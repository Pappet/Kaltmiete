//! Speichern, laden und Autosave im ganzen Spiel, mit echten Dateien.

use super::*;
use crate::intent_log::ViewPose;
use crate::menu::tests::begin;
use crate::menu::{LOAD, MENU, Page, QUICK_SAVE};
use crate::player::ViewMode;
use crate::player::tests::{frames, key, tap};
use crate::reload::tests::{args, load, program, saved, sim};
use crate::saves::Kind;
use crate::saves::tests::TempDir;
use bevy::time::TimeUpdateStrategy;
use city_core::{Intent, Money, TimeScale};
use std::collections::BTreeMap;
use std::fs;
use std::time::Duration;

fn menu(app: &App) -> &Menu {
    app.world().resource()
}

fn note(app: &App) -> &str {
    &app.world().resource::<Note>().text
}

fn hash(app: &mut App) -> (SimTime, u64) {
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    (sim.now(), sim.state_hash())
}

/// Wartet auf den Schreiber und lässt die Ansicht davon hören.
fn written(app: &mut App) {
    let wait = |mut session: ResMut<Session>, mut menu: ResMut<Menu>, mut note: ResMut<Note>| {
        session.settle(WAIT, &mut menu, &mut note);
    };
    app.world_mut().run_system_cached(wait).unwrap();
    app.update();
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            out.insert(path.display().to_string(), fs::read(&path).unwrap());
        }
    }
    out
}

/// Die Stände, die das Menü kennt, ohne Protokolle und den Beginn der Sitzung.
fn listed(dir: &Path) -> Vec<String> {
    let all = files(dir).into_keys();
    all.filter(|f| f.ends_with(".kalt") && !f.ends_with("sitzung.kalt"))
        .collect()
}

/// Spielt jedes Protokoll in `dir` nach, neben dem ein Stand liegt. Je Datei die Zahl der
/// Intents und der gleichen Hashes.
fn replayed(dir: &Path) -> BTreeMap<String, (u64, u64)> {
    let content = crate::content_dir(&args(dir));
    let checksum = content_checksum(&content).unwrap();
    let all = files(dir).into_keys();
    let all: Vec<_> = all.filter(|f| f.ends_with(".jsonl")).collect();
    let play = |file: String| {
        let registry = city_content::Registry::load_dir(&content).unwrap();
        let path = Path::new(&file);
        let report = city_headless::replay::replay_file(path, registry, checksum);
        let report = report.unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(report.divergence.is_none(), "{file}: {report:?}");
        assert!(!report.truncated, "{file}");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        (name, (report.intents, report.hashes))
    };
    all.into_iter().map(play).collect()
}

/// Stellt den Lauf auf „Max“ und den Beobachter und rechnet bis `end`, in großen Bildern.
fn run_to(app: &mut App, end: SimTime) {
    // Eine halbe Sekunde je Bild sind bei 120× 15 Spielminuten.
    let frame = TimeUpdateStrategy::ManualDuration(Duration::from_millis(500));
    app.insert_resource(frame);
    if *app.world().resource::<ViewMode>() == ViewMode::FirstPerson {
        tap(app, KeyCode::Tab);
    }
    app.world_mut().resource_mut::<Clockwork>().request = Some(TimeScale::X120);
    while sim(app).now() < end {
        app.update();
    }
}

/// Fünf Spieltage im Zeitraffer: Je Tag entsteht ein Stand, drei bleiben, und jeder lässt sich
/// laden. Der Lauf ohne Spielstände hat in jedem Bild denselben Hash.
#[test]
fn autosave_je_spieltag() {
    let (dir, other) = (TempDir::new("autosave"), TempDir::new("autosave-ohne"));
    let mut app = program(&dir.0);
    let mut plain = program(&other.0);
    begin(&mut app, "Anna");
    begin(&mut plain, "Anna");
    plain.world_mut().resource_mut::<Session>().game = None;
    // Auch ohne mitzuschreiben.
    plain.world_mut().resource_mut::<Clockwork>().log.dense = None;
    let folder = dir.0.join("anna-1");
    assert!(
        listed(&dir.0).is_empty(),
        "am ersten Morgen gibt es noch keinen"
    );
    let mut seen = Vec::new();
    for day in 1..=5 {
        for app in [&mut app, &mut plain] {
            run_to(app, SimTime::at(day, 5, 0));
        }
        written(&mut app);
        plain.update();
        assert_eq!(hash(&mut app), hash(&mut plain), "Tag {day}");
        let newest = folder.join("autosave_1.kalt");
        let (header, _) = saves::read(&newest).unwrap();
        // Im ersten Bild nach der Tagesplanung, bei 120× also höchstens eine Viertelstunde
        // später.
        let late = header.sim_time.ticks() - next_autosave(SimTime::at(day, 0, 0)).ticks();
        assert!(late <= 1_800, "Tag {day}: {late} Ticks");
        seen.push(header.sim_time);
        assert_eq!(listed(&folder).len(), seen.len().min(3));
    }
    assert!(listed(&other.0).is_empty(), "ohne Spiel kein Stand");
    // Jeder der drei hat noch sein Protokoll, und jedes ergibt dieselben Hashes: einen Tag bei
    // 120×, also mindestens alle zehn Spielminuten einen.
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);
    let logs = replayed(&folder);
    let names: Vec<_> = logs.keys().map(String::as_str).collect();
    let want = [
        "autosave_1.jsonl",
        "autosave_2.jsonl",
        "autosave_3.jsonl",
        "schliessen.jsonl",
        "sitzung.jsonl",
    ];
    assert_eq!(names, want);
    for day in &want[1..3] {
        assert!(logs[*day].1 >= 144, "{day}: {:?}", logs[*day]);
    }
    let mut list = Saves::new(dir.0.clone()).list();
    list.retain(|e| e.kind != Kind::Closing);
    let times: Vec<_> = list.iter().map(|e| e.head.as_ref().unwrap().at).collect();
    assert_eq!(times, [seen[4], seen[3], seen[2]]);
    for entry in &list {
        assert_eq!(entry.kind, Kind::Auto);
        load(&mut plain, &entry.path);
        let at = entry.head.as_ref().unwrap().at;
        assert!(sim(&plain).now() - at < 60);
    }
}

/// Ohne eigenen Ordner gibt es keine Messung: Die Stände des Spielers fände sie sonst selbst.
#[test]
fn messung_nur_im_eigenen_ordner() {
    let file = std::env::temp_dir().join("messung.json");
    for scene in &crate::measure::GAME_SCENES {
        let list = ["--messen", "--messszene", scene.key, "--messdatei"];
        let list = list.into_iter().chain(file.to_str()).map(str::to_owned);
        let mut args = crate::args::parse(list).unwrap();
        let dir = args.saves.clone().unwrap();
        assert!(dir.starts_with(std::env::temp_dir()));
        assert_ne!(Some(&dir), saves::system_dir().as_ref());
        assert!(Session::new(&args).is_ok());
        args.saves = None;
        assert!(Session::new(&args).is_err(), "{}", scene.key);
    }
}

/// Schnellspeichern, etwas anderes tun, laden: dieselbe Welt, und danach läuft sie bitgleich
/// weiter wie ohne Unterbrechung.
#[test]
fn schnell_speichern_und_laden() {
    let dir = TempDir::new("schnell");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 60);
    {
        let mut player = app.world_mut().resource_mut::<Player>();
        (player.yaw, player.pitch) = (33.0, -12.0);
    }
    frames(&mut app, 10);
    app.world_mut().resource_mut::<Clockwork>().paused = true;
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    let (at, before) = hash(&mut app);
    assert_eq!(note(&app), format!("Gespeichert: {}", moment(at)));
    let player = app.world().resource::<Player>();
    let stood = (player.walk.foot, player.yaw, player.pitch);
    let path = dir.0.join("anna-1/schnell.kalt");
    let (header, _) = saves::read(&path).unwrap();
    assert_eq!((header.sim_time, header.state_hash), (at, before));

    // Dieselben Ticks ohne Ansicht: einmal weiter, einmal aus der Datei.
    let onward = |sim: &mut SimWorld| {
        sim.push_intent(sim.now(), Intent::SetAutopilot(true))
            .unwrap();
        sim.run_until(at + SimTime::TICKS_PER_DAY, true);
        sim.state_hash()
    };
    app.world_mut().resource_mut::<Clockwork>().paused = false;
    app.world_mut().resource_mut::<Player>().yaw = 170.0;
    let on = onward(&mut app.world_mut().resource_mut::<Sim>().0);
    // Über die Liste: `F9`, Eingabe.
    tap(&mut app, LOAD);
    assert_eq!(menu(&app).page, Some(Page::Load));
    assert_eq!(menu(&app).entries.len(), 1);
    app.world_mut()
        .write_message(bevy::input::keyboard::KeyboardInput {
            key_code: KeyCode::Enter,
            logical_key: bevy::input::keyboard::Key::Enter,
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    let session = app.world().resource::<Session>();
    let opened = session.open(&path, "mini", &ModelSet::default()).unwrap();
    let mut again = opened.sim;
    assert_eq!((again.now(), again.state_hash()), (at, before));
    assert_eq!(onward(&mut again), on, "läuft bitgleich weiter");
    app.update();
    assert!(menu(&app).page.is_none(), "{:?}", menu(&app).message);
    assert!(sim(&app).now() - at < 5);
    let player = app.world().resource::<Player>();
    let stands = (player.walk.foot, player.yaw, player.pitch);
    assert!(
        stands.0.distance(stood.0) < 0.01,
        "{stands:?} statt {stood:?}"
    );
    assert_eq!((stands.1, stands.2), (stood.1, stood.2));
    assert_eq!(note(&app), format!("Geladen: Anna, {}", moment(at)));
}

/// Kaputte, fremde und zu neue Dateien: eine Meldung, das Spiel läuft unverändert weiter, und
/// keine Datei ist angefasst.
#[test]
fn kaputte_dateien_schaden_nicht() {
    let dir = TempDir::new("kaputt");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    let folder = dir.0.join("anna-1");
    let good = fs::read(folder.join("schnell.kalt")).unwrap();
    let mut newer = good.clone();
    newer[4..8].copy_from_slice(&7_u32.to_le_bytes());
    let mut flipped = good.clone();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 0x10;
    // Lesbar, aber der Zustand gehört nicht zu seinem Hash.
    let (mut header, game) = saves::read(&folder.join("schnell.kalt")).unwrap();
    header.state_hash ^= 1;
    let mut other_hash = Vec::new();
    game.write(&header, &mut other_hash).unwrap();
    // Ein Viertel, das es im Fenster nicht gibt.
    let (header, mut game) = saves::read(&folder.join("schnell.kalt")).unwrap();
    game.setup.scenario["district"] = "anderswo".into();
    let mut elsewhere = Vec::new();
    game.write(&header, &mut elsewhere).unwrap();
    let bad: [(&str, &[u8], &str); 7] = [
        ("leer", b"", "kein Spielstand"),
        ("fremd", b"PNG und noch viel mehr", "kein Spielstand"),
        ("halb", &good[..middle], "unvollständig"),
        ("bit", &flipped, "beschädigt"),
        ("neu", &newer, "neueren Version"),
        ("hash", &other_hash, "beschädigt"),
        ("ort", &elsewhere, "anderen Viertel"),
    ];
    for (name, bytes, _) in &bad {
        fs::write(folder.join(format!("{name}.kalt")), bytes).unwrap();
    }
    let before = files(&dir.0);
    tap(&mut app, MENU);
    let stood = hash(&mut app);
    for (name, _, why) in &bad {
        let path = folder.join(format!("{name}.kalt"));
        let mut menu = app.world_mut().resource_mut::<Menu>();
        menu.message = None;
        menu.wish = Some(Wish::Load(path));
        app.update();
        let menu = self::menu(&app);
        let message = &menu.message.as_ref().expect(name).text;
        assert!(message.contains(why), "{name}: {message}");
        assert!(menu.page.is_some(), "{name}: das Menü bleibt offen");
        assert_eq!(menu.playing.as_ref().unwrap().name, "Anna");
        assert_eq!(hash(&mut app), stood, "{name}");
    }
    assert_eq!(files(&dir.0), before);
}

/// Lässt sich nicht schreiben, sagt es die Ansicht, und das Spiel geht weiter. „Speichern und
/// beenden“ beendet dann nicht.
#[test]
fn schreiben_scheitert() {
    let dir = TempDir::new("voll");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    // Wo der Ordner hin soll, liegt eine Datei.
    written(&mut app);
    fs::remove_dir_all(dir.0.join("anna-1")).unwrap();
    fs::write(dir.0.join("anna-1"), b"im Weg").unwrap();
    app.world_mut().resource_mut::<Menu>().wish = Some(Wish::SaveAndQuit);
    app.update();
    written(&mut app);
    assert!(
        note(&app).starts_with("Speichern fehlgeschlagen"),
        "{}",
        note(&app)
    );
    assert!(app.should_exit().is_none());
    let at = sim(&app).now();
    frames(&mut app, 60);
    assert!(sim(&app).now() > at);
    fs::remove_file(dir.0.join("anna-1")).unwrap();
    app.world_mut().resource_mut::<Menu>().wish = Some(Wish::SaveAndQuit);
    for _ in 0..500 {
        app.update();
        if app.should_exit().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.should_exit().is_some(), "gespeichert und beendet");
    assert!(saves::read(&dir.0.join("anna-1/schnell.kalt")).is_ok());
}

/// Fenster zu: Der Stand liegt auf seinem eigenen Platz, der andere bleibt, und „Fortsetzen“
/// macht genau dort weiter, auch wenn davor ein älterer geladen war.
#[test]
fn schliessen_speichert() {
    let dir = TempDir::new("schliessen");
    let folder = dir.0.join("anna-1");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    let quick = fs::read(folder.join("schnell.kalt")).unwrap();
    frames(&mut app, 90);
    load(&mut app, &folder.join("schnell.kalt"));
    frames(&mut app, 60);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let end = hash(&mut app);
    drop(app);
    assert_eq!(listed(&folder).len(), 2);
    assert_eq!(fs::read(folder.join("schnell.kalt")).unwrap(), quick);
    let (header, _) = saves::read(&folder.join("schliessen.kalt")).unwrap();
    assert_eq!((header.sim_time, header.state_hash), end);

    let mut app = program(&dir.0);
    let newest = menu(&app).newest().unwrap();
    assert_eq!(newest.kind, Kind::Closing);
    tap(&mut app, KeyCode::Enter);
    assert!(menu(&app).page.is_none(), "{:?}", menu(&app).message);
    assert!(sim(&app).now() - end.0 < 5);
}

/// Nichts zu speichern: im Startmenü, nach „Beenden, ohne zu speichern“ und wenn der Tick schon
/// gespeichert ist. Ein Fehler hält das Beenden nicht auf.
#[test]
fn schliessen_ohne_stand() {
    let dir = TempDir::new("schliessen-ohne");
    let closing = dir.0.join("anna-1/schliessen.kalt");
    let mut app = program(&dir.0);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);
    assert!(files(&dir.0).is_empty(), "im Startmenü");

    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    app.world_mut().resource_mut::<Menu>().wish = Some(Wish::Quit);
    app.update();
    assert!(app.should_exit().is_some());
    drop(app);
    assert!(listed(&dir.0).is_empty(), "ohne zu speichern");

    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    app.world_mut().resource_mut::<Clockwork>().paused = true;
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);
    assert!(!closing.exists(), "schon gespeichert");

    fs::remove_dir_all(dir.0.join("anna-1")).unwrap();
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    written(&mut app);
    fs::remove_dir_all(dir.0.join("anna-1")).unwrap();
    fs::write(dir.0.join("anna-1"), b"im Weg").unwrap();
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let message = &menu(&app).message.as_ref().unwrap().text;
    assert!(message.starts_with("Speichern fehlgeschlagen"), "{message}");
    drop(app);
    assert_eq!(fs::read(dir.0.join("anna-1")).unwrap(), b"im Weg");
}

/// Ein neues Spiel ist dieselbe Welt wie `city_view --fp`, gleich welches Spiel davor lief,
/// und überschreibt kein altes mit demselben Namen.
#[test]
fn neues_spiel_ist_immer_gleich() {
    let dir = TempDir::new("gleich");
    let args = args(&dir.0);
    let mut scenario = crate::read_scenario(&args).unwrap();
    let started = entry::start_of(&args, &mut scenario).unwrap();
    let built = crate::build(&started, scenario, SimTime::ZERO, |_| ModelSet::default());
    let mut want = built.unwrap().1;
    let mut app = program(&dir.0);
    for round in 1..=2 {
        let session = app.world().resource::<Session>();
        let mut opened = session.new_game("Anna", &ModelSet::default()).unwrap();
        assert_eq!(opened.sim.state_hash(), want.state_hash(), "Runde {round}");
        begin(&mut app, "Anna");
        frames(&mut app, 30);
        tap(&mut app, QUICK_SAVE);
        written(&mut app);
        assert!(dir.0.join(format!("anna-{round}/schnell.kalt")).exists());
        tap(&mut app, MENU);
    }
}

/// Ein Stand, der von Hand im Ordner liegt, lädt, bleibt aber, wie er ist: Das Spiel schreibt
/// in einem neuen Ordner weiter.
#[test]
fn fremder_stand_bleibt() {
    let dir = TempDir::new("fremd");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    let (header, mut game) = saves::read(&dir.0.join("anna-1/schnell.kalt")).unwrap();
    // Wie aus `city_headless`: ohne Namen und ohne Blick.
    (game.setup.name, game.look) = (None, None);
    let path = dir.0.join("stand.kalt");
    let mut bytes = Vec::new();
    game.write(&header, &mut bytes).unwrap();
    fs::write(&path, &bytes).unwrap();
    load(&mut app, &path);
    assert_eq!(menu(&app).playing.as_ref().unwrap().name, UNNAMED);
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    assert!(dir.0.join("ohne-namen-1/schnell.kalt").exists());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

/// Ein Stand mit Name und Blick trägt ein Protokoll (Notiz 0071): Es spielt sich nach, auch
/// aus einem Fehlerpaket. So kann das Mitschreiben im Spiel daran anschließen.
#[test]
fn stand_der_ansicht_nachspielen() {
    let dir = TempDir::new("protokoll");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    let (header, game) = saves::read(&dir.0.join("anna-1/schnell.kalt")).unwrap();
    assert!(game.look.is_some() && game.setup.name.as_deref() == Some("Anna"));
    let session = app.world().resource::<Session>();
    let path = dir.0.join("anna-1/schnell.kalt");
    let opened = session.open(&path, "mini", &ModelSet::default());
    let mut sim = opened.unwrap().sim;

    let folder = dir.0.join("auto");
    let saves = city_save::file::Autosaves::new(&folder);
    let mut log = city_save::session::SessionLog::new(saves);
    log.store(&mut sim, &header, &game).unwrap();
    let on = Intent::SetAutopilot(true);
    log.intent(&mut sim, &on);
    sim.push_intent(sim.now(), on).unwrap();
    let end = sim.now() + SimTime::TICKS_PER_HOUR;
    while sim.now() < end {
        let stop = log.next_stop(sim.now(), end);
        sim.run_until(stop, true);
        log.checkpoint(&mut sim);
    }
    log.finish(&mut sim);
    assert!(log.take_error().is_none());

    let content = crate::content_dir(&args(&dir.0));
    let checksum = content_checksum(&content).unwrap();
    let protocol = folder.join("autosave_1.jsonl");
    let bundle = dir.0.join("fehler");
    city_headless::package::package(&protocol, &content, &bundle).unwrap();
    for file in [protocol, bundle.join(city_headless::package::PROTOCOL)] {
        let registry = city_content::Registry::load_dir(&content).unwrap();
        let report = city_headless::replay::replay_file(&file, registry, checksum).unwrap();
        assert_eq!((report.intents, report.last_equal), (1, Some(end)));
        assert!(report.divergence.is_none(), "{report:?}");
    }
}

/// Ein Abend und eine Nacht, gespielt wie am Bildschirm: gehen und schauen bei 1×, Autopilot mit
/// 20×, Schlaf mit 120× über den Autosave hinweg, dazwischen gespeichert, geladen und am Ende
/// geschlossen. Jedes Protokoll beginnt an seinem Stand und ergibt an jedem Prüfpunkt denselben
/// Hash.
#[test]
fn protokolle_einer_sitzung() {
    let dir = TempDir::new("mitschreiben");
    let folder = dir.0.join("anna-1");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    key(&mut app, KeyCode::KeyW, true);
    frames(&mut app, 40);
    key(&mut app, KeyCode::KeyW, false);
    for _ in 0..20 {
        app.world_mut().resource_mut::<Player>().yaw += 7.0;
        app.update();
    }
    tap(&mut app, QUICK_SAVE);
    frames(&mut app, 60);
    written(&mut app);
    let first = replay_lines(&folder.join("sitzung.jsonl"));
    assert!(first.iter().any(|l| l.contains("pose")), "Posen bei 1×");

    // Bis zum Abend mit dem Autopilot, ein Zeitraffer wie mit `3`.
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 10);
    let frame = TimeUpdateStrategy::ManualDuration(Duration::from_millis(250));
    app.insert_resource(frame);
    while sim(&app).now() < SimTime::at(0, 22, 0) {
        if app.world().resource::<Clockwork>().scale == TimeScale::X1 {
            tap(&mut app, KeyCode::Digit3);
        }
        app.update();
    }
    // Die Nacht im Beobachter mit 120×, über den Autosave hinweg.
    tap(&mut app, KeyCode::Tab);
    app.world_mut().resource_mut::<Clockwork>().request = Some(TimeScale::X120);
    while sim(&app).now() < SimTime::at(1, 6, 0) {
        app.update();
    }
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    written(&mut app);
    load(&mut app, &folder.join("autosave_1.kalt"));
    // Er schläft noch. Das Protokoll gilt auch, wenn gleich danach wieder geladen wird.
    frames(&mut app, 60);
    written(&mut app);
    for end in ["kalt", "jsonl"] {
        let from = folder.join("sitzung").with_extension(end);
        fs::copy(&from, folder.join("schlafend").with_extension(end)).unwrap();
    }
    load(&mut app, &folder.join("schnell.kalt"));
    frames(&mut app, 60);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);

    let logs = replayed(&folder);
    let names: Vec<_> = logs.keys().map(String::as_str).collect();
    let want = [
        "autosave_1.jsonl",
        "schlafend.jsonl",
        "schliessen.jsonl",
        "schnell.jsonl",
        "sitzung.jsonl",
    ];
    assert_eq!(names, want);
    // Vom Schnellspeichern bis zum Autosave: der Tag und die halbe Nacht.
    let (intents, hashes) = logs["schnell.jsonl"];
    assert!(intents > 20 && hashes > 120, "{intents} {hashes}");
    assert!(logs["autosave_1.jsonl"].1 >= 12, "bis 06:00");
    assert!(logs["sitzung.jsonl"].0 > 10, "nach dem Laden wieder Posen");
}

/// Ein Nachbar zieht aus, während der Spieler bei 1× im Haus geht (Notiz 0080): Die Protokolle
/// davor und ab der Mitte des Auszugs ergeben an jedem Prüfpunkt denselben Hash.
#[test]
fn protokoll_ueber_einen_auszug() {
    let dir = TempDir::new("auszug-protokoll");
    let eight = SimTime::at(1, 8, 0);
    let before = saved(&dir.0, "neues_spiel", |sim| {
        let contract = city_sim::contract_id("mini", "a_flat_6");
        assert!(sim.force_eviction_for_test(contract, eight));
        sim.run_until(SimTime::from_ticks(eight.ticks() - 20), true);
        assert!(sim.departures().is_empty());
    });
    let mut app = program(&dir.0);
    load(&mut app, &before);
    let folder = app.world().resource::<Session>().game.as_ref().unwrap();
    let folder = folder.dir.clone();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        100,
    )));
    key(&mut app, KeyCode::KeyW, true);
    while sim(&app).now() < eight + 400 {
        app.update();
    }
    assert!(!sim(&app).departures().is_empty(), "mitten im Auszug");
    tap(&mut app, QUICK_SAVE);
    while !sim(&app).departures().is_empty() {
        app.update();
        assert!(sim(&app).now() < eight + SimTime::TICKS_PER_HOUR);
    }
    frames(&mut app, 30);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);
    let logs = replayed(&folder);
    for name in ["sitzung.jsonl", "schnell.jsonl"] {
        assert!(logs[name].0 > 300, "{name}: {logs:?}");
    }
}

fn replay_lines(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Stürzt das Programm ab, endet das Protokoll irgendwo. Bis zur letzten ganzen Zeile spielt es
/// nach, und dahin reicht es ohne geordnetes Ende.
#[test]
fn protokoll_nach_absturz() {
    let dir = TempDir::new("absturz");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 120);
    written(&mut app);
    let now = sim(&app).now();
    // Kein Ende, kein Schließen: So liegt die Datei nach einem Absturz da.
    let path = dir.0.join("anna-1/sitzung.jsonl");
    let whole = fs::read(&path).unwrap();
    let content = crate::content_dir(&args(&dir.0));
    let checksum = content_checksum(&content).unwrap();
    let play = |bytes: &[u8]| {
        let crash = dir.0.join("absturz.jsonl");
        fs::copy(path.with_extension("kalt"), crash.with_extension("kalt")).unwrap();
        fs::write(&crash, bytes).unwrap();
        let registry = city_content::Registry::load_dir(&content).unwrap();
        city_headless::replay::replay_file(&crash, registry, checksum).unwrap()
    };
    let report = play(&whole);
    assert!(report.divergence.is_none() && !report.truncated);
    let reached = report.last_equal.unwrap();
    assert!(now - reached <= 2, "bis {reached} von {now}");
    for cut in [1, 30, 200] {
        let report = play(&whole[..whole.len() - cut]);
        assert!(report.truncated && report.divergence.is_none(), "{cut}");
        assert!(report.hashes > 20, "{cut}: {report:?}");
    }
}

/// Lässt sich nur das Protokoll nicht schreiben, gibt es den Stand trotzdem. Das Spiel läuft
/// weiter und sagt es, und der nächste Stand beginnt ein neues Protokoll.
#[test]
fn protokoll_scheitert() {
    let dir = TempDir::new("protokoll-voll");
    let folder = dir.0.join("anna-1");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    // Ein Ordner am Platz der Datei.
    fs::create_dir(folder.join("schnell.jsonl")).unwrap();
    tap(&mut app, QUICK_SAVE);
    written(&mut app);
    assert!(saves::read(&folder.join("schnell.kalt")).is_ok());
    frames(&mut app, 2);
    assert!(app.world().resource::<Clockwork>().log.dense.is_none());
    let at = sim(&app).now();
    frames(&mut app, 60);
    assert!(sim(&app).now() > at);
    fs::remove_dir(folder.join("schnell.jsonl")).unwrap();
    tap(&mut app, QUICK_SAVE);
    frames(&mut app, 60);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    drop(app);
    let logs = replayed(&folder);
    assert!(logs["schnell.jsonl"].0 > 10, "{logs:?}");
}

/// Was Speichern und Laden kosten, für Notiz 0074:
/// `cargo test --profile ci -p city_view messung_spielstand -- --ignored --nocapture`
#[test]
#[ignore = "Messung"]
fn messung_spielstand() {
    let dir = TempDir::new("messung");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    run_to(&mut app, SimTime::at(3, 10, 0));
    written(&mut app);
    let median = |mut all: Vec<Duration>| {
        all.sort();
        format!(
            "Median {:?}, längste {:?}",
            all[all.len() / 2],
            all[all.len() - 1]
        )
    };
    let (mut in_frame, mut on_disk) = (Vec::new(), Vec::new());
    app.world_mut()
        .resource_scope(|world, mut session: Mut<Session>| {
            let player = world.resource::<Player>().clone();
            let mut clock = world.resource::<Clockwork>().clone();
            let sim = &mut world.resource_mut::<Sim>().0;
            for i in 0..200 {
                let slot = [Slot::Auto, Slot::Quick][i % 2];
                let start = Instant::now();
                session.write(slot, sim, &player, &mut clock);
                in_frame.push(start.elapsed());
                let news = session.writer.finished(WAIT).into_iter();
                on_disk.extend(news.filter_map(|n| match n {
                    News::Saved(done) => Some(done.took),
                    News::LogFailed(_) => None,
                }));
            }
        });
    let path = dir.0.join("anna-1/schnell.kalt");
    // Je Tick bei 1× mit Pose: ohne und mit Mitschreiben, im Wechsel gegen Drift.
    let pose = ViewPose {
        eye: Vec3::new(5.0, 1.6, 6.5),
        yaw_deg: 10.0,
        pitch_deg: 0.0,
    };
    let mut ticks = [Vec::new(), Vec::new()];
    app.world_mut()
        .resource_scope(|world, mut session: Mut<Session>| {
            let player = world.resource::<Player>().clone();
            let sim = &mut world.resource_mut::<Sim>().0;
            for round in 0..20 {
                let mut clock = Clockwork::new(TimeScale::X1);
                let dense = round % 2 == 1;
                if dense {
                    session.write(Slot::Quick, sim, &player, &mut clock);
                }
                let (from, start) = (sim.now(), Instant::now());
                for _ in 0..600 {
                    clock.frame(sim, Duration::from_millis(16), Some(&pose));
                    if dense {
                        session.pass_on(&mut clock);
                    }
                }
                let n = sim.now() - from;
                ticks[usize::from(dense)].push(start.elapsed() / u32::try_from(n).unwrap());
                session.writer.finished(WAIT);
            }
        });
    let [without, with] = ticks;
    println!("Je Tick ohne Mitschreiben: {}", median(without));
    println!("Je Tick mit: {}", median(with));
    let log = fs::metadata(dir.0.join("anna-1/schnell.jsonl")).unwrap();
    println!("Protokoll nach 288 Ticks: {} Byte", log.len());
    println!("Im Bild: {}", median(in_frame));
    println!("Schreiben nebenher: {}", median(on_disk));
    println!("Größe: {} Byte", fs::metadata(&path).unwrap().len());
    let time = |what: &str, mut act: Box<dyn FnMut() + '_>| {
        let all = (0..10).map(|_| {
            let start = Instant::now();
            act();
            start.elapsed()
        });
        println!("{what}: {}", median(all.collect()));
    };
    let session = app.world().resource::<Session>();
    let models = ModelSet::default();
    let open = || _ = session.open(&path, "mini", &models).unwrap();
    time("Laden, Welt bauen", Box::new(open));
    time(
        "Neues Spiel, Welt bauen",
        Box::new(|| _ = session.new_game("B", &models).unwrap()),
    );
    time("Liste lesen", Box::new(|| _ = session.saves.list()));
    time(
        "Laden mit dem ersten Bild",
        Box::new(|| load(&mut app, &path)),
    );
}

/// Ein neues Spiel mit `--balance mvp` hat das günstige Angebot, und sein Stand trägt das Profil:
/// Er lädt damit auch in einem Programm ohne die Option (Notiz 0099).
#[test]
fn balance_profil_bleibt_im_stand() {
    use city_sim::player::EstateRules;
    let due = |sim: &SimWorld| sim.world().resource::<EstateRules>().0.due_at_purchase();
    let dir = TempDir::new("profil");
    let plain = args(&dir.0);
    let profile = Args {
        balance: Some("mvp".into()),
        ..plain.clone()
    };
    let models = ModelSet::default();
    let session = Session::new(&profile).unwrap();
    let mut opened = session.new_game("Anna", &models).unwrap();
    assert_eq!(due(&opened.sim), Money::from_euros(320));

    let (setup, checksum) = (opened.game.setup.clone(), session.content_checksum);
    let (header, game) = SavedGame::capture(&mut opened.sim, setup, checksum);
    let path = dir.0.join("profil.kalt");
    game.write(&header, fs::File::create(&path).unwrap())
        .unwrap();
    let session = Session::new(&plain).unwrap();
    let loaded = session.open(&path, "mini", &models).unwrap();
    assert_eq!(due(&loaded.sim), Money::from_euros(320));
    let normal = session.new_game("Anna", &models).unwrap();
    assert_eq!(due(&normal.sim), Money::from_euros(1_320));
}
