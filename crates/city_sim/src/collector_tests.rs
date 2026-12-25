//! Der Flaschensammler im Grundviertel (Issue #79): Runden, Besuchsgedächtnis.

use crate::ai::{VisitedPlaces, resolve_binding_source_in_world};
use crate::day_plan::Role;
use crate::execution::TaskEventKind;
use crate::objects::ObjectsByPlace;
use crate::population::Households;
use crate::scheduler::AgentIndex;
use crate::tasks::Binding;
use crate::test_support::{give_role, place};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::Entity;
use city_content::{BindingSource, Registry};
use city_core::{AgentId, PlaceId, SimTime, Weekday};
use std::collections::BTreeMap;

const ROUND: &str = "deposit.collect_round";
const COLLECTOR: &str = "bottle_collector";
/// Alle Außenbereiche des Grundviertels.
const ZONES: [&str; 11] = [
    "backyard",
    "backyard_east",
    "sidewalk_a",
    "sidewalk_b",
    "sidewalk_c",
    "main_street_west",
    "main_street",
    "main_street_east",
    "sidewalk_d",
    "sidewalk_e",
    "tram_stop",
];

/// Grundviertel, in dem der Alleinstehende in `a_flat_4` die Rolle `role` hat.
fn registry(role: &str) -> Registry {
    let mut reg = Registry::load_dir("../../content").unwrap();
    give_role(&mut reg, role);
    reg
}

fn world_at(reg: &Registry, start: SimTime) -> SimWorld {
    let mut sim = SimWorld::new(1, reg);
    sim.world_mut().resource_mut::<Clock>().now = start;
    sim.populate_district(reg, "mini").unwrap();
    sim
}

/// Der Bewohner aus `a_flat_4`.
fn resident(sim: &SimWorld) -> (AgentId, Entity) {
    let homes = &sim.world().resource::<Households>().0;
    let id = homes
        .values()
        .find(|h| h.unit == "a_flat_4")
        .unwrap()
        .members[0];
    (id, sim.world().resource::<AgentIndex>().0[&id])
}

/// Liegt `at` in einer Schicht des Sammlers, samt Streuung? Er bricht so früh auf,
/// dass er rechtzeitig am Treffpunkt wäre, und sucht unterwegs schon.
fn in_some_shift(reg: &Registry, at: SimTime) -> bool {
    let minute = u16::try_from(at.hour() * 60 + at.minute()).unwrap();
    reg.roles[COLLECTOR].shifts.iter().any(|s| {
        s.days.contains(&at.weekday())
            && (s.start_minute - s.jitter_minutes - 10..=s.end_minute + s.jitter_minutes)
                .contains(&minute)
    })
}

fn zones(sim: &SimWorld) -> BTreeMap<PlaceId, &'static str> {
    ZONES.iter().map(|&key| (place(sim, key), key)).collect()
}

/// Erst nie besuchte Zonen, die nähere zuerst; danach die mit dem ältesten
/// Besuch, egal wie weit. Gesperrte zählen nicht, und bei gleichem Alter und Weg
/// entscheidet die Kennung.
#[test]
fn round_binds_the_zone_visited_longest_ago() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (_, entity) = resident(&sim);
    let here = place(&sim, "sidewalk_a");
    let source = BindingSource::LeastRecentlyVisitedPlace("public_outdoor".into());
    let next = |sim: &SimWorld| {
        let access = crate::ai::agent_access(sim.world(), entity);
        let world = sim.world();
        match resolve_binding_source_in_world(world, entity, &source, here, &access) {
            Some(Binding::Place(place)) => Some(place),
            None => None,
            other => panic!("{other:?}"),
        }
    };
    let visit = |sim: &mut SimWorld, place: PlaceId, at: u64| {
        let mut entity = sim.world_mut().entity_mut(entity);
        let mut visited = entity.entry::<VisitedPlaces>().or_default();
        visited.get_mut().0.insert(place, SimTime(at));
    };
    let names = zones(&sim);
    // Nie besucht: der Reihe nach alle elf, die nächste zuerst.
    let mut order = Vec::new();
    for at in 1..=11 {
        let zone = next(&sim).unwrap();
        order.push(names[&zone]);
        visit(&mut sim, zone, at);
    }
    assert_eq!(order[0], "sidewalk_a");
    let mut all = order.clone();
    all.sort_unstable();
    let mut expected = ZONES;
    expected.sort_unstable();
    assert_eq!(all, expected);
    // Danach in derselben Folge wieder von vorn.
    for (at, &name) in (12..).zip(&order) {
        let zone = next(&sim).unwrap();
        assert_eq!(names[&zone], name);
        visit(&mut sim, zone, at);
    }
    // Der älteste Besuch gewinnt auch gegen den Ort, an dem er steht.
    let far = place(&sim, "tram_stop");
    visit(&mut sim, far, 0);
    assert_eq!(next(&sim), Some(far));
    // Gesperrt: die nächstältere.
    sim.set_place_locked(far, true);
    let after = next(&sim).unwrap();
    assert_eq!(
        names[&after],
        order.iter().copied().find(|&n| n != "tram_stop").unwrap()
    );
    // Alles gleich alt: Der Weg entscheidet.
    for &zone in names.keys() {
        visit(&mut sim, zone, 5);
    }
    assert_eq!(next(&sim), Some(here));
    // Ohne ein Objekt mit dem Tag gibt es kein Ziel.
    let none = BindingSource::LeastRecentlyVisitedPlace("unbekannt".into());
    let access = crate::ai::agent_access(sim.world(), entity);
    let bound = resolve_binding_source_in_world(sim.world(), entity, &none, here, &access);
    assert_eq!(bound, None);
}

/// Das Besuchsgedächtnis geht in den Hash ein, je Ort und Zeit. Ohne die
/// Komponente bleibt er, wie er war.
#[test]
fn visits_are_hashed() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (_, entity) = resident(&sim);
    let [a, b] = ["sidewalk_a", "sidewalk_b"].map(|key| place(&sim, key));
    let before = sim.state_hash();
    let mut hash = |visits: &[(PlaceId, u64)]| {
        let visits = visits.iter().map(|&(p, t)| (p, SimTime(t))).collect();
        sim.world_mut()
            .entity_mut(entity)
            .insert(VisitedPlaces(visits));
        sim.state_hash()
    };
    let hashes = [
        before,
        hash(&[(a, 1)]),
        hash(&[(b, 1)]),
        hash(&[(a, 2)]),
        hash(&[(a, 1), (b, 1)]),
    ];
    let distinct: std::collections::BTreeSet<u64> = hashes.iter().copied().collect();
    assert_eq!(distinct.len(), hashes.len());
    sim.world_mut().entity_mut(entity).remove::<VisitedPlaces>();
    assert_eq!(sim.state_hash(), before);
}

/// Eine Woche: Runden nur von Montag bis Samstag in den Schichten, durch alle
/// Zonen, jede zuletzt vor den anderen besucht. Das Gedächtnis hält den Beginn
/// jeder Suche fest. Sonst sammelt niemand, und niemand sonst merkt sich Besuche.
#[test]
fn collector_walks_all_zones_in_his_shifts() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (id, entity) = resident(&sim);
    let names = zones(&sim);
    let place_of: BTreeMap<_, _> = (sim.world().resource::<ObjectsByPlace>().0)
        .iter()
        .flat_map(|(&p, objects)| objects.iter().map(move |o| (o.0, p)))
        .collect();
    let mut last: BTreeMap<PlaceId, SimTime> = BTreeMap::new();
    let mut searches = 0;
    for hour in 1..=7 * 24 {
        sim.run_until(SimTime(hour * SimTime::TICKS_PER_HOUR), true);
        let events = sim.drain_task_events();
        for e in events.iter().filter(|e| e.task_id == ROUND) {
            assert_eq!(e.agent, id, "{e:?}");
            match e.kind {
                TaskEventKind::Started { .. } => {
                    // Der Weg zum Dienst beginnt vorher.
                    assert_ne!(e.at.weekday(), Weekday::Sunday, "{}", e.at);
                }
                TaskEventKind::Arrived { .. } => {
                    let zone = place_of[&e.object_id.unwrap()];
                    assert!(names.contains_key(&zone));
                    assert!(in_some_shift(&reg, e.at), "{}", e.at);
                    last.insert(zone, e.at);
                    searches += 1;
                }
                _ => {}
            }
        }
    }
    let visited = sim.world().get::<VisitedPlaces>(entity).unwrap();
    assert_eq!(visited.0, last);
    assert_eq!(last.len(), names.len(), "{searches} Suchen");
    assert!(searches > 40, "{searches}");
    let world = sim.world();
    for (&other, &e) in &world.resource::<AgentIndex>().0 {
        assert_eq!(world.get::<VisitedPlaces>(e).is_some(), other == id);
    }
}

/// Ohne die Rolle ist die Runde für niemanden ein Kandidat.
#[test]
fn round_needs_the_role() {
    for role in [COLLECTOR, "unemployed"] {
        let reg = registry(role);
        let mut sim = world_at(&reg, SimTime::ZERO);
        let mut offered = 0;
        for minute in (0..24 * 60).step_by(10) {
            sim.run_until(SimTime::at(0, 0, minute), true);
            for (&id, &entity) in &sim.world().resource::<AgentIndex>().0 {
                let candidates = crate::ai::candidates_for_test(sim.world(), id);
                if candidates.iter().any(|c| c.task_id == ROUND) {
                    let role = sim.world().get::<Role>(entity).unwrap();
                    assert_eq!(role.role_id, COLLECTOR);
                    offered += 1;
                }
            }
        }
        assert_eq!(offered > 0, role == COLLECTOR, "{offered}");
    }
}
