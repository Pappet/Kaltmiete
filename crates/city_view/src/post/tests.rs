//! Das Postfach mit den Tasten des Spiels, im Viertel mit Spieler und Physik.

use super::*;
use crate::act::tests::{
    MORNING, clock, note, pace, playing, playing_scenario, record_path, replayed, sim, town,
};
use crate::act_text;
use crate::args::{Args, PlayerChoice};
use crate::intent_log::LogEntry;
use crate::locks::tests::game;
use crate::player::Player;
use crate::player::tests::{frames, key, tap};
use crate::walk_tests::registry;
use bevy::window::CursorOptions;
use bevy::window::PrimaryWindow;
use city_content::PlayerStartDef;
use city_core::{Money, SimTime, TimeScale};
use city_sim::Households;
use city_sim::object_id;
use city_sim::player::MessageKind;
use city_sim::rent::DunningStage;

const RADIATOR: &str = "a_flat_2_radiator";
const FAUCET: &str = "a_flat_2_faucet";
const STOVE: &str = "a_flat_2_stove";

fn post(app: &App) -> &Post {
    app.world().resource()
}

fn toast(app: &App) -> Option<(String, Vec<String>)> {
    let now = app.world().resource::<Toast>().text.as_ref()?;
    let titles = now.titles.iter().map(|t| t.text.clone()).collect();
    Some((now.heading.clone(), titles))
}

fn sim_mut(app: &mut App) -> &mut SimWorld {
    &mut app.world_mut().resource_mut::<Sim>().into_inner().0
}

fn fail(app: &mut App, key: &str) -> ObjectId {
    let object = object_id("mini", key);
    assert!(sim_mut(app).fail_object_for_test(object));
    object
}

/// Gesendete Meldungen, Lesemarken und Zahlungen in Reihenfolge.
fn wishes(app: &App) -> Vec<Intent> {
    let entries = clock(app).log.entries.iter();
    let posts = entries.filter_map(|e| match e {
        LogEntry::Intent(
            _,
            i @ (Intent::ReportDefect { .. }
            | Intent::MarkMessagesRead { .. }
            | Intent::DecideRepair { .. }
            | Intent::PayBill { .. }
            | Intent::PayArrears { .. }),
        ) => Some(i.clone()),
        _ => None,
    });
    posts.collect()
}

fn report(object: ObjectId) -> Intent {
    Intent::ReportDefect { object }
}

fn read(up_to: u64) -> Intent {
    Intent::MarkMessagesRead { up_to }
}

/// Bis in das Bild gleich nach einem Tick. Bei 144 Bildern je Sekunde folgen dann
/// mindestens drei ohne.
fn after_a_tick(app: &mut App) -> SimTime {
    let before = sim(app).now();
    while sim(app).now() == before {
        app.update();
    }
    sim(app).now()
}

fn unread(app: &App) -> usize {
    post(app).unread_count(sim(app))
}

/// Ein Fenster mit Fokus, wie im Spiel.
fn with_window(app: &mut App) -> Entity {
    let window = Window {
        focused: true,
        ..default()
    };
    let parts = (window, CursorOptions::default(), PrimaryWindow);
    app.world_mut().spawn(parts).id()
}

/// `P`, Eingabe: Der Mangel ist gemeldet. Zweimal Eingabe vor dem nächsten Tick meldet
/// einmal, danach ist nichts mehr zu melden. Schließen markiert alles als gelesen.
#[test]
fn melden_mit_den_tasten() {
    for enter in [KeyCode::Enter, KeyCode::NumpadEnter] {
        let mut app = town(144.0, MORNING);
        let radiator = fail(&mut app, RADIATOR);
        frames(&mut app, 2);
        assert_eq!(unread(&app), 1);
        tap(&mut app, KeyCode::KeyP);
        assert!(post(&app).open);
        assert_eq!(post(&app).pick, Some(Pick::Defect(radiator)));
        assert_eq!(wishes(&app), [], "Öffnen sendet nichts");
        let tick = after_a_tick(&mut app);
        for down in [true, false, true] {
            key(&mut app, enter, down);
            app.update();
        }
        assert_eq!(sim(&app).now(), tick, "noch kein Tick");
        assert_eq!(wishes(&app), [report(radiator)]);
        key(&mut app, enter, false);
        frames(&mut app, 20);
        assert!(note(&app).starts_with("Mangel gemeldet: Heizkörper"));
        assert!(sim(&app).player_defects()[0].reported_at.is_some());
        assert!(post(&app).reporting.is_empty());
        tap(&mut app, enter);
        frames(&mut app, 20);
        assert_eq!(wishes(&app), [report(radiator)], "schon gemeldet");
        assert_eq!(unread(&app), 1, "offen bleibt es ungelesen");
        tap(&mut app, KeyCode::KeyP);
        assert!(!post(&app).open);
        frames(&mut app, 20);
        assert_eq!(wishes(&app), [report(radiator), read(0)]);
        // Geschlossen meldet Eingabe nichts.
        fail(&mut app, FAUCET);
        tap(&mut app, enter);
        frames(&mut app, 20);
        assert_eq!(wishes(&app).len(), 2);
    }
}

/// Pfeil hoch und runter blättern, gehalten in festem Takt, und neigen den Blick solange
/// nicht. Links und rechts drehen weiter, und er kann gehen.
#[test]
fn blaettern_mit_den_pfeilen() {
    let mut app = town(100.0, MORNING);
    let broken = [RADIATOR, FAUCET, STOVE].map(|k| fail(&mut app, k));
    frames(&mut app, 2);
    let view = |app: &App| {
        let player = app.world().resource::<Player>();
        (player.yaw, player.pitch)
    };
    let row = |app: &App| {
        let entries = post(app).mail(sim(app)).entries();
        assert_eq!(entries.len(), 6);
        assert_eq!(entries.get(post(app).row).copied(), post(app).pick);
        post(app).row
    };
    tap(&mut app, KeyCode::KeyP);
    let start = view(&app);
    assert_eq!(row(&app), 0);
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(row(&app), 0, "oben ist Schluss");
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(row(&app), 1);
    assert_eq!(post(&app).pick, Some(Pick::Defect(broken[1])));
    // Gehalten: 0,4 s Pause, dann alle 0,1 s.
    key(&mut app, KeyCode::ArrowUp, true);
    app.update();
    assert_eq!(row(&app), 0);
    key(&mut app, KeyCode::ArrowUp, false);
    key(&mut app, KeyCode::ArrowDown, true);
    app.update();
    assert_eq!(row(&app), 1);
    frames(&mut app, 38);
    assert_eq!(row(&app), 1);
    frames(&mut app, 4);
    assert_eq!(row(&app), 2);
    frames(&mut app, 10);
    assert_eq!(row(&app), 3);
    frames(&mut app, 100);
    assert_eq!(row(&app), 5, "unten auch");
    key(&mut app, KeyCode::ArrowDown, false);
    app.update();
    assert_eq!(post(&app).pick, Some(Pick::Message(0)), "die älteste");
    // Eine Nachricht lässt sich nicht melden.
    tap(&mut app, KeyCode::Enter);
    assert_eq!((view(&app), wishes(&app)), (start, vec![]));

    key(&mut app, KeyCode::ArrowLeft, true);
    key(&mut app, KeyCode::ArrowUp, true);
    frames(&mut app, 10);
    let (yaw, pitch) = view(&app);
    assert!(yaw > start.0 + 5.0 && pitch == start.1, "{yaw} {pitch}");
    key(&mut app, KeyCode::ArrowLeft, false);
    let foot = app.world().resource::<Player>().walk.foot;
    key(&mut app, KeyCode::KeyS, true);
    frames(&mut app, 50);
    key(&mut app, KeyCode::KeyS, false);
    assert!(app.world().resource::<Player>().walk.foot.distance(foot) > 0.3);
    // Zu gilt die Taste wieder dem Blick.
    tap(&mut app, KeyCode::KeyP);
    frames(&mut app, 10);
    assert!(view(&app).1 > start.1 + 5.0);
}

/// Im Beobachter tut `P` nichts, und `Tab` schließt. Ohne Fokus des Fensters wirkt keine
/// Taste.
#[test]
fn nur_zu_fuss_und_mit_fokus() {
    let mut app = town(60.0, MORNING);
    let window = with_window(&mut app);
    let radiator = fail(&mut app, RADIATOR);
    frames(&mut app, 2);
    tap(&mut app, KeyCode::KeyP);
    assert!(post(&app).open);
    app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
    for code in [KeyCode::Enter, KeyCode::KeyP] {
        tap(&mut app, code);
    }
    assert!(post(&app).open);
    app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
    assert_eq!(wishes(&app), []);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::Observer);
    assert!(!post(&app).open);
    frames(&mut app, 5);
    assert_eq!(wishes(&app), [read(0)], "auch so gelesen");
    for code in [KeyCode::KeyP, KeyCode::Enter] {
        tap(&mut app, code);
        assert!(!post(&app).open);
    }
    assert_eq!(wishes(&app).len(), 1);
    tap(&mut app, KeyCode::Tab);
    assert!(!post(&app).open);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(wishes(&app)[1..], [report(radiator)]);
}

/// Die Wahl hängt am Eintrag, nicht an der Zeile. Verschwindet er, gilt, was nachrückt.
#[test]
fn wahl_bleibt_beim_eintrag() {
    let mut app = town(60.0, MORNING);
    let radiator = fail(&mut app, RADIATOR);
    frames(&mut app, 2);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(
        (post(&app).pick, post(&app).row),
        (Some(Pick::Message(0)), 1)
    );
    // Ein Mangel und eine Nachricht mehr, beide darüber.
    let faucet = fail(&mut app, FAUCET);
    frames(&mut app, 2);
    assert_eq!(
        (post(&app).pick, post(&app).row),
        (Some(Pick::Message(0)), 3)
    );
    for _ in 0..2 {
        tap(&mut app, KeyCode::ArrowUp);
    }
    assert_eq!(post(&app).pick, Some(Pick::Defect(faucet)));
    // Mit der Räumung sind die Mängel weg, und die Zeilen rücken nach.
    let id = sim(&app).player().unwrap();
    assert!(sim_mut(&mut app).despawn_agent(id));
    frames(&mut app, 2);
    assert_eq!(
        (post(&app).pick, post(&app).row),
        (Some(Pick::Message(0)), 1)
    );
    tap(&mut app, KeyCode::Enter);
    assert_eq!(wishes(&app), []);
    assert_ne!(radiator, faucet);

    // Ist der erste Mangel schon gemeldet, beginnt es beim nächsten, sonst bei der Post.
    let mut app = town(60.0, MORNING);
    let radiator = fail(&mut app, RADIATOR);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 5);
    for want in [Pick::Message(0), Pick::Message(0)] {
        tap(&mut app, KeyCode::KeyP);
        tap(&mut app, KeyCode::KeyP);
        assert_eq!(post(&app).pick, Some(want));
    }
    tap(&mut app, KeyCode::KeyP);
    let faucet = fail(&mut app, FAUCET);
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(post(&app).pick, Some(Pick::Defect(faucet)));
    assert_eq!(wishes(&app)[0], report(radiator));
    // Ein leeres Postfach lässt sich auch öffnen.
    let mut app = town(60.0, MORNING);
    tap(&mut app, KeyCode::KeyP);
    for code in [KeyCode::ArrowDown, KeyCode::Enter, KeyCode::KeyP] {
        tap(&mut app, code);
    }
    frames(&mut app, 5);
    assert_eq!((post(&app).pick, wishes(&app)), (None, vec![]));
}

/// Je Schließen höchstens eine Lesemarke und nur, wenn sie etwas ändert, bei jedem Tempo und
/// auch nach der Räumung.
#[test]
fn gelesen_beim_schliessen() {
    for speed in [TimeScale::X1, TimeScale::X5, TimeScale::Headless] {
        let mut app = town(144.0, MORNING);
        fail(&mut app, RADIATOR);
        pace(&mut app, speed);
        tap(&mut app, KeyCode::KeyP);
        after_a_tick(&mut app);
        for _ in 0..3 {
            // Auch vor dem nächsten Tick noch einmal auf und zu.
            tap(&mut app, KeyCode::KeyP);
            tap(&mut app, KeyCode::KeyP);
            assert_eq!(unread(&app), 0);
        }
        tap(&mut app, KeyCode::KeyP);
        frames(&mut app, 20);
        assert_eq!(wishes(&app), [read(0)], "{speed:?}");
        assert!(sim(&app).player_messages().all(|m| m.read));
        assert_eq!((post(&app).read_to, post(&app).sent), (None, None));

        // Was danach kommt, ist neu.
        fail(&mut app, FAUCET);
        frames(&mut app, 2);
        assert_eq!(unread(&app), 1);
        let id = sim(&app).player().unwrap();
        assert!(sim_mut(&mut app).despawn_agent(id));
        frames(&mut app, 2);
        assert_eq!((unread(&app), sim(&app).player()), (1, None));
        tap(&mut app, KeyCode::KeyP);
        assert!(post(&app).open);
        tap(&mut app, KeyCode::KeyP);
        frames(&mut app, 20);
        assert_eq!(wishes(&app), [read(0), read(1)], "nach der Räumung");
        assert_eq!(unread(&app), 0);
    }
}

/// Was nach dem Schließen, aber vor der Antwort dazukommt, bleibt ungelesen.
#[test]
fn neues_unterwegs_bleibt_ungelesen() {
    let mut app = town(144.0, MORNING);
    fail(&mut app, RADIATOR);
    tap(&mut app, KeyCode::KeyP);
    after_a_tick(&mut app);
    tap(&mut app, KeyCode::KeyP);
    fail(&mut app, FAUCET);
    assert_eq!(unread(&app), 1);
    // Gleich noch einmal auf und zu: Die zweite Marke wartet auf die erste.
    tap(&mut app, KeyCode::KeyP);
    key(&mut app, KeyCode::KeyP, true);
    app.update();
    assert_eq!((unread(&app), wishes(&app)), (0, vec![read(0)]));
    key(&mut app, KeyCode::KeyP, false);
    frames(&mut app, 30);
    assert_eq!(wishes(&app), [read(0), read(1)]);
    assert!(sim(&app).player_messages().all(|m| m.read));
}

/// In der Pause wartet „gelesen“ und zeigt sich schon; melden geht nicht und sagt es. Auch
/// wer im selben Bild meldet und anhält, erfährt es.
#[test]
fn pause() {
    let mut app = town(144.0, MORNING);
    let radiator = fail(&mut app, RADIATOR);
    frames(&mut app, 2);
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(note(&app), PAUSED);
    tap(&mut app, KeyCode::KeyP);
    frames(&mut app, 30);
    assert_eq!((wishes(&app), unread(&app)), (vec![], 0));
    assert_eq!(
        sim(&app).player_unread(),
        1,
        "die Simulation weiß es noch nicht"
    );
    tap(&mut app, KeyCode::KeyP);
    let shown = post(&app).mail(sim(&app)).messages[0].1;
    assert!(!shown, "wieder offen, aber nicht neu");
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!(wishes(&app), [read(0)]);
    assert_eq!(sim(&app).player_unread(), 0);

    app.world_mut().resource_mut::<Note>().text.clear();
    tap(&mut app, KeyCode::KeyP);
    key(&mut app, KeyCode::Enter, true);
    key(&mut app, KeyCode::Space, true);
    app.update();
    key(&mut app, KeyCode::Enter, false);
    key(&mut app, KeyCode::Space, false);
    app.update();
    assert!(clock(&app).paused);
    assert_eq!((note(&app), wishes(&app).len()), (PAUSED, 1));
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!(wishes(&app).len(), 1, "nichts wird nachgeholt");
    tap(&mut app, KeyCode::Enter);
    assert_eq!(wishes(&app)[1..], [report(radiator)]);

    // Ebenso beim Schließen: Hier wird nachgeholt, denn verlangt ist es schon.
    fail(&mut app, FAUCET);
    frames(&mut app, 5);
    key(&mut app, KeyCode::KeyP, true);
    key(&mut app, KeyCode::Space, true);
    app.update();
    key(&mut app, KeyCode::KeyP, false);
    key(&mut app, KeyCode::Space, false);
    frames(&mut app, 5);
    assert_eq!((wishes(&app).len(), unread(&app)), (2, 0));
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!(wishes(&app)[2..], [read(1)]);
}

/// Über 1× meldet es genauso, und das Tempo bleibt.
#[test]
fn melden_im_zeitraffer() {
    for speed in [TimeScale::X20, TimeScale::X120, TimeScale::Headless] {
        let mut app = town(60.0, MORNING);
        let radiator = fail(&mut app, RADIATOR);
        pace(&mut app, speed);
        assert_eq!(clock(&app).scale, speed);
        tap(&mut app, KeyCode::KeyP);
        tap(&mut app, KeyCode::Enter);
        assert_eq!(wishes(&app), [report(radiator)]);
        assert!(sim(&app).player_defects()[0].reported_at.is_some());
        assert!(
            note(&app).starts_with("Mangel gemeldet: "),
            "{}",
            note(&app)
        );
        assert_eq!(clock(&app).scale, speed);
    }
}

/// Melden geht auch, während etwas läuft, und bricht es nicht ab.
#[test]
fn neben_einer_interaktion() {
    let mut app = town(60.0, MORNING);
    let radiator = fail(&mut app, RADIATOR);
    let drink = Intent::ChooseInteraction {
        object: object_id("mini", FAUCET),
        interaction: "faucet.drink".into(),
    };
    app.world_mut().resource_mut::<Clockwork>().acts.push(drink);
    frames(&mut app, 3);
    let task = sim(&app).player_task();
    assert!(task.is_some());
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 3);
    assert_eq!(wishes(&app), [report(radiator)]);
    assert!(sim(&app).player_defects()[0].reported_at.is_some());
    assert_eq!(sim(&app).player_task(), task);
}

/// Einblendung: sechs Sekunden, mehrere im selben Tick zusammen, eine neue beginnt mit
/// allen von vorn, und bei offenem Postfach erscheint keine.
#[test]
fn einblendung_bei_neuer_post() {
    let mut app = town(60.0, MORNING);
    assert_eq!(toast(&app), None);
    fail(&mut app, RADIATOR);
    app.update();
    let radiator = "Heizkörper ist kaputt".to_owned();
    let one = Some(("Neue Nachricht".to_owned(), vec![radiator.clone()]));
    assert_eq!(toast(&app), one);
    frames(&mut app, 59 * 6);
    assert_eq!(toast(&app), one);
    frames(&mut app, 10);
    assert_eq!(toast(&app), None);
    frames(&mut app, 60);
    assert_eq!(toast(&app), None, "nichts doppelt");

    // Zwei im selben Tick, die alte ist nicht dabei.
    fail(&mut app, FAUCET);
    fail(&mut app, STOVE);
    app.update();
    let faucet = "Küchenspüle ist kaputt".to_owned();
    let two = vec![faucet, "Herd ist kaputt".to_owned()];
    assert_eq!(
        toast(&app),
        Some(("2 neue Nachrichten".into(), two.clone()))
    );
    // Eine dritte, kurz bevor sie weg wäre, auch in der Pause.
    frames(&mut app, 59 * 6);
    tap(&mut app, KeyCode::Space);
    fail(&mut app, "a_flat_2_toilet");
    app.update();
    assert_eq!(
        toast(&app),
        Some(("3 neue Nachrichten".into(), two.clone()))
    );
    frames(&mut app, 59 * 6);
    assert!(toast(&app).is_some());
    frames(&mut app, 10);
    assert_eq!(toast(&app), None);

    // Öffnen beendet sie, und offen kommt keine neue, auch nicht nach dem Schließen.
    fail(&mut app, "a_flat_2_bed");
    app.update();
    assert!(toast(&app).is_some());
    key(&mut app, KeyCode::KeyP, true);
    app.update();
    assert_eq!(toast(&app), None);
    key(&mut app, KeyCode::KeyP, false);
    fail(&mut app, "a_flat_2_fridge");
    frames(&mut app, 5);
    assert_eq!(toast(&app), None);
    tap(&mut app, KeyCode::KeyP);
    frames(&mut app, 30);
    assert_eq!(toast(&app), None);
}

/// Kündigung und Räumung blenden ein. Zu Hause geräumt, steht er danach in der
/// Notunterkunft, und das Postfach bleibt lesbar.
#[test]
fn raeumung_blendet_ein() {
    let mut app = town(60.0, MORNING);
    let household = sim(&app).player_household().unwrap();
    let contract = sim(&app).contracts().of_tenant(household).unwrap().id;
    let at = SimTime::at(0, 8, 0);
    assert!(sim_mut(&mut app).force_eviction_for_test(contract, at));
    app.update();
    let last = Some(("Neue Nachricht".to_owned(), vec!["Kündigung".to_owned()]));
    assert_eq!(toast(&app), last);
    let rent = sim(&app).player_rent().unwrap();
    assert_eq!((rent.dunning, rent.next), (DunningStage::Terminated, None));
    frames(&mut app, 61 * 6);
    assert_eq!(toast(&app), None);
    sim_mut(&mut app).run_until(at + 1, true);
    frames(&mut app, 3);
    assert!(sim(&app).player_homeless());
    assert_eq!(note(&app), act_text::MOVED);
    let titles = ["Du hast die Wohnung verloren", "Deine Sachen lagern"];
    let news = (
        "2 neue Nachrichten".to_owned(),
        titles.map(str::to_owned).to_vec(),
    );
    assert_eq!(toast(&app), Some(news));
    let layout = &app.world().resource::<Content>().layout;
    let foot = app.world().resource::<Player>().walk.foot;
    let mm = [foot.x, foot.y, foot.z].map(|m| (m * 1_000.0).round() as i32);
    let place = layout.place_at_mm(mm).and_then(|p| layout.place_name(p));
    assert_eq!(place, Some("Notunterkunft"));
    assert_eq!(unread(&app), 3);
    tap(&mut app, KeyCode::KeyP);
    let registry = registry();
    let page = post_text::page(&post(&app).mail(sim(&app)), &registry);
    assert_eq!(page.rent[0].text, "Du hast keinen Mietvertrag");
    assert!(page.defects.is_empty());
    assert!(
        page.messages[2]
            .text
            .ends_with("Du hast die Wohnung verloren")
    );
    tap(&mut app, KeyCode::KeyP);
    frames(&mut app, 5);
    assert_eq!((wishes(&app), unread(&app)), (vec![read(2)], 0));
}

/// Eingabe zahlt den Rückstand, wenn eine Nachricht zur offenen Miete gewählt ist, auch
/// aus dem Rest, den die Abbuchung stehen lässt.
#[test]
fn rueckstand_zahlen_mit_eingabe() {
    let args = game();
    let mut scenario = crate::read_scenario(&args).unwrap();
    // Die Abbuchung nimmt die 50 € über dem Grundbedarf und lässt 150 € stehen.
    scenario.player = Some(PlayerStartDef {
        balance: Some(Money(20_000)),
        no_benefit: true,
        ..PlayerStartDef::default()
    });
    let mut app = playing_scenario(&args, scenario, 60.0, SimTime::at(7, 7, 59), None);
    sim_mut(&mut app).run_until(SimTime::at(7, 8, 0) + 1, true);
    app.update();
    let arrears = sim(&app).player_rent().unwrap().arrears;
    assert_eq!(arrears, Money(12_425 - 5_000));
    let left = sim(&app).player_funds().unwrap();
    tap(&mut app, KeyCode::KeyP);
    let registry = registry();
    let page = post_text::page(&post(&app).mail(sim(&app)), &registry);
    assert!(page.keys.contains("Eingabe zahlt"), "{}", page.keys);
    // In der Pause ginge nichts hinaus, und das steht da.
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::Enter);
    assert_eq!((note(&app), wishes(&app).len()), (PAUSED, 0));
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::Enter);
    after_a_tick(&mut app);
    assert_eq!(sim(&app).player_rent().unwrap().arrears, Money::ZERO);
    assert_eq!(sim(&app).player_funds().unwrap(), left - arrears);
    assert_eq!(wishes(&app), [Intent::PayArrears { amount: arrears }]);
    let page = post_text::page(&post(&app).mail(sim(&app)), &registry);
    assert!(!page.keys.contains("zahlt"), "{}", page.keys);
}

/// Ein Mangel in seinem Haus: Das Postfach öffnet darauf, `J` heißt selbst machen, Eingabe
/// beauftragt den Handwerker. In der Pause geht beides nicht, und das steht da.
#[test]
fn mangel_im_eigenen_haus() {
    let args = game();
    let mut scenario = crate::read_scenario(&args).unwrap();
    scenario.player = Some(PlayerStartDef {
        balance: Some(Money(200_000)),
        place: Some("agency_office".into()),
        ..PlayerStartDef::default()
    });
    let open = SimTime::at(1, 10, 0);
    let mut app = playing_scenario(&args, scenario, 60.0, open, None);
    let world = sim_mut(&mut app);
    let minutes = |n: u64| n * SimTime::TICKS_PER_MINUTE;
    world.run_until(world.now() + minutes(6), true);
    let buy = Intent::ChooseInteraction {
        object: object_id("mini", "agency_board"),
        interaction: "estate.buy_house".into(),
    };
    world.push_intent(world.now(), buy).unwrap();
    world.run_until(world.now() + minutes(40), true);
    assert!(world.player_house().is_some());
    let object = fail(&mut app, "c_flat_1_radiator");
    let world = sim_mut(&mut app);
    // Der Mieter meldet es, sobald er zu Hause etwas anfängt.
    while world.player_house_defects().is_empty() {
        world.run_until(world.now() + minutes(30), true);
    }
    app.update();
    tap(&mut app, KeyCode::KeyP);
    let registry = registry();
    let page = |app: &App| post_text::page(&post(app).mail(sim(app)), &registry);
    assert_eq!(
        page(&app).defects[1].text,
        "> Heizkörper, Wohnung C1 · offen"
    );
    for key in [KeyCode::KeyJ, KeyCode::Enter] {
        tap(&mut app, KeyCode::Space);
        tap(&mut app, key);
        assert_eq!((note(&app), wishes(&app).len()), (PAUSED, 0));
        tap(&mut app, KeyCode::Space);
    }
    tap(&mut app, KeyCode::KeyJ);
    after_a_tick(&mut app);
    assert_eq!(
        page(&app).defects[1].text,
        "> Heizkörper, Wohnung C1 · machst du"
    );
    tap(&mut app, KeyCode::Enter);
    after_a_tick(&mut app);
    assert_eq!(
        page(&app).defects[1].text,
        "> Heizkörper, Wohnung C1 · beauftragt"
    );
    let decide = |by| Intent::DecideRepair { object, by };
    assert_eq!(
        wishes(&app),
        [decide(RepairBy::Myself), decide(RepairBy::Craftsman)]
    );
    // Danach kommt die Rechnung, und Eingabe zahlt sie.
    let world = sim_mut(&mut app);
    while world.player_bills().next().is_none() {
        world.run_until(world.now() + minutes(30), true);
    }
    let (JobId(bill), _) = world.player_bills().next().unwrap();
    let before = world.player_funds().unwrap();
    app.update();
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyP);
    assert!(page(&app).messages[1].text.ends_with("Rechnung: 79,00 €"));
    tap(&mut app, KeyCode::Enter);
    after_a_tick(&mut app);
    assert_eq!(sim(&app).player_bills().count(), 0);
    assert_eq!(before - sim(&app).player_funds().unwrap(), Money(7_900));
    assert!(wishes(&app).contains(&Intent::PayBill { bill }));
}

/// In Aufnahmen steht das Postfach, wie es ist: Weder Tasten noch der Beobachter noch die Zeit
/// ändern etwas.
#[test]
fn aufnahme_ruht() {
    let mut app = town(60.0, MORNING);
    fail(&mut app, RADIATOR);
    frames(&mut app, 2);
    tap(&mut app, KeyCode::KeyP);
    app.world_mut().resource_mut::<Clockwork>().held = true;
    for code in [KeyCode::KeyP, KeyCode::Enter] {
        tap(&mut app, code);
    }
    app.insert_resource(ViewMode::Observer);
    fail(&mut app, FAUCET);
    let answer = "Mangel gemeldet".to_owned();
    let mut shown = app.world_mut().resource_mut::<Note>();
    shown.show(answer.clone(), NOTE_SECONDS);
    // Länger, als sie im Spiel stünde: Ein Bild braucht so viele, wie es braucht.
    frames(&mut app, 300);
    assert_eq!(note(&app), answer);
    assert!(post(&app).open);
    assert_eq!((toast(&app), wishes(&app)), (None, vec![]));
}

/// Stand des gewählten Mangels, sobald die Uhr `at` zeigt.
fn detail_at(sim: &mut SimWorld, registry: &Registry, at: SimTime) -> String {
    sim.run_until(at, true);
    let post = Post {
        pick: Some(Pick::Defect(object_id("mini", RADIATOR))),
        ..Post::default()
    };
    let page = post_text::page(&post.mail(sim), registry);
    page.detail.lines().last().unwrap().to_owned()
}

/// „Beauftragt“ steht erst da, wenn es den Auftrag gibt. Ohne Handwerker im Viertel gibt es
/// nach der Frist keinen, und das Postfach sagt es.
#[test]
fn beauftragt_nur_mit_auftrag() {
    let dir = std::env::temp_dir().join(format!("postfach-auftrag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (roles, after) in [
        ("", "Die Reparatur ist beauftragt."),
        (
            r#"role_replacements: { "craftsman": "unemployed" },"#,
            "Noch ist niemand beauftragt.",
        ),
    ] {
        let path = dir.join("lauf.ron");
        let text = format!(
            r#"Scenario(name: "Auftrag", district: "mini", seed: 1, days: 3, {roles}
                player: Some(()), objects: {{ "{RADIATOR}": (broken: Some(true)) }})"#
        );
        std::fs::write(&path, text).unwrap();
        let args = Args {
            player: PlayerChoice::Scenario,
            scenario: Some(path),
            ..Args::default()
        };
        let (content, mut sim, _) = crate::load(&args, MORNING).unwrap();
        let object = object_id("mini", RADIATOR);
        let now = sim.now();
        sim.push_intent(now, report(object)).unwrap();
        sim.run_until(now + 1, true);
        let due = sim.player_defects()[0].deadline.unwrap();
        let mut say = |at| detail_at(&mut sim, &content.registry, at);
        let waits = format!(
            "Die Reparatur wird bis {} beauftragt.",
            city_scene::clock_text(due)
        );
        assert_eq!(say(now + 1), waits);
        assert_eq!(say(due), waits, "der Tick der Frist kommt erst");
        assert_eq!(say(due + 1), after);
        assert_eq!(say(due + SimTime::TICKS_PER_HOUR / 4), after);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Der Satz zum Grundbedarf nennt den Betrag für eine Person: Er wohnt allein.
#[test]
fn er_wohnt_allein() {
    let app = town(60.0, MORNING);
    let household = sim(&app).player_household().unwrap();
    let all = &sim(&app).world().resource::<Households>().0;
    assert_eq!(all[&household].members.len(), 1);
}

/// Melden und Lesen, dann bis nach der Reparatur, in jedem Tempo und mit Pause: Die Aufnahme
/// enthält beides und spielt sich ohne Abweichung nach. Der Defekt kommt aus dem Szenario,
/// denn ein Test-Eingriff stünde nicht in der Aufnahme.
#[test]
fn melden_und_lesen_nachspielen() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let args = Args {
        player: PlayerChoice::Scenario,
        scenario: Some(root.join("../../scenarios/heizung_startwohnung.ron")),
        ..Args::default()
    };
    let path = record_path("postfach");
    let mut app = playing(&args, 60.0, MORNING, Some(&path));
    let radiator = object_id("mini", RADIATOR);
    assert_eq!(sim(&app).player_defects()[0].object, radiator);
    assert_eq!(toast(&app).unwrap().1, ["Heizkörper ist kaputt"]);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 5);
    assert!(
        note(&app).starts_with("Mangel gemeldet: "),
        "{}",
        note(&app)
    );
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyP);
    frames(&mut app, 10);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 10);
    assert_eq!(unread(&app), 0);
    pace(&mut app, TimeScale::Headless);
    for _ in 0..20_000 {
        if sim(&app).player_defects().is_empty() {
            break;
        }
        app.update();
    }
    let repaired = sim(&app).player_messages().next_back().unwrap();
    assert!(matches!(repaired.kind, MessageKind::Repair { .. }));
    assert_eq!(toast(&app).unwrap().1, ["Heizkörper ist repariert"]);
    tap(&mut app, KeyCode::Digit2);
    assert_eq!(clock(&app).scale, TimeScale::X5);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::Digit1);
    frames(&mut app, 10);
    assert_eq!(unread(&app), 0);
    // Die Datei wächst abschnittsweise, von Hash zu Hash.
    tap(&mut app, KeyCode::Digit3);
    frames(&mut app, 300);
    assert_eq!(clock(&app).scale, TimeScale::X20);
    let text = std::fs::read_to_string(&path).unwrap();
    let (report, _) = replayed(&mut app, &args, &path);
    assert_eq!(report.divergence, None);
    assert_eq!(report.last_equal, Some(sim(&app).now()));
    for (wish, times) in [("\"report\":", 1), ("\"read\":", 2)] {
        assert_eq!(text.matches(wish).count(), times, "{wish}");
    }
}
