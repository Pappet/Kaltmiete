//! Der Morgen des Auszugs im Viertel `mini`. Der Weg danach steht in `departure/tests.rs`.

use super::*;
use crate::ai::Location;
use crate::business::{Businesses, open_at};
use crate::day_plan::{BlockKind, Role};
use crate::economy::{AccountId, Booking, BookingPurpose, Bookings};
use crate::population::object_id;
use crate::test_support::{place, registry};
use crate::world::SimWorld;
use city_content::Registry;
use city_core::Money;
use std::collections::BTreeMap;

const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const SEEDS: std::ops::RangeInclusive<u64> = 1..=8;

fn eight(day: u64) -> SimTime {
    SimTime::at(day, 8, 0)
}

fn mini(registry: &Registry, seed: u64) -> SimWorld {
    let mut sim = SimWorld::new(seed, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

fn with_role(sim: &SimWorld, role: &str) -> Vec<AgentId> {
    let agents = sim.world().resource::<AgentIndex>().0.iter();
    let has = |e: Entity| (sim.world().get::<Role>(e)).is_some_and(|r| r.role_id == role);
    agents
        .filter(|&(_, &e)| has(e))
        .map(|(&id, _)| id)
        .collect()
}

fn household(sim: &SimWorld, id: AgentId) -> HouseholdId {
    sim.world()
        .get::<HouseholdMember>(entity(sim, id))
        .unwrap()
        .0
}

fn members(sim: &SimWorld, household: HouseholdId) -> Vec<AgentId> {
    sim.world().resource::<Households>().0[&household]
        .members
        .clone()
}

/// Kündigt dem Haushalt von `id` zum Tag `day`.
fn evict(sim: &mut SimWorld, id: AgentId, day: u64) {
    let tenant = household(sim, id);
    let contract = sim.contracts().of_tenant(tenant).unwrap().id;
    assert!(sim.force_eviction_for_test(contract, eight(day)));
}

fn evict_role(sim: &mut SimWorld, role: &str, day: u64) -> Vec<AgentId> {
    let staff = with_role(sim, role);
    assert!(!staff.is_empty(), "{role}");
    for &id in &staff {
        evict(sim, id, day);
    }
    staff
}

fn unit_of(sim: &SimWorld, place: PlaceId) -> Option<String> {
    let meta = sim.world().resource::<PlaceIndex>().meta(place).cloned();
    meta.unwrap().unit_id
}

fn home_unit(sim: &SimWorld, id: AgentId) -> Option<String> {
    let home = sim.world().resource::<Households>().0[&household(sim, id)].home;
    unit_of(sim, home.unwrap())
}

fn here(sim: &SimWorld, id: AgentId) -> PlaceId {
    sim.world().get::<Location>(entity(sim, id)).unwrap().place
}

fn work_blocks(sim: &SimWorld, id: AgentId, day: u64) -> usize {
    let plans = sim.world().get::<DayPlans>(entity(sim, id)).unwrap();
    let blocks = &plans.for_day(day).unwrap().blocks;
    blocks.iter().filter(|b| b.kind == BlockKind::Work).count()
}

fn bytes(sim: &SimWorld) -> Vec<u8> {
    rmp_serde::to_vec_named(&sim.snapshot()).unwrap()
}

/// Läuft bis 08:00, prüft, dass alle in `leaving` zu Hause sind, und folgt ihnen von dort bis
/// zur Haltestelle.
fn leave_from_home(sim: &mut SimWorld, leaving: &[AgentId], day: u64, label: &str) {
    sim.run_until(eight(day), true);
    let units: BTreeMap<AgentId, _> = leaving.iter().map(|&i| (i, home_unit(sim, i))).collect();
    for (&id, unit) in &units {
        let place = here(sim, id);
        assert_eq!(unit_of(sim, place), *unit, "{label}: {id} ist an {place}");
    }
    sim.step();
    for (&id, unit) in &units {
        let departure = sim.departures().get(id).expect("unterwegs");
        assert_eq!(unit_of(sim, departure.place), *unit, "{label}: {id}");
    }
    let stop = place(sim, "tram_stop");
    let mut exits = BTreeMap::new();
    while !sim.departures().is_empty() {
        for (id, departure) in sim.departures().iter() {
            exits.extend(departure.leg.map(|leg| (id, (leg.exit, departure.until))));
        }
        sim.step();
    }
    for id in leaving {
        let (exit, until) = exits[id];
        assert_eq!(exit, stop, "{label}: {id}");
        assert!(sim.now() < until, "{label}: kam nicht an");
    }
}

/// Die Abnahme: Pendler, Bäcker, Verkäufer und Handwerker sind um 08:00 zu Hause, samt
/// Haushalt, und gehen von dort zur Haltestelle.
#[test]
fn everybody_leaves_from_home() {
    let registry = registry();
    for seed in SEEDS {
        for (role, day) in [
            ("commuter", 1),
            ("baker", 2),
            ("shopkeeper", 3),
            ("craftsman", 1),
        ] {
            let mut sim = mini(&registry, seed);
            let staff = evict_role(&mut sim, role, day);
            let mut leaving: Vec<_> = staff
                .iter()
                .flat_map(|&id| members(&sim, household(&sim, id)))
                .collect();
            leaving.sort_unstable();
            leaving.dedup();
            leave_from_home(&mut sim, &leaving, day, &format!("Seed {seed}, {role}"));
        }
    }
}

/// Alle zugleich, an einem Werktag und am Sonntag.
#[test]
fn all_at_once_leave_from_home() {
    let registry = registry();
    for seed in SEEDS {
        for day in [1, 6] {
            let mut sim = mini(&registry, seed);
            let all: Vec<_> = sim
                .world()
                .resource::<AgentIndex>()
                .0
                .keys()
                .copied()
                .collect();
            assert_eq!(all.len(), 30);
            for &id in &all {
                evict(&mut sim, id, day);
            }
            leave_from_home(&mut sim, &all, day, &format!("Seed {seed}, Tag {day}"));
            assert_eq!(sim.agent_count(), 0);
        }
    }
}

/// Zieht das ganze Personal eines Ladens aus, öffnet er an dem Tag mit Vertretung, so pünktlich
/// wie sonst. Die Kündigung darf auch erst nach der Planung für den Tag kommen.
#[test]
fn the_shop_opens_with_a_substitute() {
    let registry = registry();
    for (role, shop, opens) in [("baker", "bakery", 7), ("shopkeeper", "kiosk", 8)] {
        for notice in [SimTime::ZERO, SimTime::at(0, 14, 3)] {
            let mut sim = mini(&registry, 1);
            sim.run_until(notice, true);
            let staff = evict_role(&mut sim, role, 1);
            let account = AccountId::business("mini", shop);
            sim.run_until(SimTime::at(0, 23, 0), true);
            for &id in &staff {
                assert_eq!(work_blocks(&sim, id, 1), 0);
            }
            let state = &sim.world().resource::<Businesses>().by_account[&account];
            let day = &state.days[&1];
            let duty: Vec<AgentId> = day.duty.keys().copied().collect();
            assert_eq!(duty.len(), 1, "{shop}: eine Aushilfe");
            assert!(!staff.contains(&duty[0]));
            assert_eq!(sim.substitute_role(duty[0]), Some(role));
            assert_eq!(state.counters.closed_days, 0);
            let rooms: Vec<PlaceId> = day.windows.keys().copied().collect();
            // Kundschaft wird auch nach dem Auszug bis zum Abend bedient.
            for at in [SimTime::at(1, opens, 15), eight(1) + 10 * MINUTE] {
                sim.run_until(at, true);
                let open = rooms.iter().any(|&room| open_at(sim.world(), room, at));
                assert!(open, "{shop} um {at}, Kündigung {notice}");
            }
            assert_eq!(sim.business_closed_on(&account, 1), Some(false));
            assert_eq!(sim.business_closed_on(&account, 2), Some(false));
        }
    }
}

/// Zieht nur einer von zweien aus, öffnet der andere, und niemand springt ein. Wer selbst
/// auszieht, wird an dem Tag nirgends Aushilfe.
#[test]
fn only_those_who_stay_work() {
    let registry = registry();
    let mut sim = mini(&registry, 1);
    let first = with_role(&sim, "shopkeeper")[0];
    evict(&mut sim, first, 1);
    sim.run_until(SimTime::at(1, 9, 0), true);
    let substitutes = |sim: &SimWorld| {
        let state = &sim.world().resource::<Businesses>().substitutes;
        state.active.keys().copied().collect::<Vec<_>>()
    };
    assert!(substitutes(&sim).is_empty());
    let kiosk = AccountId::business("mini", "kiosk");
    assert_eq!(sim.business_closed_on(&kiosk, 1), Some(false));

    // Alle Arbeitslosen bis auf einen ziehen mit aus: Der eine kommt.
    let mut sim = mini(&registry, 1);
    evict_role(&mut sim, "shopkeeper", 1);
    let gone = with_role(&sim, "shopkeeper");
    let (leaving, staying): (Vec<_>, Vec<_>) = {
        let unemployed = with_role(&sim, "unemployed");
        let last = household(&sim, *unemployed.last().unwrap());
        (unemployed.into_iter()).partition(|&id| household(&sim, id) != last)
    };
    for &id in &leaving {
        evict(&mut sim, id, 1);
    }
    assert!(!leaving.is_empty() && !gone.is_empty());
    sim.run_until(SimTime::at(0, 23, 0), true);
    let active = substitutes(&sim);
    assert_eq!(active.len(), 1);
    assert!(staying.contains(&active[0]), "{active:?} aus {staying:?}");
}

/// Der Handwerker bekommt an dem Morgen keinen Auftrag, und keiner bleibt an ihm hängen:
/// Am Tag darauf übernimmt ein auswärtiger Betrieb.
#[test]
fn the_craftsman_gets_no_job_that_morning() {
    let registry = registry();
    let mut sim = mini(&registry, 1);
    let [craftsman] = evict_role(&mut sim, "craftsman", 2)[..] else {
        panic!("ein Handwerker");
    };
    sim.run_until(SimTime::at(1, 18, 0), true);
    let object = object_id("mini", "b_flat_1_radiator");
    assert!(sim.fail_object_for_test(object));
    while sim.now() < eight(2) {
        sim.run_until(sim.now() + 5 * MINUTE, true);
        if sim.now().day() == 2 && sim.now() <= eight(2) {
            let job = sim.craft_jobs().by_agent.get(&craftsman);
            assert_eq!(job, None, "{}", sim.now());
        }
    }
    sim.run_until(SimTime::at(6, 0, 0), true);
    let broken = sim.defects().open.values().any(|d| d.object == object);
    assert!(!broken, "nach vier Tagen noch kaputt");
}

/// Kam die Kündigung erst am selben Tag, arbeitet er wie immer und geht von dort los.
#[test]
fn notice_on_the_same_day_changes_nothing() {
    let registry = registry();
    let mut sim = mini(&registry, 1);
    sim.run_until(SimTime::at(1, 1, 0), true);
    let baker = with_role(&sim, "baker")[0];
    evict(&mut sim, baker, 1);
    assert_eq!(work_blocks(&sim, baker, 1), 1);
    sim.run_until(eight(1), true);
    assert_ne!(unit_of(&sim, here(&sim, baker)), home_unit(&sim, baker));
    sim.step();
    assert!(sim.departures().get(baker).is_some());
}

/// Zahlen hält die Räumung eines Bewohners auch im letzten Moment nicht auf (Notiz 0031): Er
/// geht trotzdem, und zwar von zu Hause.
#[test]
fn paying_at_the_last_moment_does_not_send_him_to_work() {
    let registry = registry();
    let mut sim = mini(&registry, 1);
    let baker = with_role(&sim, "baker")[0];
    let tenant = household(&sim, baker);
    let contract = contract_of(&sim, tenant);
    evict(&mut sim, baker, 1);
    sim.run_until(SimTime::at(1, 7, 55), true);
    let contracts = sim.world_mut().resource_mut::<Contracts>().into_inner();
    contracts.active.get_mut(&contract).unwrap().arrears = Money(5_000);
    let now = sim.now();
    let paid = super::super::pay_by_hand(sim.world_mut(), tenant, Money(5_000), now);
    assert_eq!(paid, Some((Money(5_000), Money::ZERO)));
    let leaving = members(&sim, tenant);
    leave_from_home(&mut sim, &leaving, 1, "bezahlt");
}

fn contract_of(sim: &SimWorld, tenant: HouseholdId) -> ContractId {
    sim.contracts().of_tenant(tenant).unwrap().id
}

/// Entfällt die Räumung am Vortag, ist von der Regel nichts übrig: Sie gilt nur mit dem
/// Vertrag, der sie begründet.
#[test]
fn follows_the_contract_only() {
    let registry = registry();
    let mut sim = mini(&registry, 1);
    let baker = with_role(&sim, "baker")[0];
    evict(&mut sim, baker, 1);
    let e = entity(&sim, baker);
    assert!(moves_on(sim.world(), e, 1) && !moves_on(sim.world(), e, 2));
    let contract = contract_of(&sim, household(&sim, baker));
    let contracts = sim.world_mut().resource_mut::<Contracts>().into_inner();
    contracts.active.get_mut(&contract).unwrap().status = ContractStatus::Active;
    assert_eq!(moving_at(sim.world(), e), None);
    sim.run_until(SimTime::at(1, 7, 0), true);
    assert_eq!(work_blocks(&sim, baker, 1), 1);
    assert_ne!(unit_of(&sim, here(&sim, baker)), home_unit(&sim, baker));
}

/// Der Lohn der Woche davor kommt wie immer, auch wenn er am Zahltag um 08:00 auszieht.
#[test]
fn last_wage_is_paid_in_full() {
    let registry = registry();
    let wages = |evicted: bool| -> Vec<Booking> {
        let mut sim = mini(&registry, 1);
        let baker = with_role(&sim, "baker")[0];
        if evicted {
            evict(&mut sim, baker, 7);
        }
        sim.run_until(eight(7) + 1, true);
        let log = sim.world().resource::<Bookings>().iter();
        log.filter(|b| b.purpose == BookingPurpose::Wage(baker))
            .cloned()
            .collect()
    };
    assert!(!wages(false).is_empty());
    assert_eq!(wages(true), wages(false));
}

/// Mit und ohne Ereignissprung dasselbe, und an dem Morgen gespeichert und geladen geht es
/// bitgleich weiter.
#[test]
fn same_with_event_jumps_and_after_loading() {
    let registry = registry();
    let start = || {
        let mut sim = mini(&registry, 3);
        for role in ["baker", "craftsman", "shopkeeper"] {
            evict_role(&mut sim, role, 1);
        }
        sim
    };
    let (mut fast, mut full) = (start(), start());
    let end = SimTime::at(1, 12, 0);
    for (hour, minute) in [(0, 1), (4, 30), (6, 13), (7, 41), (7, 59), (8, 3)] {
        let at = SimTime::at(1, hour, minute);
        fast.run_until(at, true);
        full.run_until(at, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "{at}");
        let saved = bytes(&fast);
        let state = rmp_serde::from_slice(&saved).unwrap();
        let (mut loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
        assert_eq!(report, crate::LoadReport::default());
        assert!(bytes(&loaded) == saved, "{at}");
        loaded.run_until(end, true);
        let mut on = start();
        on.run_until(end, true);
        assert_eq!(loaded.state_hash(), on.state_hash(), "{at}");
    }
}

/// Ohne Kündigung gilt nichts davon, und der Spieler ist ausgenommen, auch im Autopilot.
#[test]
fn the_player_is_not_held() {
    use crate::player::tests::START;
    use city_content::{PlayerStartDef, StartDunning};
    let registry = crate::player::tests::registry();
    let mut sim = mini(&registry, 1);
    let start = PlayerStartDef {
        arrears: Some(Money(37_896)),
        dunning: Some(StartDunning::Terminated),
        ..START
    };
    let id = sim
        .run_to_entry(&registry, "mini", &start, SimTime::at(27, 10, 0), |_| {})
        .unwrap();
    let contract = sim.contracts().of_tenant(household(&sim, id)).unwrap();
    assert_eq!(contract.status.moving_day(), Some(28));
    assert_eq!(moving_at(sim.world(), entity(&sim, id)), None);
    for &e in sim.world().resource::<AgentIndex>().0.values() {
        assert_eq!(moving_at(sim.world(), e), None);
    }
}
