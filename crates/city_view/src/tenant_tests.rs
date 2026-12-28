//! Der Spieler wohnt im Viertel (Issue #163, Notiz 0050): Start in der Wohnung, sein Ort
//! in der Simulation auf einem Rundgang, die Szene ohne ihn und eine Aufnahme.

use bevy::prelude::*;
use city_core::{PlaceId, SimTime, TimeScale};
use city_physics::prelude::walk::WalkState;
use city_scene::VisualState;
use city_sim::Location;
use city_sim::scheduler::AgentIndex;

use crate::args::{self, Args, PlayerChoice};
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::doors::DoorsPlugin;
use crate::doors::tests::mini;
use crate::locks::tests::{follow, foot, game, now, put, town, turn};
use crate::locks::{Locks, LocksPlugin};
use crate::player::tests::{frames, key, tap, view_app_with};
use crate::player::{HOME_FOOT, HOME_YAW, Player, START_FOOT, START_YAW, ViewMode, start_point};
use crate::recorder::{self, Recorder, RecorderPlugin};
use crate::walk_tests::{middle_of, registry, route};

/// Ort des Spielers in der Simulation.
fn sim_place(app: &App) -> PlaceId {
    let sim = &app.world().resource::<Sim>().0;
    let entity = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
    sim.world().get::<Location>(entity).unwrap().place
}

fn place_key(app: &App, place: PlaceId) -> String {
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    plan.place_key(place).unwrap().to_owned()
}

/// Welt des Spiels ab `start` mit Aufnahme nach `path`, in First-Person am Startpunkt,
/// eingehängt wie in `main`.
fn recorded(args: &Args, start: SimTime, path: &std::path::Path) -> (App, u64) {
    let checksum = city_content::content_checksum(crate::content_dir(args)).unwrap();
    let app = view_app_with(60.0, true, true, |app| {
        let (content, mut sim, scenario) = crate::load(args, start).unwrap();
        let mut clock = Clockwork::new(TimeScale::X1);
        let header = recorder::header(&scenario, checksum, sim.now()).unwrap();
        let out = Box::new(recorder::create(path).unwrap());
        let command = recorder::replay_command(path, None);
        let recorder = Recorder::begin(path, command, out, &header, &mut clock, &mut sim).unwrap();
        let (foot, yaw) = start_point(args.player);
        clock.focus = crate::focus::FocusWish::at(foot, &content.layout);
        clock.set_scale(&mut sim, TimeScale::X1);
        let mut player = app.world_mut().resource_mut::<Player>();
        (player.walk, player.prev, player.yaw) = (WalkState::at(foot), foot, yaw);
        app.insert_resource(recorder)
            .insert_resource(clock)
            .insert_resource(Locks::new(args.player != PlayerChoice::None))
            .insert_resource(content)
            .insert_resource(Sim(sim))
            .insert_resource(mini())
            .add_plugins((RecorderPlugin, DoorsPlugin, LocksPlugin));
    });
    (app, checksum)
}

/// Der Startpunkt liegt in der Bruchbude, mindestens 0,5 m neben jedem Möbel. Von dort
/// sieht er Herd und Kühlschrank im Bild, die Tür liegt im Rücken.
#[test]
fn startpunkt_ist_frei() {
    assert_eq!(start_point(PlayerChoice::None), (START_FOOT, START_YAW));
    assert_eq!(
        start_point(PlayerChoice::Scenario),
        start_point(PlayerChoice::Game)
    );
    let (foot, yaw) = start_point(PlayerChoice::Game);
    assert_eq!((foot, yaw), (HOME_FOOT, HOME_YAW));
    let (_, furn) = city_graybox::furnish_registry(&registry(), "mini").unwrap();
    let ground = furn.boxes.iter().filter(|b| b.floor == 0);
    let mut nearest = f32::MAX;
    for b in ground {
        let (min, max) = (b.min(), b.max());
        let beside = |v: f32, min: f32, max: f32| (min - v).max(v - max).max(0.0);
        let away = beside(foot.x, min.x, max.x).hypot(beside(foot.z, min.z, max.z));
        assert!(away >= 0.5, "{}: {away} m", b.object);
        nearest = nearest.min(away);
        if ["a_flat_2_stove", "a_flat_2_fridge"].contains(&b.object.as_str()) {
            let mid = (min.x + max.x) / 2.0 - foot.x;
            let way = Vec3::new(mid, 0.0, (min.z + max.z) / 2.0 - foot.z).normalize();
            let view = Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z;
            // Das Bild reicht waagerecht 42,5° nach jeder Seite.
            let angle = view.angle_between(way).to_degrees();
            assert!(angle < 40.0, "{}: {angle}°", b.object);
        }
    }
    assert!(nearest < 3.0, "nächstes Möbel {nearest} m");
}

/// `city_view` ohne Optionen, vom Aufruf bis zum ersten Boden unter den Füßen: Montag
/// 07:00, eigene Wohnung, der Agent am selben Ort.
#[test]
fn spiel_beginnt_in_der_wohnung() {
    let args = args::start_of(&args::parse([]).unwrap(), true);
    assert_eq!(args.start_time(), SimTime::at(0, 7, 0));
    let path = std::env::temp_dir().join(format!("start-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (mut app, _) = recorded(&args, args.start_time(), &path);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::FirstPerson);
    let room = {
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        plan.place_id("a_flat_2_room").unwrap()
    };
    // Seit 0 Uhr läuft alles: Er beginnt durstig, aber noch nicht bei 0 (Notiz 0050).
    let needs = app.world().resource::<Sim>().0.player_needs().unwrap();
    eprintln!("{:?}", needs.values);
    assert!((5.0..15.0).contains(&needs.values["thirst"]));
    // Schon bevor die erste Pose da ist.
    assert_eq!(sim_place(&app), room);
    frames(&mut app, 60);
    let player = app.world().resource::<Player>();
    assert!(player.ready && player.walk.ground.is_some());
    let rest = (player.walk.foot - HOME_FOOT).with_y(0.0).length();
    assert!(rest < 0.001, "gerückt: {rest} m");
    assert_eq!(sim_place(&app), room);
    let pose = app.world().resource::<Sim>().0.inputs().player_pose;
    assert!(pose.is_some_and(|p| p.yaw == HOME_YAW), "{pose:?}");
    // Der Startpunkt selbst liegt im Raum: Er bliebe sonst nur dort, wo er entstand.
    for (at, key) in [(START_FOOT, "a_stairs_0"), (HOME_FOOT, "a_flat_2_room")] {
        put(&mut app, at, at + Vec3::X);
        frames(&mut app, 5);
        assert_eq!(place_key(&app, sim_place(&app)), key);
    }
}

/// Der Spieler geht von zu Hause zur Bäckerei, zum Kiosk und wieder heim, durch die
/// Sperren hindurch. Die Simulation sieht ihn genau an den Orten des Wegs, einen nach
/// dem anderen, und an jeder Station dort, wo er steht.
///
/// Dienstag 10:30, denn da haben beide Läden offen: die Bäckerei ab 7, der Kiosk ab 8 Uhr.
#[test]
fn rundgang_mit_ort() {
    let mut app = town(60.0, SimTime::at(1, 10, 30), true);
    let out = [
        "a_flat_2_room",
        "a_stairs_0",
        "sidewalk_a",
        "main_street_west",
    ];
    let legs: [&[&str]; 4] = [
        &out,
        &["main_street_west", "sidewalk_d", "bakery_shop"],
        &["bakery_shop", "sidewalk_d", "kiosk_shop"],
        &[
            "kiosk_shop",
            "sidewalk_d",
            "main_street_west",
            "sidewalk_a",
            "a_stairs_0",
            out[0],
        ],
    ];
    let start = middle_of(out[0]);
    put(&mut app, start, start + Vec3::X);
    frames(&mut app, 5);
    for keys in legs {
        let last = keys[keys.len() - 1];
        let path = route(keys, middle_of(last));
        assert!(foot(&app).distance(path[0]) < 0.2, "Anschluss vor {last}");
        let mut seen = vec![place_key(&app, sim_place(&app))];
        // Stück für Stück, damit kein Ort dazwischen verloren geht.
        for pair in path.windows(2) {
            let n = (pair[0].distance(pair[1]) / 0.3).ceil().max(1.0) as u8;
            for i in 1..=n {
                let goal = pair[0].lerp(pair[1], f32::from(i) / f32::from(n));
                assert!(
                    follow(&mut app, &[goal]),
                    "hängt bei {} vor {last}",
                    foot(&app)
                );
                let at = place_key(&app, sim_place(&app));
                if seen.last() != Some(&at) {
                    seen.push(at);
                }
            }
        }
        assert_eq!(seen, keys);
        assert_eq!(place_key(&app, sim_place(&app)), last);
        eprintln!("{last} um {}", city_scene::clock_text(now(&app)));
    }
}

/// Die Szene ist die von `city_scene` ohne den Spieler, und die Zähler passen zu den
/// übrigen. Ohne Spieler fehlt niemand.
#[test]
fn spieler_fehlt_in_der_szene() {
    for (args, players) in [(Args::default(), 0), (game(), 1)] {
        let (content, mut sim, _) = crate::load(&args, SimTime::at(0, 7, 0)).unwrap();
        assert_eq!(usize::from(sim.player().is_some()), players);
        for hour in [8, 12, 20] {
            sim.run_until(SimTime::at(0, hour, 0), true);
            let time = city_scene::scene_time(sim.now(), 0.0);
            let (reg, layout) = (&content.registry, &content.layout);
            let all = city_scene::scene(&sim, reg, &content.district, layout, time);
            let shown = CurrentScene::at(&sim, &content, 0.0).0;
            let ids = |s: &city_scene::Scene| s.agents.iter().map(|v| v.agent).collect::<Vec<_>>();
            let mut want = ids(&all);
            want.retain(|&id| Some(id) != sim.player());
            assert_eq!(want.len() + players, all.agents.len());
            assert_eq!(ids(&shown), want);
            let n = shown.counters;
            let walks =
                |v: &&city_scene::AgentVisual| matches!(v.state, VisualState::Travelling { .. });
            assert_eq!(n.visible, shown.agents.len());
            assert_eq!(n.travelling, shown.agents.iter().filter(walks).count());
            let full = shown.agents.iter().filter(|v| sim.body(v.agent).is_some());
            assert_eq!(n.full, full.count());
            assert_eq!(n.outside, all.counters.outside);
        }
    }
}

/// Messungen und `--beobachter` haben auch dann keinen Spieler, wenn das Szenario einen
/// hat; das Spiel und das Szenario selbst schon.
#[test]
fn wer_spielt() {
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/spieler_8_tage.ron");
    let file = file.to_str().unwrap();
    for (options, plays) in [
        (&[][..], true),
        (&["--cam", "haus_a"], true),
        (&["--scenario", file], true),
        (&["--beobachter"], false),
        (&["--beobachter", "--scenario", file], false),
        (&["--shots", "a.txt", "--scenario", file], false),
        (&["--messen", "5"], false),
        (
            &[
                "--messen",
                "5",
                "--messszene",
                "treppenhaus",
                "--messdatei",
                "a",
            ],
            false,
        ),
    ] {
        let args = args::parse(options.iter().map(|s| s.to_string())).unwrap();
        let scenario = crate::read_scenario(&args).unwrap();
        assert_eq!(scenario.player.is_some(), plays, "{options:?}");
        let args = args::start_of(&args, scenario.player.is_some());
        assert_eq!(args.player != PlayerChoice::None, plays, "{options:?}");
        let (_, sim, scenario) = crate::load(&args, SimTime::ZERO).unwrap();
        assert_eq!(sim.player().is_some(), plays, "{options:?}");
        // Das landet im Kopf einer Aufnahme.
        assert_eq!(scenario.player.is_some(), plays, "{options:?}");
    }
}

/// Im Beobachter bleibt der Spieler, wo er war, für die Simulation wie für die Ansicht.
#[test]
fn beobachter_laesst_ihn_stehen() {
    let mut app = town(60.0, SimTime::at(1, 10, 30), true);
    let path = route(&["a_flat_2_room", "a_stairs_0"], START_FOOT);
    put(&mut app, path[0], path[1]);
    assert!(follow(&mut app, &path));
    let (rest, place) = (foot(&app), sim_place(&app));
    assert_eq!(place_key(&app, place), "a_stairs_0");
    let pose = |app: &App| app.world().resource::<Sim>().0.inputs().player_pose;
    tap(&mut app, KeyCode::Tab);
    let last = pose(&app);
    key(&mut app, KeyCode::KeyW, true);
    tap(&mut app, KeyCode::Digit3);
    frames(&mut app, 120);
    key(&mut app, KeyCode::KeyW, false);
    assert_eq!(
        (foot(&app), sim_place(&app), pose(&app)),
        (rest, place, last)
    );
    tap(&mut app, KeyCode::Tab);
    frames(&mut app, 5);
    assert_eq!((foot(&app), sim_place(&app)), (rest, place));
}

/// Eine Fahrt mit Spieler vom Start des Spiels an: aus der Wohnung auf die Straße, kurz
/// im Zeitraffer und im Beobachter. `city_headless` spielt sie ohne Abweichung nach.
#[test]
fn fahrt_mit_spieler_replay() {
    let args = args::start_of(&args::parse([]).unwrap(), true);
    let path = std::env::temp_dir().join(format!("fahrt-spieler-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (mut app, checksum) = recorded(&args, args.start_time(), &path);
    frames(&mut app, 10);
    let keys = [
        "a_flat_2_room",
        "a_stairs_0",
        "sidewalk_a",
        "main_street_west",
    ];
    let way = route(&keys, middle_of(keys[3]));
    assert!(follow(&mut app, &way), "hängt bei {}", foot(&app));
    let at = sim_place(&app);
    assert_eq!(place_key(&app, at), keys[3]);
    turn(&mut app, middle_of("sidewalk_a"));
    tap(&mut app, KeyCode::Digit2);
    frames(&mut app, 600);
    tap(&mut app, KeyCode::Tab);
    frames(&mut app, 60);
    tap(&mut app, KeyCode::Tab);
    let mut home = way;
    home.reverse();
    assert!(follow(&mut app, &home), "zurück: {}", foot(&app));
    app.world_mut().write_message(AppExit::Success);
    app.update();

    let text = std::fs::read_to_string(&path).unwrap();
    let replay =
        |text: &str| city_headless::replay::replay(text.as_bytes(), registry(), checksum).unwrap();
    let report = replay(&text);
    assert_eq!(report.divergence, None);
    assert!(report.hashes >= 3, "{}", report.hashes);
    assert_eq!(report.last_equal, Some(now(&app)));
    // Gegenprobe: Ohne den Spieler im Kopf stimmt schon der erste Hash nicht.
    let (head, rest) = text.split_once('\n').unwrap();
    let mut plain: serde_json::Value = serde_json::from_str(head).unwrap();
    assert!(!plain["scenario"]["player"].is_null());
    plain["scenario"]["player"] = serde_json::Value::Null;
    plain["scenario"]["start"] = serde_json::Value::Null;
    let report = replay(&format!("{plain}\n{rest}"));
    assert_eq!(report.divergence.map(|d| d.tick), Some(args.start_time()));
    std::fs::remove_file(&path).unwrap();
}
