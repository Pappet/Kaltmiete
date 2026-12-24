//! Ruhende in LOD 2 am Slot: Die Szene zeigt sie dort, wo das Aufstufen sie
//! hinstellt, mit demselben Blick und derselben Haltung. Ohne Navigation bleibt
//! es beim Standpunkt.

use city_content::Registry;
use city_core::geom::mm_to_world;
use city_core::{AgentId, Intent, SimTime, TimeScale, Vec3};
use city_graybox::nav_geometry;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_scene::{AgentVisual, Posture, Scene, SceneLayout, VisualState, scene, scene_time};
use city_sim::{Body, SimWorld};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";
/// Abstand an der Tick-Grenze in Ticks.
const EPS: f64 = 1e-3;

struct Mini {
    registry: Registry,
    geometry: NavGeometry,
    layout: SceneLayout,
}

impl Mini {
    fn load() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(dir).expect("Content");
        let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
        let geometry = nav_geometry(
            registry.district(DISTRICT).unwrap(),
            registry.district_layout(DISTRICT).unwrap(),
            &gb,
            &furn,
        );
        let layout = SceneLayout::from_registry(&registry, DISTRICT)
            .unwrap()
            .with_nav(&geometry, &furn);
        Self {
            registry,
            geometry,
            layout,
        }
    }

    fn sim(&self, nav: bool) -> SimWorld {
        let mut sim = SimWorld::new(1, &self.registry);
        sim.populate_district(&self.registry, DISTRICT).unwrap();
        if nav {
            sim.set_nav(Arc::new(GridBackend), self.geometry.clone())
                .unwrap();
        }
        sim
    }

    fn scene(&self, sim: &SimWorld, frac: f64) -> Scene {
        let t = scene_time(sim.now(), frac);
        scene(sim, &self.registry, DISTRICT, &self.layout, t)
    }
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2) + (b.z - a.z).powi(2)).sqrt()
}

/// Ein Tag in LOD 2. Alle 2 Minuten kommt jedes Haus und die Straße für einen
/// Tick in LOD 0: Wer dabei einen Körper bekommt und keinen Weg geht, stand in
/// der Szene davor genau dort, ebenso, wer am Slot losgeht.
#[test]
fn ruhende_stehen_wo_das_aufstufen_sie_hinstellt() {
    let mini = Mini::load();
    let mut sim = mini.sim(true);
    let layout = mini.registry.district_layout(DISTRICT).unwrap();
    let stops = [
        "a_stairs_0",
        "b_stairs_1",
        "c_stairs_0",
        "bakery_shop",
        "kiosk_shop",
        "community_hall",
        "main_street_west",
        "main_street_east",
    ]
    .map(|key| {
        let place = layout.place_id(key).unwrap_or_else(|| panic!("{key}"));
        let p = mini.geometry.place(place).unwrap();
        let [x0, z0, x1, z1] = p.rect_mm;
        mm_to_world([x0.midpoint(x1), p.floor_mm, z0.midpoint(z1)])
    });
    let mut at_slot: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut lying, mut sitting, mut idle) = (0, 0, 0);
    // Wer beim Aufstufen mehr als 0,5 m springt, am Standpunkt wie früher und am
    // Slot.
    let mut jumps = [0, 0];
    let day = SimTime::at(1, 0, 0);
    // Zu Beginn gilt 1×.
    let faster = Intent::SetTimeScale(TimeScale::X5);
    sim.push_intent(day, faster.clone()).unwrap();
    for sample in 0..720 {
        sim.run_until(day + sample * 2 * SimTime::TICKS_PER_MINUTE, true);
        for &position in &stops {
            // Der letzte Augenblick vor dem Tick, der aufstuft.
            let before = mini.scene(&sim, 1.0 - EPS);
            assert_eq!(before.counters.full, 0, "niemand hat einen Körper");
            let resting: BTreeMap<AgentId, Option<Body>> = (before.agents.iter())
                .map(|v| (v.agent, sim.resting_body(v.agent)))
                .collect();
            for intent in [
                Intent::SetFocus { position },
                Intent::SetTimeScale(TimeScale::X1),
            ] {
                sim.push_intent(sim.now(), intent).unwrap();
            }
            sim.step();
            for v in &before.agents {
                let Some(body) = sim.body(v.agent) else {
                    continue;
                };
                assert_eq!(sim.resting_body(v.agent), None, "hat einen Körper");
                let start = body.leg.as_ref().map_or(body.pos_mm, |l| l.points_mm[0]);
                let d = dist(v.position, mm_to_world(start));
                jumps[1] += u32::from(d > 0.5);
                if matches!(v.state, VisualState::Travelling { .. }) {
                    assert_eq!(resting[&v.agent], None);
                    jumps[0] += u32::from(d > 0.5);
                    continue;
                }
                let home = mini.layout.standpoint(v.agent, v.place).unwrap();
                jumps[0] += u32::from(dist(home, mm_to_world(start)) > 0.5);
                let what = format!("{} um {}: {d} m", v.label, before.clock);
                let Some(slot) = &resting[&v.agent] else {
                    // Der Standpunkt des Körpers liegt auf dem Netz.
                    assert_eq!(v.posture, Posture::Standing, "{what}");
                    idle += u32::from(v.state == VisualState::Idle);
                    continue;
                };
                assert_eq!(v.position, mm_to_world(start), "{what}");
                assert_eq!(slot.pos_mm, start, "{what}");
                if body.leg.is_none() {
                    assert_eq!(body, slot, "{what}");
                }
                *at_slot.entry(kind(v)).or_default() += 1;
                lying += u32::from(matches!(v.posture, Posture::Lying { .. }));
                sitting += u32::from(v.posture == Posture::Sitting);
            }
            sim.push_intent(sim.now(), faster.clone()).unwrap();
            sim.step();
        }
    }
    println!("am Slot {at_slot:?}, liegend {lying}, sitzend {sitting}, untätig {idle}");
    println!(
        "über 0,5 m beim Aufstufen: {} vom Standpunkt, {} jetzt",
        jumps[0], jumps[1]
    );
    let seen = |kind| at_slot.get(kind).copied().unwrap_or(0);
    assert!(seen("tut etwas") > 10_000 && seen("steht an") > 0);
    assert!(lying > 100 && sitting > 100 && idle > 100);
}

fn kind(v: &AgentVisual) -> &'static str {
    match v.state {
        VisualState::Interacting => "tut etwas",
        VisualState::Queued => "steht an",
        VisualState::Waiting => "wartet",
        VisualState::Idle | VisualState::Travelling { .. } => "anderes",
    }
}

/// Wechsel von 5× auf 1× und zurück am Herd: Lage, Blick und Haltung bleiben
/// gleich, in LOD 2 vor dem Wechsel, in LOD 0 und wieder in LOD 2. Am Herd
/// steht, wer am Dienstag ab 04:00 als Erster allein kocht; wer das ist,
/// entscheidet die Aktionswahl.
#[test]
fn am_herd_beim_wechsel() {
    let mini = Mini::load();
    let mut sim = mini.sim(true);
    let cooks = |scene: &Scene| -> Vec<AgentVisual> {
        let cooks = |v: &&AgentVisual| v.label.contains("Kochen");
        scene.agents.iter().filter(cooks).cloned().collect()
    };
    let at_stove = |scene: &Scene| {
        let found = cooks(scene);
        found.len() == 1 && found[0].state == VisualState::Interacting
    };
    sim.run_until(SimTime::at(1, 4, 0), true);
    while !at_stove(&mini.scene(&sim, 0.5)) {
        assert!(sim.now() < SimTime::at(1, 12, 0), "niemand kocht allein");
        sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
    }
    let speed = |sim: &mut SimWorld, scale| {
        sim.push_intent(sim.now(), Intent::SetTimeScale(scale))
            .unwrap();
    };
    speed(&mut sim, TimeScale::X5);
    let cook = |scene: &Scene| {
        let found = cooks(scene);
        assert_eq!(found.len(), 1);
        found[0].clone()
    };
    let first = cook(&mini.scene(&sim, 0.5));
    let place = mini.layout.standpoint(first.agent, first.place).unwrap();
    let away = dist(first.position, place);
    println!("Herd {away} m vom Standpunkt, Blick {}°", first.yaw);
    assert!(away > 1.0, "der Test unterscheidet Slot und Standpunkt");
    let position = first.position;
    sim.push_intent(sim.now(), Intent::SetFocus { position })
        .unwrap();
    for scale in [TimeScale::X5, TimeScale::X1, TimeScale::X5, TimeScale::X1] {
        speed(&mut sim, scale);
        for _ in 0..3 {
            sim.step();
            assert_eq!(sim.body(first.agent).is_some(), scale == TimeScale::X1);
            for frac in [0.0, 0.5] {
                assert_eq!(cook(&mini.scene(&sim, frac)), first);
            }
        }
    }
}

/// Ohne Navigation kennt die Simulation keinen Slot-Punkt: Alle stehen an ihrem
/// Standpunkt. Mit ihr stehen dort nur Untätige.
#[test]
fn ohne_navigation_am_standpunkt() {
    let mini = Mini::load();
    let (mut with, mut without) = (mini.sim(true), mini.sim(false));
    let mut moved = 0;
    for hour in 1..24 {
        for sim in [&mut with, &mut without] {
            sim.run_until(SimTime::at(1, hour, 0), true);
        }
        let [with, without] = [&with, &without].map(|sim| mini.scene(sim, 0.5));
        assert_eq!(with.counters, without.counters);
        for (v, w) in with.agents.iter().zip(&without.agents) {
            if !matches!(w.state, VisualState::Travelling { .. }) {
                let at = mini.layout.standpoint(w.agent, w.place).unwrap();
                assert_eq!((w.position, w.posture), (at, Posture::Standing));
            }
            if v.position == w.position {
                assert_eq!(v, w);
            } else {
                moved += 1;
                assert_eq!((v.state, &v.label), (w.state, &w.label));
                assert_eq!((v.floor, &v.building), (w.floor, &w.building));
            }
            if v.state == VisualState::Idle {
                assert_eq!(v, w);
            }
        }
    }
    println!("{moved} Kapseln am Slot statt am Standpunkt");
    assert!(moved > 200, "{moved}");
}

/// Zahl der Sprünge über 0,5 m an einer Tick-Grenze an einem Spieltag, nach dem,
/// was der Bewohner davor und danach tat. Dazu ihre Weiten und der größte Schritt
/// eines Gehenden je Tick.
#[derive(Default)]
struct Jumps {
    count: BTreeMap<String, u32>,
    ways: Vec<f32>,
    stride: f32,
}

impl Jumps {
    fn print(&mut self, what: &str) {
        self.ways.sort_by(f32::total_cmp);
        let n = self.ways.len();
        // Ohne Slots gibt es an manchem Tag gar keinen Sprung.
        let way = |i: usize| self.ways.get(i).copied().unwrap_or(0.0);
        println!(
            "{what}: {n} Sprünge, Median {:.2} m, größter {:.2} m, {:?}; Schritt {:.3} m",
            way(n / 2),
            way(n.saturating_sub(1)),
            self.count,
            self.stride
        );
    }

    fn add(&mut self, before: &Scene, after: &Scene) {
        let mut agents = before.agents.iter().peekable();
        for v in &after.agents {
            while agents.next_if(|b| b.agent < v.agent).is_some() {}
            let Some(b) = agents.next_if(|b| b.agent == v.agent) else {
                continue;
            };
            let d = dist(b.position, v.position);
            if d > 0.5 {
                let name = |s: &VisualState| match s {
                    VisualState::Idle => "ohne Task",
                    VisualState::Travelling { .. } => "Weg",
                    _ => "Slot",
                };
                let what = format!("{} → {}", name(&b.state), name(&v.state));
                *self.count.entry(what).or_default() += 1;
                self.ways.push(d);
            }
        }
    }
}

/// Misst, wie oft die Szene in LOD 2 springt, ohne Slots (die Regel von früher,
/// wie ohne Navigation) und mit. `city_view` glättet die Sprünge erst danach.
#[test]
fn spruenge_je_spieltag() {
    let mini = Mini::load();
    let mut counted = [true, false].map(|nav| {
        let mut sim = mini.sim(nav);
        sim.run_until(SimTime::at(1, 0, 0), true);
        let mut jumps = Jumps::default();
        let mut last: Option<Scene> = None;
        while sim.now() < SimTime::at(2, 0, 0) {
            let before = mini.scene(&sim, 1.0 - EPS);
            if let Some(start) = last.take() {
                // Innerhalb eines Ticks geht die Kapsel stetig.
                for (a, b) in start.agents.iter().zip(&before.agents) {
                    jumps.stride = jumps.stride.max(dist(a.position, b.position));
                }
            }
            sim.step();
            let after = mini.scene(&sim, EPS);
            jumps.add(&before, &after);
            last = Some(after);
        }
        (jumps, sim.state_hash())
    });
    for (what, (jumps, _)) in ["mit Slots", "ohne Slots"].iter().zip(&mut counted) {
        jumps.print(what);
        // Darauf verlässt sich `city_view`: Wer geht, kommt je Tick nicht weiter.
        assert!(jumps.stride < 0.125, "{}", jumps.stride);
    }
    assert_eq!(counted[0].1, counted[1].1, "gleicher Ablauf");
    let [with, without] = counted.each_ref().map(|(jumps, _)| jumps.ways.len());
    assert!(without < 10 && with > 100, "{without}, {with}");
}
