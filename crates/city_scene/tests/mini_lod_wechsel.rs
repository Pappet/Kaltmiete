//! Auf- und Abstufen über Intents am Mini-Viertel (Issue #120): ein Morgen mit
//! wanderndem Fokus auf dem echten Raster, mit vielen Wechseln mitten auf
//! Kanten, Treppen und Tramfahrten.

use city_content::Registry;
use city_core::geom::mm_to_world;
use city_core::{AgentId, Intent, PlaceId, SimTime, TimeScale};
use city_nav::EdgeKind;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_sim::body::{Body, MAX_MM_PER_TICK};
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, Location, SimWorld, TaskPhase};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";
/// Alle so viele Ticks fällt der Zeitfaktor für einen Tick auf 5×: Alle
/// Körper verschwinden und entstehen neu.
const RESET_TICKS: u64 = 40;
/// So lange bleibt der Fokus an einem Ort.
const STAY_TICKS: u64 = 10 * SimTime::TICKS_PER_MINUTE;

fn start(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, DISTRICT).unwrap();
    sim.run_until(SimTime::at(1, 3, 30), true);
    sim
}

/// Kante, auf der jemand geht: aus welchem Ort in welchen.
fn edge(sim: &SimWorld, id: AgentId) -> Option<(PlaceId, PlaceId)> {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&id];
    let from = world.get::<Location>(entity)?.place;
    match world.get::<CurrentTask>(entity)?.phase {
        TaskPhase::Travelling { next, .. } => Some((from, next)),
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Seen {
    up: u32,
    up_from_flight: u32,
    down: u32,
    tram: u32,
}

impl Seen {
    /// Prüft einen eben entstandenen Körper auf seiner Kante.
    fn check(&mut self, geo: &NavGeometry, (from, to): (PlaceId, PlaceId), body: &Body) {
        let portal = geo.portal_between(from, to).expect("Kante mit Körperweg");
        let ends = [from, to].map(|p| geo.place(p).unwrap().tile);
        let leg = body.leg.as_ref().expect("geht weiter");
        assert_eq!(leg.end_tile, Some(ends[1]));
        assert!(body.tile.is_some_and(|t| ends.contains(&t)));
        if portal.kind != EdgeKind::Stairs {
            return;
        }
        let foot = portal.points[0];
        if foot.tile == Some(ends[0]) {
            self.up += 1;
            // Wer schon auf dem Lauf ist, geht nicht erst zum Antritt hinunter.
            if leg.points_mm[0][1] > foot.point_mm[1] + 100 {
                self.up_from_flight += 1;
                assert!(!leg.points_mm.contains(&foot.point_mm));
            }
        } else {
            self.down += 1;
        }
    }
}

/// Fokus reihum in den Treppenhäusern, auf der Straße, an der Haltestelle und in
/// der Bäckerei. Orte, Zeiten und Zufall bleiben die des Laufs ohne
/// Navigation, kein Körper springt, keiner braucht einen Abgleich.
#[test]
fn wechsel_am_morgen() {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let geo = city_graybox::registry_nav_geometry(&registry, DISTRICT).unwrap();
    let layout = registry.district_layout(DISTRICT).unwrap();
    let stops = [
        "a_stairs_0",
        "tram_stop",
        "b_stairs_1",
        "bakery_shop",
        "main_street_east",
        "c_stairs_0",
    ]
    .map(|key| {
        let place = layout.place_id(key).unwrap_or_else(|| panic!("{key}"));
        let p = geo.place(place).unwrap();
        let [x0, z0, x1, z1] = p.rect_mm;
        mm_to_world([x0.midpoint(x1), p.floor_mm, z0.midpoint(z1)])
    });
    let (mut sim, mut plain) = (start(&registry), start(&registry));
    sim.set_nav(Arc::new(GridBackend), geo.clone()).unwrap();
    let ids: Vec<AgentId> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();

    let mut seen = Seen::default();
    let mut last: BTreeMap<AgentId, [i32; 3]> = BTreeMap::new();
    while sim.now() < SimTime::at(1, 9, 0) {
        let now = sim.now();
        let mut intents = Vec::new();
        if now.is_aligned(STAY_TICKS) {
            let stop = (now.ticks() / STAY_TICKS) as usize % stops.len();
            intents.push(Intent::SetFocus {
                position: stops[stop],
            });
        }
        match now.ticks() % RESET_TICKS {
            0 => intents.push(Intent::SetTimeScale(TimeScale::X5)),
            1 => intents.push(Intent::SetTimeScale(TimeScale::X1)),
            _ => {}
        }
        for intent in intents {
            sim.push_intent(now, intent.clone()).unwrap();
            plain.push_intent(now, intent).unwrap();
        }
        let before: BTreeMap<AgentId, _> = ids.iter().map(|&id| (id, edge(&sim, id))).collect();
        sim.step();
        plain.run_until(now + 1, true);
        let mut current = BTreeMap::new();
        for &id in &ids {
            let travels = edge(&sim, id);
            let same_edge = travels == before[&id];
            let tram = travels.filter(|&(a, b)| geo.portal_between(a, b).is_none());
            let Some(body) = sim.body(id) else {
                seen.tram += u32::from(tram.is_some());
                continue;
            };
            assert!(tram.is_none() || !same_edge, "{id} fährt mit Körper Tram");
            match last.get(&id) {
                Some(p) => {
                    let step2: u64 = (0..3)
                        .map(|k| u64::from(p[k].abs_diff(body.pos_mm[k])).pow(2))
                        .sum();
                    let step = step2.isqrt();
                    assert!(step <= MAX_MM_PER_TICK + 5, "{id} springt {step} mm");
                }
                // Neuer Körper mitten auf der Kante.
                None => {
                    if let Some(pair) = travels.filter(|_| same_edge) {
                        seen.check(&geo, pair, body);
                    }
                }
            }
            current.insert(id, body.pos_mm);
        }
        last = current;
        if now.is_aligned(SimTime::TICKS_PER_MINUTE) {
            assert_eq!(sim.state_hash_masked(), plain.state_hash(), "{now}");
        }
    }
    let (nav, lod) = (sim.nav_stats(), sim.lod_stats());
    println!("{seen:?}\n{nav:?}\n{lod:?}");
    assert_eq!((nav.resyncs, nav.fallbacks), (0, 0));
    assert!(lod.max_promote_offset_mm <= 1_500);
    assert!(seen.up_from_flight > 0 && seen.down > 0 && seen.tram > 0);
    assert!(seen.up > seen.up_from_flight);
    assert!(lod.demotions > 0 && lod.promoted_en_route > 0);
}
