//! Umschalten mit den Tasten des Spiels, mit Physik, Navigation und Körper in LOD 0.

use super::*;
use crate::act::tests::{
    MORNING, SHOPPING, begin, doing, empty_town, note, place, playing, record_path, replayed, sim,
    stand_at, task, town, with_snack,
};
use crate::act_hud::{self, ActHudPlugin};
use crate::args::{self, Args};
use crate::camera::{FOLLOW_OFFSET, Follow};
use crate::doors::tests::player_app_with;
use crate::furniture::Furniture;
use crate::intent_log::{LogEntry, ViewPose};
use crate::locks::tests::{foot, game, now, put, turn};
use crate::player::tests::{frames, key, tap};
use crate::post::{Post, PostPlugin, Toast};
use crate::post_hud::{self, PostHudPlugin, UnreadLine};
use crate::walk_tests::middle_of;
use city_core::SimTime;
use city_graybox::coords::mm_to_meters;
use city_scene::agent_lines;
use city_sim::player::PlayerPhase;
use std::path::PathBuf;
use std::time::Duration;

/// Weiter darf die Kamera beim Umschalten in einem Bild nicht rücken (Meter).
const JUMP: f32 = 0.3;

fn clock(app: &App) -> &Clockwork {
    app.world().resource()
}

fn driver(app: &App) -> Driver {
    app.world().resource::<Ride>().driver
}

fn eye(app: &mut App) -> Vec3 {
    let mut cams = app.world_mut().query_filtered::<&Transform, With<FlyCam>>();
    cams.single(app.world()).unwrap().translation
}

/// Rechnet `n` Bilder und gibt den größten Weg der Kamera in einem zurück.
fn watch(app: &mut App, n: u32) -> f32 {
    let mut last = eye(app);
    let mut most = 0.0_f32;
    for _ in 0..n {
        app.update();
        let at = eye(app);
        most = most.max(at.distance(last));
        last = at;
    }
    most
}

/// Drückt eine Taste und rechnet zwei Bilder; größter Weg der Kamera dabei.
fn press(app: &mut App, code: KeyCode) -> f32 {
    key(app, code, true);
    let down = watch(app, 1);
    key(app, code, false);
    down.max(watch(app, 1))
}

/// Rechnet, bis die Simulation umgeschaltet hat; größter Weg der Kamera.
fn switched(app: &mut App, on: bool) -> f32 {
    let mut most = 0.0_f32;
    for _ in 0..120 {
        if sim(app).autopilot_since().is_some() == on {
            return most;
        }
        most = most.max(watch(app, 1));
    }
    panic!("schaltet nicht um: {on}");
}

fn body(app: &App) -> Option<Vec3> {
    let sim = sim(app);
    let [x, y, z] = sim.body(sim.player()?)?.pos_mm;
    Some(Vec3::new(mm_to_meters(x), mm_to_meters(y), mm_to_meters(z)))
}

/// Wartet, bis sein Körper steht.
fn settled(app: &mut App) {
    for _ in 0..60 * 30 {
        let id = sim(app).player().unwrap();
        if sim(app).body(id).unwrap().leg.is_none()
            && matches!(driver(app), Driver::Autopilot(None))
        {
            return;
        }
        app.update();
    }
    panic!("kommt nicht an: {:?}", task(app));
}

fn mode(app: &App) -> ViewMode {
    *app.world().resource()
}

/// Gesendetes ab `from`: Posen als `.`, Umschalten als `an` und `aus`, Abbruch als `F`.
fn sent(app: &App, from: usize) -> Vec<&'static str> {
    let entries = clock(app).log.entries[from..].iter();
    let known = entries.filter_map(|e| match e {
        LogEntry::Intent(_, Intent::PlayerPose { .. }) => Some("."),
        LogEntry::Intent(_, Intent::SetAutopilot(true)) => Some("an"),
        LogEntry::Intent(_, Intent::SetAutopilot(false)) => Some("aus"),
        LogEntry::Intent(_, Intent::AbortInteraction) => Some("F"),
        _ => None,
    });
    known.collect()
}

fn logged(app: &App) -> usize {
    clock(app).log.entries.len()
}

/// Geht nach dem Ausschalten in einer von acht Richtungen in höchstens zwei Sekunden einen
/// halben Meter weit. Vorher tritt er aus dem Möbel, ohne Sprung und ohne zu fallen.
fn walks_away(app: &mut App, name: &str) {
    let level = foot(app).y;
    for _ in 0..120 {
        if driver(app) == Driver::Player {
            break;
        }
        assert!(watch(app, 1) <= JUMP, "{name}: Sprung beim Aufstehen");
    }
    assert_eq!(driver(app), Driver::Player, "{name}");
    let from = foot(app);
    let walked = (0..8_u8).any(|i| {
        let dir = Quat::from_rotation_y(f32::from(i) * std::f32::consts::FRAC_PI_4) * Vec3::X;
        let start = foot(app);
        turn(app, start + dir * 5.0);
        key(app, KeyCode::KeyW, true);
        let jump = watch(app, 120);
        key(app, KeyCode::KeyW, false);
        frames(app, 10);
        assert!(jump <= JUMP, "{name}: {jump} m in einem Bild");
        (foot(app) - start).with_y(0.0).length() >= 0.5
    });
    assert!(walked, "{name}: sitzt fest bei {from}");
    assert!((foot(app).y - level).abs() < 0.3, "{name}: fällt");
}

/// Fuß unter dem Auge: Simulation und Ansicht meinen dieselbe Höhe.
#[test]
fn augenhoehe() {
    let mm = city_sim::player::EYE_HEIGHT_MM;
    assert_eq!(meters_to_mm(f64::from(EYE_HEIGHT)), mm);
}

/// Direkt am Takt: Zwischen Senden und Tick gibt es bei 144 Hz mehrere Bilder. In keinem
/// geht eine Pose hinaus, und er bleibt an. Mit einem Szenario gilt das ab dem ersten Bild.
#[test]
fn keine_pose_auch_ohne_tick() {
    let pose = ViewPose {
        eye: crate::player::HOME_FOOT + Vec3::Y * EYE_HEIGHT,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
    };
    let dt = Duration::from_secs_f64(1.0 / 144.0);
    for from_start in [false, true] {
        let args = if from_start { piloted() } else { game() };
        let (_, mut sim, _) = crate::load(&args, MORNING).unwrap();
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.log.full = true;
        if !from_start {
            while clock.frame(&mut sim, dt, Some(&pose)) == 0 {}
            assert!(!clock.autopilot());
            clock.acts.push(Intent::SetAutopilot(true));
        }
        let (mut idle, mut ticks) = (0, 0);
        for _ in 0..288 {
            let n = clock.frame(&mut sim, dt, Some(&pose));
            assert!(clock.autopilot());
            idle += u32::from(n == 0);
            ticks += n;
        }
        assert!(
            idle > 200 && ticks > 50,
            "{idle} Bilder ohne Tick, {ticks} Ticks"
        );
        assert!(sim.autopilot_since().is_some());
        let poses = |clock: &Clockwork| {
            let entries = clock.log.entries.iter();
            entries
                .filter(|e| matches!(e, LogEntry::Intent(_, Intent::PlayerPose { .. })))
                .count()
        };
        // Eine vom Bild davor, eine vor dem Umschalten.
        assert_eq!(poses(&clock), if from_start { 0 } else { 2 });

        // Aus: Die Pose geht davor hinaus und danach wieder mit jedem Tick.
        clock.acts.push(Intent::SetAutopilot(false));
        let before = poses(&clock);
        let ticks: u64 = (0..144)
            .map(|_| clock.frame(&mut sim, dt, Some(&pose)))
            .sum();
        assert!(!clock.autopilot() && sim.autopilot_since().is_none());
        assert_eq!(poses(&clock) - before, ticks as usize + 1);
    }
}

/// Szenario mit Autopilot ab dem Einzug.
fn piloted() -> Args {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    Args {
        scenario: Some(root.join("scenarios/autopilot_8_tage.ron")),
        ..game()
    }
}

/// Einschalten im Gehen, auf der Treppe und auf der Straße, eine Weile mitfahren, mit jeder
/// der drei Tasten übernehmen: Die Kamera springt nie, und keine Pose geht hinaus.
#[test]
fn umschalten_springt_nicht() {
    let stairs = {
        let app = town(60.0, MORNING);
        let doors = &app.world().resource::<Doors>().all;
        let o = doors.iter().map(|d| &d.opening);
        let mut o = o.filter(|o| o.a_key == "a_stairs_0" || o.b_key == "a_stairs_0");
        let c = o.next().unwrap().center();
        Vec3::new(c.x, c.y, c.z)
    };
    let spots = [
        ("Wohnung", crate::player::HOME_FOOT),
        ("Tür", stairs),
        ("Straße", Vec3::new(5.0, 0.0, 6.5)),
    ];
    let offs = [KeyCode::KeyO, KeyCode::KeyW, KeyCode::KeyF];
    for hz in [60.0, 144.0] {
        for ((name, spot), off) in spots.into_iter().zip(offs) {
            let mut app = town(hz, MORNING);
            put(&mut app, spot, spot + Vec3::X);
            frames(&mut app, 10);
            key(&mut app, KeyCode::KeyW, true);
            frames(&mut app, 20);
            let from = logged(&app);
            let shown = eye(&mut app);
            let mut most = press(&mut app, KeyCode::KeyO);
            assert!(clock(&app).autopilot(), "{name}");
            assert_eq!(note(&app), ON);
            most = most.max(switched(&mut app, true));
            assert!(body(&app).is_some(), "{name}: ohne Körper");
            assert!(eye(&mut app).distance(shown) < 0.6, "{name}");
            // Umsehen bleibt frei und schaltet nicht aus.
            let yaw = app.world().resource::<Player>().yaw;
            key(&mut app, KeyCode::ArrowLeft, true);
            most = most.max(watch(&mut app, hz as u32 / 4));
            key(&mut app, KeyCode::ArrowLeft, false);
            let turned = app.world().resource::<Player>().yaw;
            assert!((turned - yaw).abs() > 5.0, "{name}: {yaw} -> {turned}");
            // Das gehaltene W schaltet nicht wieder aus.
            most = most.max(watch(&mut app, 8 * hz as u32));
            assert!(clock(&app).autopilot(), "{name}");
            key(&mut app, KeyCode::KeyW, false);
            let at = body(&app).unwrap();
            assert!(
                foot(&app).distance(at) < 0.2,
                "{name}: {} statt {at}",
                foot(&app)
            );
            assert_eq!(eye(&mut app), foot(&app) + Vec3::Y * EYE_HEIGHT);
            let log = sent(&app, from);
            let on = log.iter().position(|e| *e == "an").unwrap();
            assert_eq!(log[on..], ["an"], "{name}: Posen im Autopilot");

            let from = logged(&app);
            most = most.max(press(&mut app, off));
            most = most.max(switched(&mut app, false));
            assert_eq!(note(&app), OFF);
            most = most.max(watch(&mut app, hz as u32));
            let want: &[_] = match off {
                KeyCode::KeyF => &[".", "aus", "F", "."],
                _ => &[".", "aus", ".", "."],
            };
            assert_eq!(sent(&app, from)[..4], *want, "{name}");
            eprintln!("{name}, {hz} Hz: höchstens {most:.3} m je Bild");
            assert!(most <= JUMP, "{name}, {hz} Hz: {most} m in einem Bild");
            assert!(!clock(&app).autopilot() && sim(&app).autopilot_since().is_none());
        }
    }
}

/// Mit dem Szenario-Schalter steuert er vom ersten Bild an, die Kamera steht gleich bei ihm,
/// und er lebt weiter, bis der Spieler übernimmt.
#[test]
fn szenario_beginnt_im_autopilot() {
    let args = args::start_of(&piloted(), true);
    let mut app = playing(&args, 60.0, MORNING, None);
    assert!(clock(&app).autopilot());
    let at = body(&app).expect("Körper");
    assert!(foot(&app).distance(at) < 0.1, "{} statt {at}", foot(&app));
    for _ in 0..30 {
        assert!(watch(&mut app, 60) <= JUMP);
    }
    assert!(sim(&app).autopilot_since() < Some(MORNING));
    assert_eq!(sent(&app, 0), [""; 0]);
    let scene = app.world().resource::<CurrentScene>();
    let me = sim(&app).player();
    assert!(scene.0.agents.iter().all(|v| Some(v.agent) != me));
    press(&mut app, KeyCode::KeyW);
    switched(&mut app, false);
}

/// Übernahme an jedem Möbel, das der Auftrag nennt: Er tut es weiter, steht dabei still, `F`
/// bricht ab, und danach kann er weggehen.
#[test]
fn uebernahme_am_moebel() {
    let cases = [
        (MORNING, "a_flat_2_bed", "bed.sleep"),
        (MORNING, "a_flat_2_toilet", "toilet.use"),
        (MORNING, "a_flat_2_stove", "stove.cook"),
        (SHOPPING, "community_sofa", "sofa.relax"),
    ];
    for (at, object, interaction) in cases {
        let mut app = town(60.0, at);
        if interaction == "stove.cook" {
            stand_at(&mut app, "a_flat_2_fridge");
            begin(&mut app, "pantry.take");
            crate::act::tests::finish(&mut app, KeyCode::Digit2);
        }
        if interaction == "bed.sleep" {
            // Durstig wachte er gleich wieder auf.
            stand_at(&mut app, "a_flat_2_faucet");
            begin(&mut app, "faucet.drink");
            crate::act::tests::finish(&mut app, KeyCode::Digit2);
        }
        stand_at(&mut app, object);
        begin(&mut app, interaction);
        take_over(&mut app, object, interaction);
        tap(&mut app, KeyCode::KeyF);
        frames(&mut app, 3);
        assert_eq!(task(&app), None, "{object}");
        walks_away(&mut app, object);
    }
}

/// Schaltet mitten in `interaction` ein, wartet, bis der Körper am Platz ist, und übernimmt.
fn take_over(app: &mut App, object: &str, interaction: &str) {
    let mut most = press(app, KeyCode::KeyO);
    most = most.max(switched(app, true));
    // Es gehört jetzt dem Autopilot: Nichts hält den Spieler, kein Fortschritt steht da.
    assert_eq!((task(app), doing(app).busy()), (None, false), "{object}");
    settled(app);
    let running = sim(app).player_task().map(|t| t.interaction);
    assert_eq!(running.as_deref(), Some(interaction), "{object}");
    most = most.max(press(app, KeyCode::KeyO));
    most = most.max(switched(app, false));
    most = most.max(watch(app, 60));
    assert!(most <= JUMP, "{object}: {most} m in einem Bild");
    assert_eq!(task(app).map(|t| t.0), Some(interaction), "{object}");
}

/// An der Theke zahlt er nach der Übernahme noch, in der Schlange behält er den Platz und
/// darf gleich gehen.
#[test]
fn uebernahme_an_der_kasse() {
    let mut app = town(60.0, SHOPPING);
    with_snack(&mut app);
    begin(&mut app, "checkout.pay");
    for _ in 0..60 * 300 {
        if matches!(phase(&app), Some(PlayerPhase::Running { .. })) {
            break;
        }
        app.world_mut().resource_mut::<Player>().yaw += 0.1;
        app.update();
    }
    take_over(&mut app, "Theke", "checkout.pay");
    assert!(doing(&app).holds());
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    walks_away(&mut app, "Theke");

    let mut app = town(60.0, SHOPPING);
    with_snack(&mut app);
    empty_town(&mut app, SimTime::TICKS_PER_HOUR);
    begin(&mut app, "checkout.pay");
    assert!(matches!(phase(&app), Some(PlayerPhase::Queued { .. })));
    take_over(&mut app, "Schlange", "checkout.pay");
    assert!(!doing(&app).holds());
    walks_away(&mut app, "Schlange");
}

fn phase(app: &App) -> Option<PlayerPhase> {
    sim(app).player_task().map(|t| t.phase)
}

/// Aus jedem Platz an jedem Möbel des Viertels kommt er heraus, auch aus denen, die er heute
/// nicht benutzt.
#[test]
fn aus_jedem_platz_heraus() {
    let mut app = town(60.0, MORNING);
    let furn = &app.world().resource::<Furniture>().0;
    let slots: Vec<_> = furn
        .placements
        .iter()
        .flat_map(|p| p.slots.iter().map(|s| (p.object.clone(), s.point_mm)))
        .collect();
    let mut moved = 0;
    for (object, mm) in &slots {
        let at = Vec3::from(mm.map(mm_to_meters));
        put(&mut app, at, at + Vec3::X);
        app.world_mut().resource_mut::<Ride>().driver = Driver::Leaving { to: None };
        app.update();
        moved += u32::from(driver(&app) != Driver::Player);
        walks_away(&mut app, object);
    }
    eprintln!("{} Plätze, aus {moved} tritt er heraus", slots.len());
    assert!(moved > 10);
}

/// Im Beobachter steht er wie ein Bewohner in der Szene, `O` schaltet auch dort, die
/// Flugtasten nicht. Von Hand fehlt er.
#[test]
fn beobachter() {
    let mut app = town(60.0, MORNING);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(mode(&app), ViewMode::Observer);
    let shown = |app: &App| {
        let me = sim(app).player();
        let agents = &app.world().resource::<CurrentScene>().0.agents;
        agents.iter().find(|v| Some(v.agent) == me).cloned()
    };
    assert_eq!(shown(&app), None);
    press(&mut app, KeyCode::KeyO);
    switched(&mut app, true);
    frames(&mut app, 60);
    let v = shown(&app).expect("in der Szene");
    assert!(v.label.starts_with("Du · "), "{}", v.label);
    assert!(foot(&app).distance(foot_of(&v)) < 1e-3);
    for code in [KeyCode::KeyW, KeyCode::KeyF] {
        tap(&mut app, code);
        assert!(clock(&app).autopilot(), "{code:?}");
    }
    // Er lässt sich verfolgen und hat ein Feld wie ein Bewohner, nur ohne Rolle.
    let me = v.agent;
    app.world_mut().resource_mut::<Follow>().agent = Some(me);
    app.world_mut().resource_mut::<Follow>().offset = FOLLOW_OFFSET;
    frames(&mut app, 5);
    assert!(eye(&mut app).distance(foot(&app) + FOLLOW_OFFSET) < JUMP);
    let content = app.world().resource::<Content>();
    let field = agent_lines(sim(&app), &content.registry, &content.layout, me).unwrap();
    assert!(field[0].starts_with("Du · ohne Rolle"), "{field:?}");
    // Zu Fuß geht es an derselben Stelle weiter.
    let before = foot(&app);
    tap(&mut app, KeyCode::Tab);
    assert!(clock(&app).autopilot() && foot(&app).distance(before) < JUMP);
    assert_eq!(shown(&app), None);
    tap(&mut app, KeyCode::Tab);
    // Ausgeschaltet, während die Kamera ihm folgt: Sie bleibt stehen.
    app.world_mut().resource_mut::<Follow>().agent = Some(me);
    frames(&mut app, 5);
    press(&mut app, KeyCode::KeyO);
    switched(&mut app, false);
    frames(&mut app, 5);
    assert_eq!(shown(&app), None);
    assert!(watch(&mut app, 30) < 1e-3);
}

/// Im Zeitraffer bleibt das Tempo, auch wenn er ansteht. In der Pause schaltet nichts um. `W`
/// geht auf 1× und übernimmt. Eine Stelle gibt es hier nicht: Zusage und Schicht hielten an.
#[test]
fn zeitraffer_und_pause() {
    let mut app = town(60.0, MORNING);
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    sim.close_openings_for_test();
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 5);
    assert!(!clock(&app).autopilot());
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyO);
    tap(&mut app, KeyCode::Digit3);
    let (mut queued, mut places) = (0, std::collections::BTreeSet::new());
    while now(&app) < SimTime::at(2, 0, 0) || queued == 0 {
        assert!(now(&app) < SimTime::at(8, 0, 0), "steht nie an");
        app.update();
        assert_eq!(clock(&app).scale, TimeScale::X20);
        assert!(clock(&app).autopilot());
        queued += u32::from(matches!(phase(&app), Some(PlayerPhase::Queued { .. })));
        places.insert(place(&app));
    }
    eprintln!("{queued} Bilder in der Schlange, {} Orte", places.len());
    assert!(places.len() > 4);
    // Ein Wunsch nach 1× wirkte erst im Bild danach.
    for _ in 0..5 {
        app.update();
        assert_eq!(clock(&app).scale, TimeScale::X20);
    }
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyW);
    assert!(clock(&app).autopilot(), "Pause");
    assert_eq!(clock(&app).scale, TimeScale::X20, "Pause");
    tap(&mut app, KeyCode::Space);
    app.update();
    let runs = app.world().resource::<Sim>().0.lapse().is_some();
    assert!(
        runs && clock(&app).scale == TimeScale::X20,
        "nach der Pause"
    );
    let jump = press(&mut app, KeyCode::KeyW);
    switched(&mut app, false);
    assert!(jump <= JUMP);
    assert_eq!(clock(&app).scale, TimeScale::X1);
}

/// Gibt es den Spieler nicht mehr, ist er aus, und die Kamera bleibt, wo sie war.
#[test]
fn ohne_spieler_ist_er_aus() {
    let mut app = town(60.0, MORNING);
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 60);
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.despawn_agent(id));
    assert!(watch(&mut app, 60) <= JUMP);
    assert!(!clock(&app).autopilot());
    assert_eq!(driver(&app), Driver::Player);
    assert_eq!(note(&app), crate::act_text::EVICTED);
    tap(&mut app, KeyCode::KeyO);
    assert!(!clock(&app).autopilot());
}

/// Eine Fahrt mit Umschalten durch alle Tasten spielt `city_headless` bitgleich nach.
#[test]
fn aufnahme_mit_umschalten() {
    let args = game();
    let path = record_path("autopilot");
    let mut app = playing(&args, 144.0, MORNING, Some(&path));
    for off in [KeyCode::KeyO, KeyCode::KeyW, KeyCode::KeyF] {
        tap(&mut app, KeyCode::KeyO);
        frames(&mut app, 144 * 4);
        tap(&mut app, KeyCode::Digit3);
        frames(&mut app, 144 * 3);
        assert!(clock(&app).autopilot());
        tap(&mut app, off);
        tap(&mut app, KeyCode::Digit1);
        frames(&mut app, 144);
        assert!(!clock(&app).autopilot());
    }
    let text = std::fs::read_to_string(&path).unwrap();
    // Zwischen `true` und `false` steht nur die Pose, die vor dem Ausschalten hinausging.
    let mut on = None;
    for line in text.lines() {
        if line.contains("\"autopilot\":true") {
            on = Some(0);
        } else if line.contains("\"autopilot\":false") {
            assert_eq!(on.take(), Some(1), "{line}");
        } else if let Some(poses) = &mut on
            && line.contains("\"pose\"")
        {
            *poses += 1;
        }
    }
    let (report, _) = replayed(&mut app, &args, &path);
    assert_eq!(report.divergence, None);
    assert_eq!(report.last_equal, Some(now(&app)));
}

/// Unter der Uhr steht, was er tut, sonst nichts. Nach dem Ausschalten mitten im Tun nennt
/// der Fortschritt `F`.
#[test]
fn zeile_unter_der_uhr() {
    let mut app = player_app_with(|app| {
        app.add_plugins((crate::act::ActPlugin, ActHudPlugin, AutopilotPlugin))
            .add_plugins((PostPlugin, PostHudPlugin))
            .add_systems(
                Startup,
                (act_hud::spawn, post_hud::spawn)
                    .chain()
                    .after(crate::aim::spawn),
            )
            .add_systems(Startup, spawn.after(act_hud::spawn));
    });
    tap(&mut app, KeyCode::Tab);
    let seen = |app: &mut App| {
        let mut lines = app
            .world_mut()
            .query_filtered::<(&Text, &Node, &ChildOf), With<AutopilotLine>>();
        let (text, node, column) = lines.single(app.world()).unwrap();
        let (text, on, column) = (text.0.clone(), node.display == Display::Flex, column.0);
        let children = app.world().get::<Children>(column).unwrap();
        assert!(app.world().get::<ClockText>(children[0]).is_some());
        assert!(app.world().get::<AutopilotLine>(children[1]).is_some());
        let last = *children.last().unwrap();
        assert!(app.world().get::<UnreadLine>(last).is_some());
        on.then_some(text)
    };
    assert_eq!(seen(&mut app), None);
    let home = middle_of("a_flat_2_room");
    put(&mut app, home, home + Vec3::X);
    frames(&mut app, 5);
    tap(&mut app, KeyCode::KeyO);
    let mut shown = std::collections::BTreeSet::new();
    for _ in 0..60 * 60 {
        app.update();
        shown.insert(seen(&mut app).expect("Zeile"));
    }
    eprintln!("{shown:?}");
    assert!(
        shown
            .iter()
            .all(|s| s.starts_with("Autopilot") && !s.contains('—'))
    );
    assert!(shown.iter().any(|s| s.starts_with("Autopilot · ")));
    for _ in 0..60 * 120 {
        if matches!(phase(&app), Some(PlayerPhase::Running { .. })) {
            break;
        }
        app.update();
    }
    let what = sim(&app).player_task().unwrap().interaction;
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 5);
    assert_eq!(seen(&mut app), None);
    assert_eq!(task(&app), Some((what.as_str(), true)));
    let mut texts = app.world_mut().query::<(&Text, &Node)>();
    let mut hints = texts.iter(app.world());
    let (_, hint) = hints
        .find(|(t, _)| t.0 == crate::act_text::ABORT_KEY)
        .unwrap();
    assert_eq!(hint.display, Display::Flex);
}

/// Die Spalte oben links rechnet mit zwei Zeilen (`act_hud`), die Schrift ist je Zeichen
/// 0,602 so breit wie hoch. So viele braucht auch die längste Tätigkeit höchstens.
#[test]
fn zeile_passt_in_die_spalte() {
    let (content, ..) = crate::load(&game(), MORNING).unwrap();
    let places = content.layout.places();
    let trips = places.map(|p| format!("unterwegs → {}", p.name));
    let deeds = content.registry.interactions.values();
    let deeds = deeds.map(|i| i.name.clone());
    let width = (LINE_WIDTH / (crate::hud::CHAR_WIDTH * LABEL_SIZE)) as usize;
    for activity in trips.chain(deeds) {
        let ride = Ride {
            activity: Some(activity),
            ..default()
        };
        let text = line(&ride);
        let (mut lines, mut used) = (1, 0);
        for word in text.split(' ') {
            let n = word.chars().count();
            assert!(n <= width, "{text}");
            if used > 0 && used + 1 + n > width {
                (lines, used) = (lines + 1, 0);
            }
            used += n + usize::from(used > 0);
        }
        assert!(lines <= 2, "{text}: {lines} Zeilen zu {width} Zeichen");
    }
}

/// Postfach und Autopilot zusammen: Neue Mängel blenden ein, `P`, Pfeile und Eingabe wirken,
/// und er bleibt an, ohne dass eine Pose hinausgeht. Was er selbst meldet, steht danach im
/// Postfach, eine Antwort in der Bildmitte gibt es dazu nicht.
#[test]
fn postfach_im_autopilot() {
    let fail = |app: &mut App, key: &str| {
        let object = city_sim::object_id("mini", key);
        let mut sim = app.world_mut().resource_mut::<Sim>();
        assert!(sim.0.fail_object_for_test(object));
        object
    };
    let reported = |app: &App, object| {
        let defects = sim(app).player_defects();
        let defect = defects.iter().find(|d| d.object == object).unwrap();
        defect.reported_at.is_some()
    };
    let toast = |app: &App| {
        let toast = app.world().resource::<Toast>().text.as_ref();
        toast.map(|t| t.titles.last().unwrap().text.clone())
    };
    for hz in [60.0, 144.0] {
        let mut app = town(hz, MORNING);
        tap(&mut app, KeyCode::KeyO);
        switched(&mut app, true);
        frames(&mut app, 60);
        let from = logged(&app);

        let faucet = fail(&mut app, "a_flat_2_faucet");
        app.update();
        assert_eq!(toast(&app).as_deref(), Some("Küchenspüle ist kaputt"));
        assert!(!reported(&app, faucet));
        tap(&mut app, KeyCode::KeyP);
        assert!(app.world().resource::<Post>().open);
        tap(&mut app, KeyCode::ArrowDown);
        tap(&mut app, KeyCode::ArrowUp);
        tap(&mut app, KeyCode::Enter);
        frames(&mut app, 20);
        assert!(reported(&app, faucet));
        let answer = note(&app).to_owned();
        assert!(answer.starts_with("Mangel gemeldet: Küchenspüle"));
        tap(&mut app, KeyCode::KeyP);
        frames(&mut app, 20);
        assert!(sim(&app).player_messages().all(|m| m.read));
        assert_eq!(sent(&app, from), [""; 0]);
        assert!(clock(&app).autopilot() && sim(&app).autopilot_since().is_some());

        // Jetzt meldet er selbst, bei seiner nächsten Wahl zu Hause.
        let shown = NOTE_SECONDS * hz as f32;
        frames(&mut app, shown as u32 + 10);
        let bed = fail(&mut app, "a_flat_2_bed");
        app.update();
        assert_eq!(toast(&app).as_deref(), Some("Metallbett ist kaputt"));
        tap(&mut app, KeyCode::Digit3);
        for _ in 0..60 * hz as u32 {
            if reported(&app, bed) {
                break;
            }
            assert_eq!(note(&app), "");
            app.update();
        }
        assert!(reported(&app, bed));
        frames(&mut app, 5);
        assert_eq!(note(&app), "");
        assert_eq!(sent(&app, from), [""; 0]);
        assert!(clock(&app).autopilot());
    }
}
