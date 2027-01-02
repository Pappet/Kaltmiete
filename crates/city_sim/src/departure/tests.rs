use super::*;
use crate::rent::{ContractStatus, Contracts};
use crate::scheduler::AgentIndex;
use crate::test_support::{assert_moved_out, place, registry};
use crate::world::SimWorld;
use crate::{Households, contract_id};
use city_content::Registry;
use city_core::HouseholdId;

const EIGHT: SimTime = SimTime::at(1, 8, 0);
/// Haus A, oben, zwei Bewohner.
const UNIT: &str = "a_flat_6";

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

/// Kündigt `unit` zum Dienstag um 08:00 und liefert den Haushalt.
fn evict(sim: &mut SimWorld, unit: &str) -> (HouseholdId, Vec<AgentId>) {
    let contract = contract_id("mini", unit);
    let tenant = sim.contracts().active[&contract].tenant;
    assert!(sim.force_eviction_for_test(contract, EIGHT));
    let mut members = sim.world().resource::<Households>().0[&tenant]
        .members
        .clone();
    members.sort_unstable();
    (tenant, members)
}

/// Wer von `members` um 08:00 zu Hause ist.
fn at_home(sim: &SimWorld, members: &[AgentId]) -> AgentId {
    assert_eq!(sim.now(), EIGHT);
    let index = sim.world().resource::<PlaceIndex>();
    let home = |id: &&AgentId| {
        let entity = sim.world().resource::<AgentIndex>().0[id];
        let place = sim.world().get::<Location>(entity).unwrap().place;
        index.meta(place).unwrap().unit_id.as_deref() == Some(UNIT)
    };
    *members.iter().find(home).expect("niemand zu Hause")
}

fn evict_all(sim: &mut SimWorld) {
    let ids: Vec<_> = sim.contracts().active.keys().copied().collect();
    for id in ids {
        assert!(sim.force_eviction_for_test(id, EIGHT));
    }
}

fn frist(registry: &Registry) -> SimTime {
    EIGHT + u64::from(registry.balance.rent.move_out_minutes) * SimTime::TICKS_PER_MINUTE
}

/// Läuft Tick für Tick bis niemand mehr unterwegs ist. Liefert je Ausgezogenem die Orte
/// auf seinem Weg und wann er fort war.
fn follow(sim: &mut SimWorld) -> BTreeMap<AgentId, (Vec<PlaceId>, SimTime)> {
    let mut seen: BTreeMap<AgentId, (Vec<PlaceId>, SimTime)> = BTreeMap::new();
    while !sim.departures().0.is_empty() {
        for (id, departure) in sim.departures().iter() {
            let (places, gone) = seen.entry(id).or_default();
            if places.last() != Some(&departure.place) {
                places.push(departure.place);
            }
            *gone = sim.now();
        }
        sim.step();
    }
    seen
}

/// Um 08:00 ist der Auszug ganz abgeschlossen. Danach geht der Bewohner von Ort zu Ort aus
/// der Wohnung bis zur Haltestelle, ohne wieder zum Haushalt oder Agenten zu werden.
#[test]
fn walks_from_the_flat_to_the_tram() {
    let registry = registry();
    let mut sim = mini(&registry);
    let (tenant, members) = evict(&mut sim, UNIT);
    sim.run_until(EIGHT, true);
    let id = at_home(&sim, &members);
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let home = sim.world().get::<Location>(entity).unwrap().place;
    let name = sim.world().get::<Identity>(entity).cloned();

    sim.step();
    assert_moved_out(&mut sim, tenant, &members);
    let departure = sim.departures().get(id).unwrap();
    assert_eq!((departure.place, &departure.identity), (home, &name));
    assert_eq!(departure.until, frist(&registry));
    let seen = follow(&mut sim);
    assert_moved_out(&mut sim, tenant, &members);

    assert_eq!(seen.keys().copied().collect::<Vec<_>>(), members);
    for (places, gone) in seen.values() {
        check_way(&sim, places);
        assert!(*gone < frist(&registry));
    }
}

/// Der Weg `places` beginnt in [`UNIT`], führt von Ort zu Ort und endet an der Haltestelle.
fn check_way(sim: &SimWorld, places: &[PlaceId]) {
    let index = sim.world().resource::<PlaceIndex>();
    let units: Vec<_> = places
        .iter()
        .map(|&p| index.meta(p).unwrap().unit_id.as_deref())
        .collect();
    assert_eq!(units[0], Some(UNIT));
    // Wer die Wohnung verlassen hat, kommt nicht zurück.
    let left = units.iter().position(|&u| u != Some(UNIT)).unwrap();
    assert!(units[left..].iter().all(|&u| u != Some(UNIT)), "{units:?}");
    for pair in places.windows(2) {
        assert!(index.edge_ticks(pair[0], pair[1]).is_some(), "{pair:?}");
    }
    // Mit der Ankunft an der Haltestelle ist er fort; dort sieht man ihn nicht mehr warten.
    let stop = place(sim, "tram_stop");
    let last = *places.last().unwrap();
    assert!(index.edge_ticks(last, stop).is_some(), "{places:?}");
}

/// Alle auf einmal: Wer im Viertel ist, geht los und kommt lange vor der Frist an. Kam die
/// Kündigung vorher, gehen alle von zu Hause. Kam sie erst am selben Tag, sind sie überall, und
/// wer schon draußen ist, geht nirgends mehr.
#[test]
fn everybody_reaches_the_tram_in_time() {
    let registry = registry();
    for (notice, from_home) in [(SimTime::ZERO, true), (SimTime::at(1, 0, 30), false)] {
        let mut sim = mini(&registry);
        sim.run_until(notice, true);
        evict_all(&mut sim);
        sim.run_until(EIGHT, true);
        let index = sim.world().resource::<PlaceIndex>();
        // Wer an der Haltestelle steht, steigt gleich ein.
        let stop = place(&sim, "tram_stop");
        let outside = |entity| {
            let place = sim.world().get::<Location>(entity).unwrap().place;
            place == stop || index.meta(place).unwrap().category == PlaceCategory::OutsideWorld
        };
        let agents = &sim.world().resource::<AgentIndex>().0;
        let away = agents.values().filter(|&&e| outside(e)).count();
        let all = agents.len();
        assert_eq!(away == 0, from_home, "{away} draußen");
        sim.step();
        assert_eq!(sim.agent_count(), 0);
        assert_eq!(sim.departures().0.len(), all - away);
        let seen = follow(&mut sim);
        let longest = seen.values().map(|(_, gone)| *gone - EIGHT).max().unwrap();
        println!(
            "längster Weg: {:.1} Spielminuten",
            longest as f64 / SimTime::TICKS_PER_MINUTE as f64
        );
        // Die Frist lässt mindestens doppelt so viel Zeit, wie der längste Weg braucht.
        assert!(EIGHT + 2 * longest <= frist(&registry), "{longest} Ticks");
    }
}

/// Ein versperrter Weg hält den Auszug nicht auf: Vertrag und Wohnung sind um 08:00 frei,
/// und bei der Frist ist jeder fort, mit und ohne Ereignissprung im selben Tick.
#[test]
fn a_blocked_way_ends_with_the_deadline() {
    let registry = registry();
    for locked in ["a_stairs_0", "tram_stop"] {
        let run = |fast: bool| {
            let mut sim = mini(&registry);
            let (tenant, members) = evict(&mut sim, UNIT);
            sim.run_until(EIGHT, fast);
            let id = at_home(&sim, &members);
            let door = place(&sim, locked);
            sim.set_place_locked(door, true);
            sim.run_until(EIGHT + 1, fast);
            assert_moved_out(&mut sim, tenant, &members);
            let mut hashes = Vec::new();
            let until = frist(&registry);
            for at in [SimTime::at(1, 8, 7), until] {
                sim.run_until(at, fast);
                let departure = sim.departures().get(id).unwrap();
                assert_eq!(departure.leg, None, "{locked}");
                hashes.push(sim.state_hash());
            }
            sim.run_until(until + 1, fast);
            assert_eq!(sim.departures().0.len(), 0, "{locked}");
            hashes.push(sim.state_hash());
            assert_moved_out(&mut sim, tenant, &members);
            hashes
        };
        assert_eq!(run(true), run(false), "{locked}");
    }
}

/// Geht das Treppenhaus zu, während er hinuntergeht, bleibt er oben. Ist es wieder
/// offen, geht er weiter.
#[test]
fn waits_at_a_locked_door_and_goes_on() {
    let registry = registry();
    let mut sim = mini(&registry);
    let (_, members) = evict(&mut sim, UNIT);
    let hall = place(&sim, "a_stairs_0");
    sim.run_until(EIGHT, true);
    let id = at_home(&sim, &members);
    let leg = |sim: &SimWorld| sim.departures().get(id).unwrap().leg;
    sim.step();
    while leg(&sim).unwrap().next != hall {
        sim.step();
    }
    let (above, arrival) = {
        let departure = sim.departures().get(id).unwrap();
        (departure.place, departure.leg.unwrap().arrival)
    };
    sim.set_place_locked(hall, true);
    sim.run_until(arrival + 1, true);
    let departure = sim.departures().get(id).unwrap();
    assert_eq!((departure.place, departure.leg), (above, None));
    sim.set_place_locked(hall, false);
    let retry = SimTime(arrival.ticks().next_multiple_of(SimTime::NEEDS_PERIOD));
    sim.run_until(retry + 1, true);
    assert_eq!(leg(&sim).unwrap().next, hall);
    let gone = follow(&mut sim)[&id].1;
    assert!(gone + 1 < frist(&registry), "kam nicht an");
}

/// Der Auszug aus Unzufriedenheit nimmt denselben Weg.
#[test]
fn tenants_who_gave_notice_walk_too() {
    let registry = registry();
    let mut sim = mini(&registry);
    let (tenant, members) = evict(&mut sim, UNIT);
    let contract = contract_id("mini", UNIT);
    let mut contracts = sim.world_mut().resource_mut::<Contracts>();
    let status = &mut contracts.active.get_mut(&contract).unwrap().status;
    let ContractStatus::Terminated { at, .. } = *status else {
        panic!("{status:?}");
    };
    *status = ContractStatus::NoticeByTenant {
        at,
        moves_out_at: EIGHT,
    };
    sim.run_until(EIGHT, true);
    sim.step();
    assert_moved_out(&mut sim, tenant, &members);
    assert!(sim.departures().0.keys().eq(&members));
    let seen = follow(&mut sim);
    assert!(seen.values().all(|(_, gone)| *gone < frist(&registry)));
}

/// Der Weg ändert sonst nichts: Sind alle fort, gleicht die Welt der, in der sie nach
/// einer Minute verschwanden. Mit und ohne Ereignissprung ist er derselbe.
#[test]
fn the_walk_changes_nothing_else() {
    let mut registry = registry();
    let run = |registry: &Registry, fast: bool| {
        let mut sim = mini(registry);
        for unit in [UNIT, "b_flat_5", "c_flat_2"] {
            evict(&mut sim, unit);
        }
        sim.run_until(EIGHT + 700, fast);
        let walking = (sim.departures().0.len(), sim.state_hash());
        let mut after = Vec::new();
        for hour in [10, 14, 23] {
            sim.run_until(SimTime::at(1, hour, 0), fast);
            after.push(sim.state_hash());
        }
        (walking, after)
    };
    let (walking, after) = run(&registry, true);
    assert!(walking.0 > 0, "niemand unterwegs");
    assert_eq!(run(&registry, false), (walking, after.clone()));
    registry.balance.rent.move_out_minutes = 1;
    let (gone, at_once) = run(&registry, true);
    assert_eq!(gone.0, 0);
    assert_eq!(at_once, after);
}

/// Mitten im Auszug gespeichert und geladen, geht es genauso weiter: unterwegs, vor einer
/// versperrten Tür und danach.
#[test]
fn saved_on_the_way_goes_on_the_same() {
    let registry = registry();
    let bytes = |sim: &SimWorld| rmp_serde::to_vec_named(&sim.snapshot()).unwrap();
    let mut sim = mini(&registry);
    evict_all(&mut sim);
    sim.run_until(EIGHT + 1, true);
    let stop = place(&sim, "tram_stop");
    let (mut walking, mut waiting) = (0, 0);
    let mut saves: Vec<(Vec<u8>, SimTime)> = Vec::new();
    for minute in 0..70 {
        sim.run_until(EIGHT + 1 + minute * 137, true);
        // Eine Weile ist die Haltestelle gesperrt.
        sim.set_place_locked(stop, (10..30).contains(&minute));
        let legs = sim.departures().0.values().map(|d| d.leg.is_some());
        walking += usize::from(legs.clone().any(|leg| leg));
        waiting += usize::from(legs.clone().any(|leg| !leg));
        if let Some((before, _)) = saves.last() {
            let state = rmp_serde::from_slice(before).unwrap();
            let (mut loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
            assert_eq!(report, crate::LoadReport::default());
            assert_eq!(bytes(&loaded), *before);
            loaded.run_until(sim.now(), minute % 2 == 0);
            loaded.set_place_locked(stop, (10..30).contains(&minute));
            assert_eq!(loaded.departures(), sim.departures(), "Schritt {minute}");
            assert_eq!(bytes(&loaded), bytes(&sim), "Schritt {minute}");
        }
        saves.push((bytes(&sim), sim.now()));
    }
    assert!(walking > 5 && waiting > 5, "{walking} und {waiting}");
    assert!(sim.departures().0.is_empty());
    // Einer von mitten drin bis zum Ende, falls ein Fehler erst später wirkt.
    let end = SimTime::at(1, 20, 0);
    let state = rmp_serde::from_slice(&saves[12].0).unwrap();
    let (mut loaded, _) = SimWorld::restore(state, &registry, None).unwrap();
    sim.run_until(end, true);
    loaded.run_until(saves[30].1, true);
    loaded.set_place_locked(stop, false);
    loaded.run_until(end, true);
    assert_eq!(loaded.state_hash(), sim.state_hash());
}
