//! Auf- und Abstufen über Intents am Mini-Viertel (Issue #120): ein Morgen mit
//! wanderndem Fokus auf dem echten Raster, mit vielen Wechseln mitten auf
//! Kanten, Treppen und Tramfahrten.

use city_content::{PlayerStartDef, Registry};
use city_core::geom::{mm_to_world, world_to_mm};
use city_core::{AgentId, Intent, LapseGoal, PlaceId, SimTime, TimeScale};
use city_nav::geometry::{NavGeometry, leg_point_mm, standpoint_mm};
use city_nav::{EdgeKind, NavBackend};
use city_nav_grid::GridBackend;
use city_scene::SceneLayout;
use city_sim::body::{Body, MAX_MM_PER_TICK};
use city_sim::player::Stop;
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

/// Ort eines Agenten; unterwegs dazu der nächste Ort und die Ankunft dort.
type Whereabouts = (PlaceId, Option<(PlaceId, SimTime)>);

fn whereabouts(sim: &SimWorld, id: AgentId) -> Whereabouts {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&id];
    let from = world.get::<Location>(entity).unwrap().place;
    let edge = match world.get::<CurrentTask>(entity).map(|t| &t.phase) {
        Some(&TaskPhase::Travelling {
            next, leg_arrival, ..
        }) => Some((next, leg_arrival)),
        _ => None,
    };
    (from, edge)
}

/// Die Regel für LOD 0, aus der Szene nachgerechnet: im Haus des Fokus, oder
/// draußen im Umkreis. Unterwegs zählen beide Orte der Kante.
struct Rule<'a> {
    geo: &'a NavGeometry,
    scene: &'a SceneLayout,
}

impl Rule<'_> {
    fn building(&self, place: PlaceId) -> Option<&str> {
        self.scene.place(place).unwrap().building.as_deref()
    }

    /// `focus`: Punkt und Ort des Fokus. `was`: War der Agent im Tick davor in
    /// LOD 0?
    fn full(
        &self,
        id: AgentId,
        (here, edge): Whereabouts,
        now: SimTime,
        was: bool,
        focus: ([i32; 3], PlaceId),
    ) -> bool {
        let Some(from) = self.geo.place(here) else {
            return false;
        };
        let (shown, next) = match edge {
            None => (standpoint_mm(id, from), None),
            Some((next, arrival)) => {
                let portal = self.geo.portal_between(here, next);
                let (Some(to), Some(portal)) = (self.geo.place(next), portal) else {
                    return false;
                };
                let cost = self.scene.edge(here, next).unwrap().cost_ticks;
                let elapsed = cost - (arrival - now);
                let at = leg_point_mm(id, from, to, portal, elapsed, cost).0;
                (at, Some(next))
            }
        };
        let [dx, dz] = [0, 2].map(|k| i64::from(shown[k] - focus.0[k]));
        let limit = if was { 45_000 } else { 35_000 };
        [Some(here), next]
            .into_iter()
            .flatten()
            .any(|p| match self.building(p) {
                Some(building) => self.building(focus.1) == Some(building),
                None => dx * dx + dz * dz <= limit * limit,
            })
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
/// der Bäckerei. In jedem Tick ist genau in LOD 0, wer nach der Regel dort
/// hingehört. Orte, Zeiten und Zufall bleiben die des Laufs ohne Navigation,
/// kein Körper springt, keiner braucht einen Abgleich.
#[test]
fn wechsel_am_morgen() {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let geo = city_graybox::registry_nav_geometry(&registry, DISTRICT).unwrap();
    let scene = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    let rule = Rule {
        geo: &geo,
        scene: &scene,
    };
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
        ([x0.midpoint(x1), p.floor_mm, z0.midpoint(z1)], place)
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
    let mut focus = stops[0];
    let mut last: BTreeMap<AgentId, [i32; 3]> = BTreeMap::new();
    while sim.now() < SimTime::at(1, 11, 0) {
        let now = sim.now();
        let mut intents = Vec::new();
        if now.is_aligned(STAY_TICKS) {
            let stop = (now.ticks() / STAY_TICKS) as usize % stops.len();
            focus = stops[stop];
            intents.push(Intent::SetFocus {
                position: mm_to_world(focus.0),
            });
        }
        let fast = now.ticks() % RESET_TICKS == 0;
        match now.ticks() % RESET_TICKS {
            0 => intents.push(Intent::SetTimeScale(TimeScale::X5)),
            1 => intents.push(Intent::SetTimeScale(TimeScale::X1)),
            _ => {}
        }
        for intent in intents {
            sim.push_intent(now, intent.clone()).unwrap();
            plain.push_intent(now, intent).unwrap();
        }
        let before: BTreeMap<AgentId, _> =
            ids.iter().map(|&id| (id, whereabouts(&sim, id))).collect();
        sim.step();
        plain.run_until(now + 1, true);
        let mut current = BTreeMap::new();
        for &id in &ids {
            let was = last.contains_key(&id);
            let want = !fast && rule.full(id, before[&id], now, was, focus);
            let is = sim.body(id).is_some();
            assert_eq!(is, want, "{now} {id} {:?}, vorher {was}", before[&id]);
            let edge = |(from, edge): Whereabouts| edge.map(|(next, _)| (from, next));
            let travels = edge(whereabouts(&sim, id));
            let same_edge = travels == edge(before[&id]);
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
    assert_eq!((nav.stuck(), nav.displaced), (0, 0));
    // Neben die Möbel, die im Weg des Punkts aus LOD 2 stehen.
    assert!((1..=1_500).contains(&lod.max_promote_offset_mm));
    assert!(seen.up_from_flight > 0 && seen.down > 0 && seen.tram > 0);
    assert!(seen.up > seen.up_from_flight);
    assert!(lod.demotions > 0 && lod.promoted_en_route > 0);
}

/// Rückkehr aus dem Zeitraffer (Issue #166): Endet er in der Nacht oder am Morgen, steht
/// nach dem ersten Tick bei 1× jeder in Reichweite auf dem Netz seines Orts, und danach
/// springt keiner.
#[test]
fn rueckkehr_aus_dem_zeitraffer() {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let geo = city_graybox::registry_nav_geometry(&registry, DISTRICT).unwrap();
    let scene = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    let rule = Rule {
        geo: &geo,
        scene: &scene,
    };
    let meshes: BTreeMap<_, _> = geo
        .tiles
        .iter()
        .map(|t| (t.tile, GridBackend.build(&t.input, &geo.settings).unwrap()))
        .collect();
    let layout = registry.district_layout(DISTRICT).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    let start = PlayerStartDef::default();
    let player = sim.spawn_player(&registry, DISTRICT, &start).unwrap();
    sim.set_nav(Arc::new(GridBackend), geo.clone()).unwrap();
    let index = &sim.world().resource::<AgentIndex>().0;
    let ids: Vec<AgentId> = index.keys().copied().filter(|&id| id != player).collect();

    let mut met = (0, 0);
    for (until, key, scale) in [
        (SimTime::at(1, 2, 47) + 3, "a_stairs_0", TimeScale::X120),
        (SimTime::at(1, 6, 45) + 3, "sidewalk_a", TimeScale::X20),
        (SimTime::at(1, 7, 1) + 3, "main_street_west", TimeScale::X20),
        (SimTime::at(1, 7, 12) + 1, "b_stairs_1", TimeScale::X20),
        (SimTime::at(1, 7, 25) + 3, "sidewalk_d", TimeScale::X20),
    ] {
        let place = layout.place_id(key).unwrap();
        let p = geo.place(place).unwrap();
        let [x0, z0, x1, z1] = p.rect_mm;
        let focus = ([x0.midpoint(x1), p.floor_mm, z0.midpoint(z1)], place);
        sim.run_until(SimTime::from_ticks(until.ticks() - 600), true);
        let goal = Some(LapseGoal { until: Some(until) });
        for intent in [Intent::SetTimeScale(scale), Intent::SetLapse(goal)] {
            sim.push_intent(sim.now(), intent).unwrap();
        }
        while sim.run_until_halt(sim.now() + 4, true) == Stop::Reached {
            assert!(sim.now() < until, "hält nicht");
        }
        assert_eq!(sim.now(), until);
        assert!(ids.iter().all(|&id| sim.body(id).is_none()));

        let position = mm_to_world(focus.0);
        for intent in [
            Intent::SetFocus { position },
            Intent::SetTimeScale(TimeScale::X1),
        ] {
            sim.push_intent(until, intent).unwrap();
        }
        let before: Vec<_> = ids.iter().map(|&id| whereabouts(&sim, id)).collect();
        sim.step();
        let (mut walking, mut standing, mut off_net) = (0, 0, 0);
        for (&id, &place) in ids.iter().zip(&before) {
            let want = rule.full(id, place, until, false, focus);
            let Some(body) = sim.body(id) else {
                assert!(!want, "{id} fehlt");
                continue;
            };
            assert!(want, "{id} ist nicht in Reichweite");
            let tile = body.tile.expect("steht auf einer Kachel");
            let now = whereabouts(&sim, id);
            let ends = [Some(now.0), now.1.map(|e| e.0), Some(place.0)];
            let mut own = ends.into_iter().flatten().filter_map(|p| geo.place(p));
            assert!(own.any(|p| p.tile == tile), "{id} steht in {tile:?}");
            let near = GridBackend.nearest_walkable(&meshes[&tile], mm_to_world(body.pos_mm));
            let near = world_to_mm(near.unwrap());
            let off = (0..3).map(|k| near[k].abs_diff(body.pos_mm[k]));
            let off = off.max().unwrap();
            let travels = now.1.is_some();
            // Nur wer gerade ein Möbel benutzt, ist daneben, nämlich darauf.
            let entity = sim.world().resource::<AgentIndex>().0[&id];
            let task = sim.world().get::<CurrentTask>(entity);
            let uses = task.is_some_and(|t| {
                t.target.is_some() && matches!(t.phase, TaskPhase::Interacting { .. })
            });
            assert!(off <= if uses { 1_000 } else { 0 }, "{id}: {off} mm");
            off_net = off_net.max(off);
            walking += u32::from(travels);
            standing += u32::from(!travels);
        }
        println!(
            "{until}: {walking} gehen, {standing} stehen, höchstens {off_net} mm neben dem Netz"
        );
        met = (met.0 + walking, met.1 + standing);
        let mut last: BTreeMap<AgentId, [i32; 3]> = BTreeMap::new();
        for _ in 0..600 {
            let bodies = ids
                .iter()
                .filter_map(|&id| Some((id, sim.body(id)?.pos_mm)));
            let current: BTreeMap<_, _> = bodies.collect();
            for (id, at) in &current {
                let Some(was) = last.get(id) else { continue };
                let axes = (0..3).map(|k| u64::from(was[k].abs_diff(at[k])).pow(2));
                let step = axes.sum::<u64>().isqrt();
                assert!(step <= MAX_MM_PER_TICK + 5, "{id} springt {step} mm");
            }
            last = current;
            sim.step();
        }
    }
    assert!(met.0 >= 5 && met.1 >= 10, "{met:?}");
}
