//! Speichern, laden und Autosave im ganzen Spiel, mit echten Dateien.

use super::*;
use crate::menu::tests::begin;
use crate::menu::{LOAD, MENU, Page, QUICK_SAVE};
use crate::player::ViewMode;
use crate::player::tests::{frames, tap};
use crate::reload::tests::{args, load, program, sim};
use crate::saves::Kind;
use crate::saves::tests::TempDir;
use bevy::time::TimeUpdateStrategy;
use city_core::{Intent, TimeScale};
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
    let folder = dir.0.join("anna-1");
    assert!(!folder.exists(), "am ersten Morgen gibt es noch keinen");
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
        assert_eq!(files(&folder).len(), seen.len().min(3));
    }
    assert!(files(&other.0).is_empty(), "ohne Spiel kein Stand");
    let list = Saves::new(dir.0.clone()).list();
    let times: Vec<_> = list.iter().map(|e| e.head.as_ref().unwrap().at).collect();
    assert_eq!(times, [seen[4], seen[3], seen[2]]);
    for entry in &list {
        assert_eq!(entry.kind, Kind::Auto);
        load(&mut plain, &entry.path);
        let at = entry.head.as_ref().unwrap().at;
        assert!(sim(&plain).now() - at < 60);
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
    assert_eq!(files(&folder).len(), 2);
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
    assert!(files(&dir.0).is_empty(), "ohne zu speichern");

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
            let sim = &mut world.resource_mut::<Sim>().0;
            for i in 0..200 {
                let start = Instant::now();
                let slot = [Slot::Auto, Slot::Quick][i % 2];
                let start = Instant::now();
                session.write(slot, sim, &player);
                in_frame.push(start.elapsed());
                on_disk.extend(session.writer.finished(WAIT).iter().map(|d| d.took));
            }
        });
    let path = dir.0.join("anna-1/schnell.kalt");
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
