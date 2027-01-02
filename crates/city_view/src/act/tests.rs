//! Handeln mit den Tasten des Spiels, im Viertel mit Spieler und Physik.

use super::*;
use crate::args::{self, Args};
use crate::autopilot::AutopilotPlugin;
use crate::doors::DoorsPlugin;
use crate::doors::tests::mini;
use crate::focus::FocusWish;
use crate::furniture::Furniture;
use crate::gig_crates;
use crate::intent_log::{LogEntry, OutgoingPose};
use crate::lapse::LapsePlugin;
use crate::letting::LettingPlugin;
use crate::locks::tests::{follow, foot, game, now, put, turn};
use crate::locks::{Locks, LocksPlugin};
use crate::models::ModelSet;
use crate::player::EYE_HEIGHT;
use crate::player::tests::{frames, key, tap, view_app_with};
use crate::post::PostPlugin;
use crate::recap::RecapPlugin;
use crate::recorder::{self, Recorder, RecorderPlugin};
use crate::till::TillPlugin;
use crate::walk_tests::{middle_of, registry, route};
use bevy::ecs::system::RunSystemOnce;
use bevy::window::PrimaryWindow;
use city_content::ScenarioDef;
use city_core::AgentId;
use city_graybox::Side;
use city_save::replay::{ReplayEntry, ReplayReader};
use city_sim::player::HaltReason;
use city_sim::scheduler::AgentIndex;
use city_sim::{Location, object_id};
use std::path::Path;

/// Dienstag 10:30: Bäckerei und Kiosk haben offen.
pub(crate) const SHOPPING: SimTime = SimTime::at(1, 10, 30);
/// Montag 07:00, der Beginn des Spiels.
pub(crate) const MORNING: SimTime = SimTime::at(0, 7, 0);

/// Das Spiel ab `at` ohne Bild, der Spieler am Startpunkt; mit `path` als Aufnahme.
pub(crate) fn playing(args: &Args, hz: f64, at: SimTime, path: Option<&Path>) -> App {
    playing_scenario(args, crate::read_scenario(args).unwrap(), hz, at, path)
}

/// Wie [`playing`] mit einem schon gelesenen Szenario.
pub(crate) fn playing_scenario(
    args: &Args,
    scenario: ScenarioDef,
    hz: f64,
    at: SimTime,
    path: Option<&Path>,
) -> App {
    let mut app = view_app_with(hz, true, true, |app| {
        let built = crate::build(args, scenario, at, |_| ModelSet::default());
        let (content, mut sim, scenario, _) = built.unwrap();
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.log.full = true;
        if let Some(path) = path {
            let checksum = city_content::content_checksum(crate::content_dir(args)).unwrap();
            let header = recorder::header(&scenario, checksum, sim.now()).unwrap();
            let out = Box::new(recorder::create(path).unwrap());
            let command = recorder::replay_command(path, None);
            let recorder = Recorder::begin(path, command, out, &header, &mut clock, &mut sim);
            app.insert_resource(recorder.unwrap())
                .add_plugins(RecorderPlugin);
        }
        let (foot, yaw, pitch) = crate::entry::start_point(args, &scenario, &content);
        clock.focus = FocusWish::at(foot, &content.layout);
        clock.set_scale(&mut sim, TimeScale::X1);
        let mut player = app.world_mut().resource_mut::<Player>();
        player.place(foot, yaw, pitch);
        let (_, furn) = city_graybox::furnish_registry(&content.registry, "mini").unwrap();
        app.insert_resource(clock)
            .insert_resource(Locks::new(true))
            .insert_resource(content)
            .insert_resource(Sim(sim))
            .insert_resource(mini())
            .insert_resource(Furniture(furn))
            .add_plugins((DoorsPlugin, aim::AimPlugin, LocksPlugin))
            .add_plugins((
                ActPlugin,
                PostPlugin,
                LapsePlugin,
                AutopilotPlugin,
                TillPlugin,
                LettingPlugin,
                crate::seated::SeatedPlugin,
            ))
            // Von selbst käme er in jedem Test, der schläft.
            .add_plugins(RecapPlugin { auto: false });
    });
    frames(&mut app, 10);
    app
}

pub(crate) fn town(hz: f64, at: SimTime) -> App {
    playing(&game(), hz, at, None)
}

pub(crate) fn sim(app: &App) -> &SimWorld {
    &app.world().resource::<Sim>().0
}

pub(crate) fn doing(app: &App) -> &Doing {
    app.world().resource()
}

pub(crate) fn clock(app: &App) -> &Clockwork {
    app.world().resource()
}

pub(crate) fn note(app: &App) -> &str {
    &app.world().resource::<Note>().text
}

/// Laufende Interaktion und ob er dafür stillsteht.
pub(crate) fn task(app: &App) -> Option<(&str, bool)> {
    let task = doing(app).task.as_ref()?;
    Some((&task.interaction, doing(app).holds()))
}

pub(crate) fn place(app: &App) -> String {
    let world = sim(app).world();
    let entity = world.resource::<AgentIndex>().0[&sim(app).player().unwrap()];
    let place = world.get::<Location>(entity).unwrap().place;
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    plan.place_key(place).unwrap().to_owned()
}

/// Gesendete Wünsche in Reihenfolge, ohne Posen und Fokus.
pub(crate) fn sent(app: &App) -> Vec<&str> {
    let entries = clock(app).log.entries.iter();
    let acts = entries.filter_map(|e| match e {
        LogEntry::Intent(_, Intent::ChooseInteraction { interaction, .. }) => {
            Some(interaction.as_str())
        }
        LogEntry::Intent(_, Intent::AbortInteraction) => Some("F"),
        _ => None,
    });
    acts.collect()
}

/// Fragt das Angebot für ein Möbel ab, als läge es im Fadenkreuz. Gilt für die Tasten des
/// nächsten Bilds.
fn point_at(app: &mut App, object: &str) {
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    let furn = &app.world().resource::<Furniture>().0;
    let b = furn.boxes.iter().find(|b| b.object == object).unwrap();
    assert!(plan.place_key(b.place).is_some());
    let aimed = aim::Aimed {
        object: object_id("mini", object),
        place: b.place,
    };
    app.insert_resource(AimedObject(Some(aimed)));
    app.world_mut().run_system_once(offer).unwrap();
}

pub(crate) fn offered(app: &App) -> &Offer {
    app.world().resource()
}

/// Mitte der Vorderseite und wohin sie zeigt.
fn front(app: &App, object: &str) -> (Vec3, Vec3) {
    let furn = &app.world().resource::<Furniture>().0;
    let b = furn.boxes.iter().find(|b| b.object == object).unwrap();
    let vec = |p: city_core::Vec3| Vec3::new(p.x, p.y, p.z);
    let (min, max) = (vec(b.min()), vec(b.max()));
    let outward = match b.front {
        Side::North => Vec3::NEG_Z,
        Side::South => Vec3::Z,
        Side::West => Vec3::NEG_X,
        Side::East => Vec3::X,
    };
    (
        (min + max) / 2.0 + outward * (max - min) / 2.0 + Vec3::Y * (max.y - min.y) * 0.3,
        outward,
    )
}

/// Sieht ein Möbel an, wie mit der Maus.
pub(crate) fn look(app: &mut App, object: &str) {
    let (goal, _) = front(app, object);
    turn(app, goal);
    let dir = goal - foot(app) - Vec3::Y * EYE_HEIGHT;
    let mut player = app.world_mut().resource_mut::<Player>();
    player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
    frames(app, 3);
    let want = Some(object_id("mini", object));
    assert_eq!(offered(app).object, want, "{object} nicht im Fadenkreuz");
}

/// Stellt ihn 0,7 m vor ein Möbel und sieht es an.
pub(crate) fn stand_at(app: &mut App, object: &str) {
    let (face, outward) = front(app, object);
    let at = (face + outward * 0.7).with_y(0.0);
    put(app, at, face);
    frames(app, 5);
    look(app, object);
}

/// Wählt eine Zeile mit `Q`, ohne sie zu beginnen.
fn pick(app: &mut App, interaction: &str) {
    for _ in 0..=offered(app).rows.len() {
        let offer = offered(app);
        if offer.rows[offer.selected().unwrap()].id == interaction {
            return;
        }
        tap(app, KeyCode::KeyQ);
    }
    panic!("{interaction} fehlt in {:?}", offered(app).rows);
}

/// Beginnt eine Interaktion des Möbels im Fadenkreuz mit `Q` und `E`. Steht gerade jemand
/// davor, wartet er. Schlaf beginnt ohne Zeitraffer.
pub(crate) fn begin(app: &mut App, interaction: &str) {
    pick(app, interaction);
    for _ in 0..60 * 120 {
        let offer = offered(app);
        if offer.rows[offer.selected().unwrap()].blocked.as_deref() != Some("besetzt") {
            break;
        }
        app.update();
    }
    let offer = offered(app);
    let row = &offer.rows[offer.selected().unwrap()];
    assert_eq!(row.blocked, None, "{interaction}");
    tap(app, KeyCode::KeyE);
    if sim(app).latest_alarm(interaction).is_some() {
        // Das erste `E` öffnet nur den Wecker.
        tap(app, KeyCode::KeyE);
        tap(app, KeyCode::Digit1);
    }
    frames(app, 3);
    let running = task(app).map(|t| t.0.to_owned());
    assert_eq!(running.as_deref(), Some(interaction), "{}", note(app));
}

/// Wartet bei Tempo `speed`, bis nichts mehr läuft. Endet der Zeitraffer vorher, beginnt er
/// ihn wieder.
pub(crate) fn finish(app: &mut App, speed: KeyCode) {
    tap(app, speed);
    let mut fast = clock(app).scale != TimeScale::X1;
    for _ in 0..20_000 {
        if !doing(app).busy() {
            assert_eq!(fast, speed != KeyCode::Digit1, "im Zeitraffer");
            tap(app, KeyCode::Digit1);
            return;
        }
        if clock(app).scale == TimeScale::X1 && speed != KeyCode::Digit1 {
            tap(app, speed);
        }
        app.update();
        fast |= clock(app).scale != TimeScale::X1;
    }
    panic!("wird nicht fertig: {:?}", doing(app));
}

/// Setzt das Tempo am Zeitraffer vorbei: Kein Ereignis beendet es.
pub(crate) fn pace(app: &mut App, scale: TimeScale) {
    app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
    frames(app, 2);
}

/// Schläft mit den Tasten bis zum vorgeschlagenen Wecker und schläft nach jedem früheren
/// Ende weiter. Die Gründe der Reihe nach.
pub(crate) fn sleep_through(app: &mut App) -> Vec<HaltReason> {
    tap(app, KeyCode::KeyE);
    tap(app, KeyCode::KeyE);
    let mut reasons = Vec::new();
    for _ in 0..20_000 {
        app.update();
        if sim(app).lapse().is_some() || clock(app).scale != TimeScale::X1 {
            continue;
        }
        let Some(halt) = sim(app).last_halt().cloned() else {
            continue;
        };
        let asleep = task(app).is_some();
        reasons.push(halt.reason);
        if !asleep || reasons.last() == Some(&HaltReason::Time) {
            return reasons;
        }
        tap(app, KeyCode::KeyR);
        tap(app, KeyCode::Enter);
    }
    panic!("wacht nicht auf: {:?}", doing(app));
}

/// Nimmt einen Imbiss im Kiosk und stellt sich vor die Theke.
pub(crate) fn with_snack(app: &mut App) {
    stand_at(app, "kiosk_display_1");
    begin(app, "goods.take_snack");
    finish(app, KeyCode::Digit2);
    assert!(carries_foreign(sim(app)));
    stand_at(app, "kiosk_counter_1");
}

/// Schickt alle anderen für `ticks` in eine Wohnung: An der Kasse bedient niemand.
pub(crate) fn empty_town(app: &mut App, ticks: u64) {
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    let home = plan.place_id("a_flat_1_living").unwrap();
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let player = sim.player().unwrap();
    let until = sim.now() + ticks;
    let all: Vec<AgentId> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    for id in all.into_iter().filter(|&id| id != player) {
        assert!(sim.park_agent_for_test(id, home, until));
    }
}

fn row(id: &str, free: bool) -> Row {
    Row {
        id: id.into(),
        name: id.into(),
        price: city_core::Money::ZERO,
        ticks: (2, 4),
        blocked: (!free).then(|| "kaputt".into()),
        does: None,
    }
}

/// Die Auswahl beginnt auf der ersten Zeile, die geht, folgt ihr, solange niemand wählt,
/// und bleibt danach bei ihrer Interaktion, auch wenn sich die Zeilen verschieben.
#[test]
fn auswahl_haelt_die_interaktion() {
    let picked = |o: &Offer| o.selected().map(|i| o.rows[i].id.clone());
    let mut o = Offer::default();
    o.next();
    assert_eq!(o.selected(), None);
    let bed = Some(ObjectId(1));
    o.set(bed, vec![row("a", false), row("b", false)], false);
    assert_eq!(picked(&o).as_deref(), Some("a"), "nichts geht");
    o.set(bed, vec![row("a", false), row("b", true)], false);
    assert_eq!(picked(&o).as_deref(), Some("b"), "folgt dem, was geht");
    o.set(bed, vec![row("a", true), row("b", true)], false);
    assert_eq!(picked(&o).as_deref(), Some("b"), "springt nicht zurück");
    o.next();
    assert_eq!(
        picked(&o).as_deref(),
        Some("a"),
        "nach der letzten die erste"
    );
    o.set(bed, vec![row("b", true), row("a", false)], false);
    assert_eq!(picked(&o).as_deref(), Some("a"), "gewählt bleibt gewählt");
    o.set(bed, vec![row("b", true)], false);
    assert_eq!(picked(&o).as_deref(), Some("b"), "die Zeile ist weg");
    o.next();
    o.set(
        Some(ObjectId(2)),
        vec![row("c", true), row("b", true)],
        false,
    );
    assert_eq!(picked(&o).as_deref(), Some("c"), "neues Ziel");
    o.set(None, Vec::new(), false);
    assert_eq!((o.selected(), o.rows.len()), (None, 0));
}

/// Nach dem Bezahlen bleibt die Auswahl beim Bezahlen, statt auf die Bewerbung zu rutschen.
/// Bewerben ist nur vorgewählt, wenn es beim Hinsehen dort nichts anderes gibt.
#[test]
fn bewerben_nur_mit_wahl() {
    let picked = |o: &Offer| o.selected().map(|i| o.rows[i].id.clone());
    let (counter, other) = (Some(ObjectId(1)), Some(ObjectId(2)));
    let mut o = Offer::default();
    o.set(counter, vec![row("pay", true), row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("pay"));
    o.set(counter, vec![row("pay", false), row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("pay"), "bezahlt");
    o.set(counter, vec![row(APPLY, true)], false);
    assert_eq!(picked(&o), None, "nur weil der Rest wegfällt");
    o.next();
    assert_eq!(picked(&o).as_deref(), Some(APPLY));
    o.set(counter, vec![row("pay", false), row(QUIT, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("pay"), "nach der Zusage");
    o.set(other, vec![row("pay", false), row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("pay"), "beim Hinsehen");
    o.set(counter, vec![row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some(APPLY), "nichts anderes");
    o.set(counter, vec![row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some(APPLY), "bleibt stehen");
    o.set(counter, vec![row("pay", true), row(APPLY, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("pay"), "jetzt gibt es mehr");
}

/// Kündigen ist nie vorgewählt, auch wenn sonst nichts geht; mit `Q` ist es zu erreichen.
#[test]
fn kuendigen_nur_mit_wahl() {
    let picked = |o: &Offer| o.selected().map(|i| o.rows[i].id.clone());
    let mut o = Offer::default();
    let counter = Some(ObjectId(1));
    o.set(counter, vec![row("a", false), row(QUIT, true)], false);
    assert_eq!(picked(&o).as_deref(), Some("a"));
    o.next();
    assert_eq!(picked(&o).as_deref(), Some(QUIT));
    o.set(Some(ObjectId(2)), vec![row(QUIT, true)], false);
    assert_eq!(picked(&o), None);
    o.next();
    assert_eq!(picked(&o).as_deref(), Some(QUIT));
}

/// Am Brett und am Aushang des Maklers ist nie etwas vorgewählt, auch nicht bei einer einzigen
/// Zeile.
#[test]
fn am_brett_nur_mit_wahl() {
    let [crates, repair, _, back, rent] = gig_text::AT_BOARD;
    let mut o = Offer::default();
    let board = Some(ObjectId(1));
    for rows in [
        vec![row(crates, true), row(repair, false)],
        vec![row(crates, false), row(repair, false)],
        vec![row(crates, true)],
        vec![row(back, true)],
        vec![row(rent, true)],
        vec![row(house::BUY, true)],
    ] {
        o.set(None, Vec::new(), false);
        for _ in 0..2 {
            o.set(board, rows.clone(), false);
            assert_eq!(o.selected(), None, "{rows:?}");
        }
        o.next();
        assert_eq!(o.selected(), Some(0));
        o.set(board, rows, false);
        assert_eq!(o.selected(), Some(0), "gewählt bleibt gewählt");
    }
}

/// Der Kistenjob mit den Tasten: `E` allein beginnt am Brett nichts, `Q` und `E` nehmen an.
/// Dann sagt jede Meldung den nächsten Schritt, und `F` stellt eine Kiste zurück.
#[test]
fn kistenjob_mit_den_tasten() {
    let mut app = town(60.0, SimTime::at(1, 9, 0));
    // Annehmen dauert eine Spielminute.
    let finish = |app: &mut App| {
        tap(app, KeyCode::KeyE);
        frames(app, 3);
        assert!(doing(app).busy());
        let mut sim = app.world_mut().resource_mut::<Sim>();
        while sim.0.player_task().is_some() {
            sim.0.step();
        }
        frames(app, 5);
        assert!(!doing(app).busy());
    };
    stand_at(&mut app, "kiosk_pallet");
    let hint = offered(&app).rows[0].blocked.as_deref();
    assert_eq!(hint, Some(gig_text::ASK_BOARD));
    stand_at(&mut app, "community_board");
    let name = "Job: 6 Kisten tragen, Kiosk · 20,00 € Lohn";
    assert_eq!(offered(&app).rows[0].name, name);
    let blocked = offered(&app).rows[1].blocked.as_deref();
    assert_eq!(blocked, Some("nächster Aushang 04:00"));
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 5);
    assert!(sent(&app).is_empty());
    tap(&mut app, KeyCode::KeyQ);
    frames(&mut app, 2);
    finish(&mut app);
    assert_eq!(
        note(&app),
        "Job angenommen, bis 20:00\nDie Kisten stehen vor der Tür: Kiosk"
    );
    // Eine Kiste ist sofort in der Hand, auch wenn er die Kiste ansieht und nicht die Palette.
    let instant = |app: &mut App| {
        assert_eq!(offered(app).rows[0].ticks, (0, 0));
        tap(app, KeyCode::KeyE);
        frames(app, 8);
        assert!(!doing(app).busy());
    };
    stand_at(&mut app, "kiosk_pallet");
    let (edge, outward) = front(&app, "kiosk_pallet");
    let boxed = (edge - outward * 0.4).with_y(0.3);
    let above = |app: &mut App| {
        let dir = boxed - foot(app) - Vec3::Y * EYE_HEIGHT;
        let mut player = app.world_mut().resource_mut::<Player>();
        player.pitch = dir.y.atan2(dir.xz().length()).to_degrees() + 4.0;
        frames(app, 3);
        offered(app).object
    };
    assert_eq!(above(&mut app), None, "über die leere Palette hinweg");
    let (min, max) = (boxed - Vec3::splat(0.3), boxed + Vec3::splat(0.3));
    let crates = gig_crates::Stack {
        object: "kiosk_pallet".into(),
        boxes: vec![[min.into(), max.into()]],
    };
    app.world_mut().spawn(crates);
    let pallet = object_id("mini", "kiosk_pallet");
    assert_eq!(above(&mut app), Some(pallet), "die Kiste darauf");
    instant(&mut app);
    assert_eq!(note(&app), gig_text::CARRYING);
    assert!(sim(&app).player_carries_crate());
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert_eq!(note(&app), gig_text::CRATE_BACK);
    assert!(!sim(&app).player_carries_crate());
    stand_at(&mut app, "kiosk_pallet");
    instant(&mut app);
    stand_at(&mut app, "kiosk_rack");
    instant(&mut app);
    assert_eq!(
        note(&app),
        "Die Kiste steht im Regal\nNoch 5 auf der Palette vor der Tür"
    );
    let blocked = offered(&app).rows[0].blocked.as_deref();
    assert_eq!(blocked, Some("keine Kiste dabei"));
}

/// Ansehen, wählen, beginnen, umsehen, abbrechen: Während der Interaktion steht er, auch
/// mit gehaltenem `W`. Eine Gehtaste beendet den Zeitraffer, die Interaktion läuft weiter.
/// Danach geht er weiter.
#[test]
fn beginnen_und_abbrechen() {
    let mut app = town(60.0, MORNING);
    stand_at(&mut app, "a_flat_2_faucet");
    let ids: Vec<_> = offered(&app).rows.iter().map(|r| r.id.clone()).collect();
    assert_eq!(ids[0], "faucet.drink");
    begin(&mut app, "faucet.drink");
    assert_eq!(task(&app), Some(("faucet.drink", true)));
    let rest = foot(&app);
    let yaw = |app: &App| app.world().resource::<OutgoingPose>().0.unwrap().yaw_deg;
    let before = yaw(&app);
    key(&mut app, KeyCode::KeyS, true);
    frames(&mut app, 30);
    app.world_mut().resource_mut::<Player>().yaw = before - 20.0;
    app.update();
    assert_eq!((foot(&app), yaw(&app)), (rest, before - 20.0));
    key(&mut app, KeyCode::KeyS, false);
    tap(&mut app, KeyCode::Digit2);
    assert_eq!(clock(&app).scale, TimeScale::X5);
    tap(&mut app, KeyCode::KeyW);
    app.update();
    assert_eq!(clock(&app).scale, TimeScale::X1);
    assert_eq!(task(&app), Some(("faucet.drink", true)));
    assert_eq!(foot(&app), rest);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert_eq!(task(&app), None);
    assert!(!doing(&app).busy());
    let name = &registry().interactions["faucet.drink"].name;
    assert_eq!(note(&app), format!("Abgebrochen: {name}"));
    assert_eq!(sent(&app), ["faucet.drink", "F"]);
    key(&mut app, KeyCode::KeyS, true);
    frames(&mut app, 30);
    assert!(foot(&app).distance(rest) > 0.3);
    // Die Meldung steht vier Sekunden, eine halbe ist um.
    frames(&mut app, 180);
    assert_ne!(note(&app), "");
    frames(&mut app, 60);
    assert_eq!(note(&app), "");
}

/// Eine Mängelmeldung ist keine Wahl: Steht deren Antwort noch aus, wartet er weiter, ob die
/// Meldung zählt oder nicht. Kommt beides im selben Tick, zählt die Antwort auf die Wahl.
#[test]
fn meldung_beantwortet_keine_wahl() {
    let mut app = town(60.0, MORNING);
    stand_at(&mut app, "a_flat_2_faucet");
    let [home, next_door, bed, faucet] = [
        "a_flat_2_radiator",
        "a_flat_1_radiator",
        "a_flat_2_bed",
        "a_flat_2_faucet",
    ]
    .map(|key| object_id("mini", key));
    for object in [home, next_door] {
        let mut sim = app.world_mut().resource_mut::<Sim>();
        assert!(sim.0.fail_object_for_test(object));
    }
    let send = |app: &mut App, acts: &[Intent]| {
        app.world_mut().resource_mut::<Note>().text.clear();
        app.world_mut().resource_mut::<Doing>().unanswered = true;
        app.world_mut()
            .resource_mut::<Clockwork>()
            .acts
            .extend(acts.iter().cloned());
        frames(app, 5);
    };
    let waits = |app: &App| {
        assert!(doing(app).unanswered && doing(app).holds(), "{}", note(app));
        assert_eq!(task(app), None);
    };
    let report = |object| Intent::ReportDefect { object };
    send(&mut app, &[report(home)]);
    waits(&app);
    let deadline = sim(&app).player_defects()[0].deadline.unwrap();
    let until = city_scene::clock_text(deadline);
    assert_eq!(
        note(&app),
        format!("Mangel gemeldet: Heizkörper\nDie Reparatur wird bis {until} beauftragt")
    );
    for (object, want) in [
        (home, "Geht nicht: schon gemeldet"),
        (next_door, "Geht nicht: nicht deine Wohnung"),
        (bed, "Geht nicht: dort ist nichts kaputt"),
    ] {
        send(&mut app, &[report(object)]);
        waits(&app);
        assert_eq!(note(&app), want);
    }
    let drink = Intent::ChooseInteraction {
        object: faucet,
        interaction: "faucet.drink".into(),
    };
    send(&mut app, &[report(home), drink]);
    assert!(!doing(&app).unanswered);
    assert_eq!(task(&app), Some(("faucet.drink", true)));
    assert_eq!(note(&app), "Geht nicht: schon gemeldet");
}

/// Wahl rennend im letzten Bild vor der Türschwelle: Er steht noch im Raum und bleibt dort,
/// und die Interaktion läuft. Ohne die Wahl wäre er im nächsten Bild draußen.
#[test]
fn rennend_vor_der_schwelle() {
    for hz in [30.0, 144.0] {
        let mut app = town(hz, MORNING);
        let room = "a_flat_2_room";
        let door = crate::locks::tests::door(&app, room, "a_stairs_0");
        let c = door.center();
        let c = Vec3::new(c.x, c.y, c.z);
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let inside = plan.place_id(room).unwrap();
        let inward = crate::locks::tests::beside(&door, inside, 1.0, 0.0) - c;
        let shown = |app: &App| {
            let eye = app.world().resource::<OutgoingPose>().0.unwrap().eye;
            (eye - c).dot(inward)
        };
        crate::locks::tests::handle(&mut app, &door, inside, true);
        frames(&mut app, hz as u32);
        let run_up = |app: &mut App, start: f32| {
            put(app, c + inward * start, c);
            frames(app, 5);
            key(app, KeyCode::ShiftLeft, true);
            key(app, KeyCode::KeyW, true);
        };
        let overstep = |app: &App| app.world().resource::<Time<Fixed>>().overstep_fraction();
        let stop = |app: &mut App| {
            key(app, KeyCode::KeyW, false);
            key(app, KeyCode::ShiftLeft, false);
            frames(app, 30);
        };
        let mut nearest = f32::MAX;
        for i in 0..8_u8 {
            // Eigene Startpunkte, damit das letzte Bild verschieden nah an der Schwelle liegt.
            let start = 1.6 + f32::from(i) * 0.017;
            let phase = overstep(&app);
            run_up(&mut app, start);
            // Erster Lauf ohne Wahl: Wie viele Bilder bleibt er im Raum?
            let mut inside = 0;
            loop {
                app.update();
                if shown(&app) < 0.0 {
                    break;
                }
                inside += 1;
                assert!(inside < 400, "kommt nicht durch die Tür");
            }
            stop(&mut app);
            assert_eq!(place(&app), "a_stairs_0");
            // Gleiche Lage der festen Schritte zu den Bildern wie beim ersten Lauf.
            while (overstep(&app) - phase).abs() > 1e-3 {
                app.update();
            }
            run_up(&mut app, start);
            frames(&mut app, inside);
            let at = shown(&app);
            nearest = nearest.min(at);
            assert!(at >= 0.0, "{at}");
            point_at(&mut app, "a_flat_2_faucet");
            tap(&mut app, KeyCode::KeyE);
            assert_eq!(shown(&app), at, "{hz} Hz: steht, wo das Bild ihn zeigte");
            frames(&mut app, hz as u32);
            let label = format!("{hz} Hz, {at} m vor der Schwelle: {}", note(&app));
            assert_eq!(task(&app), Some(("faucet.drink", true)), "{label}");
            assert_eq!((shown(&app), place(&app).as_str()), (at, room), "{label}");
            tap(&mut app, KeyCode::KeyF);
            stop(&mut app);
            assert_eq!(task(&app), None);
        }
        eprintln!("{hz} Hz: bis {nearest} m vor der Schwelle");
        // Näher als ein Bild im Rennen (3,75 m/s).
        assert!(nearest < 3.75 / hz as f32, "{nearest}");
    }
}

/// Rennend über die Schwelle, noch davor 5× gedrückt: Er rollt in den nächsten Raum, die
/// Simulation hört davon nichts. Die Wahl dort geht trotzdem, denn seine Pose geht mit.
#[test]
fn im_zeitraffer_ueber_die_schwelle() {
    let mut app = town(60.0, MORNING);
    let door = crate::locks::tests::door(&app, "a_flat_2_room", "a_stairs_0");
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    let [room, hall] = ["a_flat_2_room", "a_stairs_0"].map(|k| plan.place_id(k).unwrap());
    let at = |place, depth| crate::locks::tests::beside(&door, place, depth, 0.0);
    put(&mut app, at(hall, 1.2), at(room, 1.0));
    frames(&mut app, 5);
    crate::locks::tests::handle(&mut app, &door, hall, true);
    frames(&mut app, 30);
    key(&mut app, KeyCode::ShiftLeft, true);
    key(&mut app, KeyCode::KeyW, true);
    // Meter bis zur Schwelle, dahinter negativ.
    let out = (at(hall, 1.0) - at(room, 0.0)).normalize();
    let depth = |app: &App| (foot(app) - at(room, 0.0)).dot(out);
    while depth(&app) > 0.25 {
        app.update();
    }
    tap(&mut app, KeyCode::Digit2);
    key(&mut app, KeyCode::KeyW, false);
    key(&mut app, KeyCode::ShiftLeft, false);
    frames(&mut app, 60);
    assert_eq!(clock(&app).scale, TimeScale::X5);
    assert!(
        depth(&app) < -0.05,
        "nicht über der Schwelle: {}",
        depth(&app)
    );
    assert_eq!(place(&app), "a_stairs_0", "keine Pose im Zeitraffer");
    point_at(&mut app, "a_flat_2_faucet");
    assert_eq!(offered(&app).rows[0].blocked, None);
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(task(&app), Some(("faucet.drink", true)), "{}", note(&app));
    assert_eq!(place(&app), "a_flat_2_room");
    assert_eq!(clock(&app).scale, TimeScale::X5, "das Tempo bleibt");
    // Von wirklich draußen sagt die Simulation nein.
    finish(&mut app, KeyCode::Digit2);
    put(&mut app, at(hall, 1.0), at(room, 1.0));
    tap(&mut app, KeyCode::Digit2);
    assert_eq!(clock(&app).scale, TimeScale::X5);
    point_at(&mut app, "a_flat_2_faucet");
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 2);
    assert_eq!((task(&app), doing(&app).busy()), (None, false));
    assert_eq!(note(&app), "Geht nicht: nicht in diesem Raum");
}

/// Bei „Max“ anstehen: Schon im nächsten Bild läuft 1×, und der Platz ist noch da. Das
/// gilt einmal: Ein danach gewähltes Tempo bleibt.
#[test]
fn anstehen_bei_max() {
    let mut app = town(60.0, SHOPPING);
    with_snack(&mut app);
    empty_town(&mut app, 6 * SimTime::TICKS_PER_HOUR);
    // Zu Fuß wählt „Max“ keine Taste mehr, der Takt kann es noch.
    pace(&mut app, TimeScale::Headless);
    assert_eq!(clock(&app).scale, TimeScale::Headless);
    pick(&mut app, "checkout.pay");
    let before = now(&app);
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert_eq!(now(&app), before + 1, "ein Tick");
    assert_eq!(task(&app), Some(("checkout.pay", false)));
    key(&mut app, KeyCode::KeyE, false);
    app.update();
    assert_eq!(clock(&app).scale, TimeScale::X1);
    assert!(now(&app) <= before + 3);
    frames(&mut app, 60);
    assert_eq!(task(&app), Some(("checkout.pay", false)), "{}", note(&app));
    // Umsehen und Gehen halten den Platz länger als die 30 Sekunden ohne Zutun.
    let rest = foot(&app);
    key(&mut app, KeyCode::KeyW, true);
    for _ in 0..40 * 60 {
        app.world_mut().resource_mut::<Player>().yaw += 3.0;
        app.update();
    }
    key(&mut app, KeyCode::KeyW, false);
    assert!(foot(&app).distance(rest) < 2.0 && place(&app) == "kiosk_shop");
    assert_eq!(task(&app), Some(("checkout.pay", false)), "{}", note(&app));
    tap(&mut app, KeyCode::Digit2);
    frames(&mut app, 60);
    assert_eq!(clock(&app).scale, TimeScale::X5, "seine Wahl gilt");
    assert!(task(&app).is_some());
    // Bei 5× verfällt der Platz nach 900 Ticks, und die Ware geht zurück.
    frames(&mut app, 500);
    assert_eq!(task(&app), None);
    assert!(!carries_foreign(sim(&app)));
}

/// Im Beobachter bleibt das Tempo auch beim Anstehen, und `E`, `Q`, `F` gelten dort nicht
/// dem Spieler.
#[test]
fn beobachter_handelt_nicht() {
    let mut app = town(60.0, SHOPPING);
    with_snack(&mut app);
    empty_town(&mut app, 6 * SimTime::TICKS_PER_HOUR);
    // In einem Bild gewählt und in den Beobachter gewechselt.
    tap(&mut app, KeyCode::Digit2);
    pick(&mut app, "checkout.pay");
    assert_eq!(clock(&app).scale, TimeScale::X5);
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert_eq!(sent(&app).last(), Some(&"checkout.pay"));
    key(&mut app, KeyCode::KeyE, false);
    app.update();
    assert_eq!(clock(&app).scale, TimeScale::X1);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::Observer);
    let count = sent(&app).len();
    let selected = offered(&app).selected();
    for code in [KeyCode::KeyF, KeyCode::KeyQ, KeyCode::KeyE] {
        tap(&mut app, code);
    }
    assert_eq!(
        (sent(&app).len(), offered(&app).selected()),
        (count, selected)
    );
    assert!(task(&app).is_some(), "steht weiter an");
    // Der Übergang nach `Queued`, während er im Beobachter ist: kein Wunsch nach 1×.
    tap(&mut app, KeyCode::Digit2);
    app.world_mut().resource_mut::<Doing>().task = None;
    frames(&mut app, 3);
    assert!(task(&app).is_some());
    assert_eq!(clock(&app).scale, TimeScale::X5);
}

/// In der Schlange im Gehen drangekommen: Er steht sofort, und das Bezahlen endet nicht
/// durch den Rest seines Schwungs.
#[test]
fn im_gehen_drangekommen() {
    let mut app = town(60.0, SHOPPING);
    with_snack(&mut app);
    empty_town(&mut app, 200);
    begin_paying(&mut app);
    key(&mut app, KeyCode::KeyW, true);
    let mut last = foot(&app);
    let mut walked = 0.0;
    for _ in 0..30_000 {
        app.world_mut().resource_mut::<Player>().yaw += 3.0;
        app.update();
        if doing(&app).holds() {
            break;
        }
        walked += foot(&app).distance(last);
        last = foot(&app);
    }
    assert!(doing(&app).holds(), "kommt nicht dran: {}", note(&app));
    assert!(walked > 1.0, "{walked} m");
    eprintln!("{walked} m in der Schlange gegangen");
    let player = app.world().resource::<Player>();
    assert_eq!(player.walk.velocity, Vec3::ZERO);
    let rest = foot(&app);
    frames(&mut app, 30);
    assert_eq!(foot(&app), rest);
    key(&mut app, KeyCode::KeyW, false);
    finish(&mut app, KeyCode::Digit1);
    let name = &registry().interactions["checkout.pay"].name;
    assert_eq!(note(&app), format!("Fertig: {name}"));
    assert!(!carries_foreign(sim(&app)));
}

fn begin_paying(app: &mut App) {
    pick(app, "checkout.pay");
    tap(app, KeyCode::KeyE);
    frames(app, 3);
    assert!(doing(app).busy(), "{}", note(app));
}

/// Zweimal `E`, bevor der nächste Tick gerechnet ist, wählt einmal, und `E` während einer
/// Interaktion tut nichts. Wer im selben Tick ansteht und abbricht, hört nur vom Abbruch
/// und kann danach wieder wählen.
#[test]
fn doppeldruck() {
    let mut app = town(144.0, SHOPPING);
    with_snack(&mut app);
    empty_town(&mut app, 6 * SimTime::TICKS_PER_HOUR);
    pick(&mut app, "checkout.pay");
    let from = sent(&app).len();
    // Bis kurz nach einem Tick, dann bleiben vier Bilder ohne.
    let tick = now(&app);
    while now(&app) == tick {
        app.update();
    }
    let tick = now(&app);
    for down in [true, false, true] {
        key(&mut app, KeyCode::KeyE, down);
        app.update();
        assert!(doing(&app).holds(), "steht ab dem Tastendruck");
    }
    assert_eq!(now(&app), tick);
    key(&mut app, KeyCode::KeyE, false);
    frames(&mut app, 10);
    assert_eq!(task(&app), Some(("checkout.pay", false)));
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 10);
    assert_eq!(sent(&app)[from..], ["checkout.pay"]);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 10);
    assert_eq!(task(&app), None);

    // Beim Abbruch ging die Ware zurück.
    with_snack(&mut app);
    pick(&mut app, "checkout.pay");
    let from = sent(&app).len();
    let tick = now(&app);
    while now(&app) == tick {
        app.update();
    }
    let tick = now(&app);
    tap(&mut app, KeyCode::KeyE);
    key(&mut app, KeyCode::KeyF, true);
    app.update();
    assert_eq!((now(&app), sent(&app)[from..].len()), (tick, 2));
    key(&mut app, KeyCode::KeyF, false);
    frames(&mut app, 10);
    assert!(!doing(&app).busy(), "{:?}", doing(&app));
    assert!(note(&app).starts_with("Abgebrochen"), "{}", note(&app));
    stand_at(&mut app, "kiosk_display_1");
    begin(&mut app, "goods.take_snack");
}

/// In der Pause senden `E` und `F` nichts, auch nicht danach; gewählt werden darf. Wer im
/// selben Bild wählt und anhält, wartet nicht auf eine Antwort.
#[test]
fn pause() {
    let mut app = town(144.0, MORNING);
    stand_at(&mut app, "a_flat_2_fridge");
    tap(&mut app, KeyCode::Space);
    assert!(clock(&app).paused);
    let first = offered(&app).selected();
    tap(&mut app, KeyCode::KeyQ);
    assert_ne!(offered(&app).selected(), first);
    pick(&mut app, "pantry.take");
    assert_eq!(note(&app), "", "nur wählen geht");
    tap(&mut app, KeyCode::KeyF);
    assert_eq!(note(&app), "", "es gibt nichts abzubrechen");
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(note(&app), PAUSED);
    for code in [KeyCode::KeyI, KeyCode::KeyV, KeyCode::KeyO] {
        app.world_mut().resource_mut::<Note>().text.clear();
        tap(&mut app, code);
        assert_eq!(note(&app), PAUSED, "{code:?}");
    }
    assert!(!doing(&app).busy());
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!((sent(&app).len(), task(&app)), (0, None));

    key(&mut app, KeyCode::KeyE, true);
    key(&mut app, KeyCode::Space, true);
    app.update();
    key(&mut app, KeyCode::KeyE, false);
    key(&mut app, KeyCode::Space, false);
    app.update();
    assert!(clock(&app).paused && !doing(&app).busy());
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!((sent(&app).len(), task(&app)), (0, None));
    begin(&mut app, "pantry.take");
    // Eine laufende Interaktion übersteht die Pause.
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 20);
    assert_eq!(task(&app), Some(("pantry.take", true)));
}

/// `E` auf einer gesperrten Zeile sagt den Grund und sendet nichts.
#[test]
fn gesperrte_zeile() {
    let mut app = town(60.0, MORNING);
    stand_at(&mut app, "a_flat_2_fridge");
    pick(&mut app, "food.eat");
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 5);
    assert_eq!(note(&app), "Geht nicht: nichts zu essen dabei");
    assert_eq!((sent(&app).len(), doing(&app).busy()), (0, false));
}

/// Unbezahlte Ware legt `F` auch zurück, wenn gerade nichts läuft; mit leeren Händen
/// sendet es nichts.
#[test]
fn ware_ohne_interaktion_zuruecklegen() {
    let mut app = town(60.0, SHOPPING);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert_eq!((sent(&app).len(), note(&app)), (0, ""));
    with_snack(&mut app);
    assert!(!doing(&app).busy());
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert_eq!(sent(&app).last(), Some(&"F"));
    assert!(!carries_foreign(sim(&app)));
    assert_eq!(note(&app), "Zurückgelegt: 1 × Imbiss");
}

/// Ohne Fokus gelten die Tasten nicht dem Spiel, mit ihm schon.
#[test]
fn ohne_fokus_keine_taste() {
    let mut app = town(60.0, MORNING);
    stand_at(&mut app, "a_flat_2_faucet");
    let window = app.world_mut().spawn((Window::default(), PrimaryWindow));
    let window = window.id();
    let focus = |app: &mut App, on| {
        app.world_mut().get_mut::<Window>(window).unwrap().focused = on;
    };
    focus(&mut app, false);
    let selected = offered(&app).selected();
    assert!(offered(&app).rows.len() > 1);
    for code in [KeyCode::KeyQ, KeyCode::KeyE] {
        tap(&mut app, code);
    }
    frames(&mut app, 5);
    assert_eq!(offered(&app).selected(), selected);
    assert_eq!((sent(&app).len(), doing(&app).busy()), (0, false));
    focus(&mut app, true);
    begin(&mut app, "faucet.drink");
    focus(&mut app, false);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert!(task(&app).is_some(), "nicht abgebrochen");
}

/// Wer nach Ladenschluss noch drinsteht, liest „geschlossen“, in einer fremden Wohnung
/// „hier nicht erlaubt“. Bis 13:00 darf er in der Bäckerei noch Neues beginnen.
#[test]
fn laden_zu() {
    for (at, why) in [
        (SimTime::at(1, 12, 50), None),
        (SimTime::at(1, 13, 5), Some("geschlossen")),
        (SHOPPING, None),
        (SimTime::at(6, 10, 30), Some("geschlossen")),
    ] {
        let mut app = town(60.0, at);
        let shown = |app: &mut App, room: &str, object: &str| {
            put(app, middle_of(room), Vec3::ZERO);
            frames(app, 5);
            point_at(app, object);
            offered(app).rows[0].blocked.clone()
        };
        // An einem der beiden Stehtische isst vielleicht jemand.
        let shop = shown(&mut app, "bakery_shop", "bakery_table_2");
        let want = why.or(Some("nichts zu essen dabei"));
        assert_eq!(shop.as_deref(), want, "{at:?}");
        let flat = shown(&mut app, "a_flat_1_living", "a_flat_1_stove");
        assert_eq!(flat.as_deref(), Some("hier nicht erlaubt"));
        let away = shown(&mut app, "sidewalk_d", "bakery_table_1");
        assert_eq!(away.as_deref(), Some("nicht in diesem Raum"));
    }
}

/// Mit der Stelle vor der Öffnung: Für Kunden ist auch er zu früh, die Kasse darf er schon
/// übernehmen.
#[test]
fn laden_zu_mit_stelle() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/start/schichtbeginn.ron"
    );
    let args = crate::args::parse(["--scenario", file].map(String::from)).unwrap();
    let mut scenario = crate::read_scenario(&args).unwrap();
    let args = crate::entry::start_of(&args, &mut scenario).unwrap();
    let at = scenario.start_time().unwrap().unwrap();
    let mut app = playing_scenario(&args, scenario, 60.0, at, None);
    put(&mut app, middle_of("bakery_shop"), Vec3::ZERO);
    frames(&mut app, 5);
    point_at(&mut app, "bakery_counter_1");
    let rows = offered(&app).rows.iter();
    let rows: Vec<_> = rows
        .map(|r| (r.name.as_str(), r.blocked.as_deref()))
        .collect();
    let registry = registry();
    let quit = registry.interactions[QUIT].name.as_str();
    let want = [(TAKE_OVER, None), (quit, Some("geschlossen"))];
    assert_eq!(rows, want);
}

/// Der Spieler verschwindet mitten in einer Interaktion: Die Meldung kommt
/// einmal, nichts bleibt stehen, er geht und wechselt die Ansicht weiter, wählt aber
/// nichts mehr. Auch eine unbeantwortete Wahl hält ihn nicht fest.
#[test]
fn spieler_verschwindet() {
    for answered in [true, false] {
        let mut app = town(144.0, MORNING);
        stand_at(&mut app, "a_flat_2_faucet");
        if answered {
            begin(&mut app, "faucet.drink");
        } else {
            tap(&mut app, KeyCode::KeyE);
        }
        assert!(doing(&app).holds());
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let id = sim.player().unwrap();
        assert!(sim.despawn_agent(id));
        frames(&mut app, 2);
        assert_eq!(note(&app), act_text::EVICTED);
        assert!(!doing(&app).busy() && offered(&app).rows.is_empty());
        let count = sent(&app).len();
        for code in [KeyCode::KeyE, KeyCode::KeyQ, KeyCode::KeyF] {
            tap(&mut app, code);
        }
        frames(&mut app, 144 * 13);
        assert_eq!((note(&app), sent(&app).len()), ("", count), "nur einmal");
        let rest = foot(&app);
        key(&mut app, KeyCode::KeyS, true);
        frames(&mut app, 72);
        key(&mut app, KeyCode::KeyS, false);
        assert!(foot(&app).distance(rest) > 0.3);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::Observer);
        tap(&mut app, KeyCode::Tab);
        assert!(app.world().resource::<OutgoingPose>().0.is_some());
    }
}

/// Neue Datei im Temp-Verzeichnis.
pub(crate) fn record_path(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// Beendet die App, spielt die Aufnahme nach und löscht sie. Dazu die Wünsche in der
/// Aufnahme der Reihe nach, der Abbruch als „F“.
pub(crate) fn replayed(
    app: &mut App,
    args: &Args,
    path: &Path,
) -> (city_headless::replay::ReplayReport, Vec<String>) {
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let checksum = city_content::content_checksum(crate::content_dir(args)).unwrap();
    let text = std::fs::read(path).unwrap();
    std::fs::remove_file(path).unwrap();
    let (lines, _) = ReplayReader::new(&text[..]).unwrap();
    let wishes = lines.filter_map(|line| match line.unwrap().entry {
        ReplayEntry::Intent(Intent::ChooseInteraction { interaction, .. }) => Some(interaction),
        ReplayEntry::Intent(Intent::AbortInteraction) => Some("F".into()),
        _ => None,
    });
    let wishes = wishes.collect();
    let report = city_headless::replay::replay(&text[..], registry(), checksum).unwrap();
    (report, wishes)
}

/// Eine Wahl im letzten Bild, dessen Tick nicht mehr gerechnet ist: Die Aufnahme rechnet
/// ihn noch, und der Endhash enthält die laufende Interaktion.
#[test]
fn wahl_im_letzten_bild() {
    let args = game();
    let path = record_path("letzte-wahl");
    let mut app = playing(&args, 144.0, MORNING, Some(&path));
    stand_at(&mut app, "a_flat_2_faucet");
    let tick = now(&app);
    while now(&app) == tick {
        app.update();
    }
    let tick = now(&app);
    key(&mut app, KeyCode::KeyE, true);
    let (report, wishes) = replayed(&mut app, &args, &path);
    assert_eq!(wishes, ["faucet.drink"]);
    assert_eq!(now(&app), tick + 1);
    assert_eq!(report.divergence, None);
    assert_eq!(report.last_equal, Some(tick + 1));
    let task = sim(&app).player_task().unwrap();
    assert_eq!(task.interaction, "faucet.drink");
}

/// Geht durch die Orte `places` vor ein Möbel und sieht es an.
fn go(app: &mut App, places: &[&str], object: &str) {
    let (face, outward) = front(app, object);
    let path = route(places, (face + outward * 0.7).with_y(0.0));
    assert!(follow(app, &path), "hängt bei {} vor {object}", foot(app));
    look(app, object);
}

/// Ein Tag allein mit den Tasten: trinken, eine Zutat holen, kochen, einkaufen, essen,
/// schlafen und abbrechen, im Wechsel der Tempi. Was kritisch wird, hält dabei an, und er
/// macht weiter. Die Aufnahme spielt `city_headless` ohne Abweichung nach.
#[test]
fn tag_mit_den_tasten() {
    let args = args::start_of(&args::parse([]).unwrap(), true);
    let path = record_path("tag");
    let mut app = playing(&args, 60.0, args.start_time(), Some(&path));
    let needs = |app: &App, id: &str| sim(app).player_needs().unwrap().values[id];
    let room = "a_flat_2_room";
    let funds = sim(&app).player_funds().unwrap();

    let thirst = needs(&app, "thirst");
    go(&mut app, &[room], "a_flat_2_faucet");
    begin(&mut app, "faucet.drink");
    finish(&mut app, KeyCode::Digit2);
    assert!(needs(&app, "thirst") > thirst + 10.0);

    go(&mut app, &[room], "a_flat_2_fridge");
    begin(&mut app, "pantry.take");
    finish(&mut app, KeyCode::Digit1);
    let hunger = needs(&app, "hunger");
    go(&mut app, &[room], "a_flat_2_stove");
    begin(&mut app, "stove.cook");
    finish(&mut app, KeyCode::Digit3);
    assert!(needs(&app, "hunger") > hunger + 10.0);

    let mut way = vec![room, "a_stairs_0", "sidewalk_a", "main_street_west"];
    way.extend(["sidewalk_d", "bakery_shop"]);
    go(&mut app, &way, "bakery_display_1");
    begin(&mut app, "goods.take_breakfast");
    finish(&mut app, KeyCode::Digit2);
    go(&mut app, &["bakery_shop"], "bakery_counter_1");
    tap(&mut app, KeyCode::Digit3);
    pick(&mut app, "checkout.pay");
    assert_eq!(clock(&app).scale, TimeScale::X20);
    tap(&mut app, KeyCode::KeyE);
    app.update();
    assert_eq!(clock(&app).scale, TimeScale::X1, "{}", note(&app));
    let mut waited = 0;
    while doing(&app).busy() {
        app.world_mut().resource_mut::<Player>().yaw += 0.5;
        app.update();
        waited += 1;
        assert!(waited < 60 * 600, "{:?}", doing(&app));
    }
    eprintln!("an der Kasse fertig nach {} s", waited / 60);
    let paid = funds - sim(&app).player_funds().unwrap();
    assert!(
        paid.is_positive() && !carries_foreign(sim(&app)),
        "{}",
        note(&app)
    );
    go(&mut app, &["bakery_shop"], "bakery_table_1");
    begin(&mut app, "food.eat_out");
    finish(&mut app, KeyCode::Digit3);
    assert!(
        sim(&app)
            .player_carried()
            .iter()
            .all(|c| c.good != "breakfast")
    );

    way.reverse();
    go(&mut app, &way, "a_flat_2_bed");
    let energy = needs(&app, "energy");
    let slept = now(&app);
    // Die Blase ist schon kritisch und weckt ihn deshalb nicht mehr.
    assert!(sim(&app).need_is_critical("bladder", needs(&app, "bladder")));
    let reasons = sleep_through(&mut app);
    eprintln!("geweckt durch {reasons:?}");
    // Früher weckt ihn höchstens ein Bedürfnis.
    let (last, early) = reasons.split_last().unwrap();
    assert_eq!(*last, HaltReason::Time);
    let need = |r: &HaltReason| matches!(r, HaltReason::Need { .. });
    assert!(early.iter().all(need), "{early:?}");
    frames(&mut app, 5);
    assert_eq!(task(&app), None);
    assert!(now(&app) >= slept + 7 * SimTime::TICKS_PER_HOUR);
    assert!(needs(&app, "energy") > energy + 10.0);

    go(&mut app, &[room], "a_flat_2_faucet");
    begin(&mut app, "faucet.drink");
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert_eq!(task(&app), None);
    let want = [
        "faucet.drink",
        "pantry.take",
        "stove.cook",
        "goods.take_breakfast",
        "checkout.pay",
        "food.eat_out",
        "bed.sleep",
        "faucet.drink",
        "F",
    ];
    let (report, wishes) = replayed(&mut app, &args, &path);
    assert_eq!(report.divergence, None);
    assert_eq!(report.last_equal, Some(now(&app)));
    assert!(report.hashes > 5, "{}", report.hashes);
    eprintln!("bis {}", city_scene::clock_text(now(&app)));
    assert_eq!(wishes, want);
}

/// Ohne Wohnung sagt die Zeile am Regal, dass der Vorrat nichts nützt. Was er gleich isst, und
/// alles andere, heißt wie immer.
#[test]
fn vorrat_ohne_wohnung() {
    let registry = registry();
    let name = |id, homeless| super::offered(id, homeless, &registry);
    assert_eq!(name("goods.take_groceries", false), "Lebensmittel nehmen");
    assert_eq!(
        name("goods.take_groceries", true),
        "Lebensmittel nehmen (ohne Wohnung kein Herd)"
    );
    assert_eq!(
        name("goods.take_snack", true),
        "Imbiss aus dem Regal nehmen"
    );
    assert_eq!(name("trash_bin.search", true), "Durchsuchen");
}
