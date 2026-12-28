//! Ort und Pose des Spielers im Autopilot (Issue #167, Notiz 0058): Beim Einschalten
//! entsteht sein Körper dort, wo er steht, geht wie der eines Bewohners weiter, und beim
//! Ausschalten steht der Spieler am selben Punkt. Auf `mini` mit der Raster-Navigation
//! und den echten Wegkosten.
//!
//! Die Ansicht spielt hier der Test: Er sendet Pose und Fokus. Am Ablauf ändert der
//! Körper nichts. Jeder Lauf schreibt deshalb seine Eingaben mit, und derselbe Lauf ohne
//! Navigation muss den gleichen maskierten Hash haben.
//!
//! Der Lauf über zwei Tage ist mit `debug_assertions` ignoriert; CI führt ihn im Release
//! aus:
//!   cargo test --release -p city_headless --test autopilot_lod0 -- --nocapture

use city_content::{PlayerStartDef, Registry, ScenarioDef};
use city_core::geom::mm_to_world;
use city_core::{AgentId, Intent, PlaceId, SimTime};
use city_graybox::colliders::{ColliderKind, ColliderShape, colliders, stair_ramps};
use city_headless::{NavMode, RunConfig, build_world};
use city_nav::EdgeKind;
use city_nav::geometry::{NavGeometry, NavPlace};
use city_nav::motion::place_at;
use city_sim::player::{EYE_HEIGHT_MM, PlayerPhase};
use city_sim::scheduler::AgentIndex;
use city_sim::{ActiveInteraction, Body, CurrentTask, Location, Role, SimWorld, object_id};
use std::collections::BTreeSet;
use std::path::Path;

type Point = [i32; 3];

/// Größter Versatz zwischen dem Fuß des Spielers und seinem neuen Körper.
const MAX_OFFSET_MM: f64 = 500.0;
/// Dasselbe, wenn der Spieler nach dem Schlafen noch im Bett steckt: bis zu dessen Rand.
const MAX_OFFSET_IN_BED_MM: f64 = 1_000.0;
/// Größter Schritt eines Körpers je Tick (3,75 m/s bei 1×).
const MAX_STEP_MM: f64 = 125.0;
/// Halbmesser der Kapsel, mit der der Spieler geht, abgerundet.
const PLAYER_RADIUS_MM: i32 = 280;
/// So hoch ist er, und so niedrige Kanten überschreitet er.
const PLAYER_HEIGHT_MM: i32 = 1_800;
const STEP_MM: i32 = 50;

fn registry() -> Registry {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load_dir(content).unwrap()
}

fn geometry(registry: &Registry) -> NavGeometry {
    city_graybox::registry_nav_geometry(registry, "mini").unwrap()
}

fn dist(a: Point, b: Point) -> f64 {
    let squares = (0..3).map(|k| f64::from(a[k] - b[k]).powi(2));
    squares.sum::<f64>().sqrt()
}

/// Fußpunkt in der Mitte eines Orts.
fn middle(geo: &NavGeometry, place: PlaceId) -> Point {
    let place = geo.place(place).unwrap();
    let [x0, z0, x1, z1] = place.rect_mm;
    [x0.midpoint(x1), place.floor_mm, z0.midpoint(z1)]
}

fn eye([x, y, z]: Point) -> Point {
    [x, y + EYE_HEIGHT_MM, z]
}

/// Das Mini-Viertel mit Spieler und allen Eingaben, die er bekam.
struct Run {
    sim: SimWorld,
    id: AgentId,
    log: Vec<(SimTime, Intent)>,
}

impl Run {
    fn new(registry: &Registry, nav: NavMode) -> Self {
        let scenario = ScenarioDef {
            player: Some(PlayerStartDef::default()),
            ..ScenarioDef::ad_hoc("mini", 1, 3)
        };
        let config = RunConfig {
            nav,
            ..RunConfig::from_scenario(&scenario)
        };
        let sim = build_world(&config, registry).unwrap().0;
        let id = sim.player().unwrap();
        let log = Vec::new();
        Self { sim, id, log }
    }

    fn send(&mut self, intent: Intent) {
        let now = self.sim.now();
        self.sim.push_intent(now, intent.clone()).unwrap();
        self.log.push((now, intent));
    }

    /// Was die Ansicht in jedem Bild sendet: Pose und Fokus am Auge.
    fn stand(&mut self, foot: Point) {
        let position = mm_to_world(eye(foot));
        let (yaw, pitch) = (0.0, 0.0);
        self.send(Intent::PlayerPose {
            position,
            yaw,
            pitch,
        });
        self.send(Intent::SetFocus { position });
    }

    fn choose(&mut self, object: &str, interaction: &str) {
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", object),
            interaction: interaction.into(),
        });
    }

    fn body(&self) -> Option<&Body> {
        self.sim.body(self.id)
    }

    fn foot(&self) -> Point {
        self.body().expect("Körper des Spielers").pos_mm
    }

    fn place(&self) -> PlaceId {
        let world = self.sim.world();
        let entity = world.resource::<AgentIndex>().0[&self.id];
        world.get::<Location>(entity).unwrap().place
    }

    fn travels(&self) -> bool {
        let world = self.sim.world();
        let entity = world.resource::<AgentIndex>().0[&self.id];
        let task = world.get::<CurrentTask>(entity);
        task.is_some_and(CurrentTask::is_travelling)
    }

    /// Beginn der laufenden Interaktion.
    fn busy_since(&self) -> Option<SimTime> {
        let world = self.sim.world();
        let entity = world.resource::<AgentIndex>().0[&self.id];
        let active = world.get::<ActiveInteraction>(entity);
        active.map(|a| a.started_at)
    }

    /// Schaltet am Fuß `foot` ein und nennt den Punkt, an dem der Körper entsteht.
    fn engage_at(&mut self, foot: Point) -> Point {
        assert!(self.body().is_none());
        self.stand(foot);
        self.send(Intent::SetAutopilot(true));
        self.sim.step();
        assert!(self.sim.autopilot_since().is_some());
        // Der erste Tick rechnet einen Weg nur bis zu seinem Anfang.
        self.foot()
    }

    /// Schaltet aus und steht danach am Fuß `foot`.
    fn release_at(&mut self, foot: Point) {
        self.stand(foot);
        self.send(Intent::SetAutopilot(false));
        self.sim.step();
        assert_eq!(self.sim.autopilot_since(), None);
        assert!(self.body().is_none());
    }

    /// Rechnet Tick für Tick, bis `done`, und lässt den Körper dabei nicht springen.
    fn step_until(&mut self, what: &str, ticks: u64, done: impl Fn(&Self) -> bool) {
        let end = self.sim.now() + ticks;
        while !done(self) {
            assert!(self.sim.now() < end, "nie: {what}");
            self.step_smoothly();
        }
    }

    fn step_smoothly(&mut self) {
        let before = self.foot();
        self.sim.step();
        let step = dist(before, self.foot());
        assert!(step <= MAX_STEP_MM, "{step:.0} mm bei {}", self.sim.now());
    }

    /// Dieselben Eingaben ohne Navigation ergeben bis auf die Körper denselben Stand.
    /// `plain` ist der Lauf dafür, bis zur ersten Eingabe.
    fn assert_same_without_bodies(mut self, mut plain: Self) {
        for (tick, intent) in &self.log {
            plain.sim.push_intent(*tick, intent.clone()).unwrap();
        }
        // Danach noch zwei Stunden, damit ein Unterschied Zeit hat zu wirken.
        for hours in 0..=2 {
            let at = self.sim.now().max(plain.sim.now()) + hours * SimTime::TICKS_PER_HOUR;
            self.sim.run_until(at, true);
            plain.sim.run_until(at, true);
            assert_eq!(self.sim.state_hash_masked(), plain.sim.state_hash(), "{at}");
        }
    }
}

/// Punkte, an denen der Spieler stehen kann: jeder Ort im Raster, wo seine Kapsel Platz
/// hat, und beide Läufe jeder Treppe mit dem Podest dazwischen.
fn standable(registry: &Registry, geo: &NavGeometry) -> Vec<Point> {
    const RASTER_MM: usize = 400;
    let (gb, furn) = city_graybox::furnish_registry(registry, "mini").unwrap();
    let solid: Vec<_> = (colliders(&gb, &furn).into_iter())
        .filter(|c| c.kind != ColliderKind::Cover)
        .filter_map(|c| match c.shape {
            ColliderShape::Cuboid { min_mm, max_mm } => Some((min_mm, max_mm)),
            ColliderShape::Ramp { .. } => None,
        })
        .collect();
    let has_room = |[x, y, z]: Point| {
        let outside = |lo: i32, hi: i32, v: i32| i64::from((lo - v).max(v - hi).max(0));
        let radius = i64::from(PLAYER_RADIUS_MM);
        solid.iter().all(|(lo, hi)| {
            let [dx, dz] = [outside(lo[0], hi[0], x), outside(lo[2], hi[2], z)];
            hi[1] <= y + STEP_MM
                || lo[1] >= y + PLAYER_HEIGHT_MM
                || dx * dx + dz * dz >= radius * radius
        })
    };
    // Dort ist ein Loch im Boden oder ein Lauf darüber.
    let in_stairwell = |[x, _, z]: Point| {
        let mut stairs = gb.stairs.iter().map(|st| st.footprint);
        stairs.any(|f| (f.x0..f.x1).contains(&x) && (f.y0..f.y1).contains(&z))
    };
    let mut points = Vec::new();
    for p in &geo.places {
        let [x0, z0, x1, z1] = p.rect_mm;
        for x in (x0..x1).step_by(RASTER_MM) {
            for z in (z0..z1).step_by(RASTER_MM) {
                points.push([x, p.floor_mm, z]);
            }
        }
        points.push(middle(geo, p.place));
    }
    points.retain(|&p| has_room(p) && !in_stairwell(p));
    for stair in &gb.stairs {
        let [first, second] = stair_ramps(stair);
        for (from, to) in [first, (first.1, second.0), second] {
            let at = |i: i32| std::array::from_fn(|k| from[k] + (to[k] - from[k]) * i / 20);
            points.extend((0..=20).map(at));
        }
    }
    points
}

/// Überall, wo der Spieler stehen kann, auch auf jeder Treppe und an jeder Wand,
/// entsteht der Körper höchstens einen halben Meter neben ihm. Der Zähler der
/// Simulation misst dasselbe.
#[test]
fn einschalten_an_jedem_ort() {
    let registry = registry();
    let geo = geometry(&registry);
    let mut run = Run::new(&registry, NavMode::Grid);
    run.sim.run_until(SimTime::at(0, 12, 0), true);
    let points = standable(&registry, &geo);
    let mut offsets = Vec::new();
    for &foot in &points {
        let place = place_at(eye(foot), geo.places.iter().map(NavPlace::place_box));
        let at = run.engage_at(foot);
        offsets.push((dist(at, foot), foot, place));
        run.release_at(foot);
        assert_eq!(Some(run.place()), place, "{foot:?}");
    }
    offsets.sort_by(|a, b| b.0.total_cmp(&a.0));
    let layout = registry.district_layout("mini").unwrap();
    let key = |place: Option<PlaceId>| place.and_then(|p| layout.place_key(p)).unwrap();
    let over = offsets.iter().filter(|o| o.0 > 100.0).count();
    println!("{} Punkte, {over} über 100 mm, größte:", points.len());
    for (offset, foot, place) in offsets.iter().take(5) {
        println!("{offset:.0} mm bei {foot:?} in {}", key(*place));
    }
    // Der Gang kommt durch jeden Ort.
    for p in &geo.places {
        let seen = offsets.iter().any(|o| o.2 == Some(p.place));
        assert!(seen, "nie in {}", key(Some(p.place)));
    }
    let worst = offsets[0].0;
    assert!(worst <= MAX_OFFSET_MM, "{worst:.0} mm");
    let (lod, nav) = (run.sim.lod_stats(), run.sim.nav_stats());
    assert_eq!(lod.max_engage_offset_mm, worst as u64);
    assert_eq!((nav.stuck(), nav.displaced), (0, 0), "{nav:?}");
}

/// Übernimmt der Spieler am Fuß des Körpers und gibt gleich wieder ab, steht er in dem
/// Ort, in dem er zu sehen ist, und der Körper entsteht wieder dort.
fn hand_over(run: &mut Run, geo: &NavGeometry) {
    let foot = run.foot();
    run.release_at(foot);
    let seen = place_at(eye(foot), geo.places.iter().map(NavPlace::place_box));
    assert_eq!(Some(run.place()), seen);
    let offset = dist(run.engage_at(foot), foot);
    assert!(offset <= MAX_OFFSET_MM, "{offset:.0} mm bei {foot:?}");
}

/// Umschalten mitten auf der Treppe und auf der Türschwelle: Die Reise bricht ab, er
/// bleibt stehen, wo er ist, und geht danach weiter.
#[test]
fn umschalten_unterwegs() {
    let registry = registry();
    let geo = geometry(&registry);
    let doors: Vec<Point> = (geo.portals.iter())
        .filter(|p| p.kind == EdgeKind::Door && p.points.len() >= 2)
        .map(|p| p.points[0].point_mm)
        .collect();
    let on_threshold = |run: &Run| doors.iter().any(|&door| dist(door, run.foot()) < 250.0);

    let mut run = Run::new(&registry, NavMode::Grid);
    run.sim.run_until(SimTime::at(0, 12, 0), true);
    // Er wohnt im Erdgeschoss und geht von oben heim.
    let layout = registry.district_layout("mini").unwrap();
    let mut foot = middle(&geo, layout.place_id("a_flat_5_living").unwrap());
    for height in [2_300, 1_500, 800] {
        run.engage_at(foot);
        run.step_until("Treppe", SimTime::TICKS_PER_HOUR, |r| {
            r.travels() && (300..=height).contains(&r.foot()[1].rem_euclid(3_000))
        });
        hand_over(&mut run, &geo);
        run.step_until("Schwelle", SimTime::TICKS_PER_DAY, |r| {
            r.travels() && on_threshold(r)
        });
        hand_over(&mut run, &geo);
        run.step_until("Reise", SimTime::TICKS_PER_DAY, Run::travels);
        run.release_at(run.foot());
        foot = middle(&geo, layout.place_id("a_flat_5_living").unwrap());
    }
    let nav = run.sim.nav_stats();
    assert_eq!(nav.stuck(), 0, "{nav:?}");
    assert!(run.sim.lod_stats().max_engage_offset_mm <= MAX_OFFSET_MM as u64);
    run.assert_same_without_bodies(Run::new(&registry, NavMode::Off));
}

/// Umschalten am Bett: Der Schlaf läuft weiter. Der Körper geht hin, der Spieler
/// übernimmt am Slot, und beim nächsten Einschalten liegt der Körper sofort dort.
#[test]
fn umschalten_am_slot() {
    let registry = registry();
    let geo = geometry(&registry);
    let bed = (geo.slots.iter().zip(0..))
        .find(|(s, _)| s.object_key == "a_flat_2_bed")
        .unwrap();
    let (slot, index) = (bed.0.point_mm, bed.1);
    let [x, z] = bed.0.access_mm[0];
    let beside = [x, geo.place(bed.0.place).unwrap().floor_mm, z];

    let mut run = Run::new(&registry, NavMode::Grid);
    run.stand(beside);
    run.choose("a_flat_2_bed", "bed.sleep");
    run.sim.run_until(SimTime::at(0, 0, 5), true);
    let sleep = run.busy_since();
    assert!(sleep.is_some());
    assert!(dist(run.engage_at(beside), beside) <= MAX_OFFSET_MM);
    run.step_until("Bett", 400, |r| r.body().unwrap().at_slot == Some(index));
    assert_eq!(run.foot(), slot);
    run.release_at(slot);
    assert_eq!(run.place(), bed.0.place);
    assert_eq!(run.engage_at(slot), slot);
    assert_eq!(run.body().unwrap().at_slot, Some(index));
    assert_eq!(run.busy_since(), sleep, "derselbe Schlaf");
    assert_eq!(run.sim.nav_stats().stuck(), 0);
    run.assert_same_without_bodies(Run::new(&registry, NavMode::Off));
}

/// Im Bett ausgeschaltet, mit `F` aufgestanden und gleich wieder eingeschaltet: Dort kann
/// niemand stehen, der Körper entsteht neben dem Bett und geht von da weiter.
#[test]
fn einschalten_im_bett_nach_dem_abbruch() {
    let registry = registry();
    let geo = geometry(&registry);
    let bed = geo.slots.iter().find(|s| s.object_key == "a_flat_2_bed");
    let bed = bed.unwrap();
    let mut run = Run::new(&registry, NavMode::Grid);
    run.stand(bed.point_mm);
    run.choose("a_flat_2_bed", "bed.sleep");
    run.sim.run_until(SimTime::at(0, 0, 5), true);
    assert_eq!(run.engage_at(bed.point_mm), bed.point_mm);
    run.stand(bed.point_mm);
    run.send(Intent::AbortInteraction);
    run.sim.step();
    assert!(run.busy_since().is_none());
    let offset = dist(run.engage_at(bed.point_mm), bed.point_mm);
    println!("{offset:.0} mm");
    let range = MAX_OFFSET_MM..=MAX_OFFSET_IN_BED_MM;
    assert!(range.contains(&offset), "{offset:.0} mm");
    assert_eq!(run.place(), bed.place);
    run.step_until("beschäftigt", SimTime::TICKS_PER_HOUR, |r| {
        r.busy_since().is_some()
    });
    assert_eq!(run.sim.nav_stats().stuck(), 0);
    run.assert_same_without_bodies(Run::new(&registry, NavMode::Off));
}

/// Umschalten in der Schlange an der Kasse: Der Platz bleibt, der Körper geht zum
/// Warteplatz, und der Spieler übernimmt dort.
#[test]
fn umschalten_in_der_schlange() {
    let registry = registry();
    let geo = geometry(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let shop = layout.place_id("kiosk_shop").unwrap();
    let middle = middle(&geo, shop);
    let queued = |run: &Run| {
        let task = run.sim.player_task();
        task.is_some_and(|t| matches!(t.phase, PlayerPhase::Queued { .. }))
    };

    // Ohne Personal, sonst käme er sofort dran.
    let without_staff = |nav| {
        let mut run = Run::new(&registry, nav);
        run.sim.run_until(SimTime::at(0, 12, 0), true);
        let world = run.sim.world();
        let agents = world.resource::<AgentIndex>().0.iter();
        let works_here = |entity| world.get::<Role>(entity).and_then(|r| r.workplace);
        let staff: Vec<AgentId> = agents
            .filter(|&(_, &entity)| works_here(entity) == Some(shop))
            .map(|(&id, _)| id)
            .collect();
        assert!(!staff.is_empty());
        for id in staff {
            let home = layout.place_id("a_flat_1_living").unwrap();
            assert!(run.sim.park_agent_for_test(id, home, SimTime::at(0, 13, 0)));
        }
        run
    };

    let mut run = without_staff(NavMode::Grid);
    run.stand(middle);
    run.choose("kiosk_display_2", "goods.take_groceries");
    run.sim.run_until(SimTime::at(0, 12, 2), true);
    run.choose("kiosk_counter_1", "checkout.pay");
    while !queued(&run) {
        run.sim.step();
        assert!(run.sim.now() < SimTime::at(0, 12, 3), "nie in der Schlange");
    }
    let offset = dist(run.engage_at(middle), middle);
    assert!(offset <= MAX_OFFSET_MM && queued(&run), "{offset:.0} mm");
    let waits = |r: &Run| {
        let slot = r.body().unwrap().at_slot;
        slot.is_some_and(|i| geo.slots[i as usize].object_key.contains("queue"))
    };
    run.step_until("Warteplatz", 600, waits);
    assert!(queued(&run));
    let place = run.foot();
    run.release_at(place);
    assert!(queued(&run), "Platz verloren");
    assert_eq!(run.engage_at(place), place);
    assert!(queued(&run), "Platz verloren");
    assert_eq!(run.sim.nav_stats().stuck(), 0);
    run.assert_same_without_bodies(without_staff(NavMode::Off));
}

/// Zwei Tage im Autopilot, die Kamera immer am Körper: Er hat in jedem Tick einen,
/// springt nie und hängt nicht fest, und am Ablauf ändert er nichts.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn zwei_tage_ohne_festhaenger() {
    let registry = registry();
    let mut run = Run::new(&registry, NavMode::Grid);
    let mut plain = Run::new(&registry, NavMode::Off);
    let home = run.place();
    let geo = geometry(&registry);
    run.engage_at(middle(&geo, home));
    let mut places = BTreeSet::new();
    let mut sent = 0;
    while run.sim.now() < SimTime::at(2, 0, 0) {
        if run.sim.now().is_aligned(30) {
            let position = mm_to_world(eye(run.foot()));
            run.send(Intent::SetFocus { position });
        }
        run.step_smoothly();
        places.insert(run.place());
        if run.sim.now().is_aligned(SimTime::TICKS_PER_HOUR) {
            for (tick, intent) in &run.log[sent..] {
                plain.sim.push_intent(*tick, intent.clone()).unwrap();
            }
            sent = run.log.len();
            let now = run.sim.now();
            plain.sim.run_until(now, true);
            assert_eq!(run.sim.state_hash_masked(), plain.sim.state_hash(), "{now}");
        }
    }
    let (nav, lod) = (run.sim.nav_stats(), run.sim.lod_stats());
    println!("{} Orte\n{nav:?}\n{lod:?}", places.len());
    assert!(places.len() > 5, "kaum unterwegs");
    assert_eq!(nav.stuck(), 0, "{nav:?}");
}
