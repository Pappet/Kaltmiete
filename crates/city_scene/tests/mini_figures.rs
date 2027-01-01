//! Was die Szene am Mini-Viertel für animierte Figuren sagt (Issue #210):
//! Zuordnung der Figuren, Tätigkeit mit Zeiten und gegangene Strecke.

use city_content::{Gender, Registry};
use city_core::{AgentId, SimTime, Vec3};
use city_graybox::nav_geometry;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_scene::{
    AgentVisual, Scene, SceneLayout, SlotStep, VisualState, figure, scene, scene_time,
};
use city_sim::scheduler::AgentIndex;
use city_sim::{ActiveInteraction, Identity, SimWorld};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";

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

    fn sim(&self) -> SimWorld {
        let mut sim = SimWorld::new(1, &self.registry);
        sim.populate_district(&self.registry, DISTRICT).unwrap();
        sim
    }

    fn scene(&self, sim: &SimWorld, frac: f64) -> Scene {
        let t = scene_time(sim.now(), frac);
        scene(sim, &self.registry, DISTRICT, &self.layout, t)
    }
}

fn agents(sim: &SimWorld) -> Vec<AgentId> {
    let index = sim.world().resource::<AgentIndex>();
    index.0.keys().copied().collect()
}

fn active(sim: &SimWorld, id: AgentId) -> Option<&ActiveInteraction> {
    let world = sim.world();
    world.get(world.resource::<AgentIndex>().0[&id])
}

/// Name und Figur aller Bewohner.
fn figures(sim: &SimWorld) -> BTreeMap<AgentId, (String, &'static str)> {
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    let of = |(&id, &entity)| {
        let identity = world.get::<Identity>(entity).unwrap();
        (id, (identity.full_name(), figure(id, identity.gender)))
    };
    index.iter().map(of).collect()
}

/// Ändert sich diese Tabelle, sehen Bewohner plötzlich anders aus.
const FIGURES: [(&str, &str); 30] = [
    ("Markus Petrović", "man_farmer"),
    ("Marco Petrović", "man_casual_2"),
    ("Peter Petrović", "man_suit"),
    ("Jasmin Zimmermann", "woman_punk"),
    ("Karin Şahin", "woman_punk"),
    ("Jasmin Şahin", "woman_worker"),
    ("Magdalena Krüger", "woman_suit"),
    ("Sandra Krüger", "woman_worker"),
    ("Frank Krüger", "man_casual_2"),
    ("Amira Ferrari", "woman_punk"),
    ("Mustafa Ferrari", "man_casual_2"),
    ("Ingrid Müller", "woman_worker"),
    ("Jan Müller", "man_worker"),
    ("Emre Jovanović", "man_casual_2"),
    ("Helga Jovanović", "woman_punk"),
    ("Monika Becker", "woman_worker"),
    ("Tobias Becker", "man_casual_2"),
    ("Jürgen Becker", "man_casual"),
    ("Sofia Richter", "woman_suit"),
    ("Ayşe Richter", "woman_casual"),
    ("Günter Klein", "man_suit"),
    ("Mustafa Klein", "man_worker"),
    ("Petra Schwarz", "woman_casual"),
    ("Florian Schwarz", "man_suit"),
    ("Peter Schwarz", "man_casual"),
    ("Elif Schwarz", "woman_punk"),
    ("Anna Schulz", "woman_punk"),
    ("Irina Schulz", "woman_casual"),
    ("Piotr Schulz", "man_punk"),
    ("Sebastian Braun", "man_suit"),
];

#[test]
fn every_resident_keeps_its_figure() {
    let mini = Mini::load();
    let mut sim = mini.sim();
    let start = figures(&sim);
    let table: Vec<_> = (start.values()).map(|(n, f)| (n.as_str(), *f)).collect();
    assert_eq!(table, FIGURES, "{table:#?}");

    // Die Szene nennt dasselbe Geschlecht wie die Simulation.
    sim.run_until(SimTime::at(1, 2, 0), true);
    let night = mini.scene(&sim, 0.0).agents;
    assert!(night.len() >= 20, "nur {} Sichtbare", night.len());
    for v in &night {
        assert_eq!(figure(v.agent, v.gender.unwrap()), start[&v.agent].1);
    }

    let (loaded, _) = SimWorld::restore(sim.snapshot(), &mini.registry, None).unwrap();
    assert_eq!(figures(&loaded), start, "nach dem Laden");

    let gone = agents(&sim)[3];
    assert!(sim.despawn_agent(gone));
    let mut rest = start;
    rest.remove(&gone);
    assert_eq!(figures(&sim), rest, "nach einem Wegzug");
}

/// Figuren gibt es für beide Geschlechter nur aus der eigenen Liste.
#[test]
fn figures_match_the_gender() {
    for id in (0..500).map(AgentId) {
        assert!(figure(id, Gender::Male).starts_with("man_"));
        assert!(figure(id, Gender::Female).starts_with("woman_"));
    }
}

/// Was in einem Tag zu sehen war.
#[derive(Default, Debug)]
struct Seen {
    /// Tag, Objekttyp und Slot.
    actions: BTreeSet<(String, Option<String>, String)>,
    /// Bilder, in denen jemand geht, während die Interaktion schon läuft.
    arriving: u32,
    /// Davon auf dem letzten Stück zum Slot.
    late: u32,
    walking: u32,
    walked_on_stairs: u32,
    /// Wer gerade am Slot ankommt: dessen Punkt, der Tag und seine Entfernung davon.
    coming: BTreeMap<AgentId, (Vec3, String, f32)>,
    /// Wer dort danach etwas tut, und wer durch einen Abbruch nicht.
    came: [u32; 2],
    leaving: u32,
}

impl Seen {
    /// Prüft die Szene gegen den Zustand der Simulation.
    fn check(&mut self, registry: &Registry, sim: &SimWorld, scene: &Scene, t: f64) {
        for v in &scene.agents {
            let what = format!("{} um {}", v.label, scene.clock);
            let travelling = matches!(v.state, VisualState::Travelling { .. });
            self.walking += u32::from(v.walked.is_some());
            self.follow_step(v, &what);
            let active = active(sim, v.agent);
            if let (Some(a), Some(SlotStep::Arriving { tag, .. })) = (active, &v.slot_step) {
                let actors = &registry.interactions[a.interaction_id.as_str()].actors;
                let mut actors = actors.iter().filter(|r| r.slots().any(|s| s == a.slot));
                assert_eq!(*tag, actors.next().unwrap().animation, "{what}");
                self.late += 1;
            }
            let Some(action) = &v.action else {
                self.arriving += u32::from(active.is_some());
                assert!(active.is_none() || v.walked.is_some(), "{what}");
                continue;
            };
            assert!(!travelling && v.walked.is_none(), "{what} geht");
            let active = active.unwrap();
            assert_eq!(
                (&action.slot, action.started_at, action.ends_at),
                (&active.slot, active.started_at, active.ends_at),
                "{what}"
            );
            let (from, to) = (action.started_at.ticks(), action.ends_at.ticks());
            assert!(from as f64 <= t && t < to as f64, "{what}: {from} {t} {to}");
            // Der Papierkorb hat keinen Slot, sonst hat genau ein Gegenstand kein Möbel.
            let slotless = action
                .object_type
                .as_deref()
                .is_none_or(|o| o == "street_trash_can");
            assert_eq!(slotless, action.slot.is_empty(), "{action:?}");
            self.actions.insert((
                action.tag.clone(),
                action.object_type.clone(),
                action.slot.clone(),
            ));
        }
    }

    /// Wer am Slot ankommt, geht geradewegs hin und tut dort, was angekündigt war.
    fn follow_step(&mut self, v: &AgentVisual, what: &str) {
        let flat = |a: Vec3, b: Vec3| (b.x - a.x).hypot(b.z - a.z);
        let came = self.coming.remove(&v.agent);
        match &v.slot_step {
            Some(SlotStep::Arriving { slot, tag }) => {
                assert!(v.walked.is_some(), "{what}");
                let left = flat(v.position, *slot);
                if let Some((old, _, before)) = &came
                    && old == slot
                {
                    assert!(left <= *before, "{what}: {before} m, dann {left} m");
                }
                self.coming.insert(v.agent, (*slot, tag.clone(), left));
            }
            Some(SlotStep::Leaving) => {
                assert!(v.walked.is_some() && v.action.is_none(), "{what}");
                self.leaving += 1;
            }
            None => {
                if let Some((slot, tag, _)) = came {
                    let there = v.action.as_ref().is_some_and(|a| a.tag == tag);
                    assert!(!there || v.position == slot, "{what}");
                    self.came[usize::from(!there)] += 1;
                }
            }
        }
    }

    /// Zwei Bilder desselben Ticks: prüft das erste und den Weg dazwischen.
    fn compare(&mut self, mini: &Mini, sim: &SimWorld, max_step: f32) {
        let [a, b] = [0.25, 0.75].map(|frac| mini.scene(sim, frac));
        self.check(&mini.registry, sim, &a, scene_time(sim.now(), 0.25));
        for (v, w) in a.agents.iter().zip(&b.agents) {
            self.walked_on_stairs += u32::from(follows(v, w, &a.clock, max_step));
        }
    }

    fn saw(&self, tag: &str, object: Option<&str>, slot: &str) -> bool {
        let key = (tag.to_owned(), object.map(str::to_owned), slot.to_owned());
        self.actions.contains(&key)
    }
}

/// Ein Tag in LOD 2: Tag, Objekt, Slot und Zeiten sind die der Simulation, an der
/// Theke hat jede Seite ihren Tag, und unterwegs tut niemand etwas.
#[test]
fn actions_follow_the_simulation() {
    let mini = Mini::load();
    let mut sim = mini.sim();
    sim.set_nav(Arc::new(GridBackend), mini.geometry.clone())
        .unwrap();
    sim.run_until(SimTime::at(1, 0, 0), true);
    let mut seen = Seen::default();
    while sim.now() < SimTime::at(2, 0, 0) {
        // Die Linie in LOD 2 kennt kein Höchsttempo.
        seen.compare(&mini, &sim, f32::INFINITY);
        sim.run_until(sim.now() + 7, true);
    }
    for (tag, object, slot) in [
        ("sleep_lie", Some("bed"), "sleep"),
        ("sit_relax", Some("sofa"), "sit"),
        ("counter_buy", Some("bakery_counter"), "customer"),
        ("counter_serve", Some("bakery_counter"), "staff"),
        // Gegenstand in der Hand, ohne Objekt und Slot.
        ("drink", None, ""),
    ] {
        assert!(seen.saw(tag, object, slot), "{tag}: {seen:#?}");
    }
    // Beim gemeinsamen Verkauf steht der Käufer zuerst im Content.
    for counter in ["bakery_counter", "kiosk_counter"] {
        assert!(
            !seen.saw("counter_buy", Some(counter), "staff"),
            "{seen:#?}"
        );
    }
    assert!(seen.walking > 1_000, "{}", seen.walking);
    assert!(seen.walked_on_stairs > 100, "{}", seen.walked_on_stairs);
    assert_eq!(seen.arriving, 0, "in LOD 2 beginnt sie am Slot");
    assert_eq!((seen.came, seen.leaving), ([0; 2], 0));
}

/// Dienstagmorgen in LOD 0: Solange der Körper noch zum Slot geht, gibt es keine
/// Tätigkeit. Die Strecke wächst um genau das, was man ihn gehen sieht; auch
/// auf der Treppe zählt der Grundriss.
#[test]
fn walked_distance_matches_the_visible_way() {
    let mini = Mini::load();
    let mut sim = mini.sim();
    sim.run_until(SimTime::at(1, 3, 30), true);
    sim.set_nav(Arc::new(GridBackend), mini.geometry.clone())
        .unwrap();
    for id in agents(&sim) {
        sim.set_full_for_test(id).unwrap();
    }
    let mut seen = Seen::default();
    while sim.now() < SimTime::at(1, 8, 0) {
        // Höchsttempo 120 mm je Tick, hier ein halber.
        seen.compare(&mini, &sim, 0.061);
        sim.step();
    }
    assert!(seen.arriving > 1_000, "{}", seen.arriving);
    println!(
        "{} Bilder mit laufender Tätigkeit am Slot angekommen",
        seen.late
    );
    assert!(seen.late > 50, "{}", seen.late);
    assert!(seen.walking > 10_000, "{}", seen.walking);
    assert!(seen.walked_on_stairs > 1_000, "{}", seen.walked_on_stairs);
    assert!(seen.saw("shower_stand", Some("shower"), "use"));
    println!(
        "{:?} angekommen, {} Bilder beim Weggehen",
        seen.came, seen.leaving
    );
    assert!(seen.came[0] > 30 && seen.came[1] < seen.came[0] / 4 && seen.leaving > 300);
}

/// Vergleicht zwei Bilder desselben Ticks. `true`, wenn er dabei auf einer
/// Treppe ging.
fn follows(v: &AgentVisual, w: &AgentVisual, clock: &str, max_step: f32) -> bool {
    let flat = |a: Vec3, b: Vec3| (b.x - a.x).hypot(b.z - a.z);
    let way = flat(v.position, w.position);
    let what = format!("{} um {clock}", v.label);
    match (v.walked, w.walked) {
        (Some(a), Some(b)) => {
            // An einer Ecke ist die Luftlinie kürzer als der Weg, nie länger.
            let step = b - a;
            assert!(step >= way - 1e-3, "{what}: {step} statt {way}");
            assert!(step <= max_step, "{what}: {step}");
            if v.yaw == w.yaw {
                assert!((step - way).abs() < 1e-3, "{what}: {step} statt {way}");
            }
            step > 0.0 && (w.position.y - v.position.y).abs() > 1e-3
        }
        (None, None) => {
            assert_eq!(way, 0.0, "{what} rückt ohne Weg");
            false
        }
        ways => panic!("{what}: {ways:?} im selben Tick"),
    }
}
