//! Die Tram im ganzen Viertel, ohne zu zeichnen.

use super::*;
use crate::args::Args;
use crate::bridge::BridgePlugin;
use crate::camera::{CamPoint, FOLLOW_OFFSET, FlyCam, Follow};
use crate::graybox::ViewCut;
use crate::inspect::tests::{field_app, inspected, point_at_centre};
use crate::player::Player;
use crate::player::tests::tap;
use crate::player::{BESIDE_TRAM, step_by_tram, walk_config};
use crate::walk_tests::{physics_app, registry, spawn_mini};
use bevy::ecs::system::SystemState;
use bevy::time::TimeUpdateStrategy;
use city_core::SimTime;
use city_physics::prelude::walk::{
    WalkConfig, WalkInput, WalkState, fits, player_shape, walk_step,
};
use city_physics::prelude::{Collider, MoveAndSlide};
use city_scene::AgentVisual;
use city_sim::SimWorld;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const TICK: Duration = Duration::from_nanos(16_666_667);

/// Takt, Szene und Tram ab `start`, ohne Bild und ohne Tasten.
fn app(start: SimTime, scale: TimeScale) -> App {
    let (content, sim, _) = crate::load(&Args::default(), start).unwrap();
    app_of(content, sim, scale)
}

fn app_of(content: Content, mut sim: SimWorld, scale: TimeScale) -> App {
    let mut clock = Clockwork::new(scale);
    clock.set_scale(&mut sim, scale);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(TICK))
        .insert_resource(Track::of(&content).unwrap())
        .init_resource::<OnStreet>()
        .init_resource::<Aside>()
        .init_resource::<Leaving>()
        .insert_resource(Sim(sim))
        .insert_resource(content)
        .insert_resource(clock)
        .add_plugins(BridgePlugin)
        .add_systems(Update, systems());
    app.update();
    app
}

fn sim(app: &App) -> &SimWorld {
    &app.world().resource::<Sim>().0
}

fn street(app: &App) -> &OnStreet {
    app.world().resource::<OnStreet>()
}

fn people(app: &App) -> &[AgentVisual] {
    &app.world().resource::<CurrentScene>().0.agents
}

fn at(v: &AgentVisual) -> Vec3 {
    Vec3::new(v.position.x, v.position.y, v.position.z)
}

/// Steckt ein Körper mit diesem Fuß im Wagen?
fn hit(street: &OnStreet, foot: Vec3, radius: f32) -> bool {
    street.now().is_some_and(|[tail, nose]| {
        (foot.z - street.z).abs() < HALF_WIDTH + radius
            && foot.x > tail - radius
            && foot.x < nose + radius
    })
}

/// So nah (Meter) kommt der Wagen einem Bewohner nie, um den Fuß gemessen.
const BODY: f32 = 0.2;

/// Abgefahrene und Angekommene, wie sie im Bild waren.
#[derive(Debug, Default)]
struct Seen {
    left: BTreeSet<AgentId>,
    came: BTreeSet<AgentId>,
    /// Längstes Warten auf die Tram und längstes Stehen nach dem Aussteigen (Ticks).
    waits: f64,
    stands: f64,
    /// Fahrgäste, die im Umriss des haltenden Wagens in einer offenen Tür zu sehen waren.
    inside: BTreeSet<AgentId>,
    /// Fahrten und Bilder mit Tram.
    trips: u32,
    frames: u32,
    /// Größter Schritt eines Fahrgasts an der Haltestelle je Bild (Meter).
    step: f32,
}

/// Begleitet die Tram von `start` bis `end`: Wer wegfährt oder kommt, tut das an einer offenen
/// Tür, niemand verschwindet oder erscheint sonst an der Haltestelle, und niemand wird überfahren.
fn watch(mut app: App, end: SimTime) -> Seen {
    let line = app.world().resource::<Track>().0.clone();
    let mut seen = Seen::default();
    let mut last: BTreeMap<AgentId, AgentVisual> = BTreeMap::new();
    let mut since: BTreeMap<AgentId, f64> = BTreeMap::new();
    let mut car = street(&app).car.map(|(x, _)| x);
    let door = |v: &AgentVisual| {
        let out = at(v).z - line.z;
        let near = |d: &f32| (at(v).x - line.halt - d).abs() < 0.3;
        out < HALF_WIDTH + 0.5 && line.doors.iter().any(near)
    };
    while sim(&app).now() < end {
        app.update();
        let scale = app.world().resource::<Clockwork>().scale;
        let ticks = f64::from(scale.ticks_per_real_second().unwrap()) / 60.0;
        let t = scene_time(
            sim(&app).now(),
            app.world().resource::<Clockwork>().fraction(),
        );
        let street = street(&app);
        // Sie erscheint nur im Westen, verschwindet nur im Osten und fährt nie zurück.
        match (car, street.car) {
            (None, Some((x, _))) => {
                // Im Dunkel hinter der Vorderkante des Bogens.
                assert!(
                    x + HALF_LENGTH < line.gates[0] - 1.2 + ticks as f32 * 0.3,
                    "{x}"
                );
                seen.trips += 1;
            }
            (Some(x), None) => {
                assert!(
                    x - HALF_LENGTH > line.gates[1] + 1.2 - ticks as f32 * 0.3,
                    "{x}"
                );
            }
            (Some(a), Some((b, _))) => {
                assert!(
                    (0.0..=0.31 * ticks as f32 + 0.01).contains(&(b - a)),
                    "{a} → {b}"
                );
            }
            (None, None) => {}
        }
        car = street.car.map(|(x, _)| x);
        seen.frames += u32::from(car.is_some());
        let open = street.car.map_or(0.0, |(_, since)| draw::doors_open(since));
        let mut now = BTreeMap::new();
        for v in people(&app).iter().filter(|v| v.building.is_none()) {
            // Nur Fahrgäste dürfen in den Wagen, und nur durch eine offene Tür.
            let rides = street.riders.contains(&v.agent);
            let enters = rides && open > 0.0 && door(v);
            let radius = if rides { 0.0 } else { BODY };
            assert!(
                !hit(street, at(v), radius) || enters,
                "{t}: {} bei {} im Wagen {:?}",
                v.label,
                at(v),
                street.car
            );
            if enters && hit(street, at(v), 0.0) {
                seen.inside.insert(v.agent);
            }
            now.insert(v.agent, v.clone());
        }
        let here = |v: &AgentVisual| v.place == line.stop;
        for (id, v) in &now {
            match last.get(id) {
                Some(old) if here(v) && here(old) && street.riders.contains(id) => {
                    seen.step = seen.step.max(at(old).distance(at(v)));
                }
                None if here(v) => {
                    // Um die Breite eines Bilds später ist er schon einen Schritt weiter.
                    let slack = ticks as f32 * 0.07;
                    assert!(
                        at(v).z - line.z < HALF_WIDTH + 0.5 + slack,
                        "{} erscheint",
                        v.label
                    );
                    assert!(street.car.is_some_and(|(x, _)| x == line.halt), "{t}");
                    seen.came.insert(*id);
                }
                _ => {}
            }
            let waits = here(v) && v.walked.is_none();
            if waits {
                let from = *since.entry(*id).or_insert(t);
                let longest = match v.label.contains("wartet auf die Tram") {
                    true => &mut seen.waits,
                    false => &mut seen.stands,
                };
                *longest = longest.max(t - from);
            } else {
                since.remove(id);
            }
        }
        for (id, old) in &last {
            let in_house = people(&app).iter().any(|v| v.agent == *id);
            if !now.contains_key(id) && !in_house && here(old) {
                let slack = ticks as f32 * 0.07;
                assert!(
                    at(old).z - line.z < HALF_WIDTH + 0.5 + slack,
                    "{t}: {} fort",
                    old.label
                );
                assert!(street.car.is_some_and(|(x, _)| x == line.halt), "{t}");
                seen.left.insert(*id);
            }
        }
        last = now;
    }
    seen
}

/// Morgens fahren alle Pendler und der Handwerker sichtbar ab, in der Ansicht zu Fuß im
/// Nenntempo und ohne Sprung.
#[test]
fn morgens_fahren_alle_sichtbar_ab() {
    let seen = watch(
        app(SimTime::at(1, 7, 0), TimeScale::X5),
        SimTime::at(1, 8, 10),
    );
    println!("{seen:?}");
    assert_eq!((seen.left.len(), seen.came.len()), (12, 0));
    assert_eq!(seen.inside, seen.left);
    // Spätestens die übernächste mögliche Tram nimmt ihn mit, auch außer der Reihe.
    assert!(seen.waits < 900.0, "{}", seen.waits);
    assert!(seen.step < 0.5, "{}", seen.step);
}

/// Am Nachmittag kommen alle sichtbar zurück, auch bei 20×.
#[test]
fn abends_kommen_alle_sichtbar_zurueck() {
    for scale in [TimeScale::X5, TimeScale::X20] {
        let seen = watch(app(SimTime::at(1, 16, 0), scale), SimTime::at(1, 17, 5));
        println!("{seen:?}");
        assert_eq!((seen.left.len(), seen.came.len()), (0, 12), "{scale:?}");
        // Bei 20× liegt der Schritt durch die Tür oft zwischen zwei Bildern.
        assert!(seen.inside.is_subset(&seen.came) && !seen.inside.is_empty());
        assert!(scale != TimeScale::X5 || seen.inside == seen.came);
        assert!(seen.stands < 900.0, "{}", seen.stands);
    }
}

/// Fahrgäste lassen sich wählen und verfolgen wie jeder Bewohner (Refs #300), obwohl die
/// Simulation sie schon oder noch in der Außenwelt führt: wartend, beim Einsteigen und beim
/// Aussteigen, mit dem Zeiger, mit `F` und zu Fuß mit dem Fadenkreuz.
#[test]
fn fahrgaeste_lassen_sich_waehlen_und_verfolgen() {
    let mut app = field_app(false, true);
    let track = Track::of(app.world().resource::<Content>()).unwrap();
    app.insert_resource(track)
        .init_resource::<OnStreet>()
        .init_resource::<Aside>()
        .init_resource::<Leaving>()
        .add_systems(Update, systems());
    point_at_centre(&mut app);
    for (hour, minute, second, waits) in [
        (7, 33, 40, true),
        (7, 35, 16, false),
        (7, 36, 30, true),
        (16, 35, 50, false),
    ] {
        let now = SimTime::at(1, hour, minute) + second * SimTime::TICKS_PER_SECOND;
        let mut state = app.world_mut().resource_mut::<Sim>();
        state.0.run_until(now, true);
        app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
        app.update();
        let riders = street(&app).riders.clone();
        let rider = people(&app).iter().find(|v| {
            riders.contains(&v.agent) && waits == v.label.contains("wartet auf die Tram")
        });
        let v = rider.expect("Fahrgast im Bild").clone();
        let (id, foot) = (v.agent, at(&v));
        let chest = foot + Vec3::Y * 0.9;
        let look = |app: &mut App, from: Vec3| {
            let p = CamPoint::looking(from, chest);
            let mut cams = app.world_mut().query::<(&mut Transform, &mut FlyCam)>();
            let (mut tf, mut cam) = cams.single_mut(app.world_mut()).unwrap();
            (*tf, *cam) = (p.transform(), FlyCam::new(&p));
            app.update();
        };
        let eye = |app: &mut App| {
            let mut cams = app.world_mut().query_filtered::<&Transform, With<FlyCam>>();
            cams.single(app.world()).unwrap().translation
        };
        look(&mut app, chest + Vec3::new(0.3, 6.0, 0.0));
        assert_eq!(inspected(&app), (Some(id.0), true), "{now}: Zeiger");
        tap(&mut app, KeyCode::KeyF);
        let followed = app.world().resource::<Follow>().agent;
        assert_eq!(followed, Some(id), "{now}: F");
        assert!(eye(&mut app).distance(foot + FOLLOW_OFFSET) < 0.01, "{now}");
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(app.world().resource::<Follow>().agent, None);

        // Zu Fuß aus 2 m; aus einer Richtung steht vielleicht jemand oder etwas davor.
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        app.insert_resource(Player::at(foot + Vec3::Z * 2.0, 0.0));
        tap(&mut app, KeyCode::Tab);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        app.update();
        let v = people(&app).iter().find(|v| v.agent == id).unwrap();
        let foot = at(v);
        let hit = (0..8).any(|i| {
            let away = Quat::from_rotation_y(i as f32 * std::f32::consts::FRAC_PI_4) * Vec3::Z;
            let mut player = Player::at(foot + away * 2.0, 0.0);
            let eye = foot + away * 2.0 + Vec3::Y * crate::player::EYE_HEIGHT;
            let look = CamPoint::looking(eye, foot + Vec3::Y * 0.9);
            (player.yaw, player.pitch) = (look.yaw_deg, look.pitch_deg);
            app.insert_resource(player);
            app.update();
            inspected(&app) == (Some(id.0), true)
        });
        assert!(hit, "{now}: Fadenkreuz");
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        tap(&mut app, KeyCode::Tab);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
    }
}

/// Die Flaschensammlerin (#306) sucht mitten auf der Fahrbahn, auch vor der Haltestelle. Kommt die
/// Tram, tritt sie zur Seite und sucht danach an ihrem Platz weiter. Der Wagen berührt dabei weder
/// sie noch sonst jemanden, und niemand springt.
#[test]
fn pfand_sammeln_im_gleis() {
    for (scale, from, until) in [
        (TimeScale::X5, (7, 0), (9, 0)),
        (TimeScale::X20, (7, 0), (9, 0)),
        (TimeScale::X5, (15, 0), (17, 0)),
    ] {
        let mut app = app(SimTime::at(1, from.0, from.1), scale);
        let line = app.world().resource::<Track>().0.clone();
        // Plätze im Gleis, an denen sie suchte, und die davon, an denen sie auswich.
        let (mut places, mut yielded) = (BTreeSet::new(), BTreeSet::new());
        let mut last: BTreeMap<AgentId, Vec3> = BTreeMap::new();
        let mut step = 0.0_f32;
        while sim(&app).now() < SimTime::at(1, until.0, until.1) {
            app.update();
            let street = street(&app);
            let clock = app.world().resource::<Clockwork>();
            let t = scene_time(sim(&app).now(), clock.fraction());
            let content = app.world().resource::<Content>();
            let raw = CurrentScene::at(sim(&app), content, clock.fraction()).0;
            let mut now = BTreeMap::new();
            for v in people(&app).iter().filter(|v| v.building.is_none()) {
                let foot = at(v);
                if street.riders.contains(&v.agent) {
                    continue;
                }
                assert!(
                    !hit(street, foot, BODY),
                    "{t}: {} {foot} {street:?}",
                    v.label
                );
                if let Some(old) = last.get(&v.agent) {
                    step = step.max(old.distance(foot));
                }
                now.insert(v.agent, foot);
                let seen = raw.agents.iter().find(|r| r.agent == v.agent);
                let Some(seen) = seen.filter(|r| r.label.contains("Pfand sammeln")) else {
                    continue;
                };
                let place = at(seen);
                if (place.z - line.z).abs() < HALF_WIDTH {
                    let key = (place.x * 10.0) as i32;
                    places.insert(key);
                    // Der Wagen fährt gerade über ihren Platz.
                    if hit(street, place, 0.0) {
                        yielded.insert(key);
                        assert!((foot.z - line.z).abs() > HALF_WIDTH + BODY, "{foot}");
                    }
                }
            }
            last = now;
        }
        println!("{scale:?}: {places:?}, ausgewichen {yielded:?}, Schritt {step}");
        assert!(
            places.len() >= 3 && !yielded.is_empty(),
            "{places:?}, {yielded:?}"
        );
        let ticks = scale.ticks_per_real_second().unwrap() as f32 / 60.0;
        // Aufholen und zur Seite zugleich, oder ein Übergang von `glide`.
        let most = (ticks * (0.2 + 0.11)).max(0.7);
        assert!(step < most, "{scale:?}: {step} m in einem Bild");
    }
}

/// Bei 1× läuft eine Fahrt samt Fahrgästen ohne Sprung, auch die Bewohner mit Körpern.
#[test]
fn eine_fahrt_bei_1x() {
    let (content, sim, _) = crate::load(&Args::default(), SimTime::at(1, 7, 28)).unwrap();
    let mut app = app_of(content, sim, TimeScale::X1);
    let content = app.world().resource::<Content>();
    let focus = crate::focus::FocusWish::at(Vec3::new(52.0, 1.6, 9.0), &content.layout);
    app.world_mut().resource_mut::<Clockwork>().focus = focus;
    for _ in 0..30 {
        app.update();
    }
    let full = app.world().resource::<CurrentScene>().0.counters.full;
    assert!(full > 0, "niemand in LOD 0");
    let seen = watch(app, SimTime::at(1, 7, 42));
    println!("{seen:?}");
    assert!(seen.left.len() >= 4);
    // Ein Schritt ist 0,03 m, ein Übergang von `glide` höchstens 0,7 m je Bild.
    assert!(seen.step < 0.7, "{}", seen.step);
}

/// Die Lage der Tram und ihre Fahrgäste hängen nur am Zustand: Nach Speichern und Laden mitten
/// im Betrieb zeigt das Bild dasselbe wie ohne.
#[test]
fn der_zustand_genuegt() {
    for start in [SimTime::at(1, 7, 29), SimTime::at(1, 16, 13)] {
        let mut app = app(start, TimeScale::X5);
        let mut with_car = 0;
        for _ in 0..24 {
            for _ in 0..25 {
                app.update();
            }
            let track = app.world().resource::<Track>().clone();
            let content = app.world().resource::<Content>();
            let t = scene_time(
                sim(&app).now(),
                app.world().resource::<Clockwork>().fraction(),
            );
            let rides = riders::rides(sim(&app), &content.layout, &track.0);
            let fresh = OnStreet::new(&track.0, &rides, t, WAITS);
            assert_eq!(fresh.car, street(&app).car);
            with_car += u32::from(fresh.car.is_some());
            let none = Leaving::default();
            let riders = riders::visuals(sim(&app), &content.layout, (&track.0, &rides, &none), t);
            for v in riders {
                let shown = people(&app).iter().find(|s| s.agent == v.agent);
                // Den Rest eines Übergangs kennt nur `glide`.
                assert!(at(shown.unwrap()).distance(at(&v)) < 6.75, "{}", v.label);
            }
        }
        assert!(with_car > 4);
    }
}

/// Bei 120× und „Max“ ist keine Tram zu sehen, und niemand wartet auf sie. Zurück bei 1× ist
/// alles da, was zum Zeitpunkt gehört.
#[test]
fn im_schnellen_zeitraffer_keine_tram() {
    let mut app = app(SimTime::at(1, 7, 30), TimeScale::X120);
    for _ in 0..60 {
        app.update();
        assert_eq!(street(&app), &OnStreet::default());
        assert!(people(&app).iter().all(|v| !v.label.contains("Tram")));
    }
    app.world_mut().resource_mut::<Clockwork>().request = Some(TimeScale::X1);
    while street(&app).car.is_none() {
        assert!(sim(&app).now() < SimTime::at(1, 9, 30));
        app.update();
    }
}

/// Wer auszieht, wartet mit dem Koffer und steigt in die nächste Tram.
#[test]
fn ausgezogene_steigen_ein() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let args = Args {
        scenario: Some(root.join("scenarios/vernachlaessigter_mangel.ron")),
        ..Args::default()
    };
    let (content, sim, _) = crate::load(&args, SimTime::at(18, 7, 59)).unwrap();
    let mut app = app_of(content, sim, TimeScale::X5);
    let stop = app.world().resource::<Track>().0.stop;
    let (mut waited, mut inside) = (BTreeSet::new(), 0);
    while self::sim(&app).now() < SimTime::at(18, 8, 40) {
        app.update();
        for v in people(&app).iter().filter(|v| v.luggage) {
            if self::sim(&app).departures().get(v.agent).is_none() {
                assert!(
                    v.place == stop && v.label.contains("zieht aus"),
                    "{}",
                    v.label
                );
                waited.insert(v.agent);
                inside += u32::from(at(v).z < 7.9);
            }
        }
    }
    assert!(!waited.is_empty() && inside > 0, "{waited:?}");
    assert!(people(&app).iter().all(|v| !v.luggage));
}

/// Bewohner von Hand: Jemand geht über die Straße, während die Tram an jeder Stelle ihrer Fahrt
/// sein kann, oder steht im Gleis. Sie berührt ihn nie, niemand springt, und danach ist er
/// wieder dort, wo die Simulation ihn hat.
#[test]
fn niemand_wird_ueberfahren() {
    let line = line::tests::mini_line();
    // Um 12:20 kommt eine, die nächste erst nach 40 Minuten.
    let (slot, pace) = (12 * 12 + 4, 1.0 / 16.0);
    assert!(line.scheduled(slot));
    let halt = halt_at(slot);
    let (mut delayed, mut aside_by) = (0, 0.0_f32);
    for scale in [0.5_f64, 2.5, 10.0] {
        for x in [11.0_f32, 33.0, 45.0, 55.0, 62.0] {
            for phase in (-330..330).step_by(6) {
                for walks in [true, false] {
                    let begin = halt + f64::from(phase);
                    let mut aside = Aside::default();
                    let mut last: Option<Vec3> = None;
                    let mut t = begin - 20.0;
                    let end = begin + 700.0;
                    while t < end {
                        let gone = ((t - begin).clamp(0.0, 130.0) * pace) as f32;
                        let z = if walks { 10.6 - gone } else { 6.9 };
                        let mut v = crate::agents::tests::visual(None, 0, 0.0);
                        v.position = city_core::Vec3::new(x, 0.0, z);
                        v.walked = walks.then_some(gone);
                        let street = OnStreet::new(&line, &[], t, 700.0);
                        let reach = |ahead| street.reach(&line, t, ahead);
                        let agents = &mut [v];
                        aside.apply(agents.iter_mut(), line.z, t, reach);
                        let shown = at(&agents[0]);
                        assert!(
                            !hit(&street, shown, 0.2),
                            "{scale}, x {x}, {phase}, {walks}: {shown} {:?}",
                            street.car
                        );
                        if let Some(last) = last {
                            // Gehen, aufholen und der Schritt zur Seite.
                            let most = scale as f32 * (2.5 * pace as f32 + 0.11) + 1e-3;
                            let way = last.distance(shown);
                            assert!(way <= most, "{scale}, x {x}, {phase}: {way} m");
                        }
                        delayed += u32::from(aside.lag(agents[0].agent) > 1.0);
                        aside_by = aside_by.max((shown.z - z).abs() * f32::from(!walks));
                        last = Some(shown);
                        t += scale;
                    }
                    let z = if walks { 10.6 - 130.0 / 16.0 } else { 6.9 };
                    assert!((last.unwrap().z - z).abs() < 1e-3, "{last:?} statt {z}");
                }
            }
        }
    }
    assert!(delayed > 1_000 && aside_by > 1.0, "{delayed}, {aside_by}");
}

/// Der Spieler an jeder Stelle der Fahrbahn, stehend und gegen die Tram rennend.
struct Ground {
    app: App,
    query: SystemState<MoveAndSlide<'static, 'static>>,
    shape: Collider,
    cfg: WalkConfig,
}

impl Ground {
    fn new() -> Self {
        let registry = registry();
        let (gb, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
        let mut app = physics_app();
        app.finish();
        app.cleanup();
        spawn_mini(&mut app, &gb, &furn);
        for _ in 0..5 {
            app.update();
        }
        let query = SystemState::new(app.world_mut());
        Self {
            app,
            query,
            shape: player_shape(),
            cfg: walk_config(crate::bridge::X1_TICKS),
        }
    }
}

/// Die Tram trifft den Spieler nirgends, und er steckt danach nicht fest: nicht zwischen ihr und
/// einem parkenden Auto, nicht vor dem Bug, nicht an den Straßenenden.
#[test]
fn der_spieler_kommt_immer_aus_dem_gleis() {
    let line = line::tests::mini_line();
    let mut ground = Ground::new();
    let dt = Duration::from_secs_f64(1.0 / 64.0);
    let halt = halt_at(12 * 12);
    let (mut tried, mut pushed) = (0, 0);
    for scale in [1_u32, 5, 20] {
        let ticks = f64::from(30 * scale);
        let step = if scale == 1 { 20 } else { 30 };
        for cell in 0..(640 / step) * 7 {
            let (i, j) = (cell / 7, cell % 7);
            let foot = Vec3::new(1.5 + (i * step) as f32 / 10.0, 0.0, 4.75 + 0.55 * j as f32);
            let mas = ground.query.get(ground.app.world()).unwrap();
            if foot.x > 64.5 || !fits(&mas, &ground.shape, foot, &ground.cfg) {
                continue;
            }
            tried += 1;
            // Erscheint sie ohne Vorlauf über ihm, ist er nach einem Schritt draußen.
            let mut street = OnStreet::new(&line, &[], halt + 60.0, 0.0);
            street.ahead = street.now();
            let (mut state, still) = (WalkState::at(foot), WalkInput::default());
            let (shape, cfg) = (&ground.shape, &ground.cfg);
            step_by_tram(&mas, shape, &mut state, still, dt, cfg, &street);
            assert!(!hit(&street, state.foot, 0.29), "{foot}: {}", state.foot);
            assert!(fits(&mas, shape, state.foot, cfg), "{foot}: {}", state.foot);
            // Stehen bleiben, oder mit gedrückter Taste auf das Gleis zu, oder ihr entgegen.
            for wish in [
                Vec3::ZERO,
                Vec3::Z * (line.z - foot.z).signum(),
                Vec3::NEG_X,
            ] {
                if scale > 1 && wish != Vec3::ZERO {
                    continue;
                }
                let mut state = WalkState::at(foot);
                let input = WalkInput { wish, run: true };
                let mut t = halt - line.arriving() - 1.5 * ticks;
                while t < halt + line.leaving() + ticks {
                    let mut street = OnStreet::new(&line, &[], t, WARNING * ticks);
                    street.ahead = street.reach(&line, t, WARNING * ticks);
                    step_by_tram(
                        &mas,
                        &ground.shape,
                        &mut state,
                        input,
                        dt,
                        &ground.cfg,
                        &street,
                    );
                    assert!(
                        !hit(&street, state.foot, 0.29),
                        "{scale}×, von {foot} mit {wish}: {} {:?}",
                        state.foot,
                        street.car
                    );
                    t += ticks / 64.0;
                    if !(3.5..9.5).contains(&state.foot.z) {
                        // Hinüber und weg, der Rest ist der Gehweg.
                        break;
                    }
                }
                pushed += u32::from((state.foot - foot).length() > 0.3);
                assert!(
                    fits(&mas, &ground.shape, state.foot, &ground.cfg),
                    "{}",
                    state.foot
                );
                assert!(state.foot.y.abs() < 0.03, "{}", state.foot);
                // Danach kann er weitergehen, in mindestens eine Richtung.
                let free = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
                    .iter()
                    .any(|&wish| {
                        let mut on = state;
                        for _ in 0..32 {
                            let input = WalkInput { wish, run: false };
                            walk_step(&mas, &ground.shape, &mut on, input, dt, &ground.cfg);
                        }
                        on.foot.distance(state.foot) > 0.4
                    });
                assert!(free, "{} steckt fest", state.foot);
            }
        }
    }
    println!("{tried} Plätze, {pushed} Mal geschoben");
    assert!(tried > 200 && pushed > 100);
    const { assert!(BESIDE_TRAM > 0.3) };
}

/// In der Mitte der Fahrbahn liegt kein Hindernis im Weg des Wagens.
#[test]
fn das_gleis_ist_frei() {
    let registry = registry();
    let (gb, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let line = line::tests::mini_line();
    for c in city_graybox::colliders(&gb, &furn) {
        let city_graybox::ColliderShape::Cuboid { min_mm, max_mm } = c.shape else {
            continue;
        };
        let guard = c.kind == city_graybox::ColliderKind::Decor && max_mm[1] == 2_200;
        let [low, high] = [min_mm[2], max_mm[2]].map(|mm| mm as f32 / 1_000.0);
        let beside = high < line.z - HALF_WIDTH || low > line.z + HALF_WIDTH;
        let on_street = max_mm[0] > 0 && min_mm[0] < 66_000;
        assert!(guard || beside || !on_street || max_mm[1] <= 0, "{c:?}");
    }
}
