//! Kapseln am Körper in LOD 0 am Mini-Viertel (Issue #119): Lage, Haltung,
//! Stockwerk und Gebäude aus `Body`, alles Übrige wie in LOD 2.

use city_content::Registry;
use city_core::{AgentId, SimTime, Vec3};
use city_graybox::nav_geometry;
use city_nav::geometry::NavSlotPose;
use city_nav::motion::floor_y;
use city_nav_grid::GridBackend;
use city_scene::{Posture, Scene, SceneCounters, SceneLayout, VisualState, scene, scene_time};
use city_sim::body::mm_to_world;
use city_sim::nav::REST_CHECK_TICKS;
use city_sim::scheduler::AgentIndex;
use city_sim::{AbortReason, SimWorld, TaskEventKind};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";

struct Mini {
    registry: Registry,
    layout: SceneLayout,
    /// Nav-Slots: Punkt in Metern.
    slots: Vec<Vec3>,
    /// Alle Bewohner in LOD 0.
    full: SimWorld,
    /// Dieselbe Welt in LOD 2, ohne Navigation: Alle stehen am Standpunkt. Mit
    /// Navigation prüft `mini_lod2_slots`.
    plain: SimWorld,
}

impl Mini {
    fn scenes(&self, frac: f64) -> [Scene; 2] {
        [&self.full, &self.plain].map(|sim| {
            let t = scene_time(sim.now(), frac);
            scene(sim, &self.registry, DISTRICT, &self.layout, t)
        })
    }
}

/// Beide Welten Dienstag 02:00: Alle sind zu Hause oder in der Außenwelt,
/// niemand ist unterwegs.
fn setup() -> Mini {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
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
    let slots = geometry
        .slots
        .iter()
        .map(|s| mm_to_world(s.point_mm))
        .collect();
    let start = || {
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, DISTRICT).unwrap();
        sim.run_until(SimTime::at(1, 2, 0), true);
        sim
    };
    let (mut full, plain) = (start(), start());
    full.set_nav(Arc::new(GridBackend), geometry).unwrap();
    let agents: Vec<AgentId> = full
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    for id in agents {
        full.set_full_for_test(id).unwrap();
    }
    Mini {
        registry,
        layout,
        slots,
        full,
        plain,
    }
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2) + (b.z - a.z).powi(2)).sqrt()
}

/// Nachts liegen die Bewohner auf ihren Betten: Lage am Slot, Liegefläche auf
/// der Oberkante des Betts. Ohne Navigation stehen alle.
#[test]
fn sleepers_lie_on_their_beds() {
    let m = setup();
    let [full, plain] = m.scenes(0.0);
    let mut lying = 0;
    for v in &full.agents {
        let body = m.full.body(v.agent).unwrap();
        assert_eq!(v.position, mm_to_world(body.pos_mm));
        let Some(slot) = body.at_slot else {
            assert_eq!(v.posture, Posture::Standing, "{}", v.label);
            continue;
        };
        assert_eq!(v.position, m.slots[slot as usize], "{}", v.label);
        if v.label.ends_with("Schlafen") {
            assert_eq!(v.posture, Posture::Lying { surface: 0.92 }, "{}", v.label);
            lying += 1;
        }
    }
    assert!(lying >= 10, "nur {lying} Schlafende");
    assert!(plain.agents.iter().all(|v| v.posture == Posture::Standing));
}

/// Dienstag 03:30–08:00, mit Tram-Fahrten: Der Körper springt in der Ansicht
/// auch zwischen den Ticks nie, geht innerhalb eines Ticks weiter, steht im
/// Höhenband seines Stockwerks, das wie das Gebäude aus seiner Kachel kommt, und
/// Sichtbarkeit, Beschriftung, Tätigkeit und Zähler sind die von LOD 2.
#[test]
fn bodies_move_smoothly_and_the_rest_matches_lod2() {
    let mut m = setup();
    m.full.run_until(SimTime::at(1, 3, 30), true);
    m.plain.run_until(SimTime::at(1, 3, 30), true);
    let mut last: BTreeMap<AgentId, Vec3> = BTreeMap::new();
    let (mut hidden, mut apart, mut stairs, mut sitting) = (0, 0, 0, 0);
    let (mut idle, mut beside, mut moving, mut next_door) = (0, 0, 0, 0);
    let mut interrupted: BTreeMap<AgentId, (SimTime, [i32; 3])> = BTreeMap::new();
    while m.full.now() < SimTime::at(1, 8, 0) {
        let [full, plain] = m.scenes(0.5);
        let later = m.scenes(0.75)[0].agents.clone();
        // Nur die Zahl der Körper unterscheidet die Zähler.
        let bodies = SceneCounters {
            full: full.agents.len(),
            ..plain.counters
        };
        assert_eq!(full.counters, bodies, "{:?}", m.full.now());
        assert_eq!(plain.counters.full, 0);
        assert_eq!(full.agents.len(), plain.agents.len());
        hidden += full.counters.outside;
        let mut current = BTreeMap::new();
        for ((v, w), next) in full.agents.iter().zip(&plain.agents).zip(&later) {
            assert_eq!(
                (v.agent, v.place, &v.label, v.state, v.color),
                (w.agent, w.place, &w.label, w.state, w.color)
            );
            // Höchsttempo 120 mm je Tick, dazu die Rundung auf mm. Wer vorher
            // unsichtbar war (Tram, Außenwelt), taucht am Standpunkt auf.
            if let Some(&p) = last.get(&v.agent) {
                let d = dist(p, v.position);
                assert!(d < 0.125, "{} springt {d} m um {}", v.label, full.clock);
            }
            current.insert(v.agent, v.position);
            // Abwärts gilt das obere Stockwerk, bis der Körper auf dem Netz
            // des unteren steht (0,36 m tiefer, Lauf 2 oben).
            let above = v.position.y - floor_y(v.floor);
            assert!(
                (-0.4..=3.1).contains(&above),
                "{} auf Stockwerk {}, {above} m über dem Boden",
                v.label,
                v.floor
            );
            stairs += usize::from(above > 0.2);
            sitting += usize::from(v.posture == Posture::Sitting);
            let here = m.layout.place(v.place).unwrap();
            // Ohne Weg und ohne Slot steht er wie in LOD 2 am Standpunkt oder,
            // wenn dort schon jemand steht, höchstens 1 m daneben. Er blickt
            // auch so, nicht mehr wie am letzten Slot.
            let body = m.full.body(v.agent).unwrap();
            // Stockwerk und Gebäude folgen dem Körper, nicht dem Ort.
            let tile = body.tile.unwrap();
            let on = m.layout.place(m.layout.place_of_tile(tile).unwrap());
            let on = on.unwrap();
            assert_eq!((v.floor, &v.building), (on.floor, &on.building));
            // Mitten auf dem Weg ist er einen viertel Tick später weiter.
            if let Some(leg) = &body.leg
                && leg.depart + 1 < m.full.now()
                && m.full.now() < leg.arrive
            {
                let d = dist(v.position, next.position);
                assert!(d > 0.0, "{} steht im Tick um {}", v.label, full.clock);
                moving += 1;
            }
            if v.state == VisualState::Idle && body.leg.is_none() && body.at_slot.is_none() {
                let d = dist(v.position, w.position);
                // Unterbricht ihn ein Ruf auf der Kante oder erledigt sich
                // der Ruf, zu dem er geht, bleibt er genau dort stehen, bis er
                // etwas tut oder heimgeht (Notiz 0042, „Heimgehen“).
                let stranded = interrupted.get(&v.agent).is_some_and(|&(at, pos)| {
                    m.full.now() - at <= REST_CHECK_TICKS && pos == body.pos_mm
                });
                assert!(d < 1.002 || stranded, "{} steht {d} m neben LOD 2", v.label);
                // Steht er dabei noch im Nachbarort, blickt er wie ein
                // Untätiger dort: vom Standpunkt zur Mitte.
                let shown_in = m.layout.place_of_tile(tile).unwrap();
                let ahead = if stranded && shown_in != v.place {
                    next_door += 1;
                    let from = m.layout.standpoint(v.agent, shown_in).unwrap();
                    let to = on.rect.center();
                    let way = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
                    city_scene::yaw_of(way).unwrap()
                } else {
                    w.yaw
                };
                assert_eq!(v.yaw, ahead, "{} um {}", v.label, full.clock);
                idle += 1;
                beside += usize::from(d >= 0.002);
            }
            apart += usize::from(here.floor != v.floor || here.building != v.building);
        }
        last = current;
        m.full.step();
        m.plain.step();
        for e in m.full.drain_task_events() {
            if let TaskEventKind::Aborted(AbortReason::Interrupted | AbortReason::CallWithdrawn) =
                e.kind
            {
                let pos = m.full.body(e.agent).unwrap().pos_mm;
                interrupted.insert(e.agent, (e.at, pos));
            }
        }
    }
    let stats = m.full.nav_stats();
    assert_eq!((stats.stuck(), stats.displaced), (0, 0), "{stats:?}");
    // Der Test hat gesehen, worum es geht: Unsichtbare, Treppen, Sitzende und
    // Kapseln, deren Körper noch oder schon in einer anderen Kachel ist als
    // ihr Ort.
    println!("unsichtbar {hidden}, Treppe {stairs}, sitzend {sitting}, versetzt {apart}");
    println!("untätig {idle}, davon neben dem Standpunkt {beside}, im Nachbarort {next_door}");
    println!("unterwegs im Tick {moving}");
    assert!(hidden > 0 && stairs > 0 && sitting > 0 && apart > 0 && idle > 0);
    // Neben dem Standpunkt zu stehen ist die Ausnahme.
    assert!(moving > 0 && beside * 10 < idle, "{beside} von {idle}");
}

/// Gezählt werden nur sichtbare Bewohner mit Körper: Von dreien, die nachts in
/// LOD 0 kommen, ist mittags einer in der Außenwelt.
#[test]
fn zaehlt_lod0() {
    let mut m = setup();
    let [night, noon] = [2, 11].map(|hour| SimTime::at(1, hour, 0));
    m.plain.run_until(noon, true);
    let [_, plain] = m.scenes(0.0);
    let visible: Vec<AgentId> = plain.agents.iter().map(|v| v.agent).collect();
    let agents = &m.plain.world().resource::<AgentIndex>().0;
    let away = *(agents.keys())
        .find(|id| !visible.contains(id))
        .expect("jemand arbeitet auswärts");

    let mut sim = SimWorld::new(1, &m.registry);
    sim.populate_district(&m.registry, DISTRICT).unwrap();
    let geometry = city_graybox::registry_nav_geometry(&m.registry, DISTRICT).unwrap();
    sim.set_nav(Arc::new(GridBackend), geometry).unwrap();
    sim.run_until(night, true);
    for id in [visible[0], visible[1], away] {
        sim.set_full_for_test(id).unwrap();
    }
    for (time, full) in [(night, 3), (noon, 2)] {
        sim.run_until(time, true);
        let t = scene_time(sim.now(), 0.0);
        let counters = scene(&sim, &m.registry, DISTRICT, &m.layout, t).counters;
        assert_eq!(counters.full, full, "{time}");
    }
    assert!(sim.body(away).is_some(), "er behält seinen Körper");
}

/// Haltung je Slot: Wer steht oder kniet, bleibt aufrecht; nur Sitzen und
/// Liegen ändern die Kapsel. In `mini` kniet noch niemand.
#[test]
fn posture_follows_the_slot() {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
    let mut geometry = nav_geometry(
        registry.district(DISTRICT).unwrap(),
        registry.district_layout(DISTRICT).unwrap(),
        &gb,
        &furn,
    );
    let mut posture = |pose| {
        geometry.slots[0].pose = pose;
        SceneLayout::from_registry(&registry, DISTRICT)
            .unwrap()
            .with_nav(&geometry, &furn)
            .posture(0)
    };
    assert_eq!(posture(NavSlotPose::Stand), Posture::Standing);
    assert_eq!(posture(NavSlotPose::Kneel), Posture::Standing);
    assert_eq!(posture(NavSlotPose::Sit), Posture::Sitting);
    assert!(matches!(posture(NavSlotPose::Lie), Posture::Lying { surface } if surface > 0.0));
    // Kennt die Ansicht die Fläche genauer, gilt ihre Höhe am Slot-Punkt.
    let (key, at) = (
        geometry.slots[0].object_key.clone(),
        geometry.slots[0].point_mm,
    );
    let layout = SceneLayout::from_registry(&registry, DISTRICT)
        .unwrap()
        .with_nav_on(&geometry, &furn, |p, point| {
            (p.object == key && point == at).then_some(0.51)
        });
    assert_eq!(layout.posture(0), Posture::Lying { surface: 0.51 });
}

/// Issue #158: Wer vor einer verschlossenen Tür steht, sieht sie an, statt wie ein
/// Untätiger zur Mitte des Orts zu blicken.
#[test]
fn abgewiesener_blickt_auf_die_tuer() {
    let mut m = setup();
    let layout = m.registry.district_layout(DISTRICT).unwrap();
    let [street, bakehouse] = ["sidewalk_d", "bakehouse"].map(|k| layout.place_id(k).unwrap());
    let sim = &mut m.full;
    sim.run_until(SimTime::at(1, 4, 0), true);
    let refused = |sim: &SimWorld| {
        let index = &sim.world().resource::<AgentIndex>().0;
        let mut ids = index.keys().copied();
        ids.find(|&id| sim.refused_door(id) == Some((street, bakehouse)))
    };
    sim.set_place_locked(bakehouse, true);
    let stands = |sim: &SimWorld| refused(sim).filter(|&id| sim.body(id).unwrap().leg.is_none());
    while stands(sim).is_none() {
        assert!(sim.now() < SimTime::at(1, 6, 0), "niemand kommt");
        // Verschlossen ginge er gar nicht erst los.
        sim.set_place_locked(bakehouse, refused(sim).is_some());
        sim.step();
        sim.set_place_locked(bakehouse, true);
    }
    let id = stands(sim).unwrap();
    let scene = &m.scenes(0.5)[0];
    let v = scene.agents.iter().find(|v| v.agent == id).unwrap();
    assert!(matches!(v.state, VisualState::Travelling { next, .. } if next == bakehouse));
    let door = m.layout.door(street, bakehouse).unwrap();
    assert_eq!(m.layout.door(bakehouse, street), Some(door));
    let way = Vec3::new(door.x - v.position.x, 0.0, door.z - v.position.z);
    assert!(dist(way, Vec3::new(0.0, 0.0, 0.0)) < 0.6);
    let ahead = city_scene::yaw_of(way).unwrap();
    assert!((v.yaw - ahead).abs() < 0.1, "{} statt {ahead}", v.yaw);
    assert_eq!(v.posture, Posture::Standing);
    // Er steht, obwohl sein Zustand „unterwegs“ heißt.
    assert_eq!((v.walked, &v.action), (None, &None));
}

/// Wer noch geht, blickt in seine Richtung, auch auf dem Weg zu einer Tür.
#[test]
fn gehende_blicken_in_ihre_richtung() {
    let mut m = setup();
    m.full.run_until(SimTime::at(1, 6, 50), true);
    let mut checked = 0;
    while m.full.now() < SimTime::at(1, 7, 10) {
        let [now, later] = [0.5, 0.75].map(|frac| m.scenes(frac)[0].clone());
        for (v, w) in now.agents.iter().zip(&later.agents) {
            let VisualState::Travelling { next, .. } = v.state else {
                continue;
            };
            let way = Vec3::new(
                w.position.x - v.position.x,
                0.0,
                w.position.z - v.position.z,
            );
            let (Some(ahead), Some(_)) = (city_scene::yaw_of(way), m.layout.door(v.place, next))
            else {
                continue;
            };
            // An einer Ecke gilt die Richtung davor oder die danach.
            if v.yaw == w.yaw && dist(v.position, w.position) > 0.01 {
                let off = (v.yaw - ahead + 180.0).rem_euclid(360.0) - 180.0;
                assert!(off.abs() < 1.0, "{}: {} statt {ahead}", v.label, v.yaw);
                checked += 1;
            }
        }
        m.full.step();
    }
    assert!(checked > 1_000, "{checked}");
}
