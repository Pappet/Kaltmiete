//! Nachspielen ab einem Spielstand (Issue #173, Notiz 0071).
//!
//! Ein Spiel mit Spieler, gerechnet wie in der Ansicht: Bilder ungleicher Länge, 1× mit
//! Pose je Tick, dann Zeitraffer bis 120× über Nacht, immer mit Ereignissprung. Er kauft
//! ein, überlässt sich dem Autopiloten und schläft; mitten im Schlaf kommt der zweite
//! Autosave. Aus den Dateien rechnet das Replay denselben Verlauf.

use city_content::{PlayerStartDef, Registry, ScenarioDef, content_checksum};
use city_core::geom::mm_to_world;
use city_core::{Intent, LapseGoal, SimTime, TimeScale};
use city_headless::package::{PROTOCOL, VERSION, package};
use city_headless::replay::{ReplayReport, replay, replay_file};
use city_headless::save::setup;
use city_headless::{NavMode, RunConfig, build_world};
use city_nav::geometry::NavGeometry;
use city_save::file::{Autosaves, save_beside};
use city_save::game::SavedGame;
use city_save::replay::{ReplayEntry, ReplayLine, ReplayReader};
use city_save::session::SessionLog;
use city_sim::player::Stop;
use city_sim::{SimWorld, autosave_tick, object_id};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn registry() -> Registry {
    Registry::load_dir(content()).unwrap()
}

fn checksum() -> u64 {
    content_checksum(content()).unwrap()
}

/// Eigener leerer Ordner je Test, am Ende gelöscht.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let name = format!("kaltmiete-nachspielen-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scenario() -> ScenarioDef {
    ScenarioDef {
        player: Some(PlayerStartDef::default()),
        ..ScenarioDef::ad_hoc("mini", 1, 3)
    }
}

fn world(registry: &Registry) -> SimWorld {
    let config = RunConfig {
        nav: NavMode::Grid,
        ..RunConfig::from_scenario(&scenario())
    };
    build_world(&config, registry).unwrap().0
}

/// Ein laufendes Spiel, das mitschreibt.
struct Game {
    sim: SimWorld,
    log: SessionLog,
    registry: Registry,
    geometry: NavGeometry,
    /// Alle Eingaben, für den Lauf ohne Protokoll.
    sent: Vec<(SimTime, Intent)>,
}

impl Game {
    fn new(folder: &Path, start: SimTime) -> Self {
        let registry = registry();
        let geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
        let mut sim = world(&registry);
        sim.run_until(start, true);
        Self {
            sim,
            log: SessionLog::new(Autosaves::new(folder)),
            registry,
            geometry,
            sent: Vec::new(),
        }
    }

    fn autosave(&mut self) {
        let setup = setup(&scenario(), NavMode::Grid);
        self.log.autosave(&mut self.sim, setup, checksum()).unwrap();
        assert!(self.log.take_error().is_none());
    }

    fn send(&mut self, intent: Intent) {
        self.log.intent(&mut self.sim, &intent);
        let now = self.sim.now();
        self.sim.push_intent(now, intent.clone()).unwrap();
        self.sent.push((now, intent));
    }

    fn choose(&mut self, object: &str, interaction: &str) {
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", object),
            interaction: interaction.into(),
        });
    }

    /// Pose in der Mitte von `place`, um `step` mm versetzt.
    fn stand(&mut self, place: &str, step: i32) {
        let layout = self.registry.district_layout("mini").unwrap();
        let place = self.geometry.place(layout.place_id(place).unwrap());
        let place = place.unwrap();
        let [x0, z0, x1, z1] = place.rect_mm;
        let x = x0.midpoint(x1) + step;
        let position = mm_to_world([x, place.floor_mm + 1_650, z0.midpoint(z1)]);
        self.send(Intent::PlayerPose {
            position,
            yaw: step as f32 * 0.37,
            pitch: -5.0,
        });
    }

    /// Bei 1×: jeder Tick mit eigener Pose.
    fn walk(&mut self, place: &str, ticks: i32) {
        for step in 0..ticks {
            self.stand(place, step);
            self.ticks(1);
        }
    }

    /// Ein Bild mit höchstens `ticks` Ticks.
    fn frame(&mut self, ticks: u64) -> Stop {
        let target = self.sim.now() + ticks;
        while self.sim.now() < target {
            let stop = self.log.next_stop(self.sim.now(), target);
            let stop = self.sim.run_until_halt(stop, true);
            self.log.checkpoint(&mut self.sim);
            if stop == Stop::Halt {
                return stop;
            }
        }
        Stop::Reached
    }

    /// Ein Bild ohne Halt.
    fn ticks(&mut self, ticks: u64) {
        assert_eq!(self.frame(ticks), Stop::Reached);
    }

    /// Bilder ungleicher Länge bis `end`, mit Autosave zur festen Zeit, oder bis zum Halt.
    fn run(&mut self, end: SimTime, ticks: u64) -> Stop {
        for i in 0.. {
            let now = self.sim.now();
            let save = autosave_tick(now.day());
            if now == save {
                self.autosave();
            }
            let mut stop = end.min(now + ticks + i % 3);
            if now < save {
                stop = stop.min(save);
            }
            if now == end || self.frame(stop.ticks() - now.ticks()) == Stop::Halt {
                break;
            }
        }
        if self.sim.now() == end {
            Stop::Reached
        } else {
            Stop::Halt
        }
    }
}

/// Zwei Autosaves mit Protokoll, einmal gespielt.
struct Session {
    /// Je Platz Spielstand und Protokoll, der neueste zuerst.
    slots: [(Vec<u8>, String); 2],
    end: SimTime,
}

fn session() -> &'static Session {
    static RUN: OnceLock<Session> = OnceLock::new();
    RUN.get_or_init(play)
}

fn play() -> Session {
    let dir = TempDir::new("spiel");
    let at = |day, hour, minute| SimTime::at(day, hour, minute);
    let start = at(0, 12, 0);
    let mut game = Game::new(&dir.0, start);
    game.autosave();

    // Einkauf bei 1×, mit Fokus in LOD 0.
    game.send(Intent::SetTimeScale(TimeScale::X1));
    game.walk("kiosk_shop", 40);
    game.choose("kiosk_display_2", "goods.take_groceries");
    game.walk("kiosk_shop", 120);
    game.choose("kiosk_counter_1", "checkout.pay");
    game.walk("kiosk_shop", 300);
    assert!(game.sim.lod_stats().promotions > 0, "niemand in LOD 0");
    game.send(Intent::SetTimeScale(TimeScale::X20));
    assert_eq!(game.run(at(0, 13, 0), 10), Stop::Reached);
    game.send(Intent::SetTimeScale(TimeScale::X1));
    game.stand("a_flat_2_room", 0);
    game.choose("a_flat_2_fridge", "pantry.store");
    game.ticks(10);
    let quality = 0.9;
    let elapsed = 40;
    game.send(Intent::CompleteInteraction { quality, elapsed });
    game.ticks(200);

    // Nachmittag im Autopilot, dann wieder von Hand.
    game.send(Intent::SetAutopilot(true));
    game.send(Intent::SetTimeScale(TimeScale::X20));
    assert_eq!(game.run(at(0, 22, 0), 10), Stop::Reached);
    game.send(Intent::SetAutopilot(false));

    // Er duscht noch: Sonst hielte der Zeitraffer in der Nacht womöglich wegen der Hygiene an, je
    // nachdem, was der Autopilot am Nachmittag getan hat.
    game.send(Intent::SetTimeScale(TimeScale::X1));
    game.walk("community_washroom", 40);
    game.choose("community_shower", "shower.use");
    game.send(Intent::SetTimeScale(TimeScale::X20));
    assert_eq!(game.run(at(0, 22, 30), 10), Stop::Reached);
    game.stand("a_flat_2_room", 0);

    // Die Nacht bei 120×, mit dem Autosave um 04:00.
    game.choose("a_flat_2_bed", "bed.sleep");
    let until = Some(at(1, 4, 30) + 3);
    game.send(Intent::SetLapse(Some(LapseGoal { until })));
    game.send(Intent::SetTimeScale(TimeScale::X120));
    assert_eq!(game.run(at(1, 12, 0), 60), Stop::Halt);
    assert_eq!(Some(game.sim.now()), until, "{:?}", game.sim.last_halt());
    game.send(Intent::SetTimeScale(TimeScale::X1));
    game.walk("a_flat_2_room", 60);
    game.log.finish(&mut game.sim);
    assert!(game.log.take_error().is_none());

    // Mitschreiben und Speichern ändern nichts: derselbe Lauf ohne beides.
    let mut plain = world(&game.registry);
    for (tick, intent) in &game.sent {
        plain.push_intent(*tick, intent.clone()).unwrap();
    }
    let end = game.sim.now();
    plain.run_until(end, true);
    assert_eq!(plain.state_hash(), game.sim.state_hash());

    let saves = Autosaves::new(&dir.0);
    let slots = [1, 2].map(|slot| {
        let protocol = saves.protocol(slot);
        let save = std::fs::read(save_beside(&protocol)).unwrap();
        (save, std::fs::read_to_string(protocol).unwrap())
    });
    Session { slots, end }
}

fn lines(protocol: &str) -> Vec<ReplayLine> {
    let (lines, _) = ReplayReader::new(protocol.as_bytes()).unwrap();
    lines.collect::<Result<_, _>>().unwrap()
}

/// Tick einer einzelnen Zeile.
fn tick_of(line: &str) -> SimTime {
    let line: serde_json::Value = serde_json::from_str(line).unwrap();
    SimTime(line["tick"].as_u64().unwrap())
}

fn is_hash(line: &ReplayLine) -> bool {
    matches!(line.entry, ReplayEntry::Hash(_))
}

/// `city_headless` mit dem Content des Projekts: Exit-Code und stderr.
fn headless(args: &[&Path]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_city_headless"));
    let out = command.arg("--content").arg(content()).args(args);
    let out = out.output().expect("city_headless startet");
    assert!(out.stdout.is_empty(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), stderr)
}

fn replayed(dir: &TempDir, save: &[u8], protocol: &str) -> Result<ReplayReport, String> {
    dir.write("spiel.kalt", save);
    let path = dir.write("spiel.jsonl", protocol);
    replay_file(&path, registry(), checksum())
}

/// Beide Protokolle ergeben an jedem Prüfpunkt denselben Hash, auch das, das mitten im
/// Schlaf beginnt; als Funktion und im Programm. Das ist zugleich das Protokoll der CI.
#[test]
fn ab_spielstand_gleich() {
    let session = session();
    let dir = TempDir::new("gleich");
    let begins = [autosave_tick(1), SimTime::at(0, 12, 0)];
    for (i, (save, protocol)) in session.slots.iter().enumerate() {
        let lines = lines(protocol);
        let hashes = lines.iter().filter(|line| is_hash(line)).count() as u64;
        let last = if i == 0 { session.end } else { begins[0] };
        assert_eq!(lines[0].tick, begins[i]);
        assert!(is_hash(&lines[0]) && is_hash(lines.last().unwrap()));
        let want = ReplayReport {
            intents: lines.len() as u64 - hashes,
            hashes,
            last_equal: Some(last),
            ..ReplayReport::default()
        };
        println!("Platz {}: {want:?}, {} Bytes", i + 1, protocol.len());
        assert_eq!(replayed(&dir, save, protocol), Ok(want));
        let (code, stderr) = headless(&["--replay".as_ref(), &dir.0.join("spiel.jsonl")]);
        assert_eq!(code, Some(0), "{stderr}");
        assert!(
            stderr.contains(&format!("{hashes} Hashes gleich")),
            "{stderr}"
        );
        assert!(!stderr.contains("Hinweis"), "{stderr}");
    }
    // Sonst prüfte der Lauf nichts.
    let kinds = ["choose", "autopilot", "lapse", "complete", "X120", "X20"];
    for kind in kinds {
        assert!(session.slots[1].1.contains(kind), "{kind} fehlt");
    }
}

/// Zwischen zwei Hashes liegen höchstens zehn Spielminuten, und jeder Tick mit Intents
/// hat einen davor und einen danach.
#[test]
fn hashes_um_jeden_tick_mit_intents() {
    for (_, protocol) in &session().slots {
        let lines = lines(protocol);
        let ticks = |hash: bool| -> BTreeSet<u64> {
            let lines = lines.iter().filter(|line| is_hash(line) == hash);
            lines.map(|line| line.tick.ticks()).collect()
        };
        let (hashes, intents) = (ticks(true), ticks(false));
        assert_eq!(
            hashes.len(),
            lines.iter().filter(|line| is_hash(line)).count()
        );
        for tick in intents {
            assert!(hashes.contains(&tick), "vor Tick {tick}");
            assert!(hashes.contains(&(tick + 1)), "nach Tick {tick}");
        }
        for (a, b) in hashes.iter().zip(hashes.iter().skip(1)) {
            assert!(b - a <= city_save::session::HASH_EVERY, "{a} bis {b}");
        }
    }
}

/// Ein veränderter Intent: Die Abweichung beginnt genau in seinem Tick.
#[test]
fn veraenderter_intent_auf_den_tick() {
    let (save, protocol) = &session().slots[1];
    let dir = TempDir::new("anders");
    let find = |part: &str, nth: usize| {
        let mut found = protocol.lines().filter(|line| line.contains(part));
        found.nth(nth).unwrap_or_else(|| panic!("{part} fehlt"))
    };
    let pose = find("\"pose\"", 77);
    let x = pose.split(['[', ',']).nth(2).unwrap();
    let moved = (x.parse::<i32>().unwrap() + 1).to_string();
    let until = SimTime::at(1, 4, 30).ticks() + 3;
    for (what, line, from, to) in [
        ("1 mm in einer Pose", pose, x, moved.as_str()),
        (
            "andere Ware",
            find("goods.take_groceries", 0),
            "goods.take_groceries",
            "goods.take_snack",
        ),
        (
            "Dauer der Arbeit",
            find("complete", 0),
            "\"elapsed\":40",
            "\"elapsed\":41",
        ),
        ("Autopilot", find("\"autopilot\":true", 0), "true", "false"),
        ("Tempo", find("X120", 0), "X120", "X1"),
        (
            "Wecker",
            find("until", 0),
            &until.to_string(),
            &(until + 1).to_string(),
        ),
    ] {
        let tick = tick_of(line);
        let changed = line.replacen(from, to, 1);
        assert_ne!(changed, line, "{what}");
        let forged = protocol.replacen(&format!("{line}\n"), &format!("{changed}\n"), 1);
        let report = replayed(&dir, save, &forged).unwrap();
        let divergence = report.divergence.unwrap_or_else(|| panic!("{what}"));
        assert_eq!(
            (report.last_equal, divergence.tick),
            (Some(tick), tick + 1),
            "{what}"
        );
        assert_eq!(report.unchecked.map(|(_, first)| first), Some(tick));
        let (code, stderr) = headless(&["--replay".as_ref(), &dir.0.join("spiel.jsonl")]);
        assert_eq!(code, Some(1), "{what}: {stderr}");
        let place = format!("Sie entsteht in Tick {} ({tick}); darin", tick.ticks());
        assert!(stderr.contains(&place), "{what}: {stderr}");
        assert!(
            stderr.contains(&format!("weicht ab: Tick {}", tick.ticks() + 1)),
            "{what}: {stderr}"
        );
    }
    // Ohne Wirkung keine Abweichung: Vor beiden Theken steht dieselbe Schlange.
    let [one, two] = [1, 2].map(|n| object_id("mini", &format!("kiosk_counter_{n}")));
    let line = find("checkout.pay", 0);
    let other = line.replacen(&one.0.to_string(), &two.0.to_string(), 1);
    assert_ne!(line, other);
    let report = replayed(&dir, save, &protocol.replacen(line, &other, 1)).unwrap();
    assert_eq!(report.divergence, None);
    // Ein fehlender Intent fällt auf wie ein veränderter.
    let tick = tick_of(pose);
    let without = protocol.replacen(&format!("{pose}\n"), "", 1);
    let report = replayed(&dir, save, &without).unwrap();
    assert_eq!(report.last_equal, Some(tick));
    assert_eq!(report.divergence.map(|d| d.tick), Some(tick + 1));
}

/// Stehen die Hashes weit auseinander, nennt das Programm die Spanne und die Intents darin.
#[test]
fn weite_hashes_ergeben_eine_spanne() {
    let (save, protocol) = &session().slots[0];
    let dir = TempDir::new("spanne");
    let all = lines(protocol);
    let first = all.iter().position(|line| !is_hash(line)).unwrap();
    // Nach dem ersten Intent nur noch der letzte Hash, und der ist falsch.
    let mut text: Vec<String> = protocol.lines().map(str::to_owned).collect();
    let last = text.len() - 1;
    text[last] = format!("{{\"tick\":{},\"hash\":\"{:016x}\"}}", session().end.0, 7);
    let mut kept: Vec<String> = text[..=first + 1].to_vec();
    let inner = text[first + 2..last].iter();
    kept.extend(inner.filter(|line| !line.contains("\"hash\"")).cloned());
    kept.push(text[last].clone());
    dir.write("spiel.kalt", save);
    let path = dir.write("spiel.jsonl", kept.join("\n") + "\n");
    let (code, stderr) = headless(&["--replay".as_ref(), &path]);
    assert_eq!(code, Some(1), "{stderr}");
    let intents = all.iter().filter(|line| !is_hash(line)).count();
    let from = all[first].tick;
    let span = format!(
        "Sie entsteht ab Tick {} ({from}) und vor Tick",
        from.ticks()
    );
    assert!(stderr.contains(&span), "{stderr}");
    let inside = format!(
        "dazwischen {intents} Intent(s), der erste in Tick {}",
        from.0
    );
    assert!(stderr.contains(&inside), "{stderr}");
}

/// Nach einem Absturz mitten in der Zeile läuft das Protokoll bis zur letzten ganzen.
#[test]
fn abgeschnittenes_protokoll() {
    let (save, protocol) = &session().slots[0];
    let dir = TempDir::new("halb");
    let ends: Vec<usize> = protocol.match_indices('\n').map(|(i, _)| i + 1).collect();
    let all = lines(protocol);
    let count = ends.len();
    for line in [2, count / 2, count - 2, count - 1] {
        let (begin, end) = (ends[line - 1], ends[line]);
        for cut in [begin, begin + 1, (begin + end) / 2, end - 1] {
            let report = replayed(&dir, save, &protocol[..cut]).unwrap();
            // Zeile 0 ist der Kopf.
            let whole = &all[..line - 1];
            let last_hash = whole.iter().rposition(is_hash).unwrap();
            let open = &whole[last_hash + 1..];
            let hashes = whole.iter().filter(|line| is_hash(line)).count();
            let want = ReplayReport {
                intents: (whole.len() - hashes) as u64,
                hashes: hashes as u64,
                last_equal: Some(whole[last_hash].tick),
                divergence: None,
                unchecked: open.first().map(|first| (open.len() as u64, first.tick)),
                truncated: cut != begin,
            };
            assert_eq!(report, want, "Zeile {line}, Byte {cut}");
        }
    }
    let cut = protocol.len() - 3;
    let path = dir.write("spiel.jsonl", &protocol[..cut]);
    let (code, stderr) = headless(&["--replay".as_ref(), &path]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("abgeschnitten"), "{stderr}");
    assert!(stderr.contains("1 Intent(s) ab"), "{stderr}");
    // Eine kaputte Zeile mittendrin bleibt ein Fehler.
    let broken = protocol.replacen("\"hash\"", "\"hahs\"", 1);
    assert!(replayed(&dir, save, &broken).unwrap_err().contains("hahs"));
    // Vom Kopf muss alles da sein.
    let error = replayed(&dir, save, &protocol[..ends[0] - 1]).unwrap_err();
    assert!(error.contains("unvollständig"), "{error}");
}

/// Falscher Content und falscher Stand fallen vor dem Rechnen auf.
#[test]
fn unpassendes_wird_vorher_gemeldet() {
    let [(newer, protocol), (older, _)] = &session().slots;
    let dir = TempDir::new("falsch");
    let error = |save: &[u8], protocol: &str| {
        let error = replayed(&dir, save, protocol).unwrap_err();
        let (code, stderr) = headless(&["--replay".as_ref(), &dir.0.join("spiel.jsonl")]);
        assert_eq!(code, Some(2), "{stderr}");
        assert!(stderr.contains(&error), "{stderr}");
        error
    };
    let foreign = protocol.replacen(&format!("{:016x}", checksum()), "0123456789abcdef", 1);
    assert!(error(newer, &foreign).contains("anderer Content"));

    let other = error(older, protocol);
    let begins = [autosave_tick(1), SimTime::at(0, 12, 0)];
    assert!(other.contains("anderer Spielstand"), "{other}");
    for begin in begins {
        assert!(other.contains(&begin.to_string()), "{other}");
    }
    // Gleiche Zeit, gleicher Hash, aber andere anstehende Intents: Das sieht nur die
    // Prüfsumme der Datei.
    let (header, game) = SavedGame::read(newer.as_slice()).unwrap();
    let restored = city_headless::save::load(header.clone(), game, &mut registry(), checksum());
    let mut sim = restored.unwrap().sim;
    let now = sim.now();
    sim.push_intent(now + 50, Intent::AbortInteraction).unwrap();
    let setup = setup(&scenario(), NavMode::Grid);
    let (pending, game) = SavedGame::capture(&mut sim, setup, checksum());
    assert_eq!(pending, header);
    let mut bytes = Vec::new();
    game.write(&pending, &mut bytes).unwrap();
    assert!(error(&bytes, protocol).contains("anderer Spielstand"));

    assert!(error(b"kein Stand", protocol).contains("keine Speicherstand-Datei"));
    assert!(error(&newer[..newer.len() / 2], protocol).contains("Spielstand"));
    for (from, to) in [
        ("\"seed\":1", "\"seed\":2"),
        ("\"nav\":\"grid\"", "\"nav\":\"off\""),
        ("\"load_agents\":0", "\"load_agents\":3"),
    ] {
        assert_eq!(protocol.matches(from).count(), 1, "{from}");
        let error = error(newer, &protocol.replace(from, to));
        assert!(error.contains("nicht die des Spielstands"), "{error}");
    }

    std::fs::remove_file(dir.0.join("spiel.kalt")).unwrap();
    let path = dir.write("spiel.jsonl", protocol);
    let (code, stderr) = headless(&["--replay".as_ref(), &path]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("spiel.kalt"), "{stderr}");
    let error = replay(protocol.as_bytes(), registry(), checksum()).unwrap_err();
    assert!(error.contains("Spielstand"), "{error}");
}

/// Das Fehlerpaket ist vollständig, lässt sich woanders nachspielen und verrät nichts
/// über den Rechner.
#[test]
fn fehlerpaket() {
    let (save, protocol) = &session().slots[0];
    let dir = TempDir::new("geheimer-name");
    dir.write("spiel.kalt", save);
    // Auch nach einem Absturz.
    let source = dir.write("spiel.jsonl", &protocol[..protocol.len() - 3]);
    let folder = dir.0.join("neu/paket");
    let args: [&Path; 4] = ["--replay".as_ref(), &source, "--package".as_ref(), &folder];
    let (code, stderr) = headless(&args);
    assert_eq!(code, Some(0), "{stderr}");
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["fehler.jsonl", "fehler.kalt", "version.txt"]);
    let (code, stderr) = headless(&["--replay".as_ref(), &folder.join(PROTOCOL)]);
    assert_eq!(code, Some(0), "{stderr}");

    let version = std::fs::read_to_string(folder.join(VERSION)).unwrap();
    println!("{version}");
    let content = format!("Content: {:016x}\n", checksum());
    for part in [
        "Revision ",
        "Spielstand: Format 1",
        "Beginn: Tick ",
        &content,
    ] {
        assert!(version.contains(part), "{part}: {version}");
    }
    let (_, game) = SavedGame::read(save.as_slice()).unwrap();
    let state = format!("{game:?}");
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/".into());
    let root = env!("CARGO_MANIFEST_DIR");
    for text in [&version, protocol, &state] {
        for private in ["geheimer-name", home.as_str(), root] {
            assert!(!text.contains(private), "{private}");
        }
    }

    // Ein zweites Paket überschreibt das erste nicht.
    let (code, stderr) = headless(&args);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("gibt es schon"), "{stderr}");
    // Mit falschem Stand entsteht keines.
    dir.write("spiel.kalt", &session().slots[1].0);
    let wrong = dir.0.join("falsch");
    let error = package(&source, &self::content(), &wrong).unwrap_err();
    assert!(error.contains("anderer Spielstand"), "{error}");
    assert!(!wrong.exists());
    // Bei geändertem Content schon, mit Hinweis.
    dir.write("spiel.kalt", save);
    let other = dir.0.join("content");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("leer.ron"), "()").unwrap();
    package(&source, &other, &wrong).unwrap();
    let version = std::fs::read_to_string(wrong.join(VERSION)).unwrap();
    assert!(version.contains("Achtung"), "{version}");

    let (code, stderr) = headless(&["--package".as_ref(), &folder]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("braucht --replay"), "{stderr}");
}

/// Ein Fehler am Protokoll kostet weder Stand noch Spiel, einer am Stand nicht das
/// laufende Protokoll.
#[test]
fn fehler_beim_mitschreiben() {
    let dir = TempDir::new("gesperrt");
    let mut game = Game::new(&dir.0, SimTime::at(0, 6, 0));
    let saves = Autosaves::new(&dir.0);
    let setup = || setup(&scenario(), NavMode::Grid);
    // Am Platz des Protokolls liegt ein Ordner.
    std::fs::create_dir(saves.protocol(1)).unwrap();
    game.log
        .autosave(&mut game.sim, setup(), checksum())
        .unwrap();
    assert!(game.log.take_error().is_some() && game.log.take_error().is_none());
    assert_eq!(saves.existing().len(), 1);
    game.send(Intent::SetTimeScale(TimeScale::X5));
    game.ticks(5);
    assert!(game.log.take_error().is_none());

    std::fs::remove_dir(saves.protocol(1)).unwrap();
    game.autosave();
    // Am Platz der Zwischendatei liegt ein Ordner: Der Stand scheitert.
    let blocked = dir.0.join("autosave_1.kalt.tmp");
    std::fs::create_dir(&blocked).unwrap();
    game.ticks(5);
    let failed = game.log.autosave(&mut game.sim, setup(), checksum());
    assert!(failed.is_err());
    game.send(Intent::SetTimeScale(TimeScale::X20));
    game.ticks(5);
    let end = game.sim.now();
    game.log.finish(&mut game.sim);
    let report = replay_file(&saves.protocol(1), registry(), checksum()).unwrap();
    assert_eq!((report.intents, report.last_equal), (1, Some(end)));
    assert_eq!(report.divergence, None);
}

/// Was das Mitschreiben bei 1× kostet (Notiz 0071):
///   cargo test --release -p city_headless --test nachspielen messung -- --ignored --nocapture
#[test]
#[ignore = "Messung"]
fn messung() {
    const TICKS: i32 = 7_200;
    let time = |record: bool| {
        let dir = TempDir::new("messung");
        let mut game = Game::new(&dir.0, SimTime::at(1, 7, 0));
        if record {
            game.autosave();
        }
        game.send(Intent::SetTimeScale(TimeScale::X1));
        let start = std::time::Instant::now();
        game.walk("bakery_shop", TICKS);
        let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(TICKS);
        game.log.finish(&mut game.sim);
        let protocol = Autosaves::new(&dir.0).protocol(1);
        let bytes = std::fs::metadata(protocol).map_or(0, |file| file.len());
        (us, bytes as f64 / f64::from(TICKS))
    };
    for record in [false, true, false, true] {
        let (us, bytes) = time(record);
        println!("mitschreiben {record}: {us:.0} µs und {bytes:.0} Byte je Tick");
    }
}
