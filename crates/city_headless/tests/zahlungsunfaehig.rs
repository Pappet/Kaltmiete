//! Szenario „Zahlungsunfähiger Mieter“ (Issue #55, Notiz 0031): Ein Haushalt
//! ohne Einkommen und ohne Wohnkostenanteil durchläuft Mahnung, zweite Mahnung,
//! Kündigung und Räumung mit den Fristen aus dem Plan, ohne vorher zu hungern.
//! Danach ist nichts von ihm übrig, und alle anderen zahlen weiter pünktlich.
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test zahlungsunfaehig

use city_content::{BandMetric, Expectation, Registry, ScenarioDef};
use city_core::{AgentId, ContractId, HouseholdId, Money, SimTime};
use city_headless::{RunConfig, run};
use city_sim::events::Calls;
use city_sim::goods::world_invariant_violations;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AccountId, Contract, DunningStage, EndCause, HouseholdMember, Households, Items, Joints,
    Queues, RentEvent, RentEventKind, Reservations, SimWorld,
};
use std::path::PathBuf;

/// Die Wohnung, die geräumt wird.
const UNIT: &str = "mini/a_flat_4";
/// Verträge in `mini` ohne den geräumten.
const OTHERS: usize = 12;
/// Zahltage (0-basiert), montags 08:00. Am letzten wird geräumt.
const PAYDAYS: [u64; 4] = [7, 14, 21, 28];
const EVICTION_DAY: u64 = 28;

const fn at_eight(day: u64) -> SimTime {
    SimTime::at(day, 8, 0)
}

/// Was der Report nicht zeigt, aus einem zweiten Lauf mit Sim-Zugriff.
struct Observed {
    /// Zustands-Hash um Mitternacht je Spieltag.
    hashes: Vec<String>,
    /// Alle Mietereignisse.
    events: Vec<RentEvent>,
    /// Der geräumte Vertrag beim Start und seine Mieter.
    contract: Contract,
    members: Vec<AgentId>,
    /// Kasse vor dem Tick 08:00 am Tag der Räumung.
    cash_before: Money,
}

fn members_of(sim: &SimWorld, household: HouseholdId) -> Vec<AgentId> {
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    let member = |entity| world.get::<HouseholdMember>(entity).map(|m| m.0);
    let of_household = index.iter().filter(|(_, e)| member(**e) == Some(household));
    of_household.map(|(&id, _)| id).collect()
}

/// Läuft im 5-Minuten-Raster und prüft den Zustand rund um die Räumung.
fn observe(registry: &Registry, config: &RunConfig, ctx: &str) -> Observed {
    let mut sim = SimWorld::new(config.seed, registry);
    for district in &config.districts {
        sim.populate_district(registry, district).unwrap();
    }
    let contracts = sim.contracts();
    assert_eq!(contracts.active.len(), OTHERS + 1, "{ctx}");
    let find = |c: &&Contract| c.unit.0 == UNIT;
    let contract = contracts.active.values().find(find).unwrap().clone();
    let cash = |sim: &SimWorld| {
        let account = AccountId::Household(contract.tenant);
        sim.ledger().balance(&account).unwrap()
    };
    // Vorbedingungen: Das Szenario greift.
    assert!(!contract.housing_benefit, "{ctx}");
    assert_eq!(cash(&sim), Money::ZERO, "{ctx}");
    let members = members_of(&sim, contract.tenant);
    assert_eq!(members.len(), 1, "{ctx}");

    let (mut hashes, mut events) = (Vec::new(), Vec::new());
    let mut cash_before = None;
    let (eviction, end) = (at_eight(EVICTION_DAY), SimTime::at(config.days, 0, 0));
    while sim.now() < end {
        let next = sim.now().ticks() + 5 * SimTime::TICKS_PER_MINUTE;
        sim.run_until(SimTime::from_ticks(next), true);
        sim.drain_task_events();
        events.extend(sim.drain_rent_events());
        if sim.now().tick_of_day() == 0 {
            hashes.push(format!("{:016x}", sim.state_hash()));
        }
        // `run_until` hält vor dem Tick des Ziels: Grundbedarf und Räumung
        // von 08:00 stehen noch aus.
        if sim.now() == eviction {
            assert!(sim.contracts().active.contains_key(&contract.id), "{ctx}");
            assert_eq!(members_of(&sim, contract.tenant), members, "{ctx}");
            cash_before = Some(cash(&sim));
        } else if sim.now() > eviction {
            assert_gone(&sim, &contract, &members, ctx);
        }
    }
    Observed {
        hashes,
        events,
        contract,
        members,
        cash_before: cash_before.unwrap(),
    }
}

/// Vom Haushalt ist nichts übrig; Geld und Ware bleiben erhalten.
fn assert_gone(sim: &SimWorld, contract: &Contract, members: &[AgentId], ctx: &str) {
    let ctx = format!("{ctx} um {}", sim.now());
    let world = sim.world();
    let account = AccountId::Household(contract.tenant);
    let items = world.resource::<Items>();
    let queues = world.resource::<Queues>();
    assert_eq!(members_of(sim, contract.tenant), [], "{ctx}");
    for &id in members {
        assert!(!world.resource::<AgentIndex>().0.contains_key(&id), "{ctx}");
        assert!(world.resource::<Reservations>().of(id).is_none(), "{ctx}");
        assert!(queues.queue_of(id).is_none(), "{ctx}");
        assert!(!world.resource::<Joints>().contains(id), "{ctx}");
        for (key, call) in world.resource::<Calls>().iter() {
            assert_ne!(call.recipient, Some(id), "{ctx}: {key:?}");
            assert!(!call.declined.contains(&id), "{ctx}: {key:?}");
        }
        assert_eq!(items.carried_by(id).count(), 0, "{ctx}");
    }
    assert!(
        items
            .iter()
            .all(|(_, i)| i.owner.as_ref() != Some(&account))
    );
    assert_eq!(world_invariant_violations(world), [""; 0], "{ctx}");
    let households = &world.resource::<Households>().0;
    assert!(!households.contains_key(&contract.tenant), "{ctx}");

    let contracts = sim.contracts();
    assert_eq!(contracts.active.len(), OTHERS, "{ctx}");
    assert!(!contracts.by_unit.contains_key(&contract.unit), "{ctx}");
    assert!(contracts.of_tenant(contract.tenant).is_none(), "{ctx}");
    let ended = &contracts.ended[&contract.id];
    let expected = Some((at_eight(EVICTION_DAY), EndCause::Eviction));
    assert_eq!((ended.ended, ended.arrears), (expected, Money::ZERO));
    let ledger = sim.ledger();
    for account in [&account, &contract.deposit_account()] {
        assert_eq!(ledger.balance(account), Some(Money::ZERO), "{ctx}");
    }
    assert_eq!(ledger.conservation_gap(), Money::ZERO, "{ctx}");
    for (good, _) in items.counters().created.keys() {
        assert_eq!(items.conservation_gap(good), 0, "{ctx}: {good}");
    }
}

/// Die Kette mit den Fristen aus dem Plan. Rechnet den Rückstand aus den
/// Ereignissen nach und liefert ihn zum Zeitpunkt der Räumung.
fn check_chain(events: &[RentEvent], id: ContractId, late_fee_percent: i64, ctx: &str) -> Money {
    let mut arrears = Money::ZERO;
    let mut chain = Vec::new();
    for event in events.iter().filter(|e| e.contract == id) {
        let after = match event.kind {
            RentEventKind::Charged {
                charge,
                paid,
                arrears: after,
            } => {
                chain.push((event.at, "Miete"));
                assert!(paid < charge.total(), "{ctx}: voll gezahlt");
                arrears = arrears + charge.total() - paid;
                after
            }
            RentEventKind::PaidLate {
                amount,
                arrears: after,
            } => {
                assert!(amount.is_positive(), "{ctx}");
                arrears -= amount;
                after
            }
            RentEventKind::Reminder { arrears: after } => {
                chain.push((event.at, "Mahnung"));
                after
            }
            RentEventKind::SecondReminder {
                arrears: after,
                fee,
            } => {
                chain.push((event.at, "zweite Mahnung"));
                assert!(fee.is_positive(), "{ctx}");
                assert_eq!(fee, arrears.percent(late_fee_percent), "{ctx}: Gebühr");
                arrears += fee;
                after
            }
            RentEventKind::Terminated {
                arrears: after,
                eviction_at,
            } => {
                chain.push((event.at, "Kündigung"));
                assert_eq!(eviction_at, at_eight(EVICTION_DAY), "{ctx}");
                after
            }
            RentEventKind::Ended {
                cause,
                arrears: before,
                ..
            } => {
                chain.push((event.at, "Räumung"));
                assert_eq!(cause, EndCause::Eviction, "{ctx}");
                before
            }
            // Unter anderem `Settled`: Der Rückstand war nie beglichen.
            ref other => panic!("{ctx}: unerwartet {other:?}"),
        };
        assert_eq!(after, arrears, "{ctx}: Rückstand nach {event:?}");
        assert!(arrears.is_positive(), "{ctx}: {event:?}");
    }
    assert_eq!(
        chain,
        [
            (at_eight(7), "Miete"),
            (at_eight(8), "Mahnung"),
            (at_eight(14), "zweite Mahnung"),
            (at_eight(14), "Miete"),
            (at_eight(21), "Kündigung"),
            (at_eight(21), "Miete"),
            (at_eight(28), "Räumung"),
        ],
        "{ctx}"
    );
    arrears
}

/// Content und Lauf des Szenarios mit `seed`.
fn load(seed: u64) -> (Registry, RunConfig) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let path = root.join("scenarios/zahlungsunfaehiger_mieter.ron");
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    let mut config = RunConfig::from_scenario(&scenario);
    assert_eq!(config.days, 30);
    // Die Räumung zählt als Räumung, nicht als Auszug (Issue #58).
    for (metric, count) in [(BandMetric::Evictions, 1), (BandMetric::TenantMoveOuts, 0)] {
        let (min, max) = (Some(count), Some(count));
        let band = Expectation::Band { metric, min, max };
        config.expectations.push(band);
    }
    (registry, config)
}

fn check_seed(seed: u64) {
    let ctx = format!("Seed {seed}");
    let (registry, config) = load(seed);
    let report = run(&config, &registry).unwrap();
    // Alle Erwartungen über 30 Tage, auch `CriticalNeeds`.
    let violations = report.violations.iter().map(ToString::to_string);
    let violations: Vec<String> = violations.collect();
    assert!(violations.is_empty(), "{ctx}: {}", violations.join("\n"));

    let seen = observe(&registry, &config, &ctx);
    let report_hashes: Vec<&str> = report.days.iter().map(|d| d.hash.as_str()).collect();
    assert_eq!(seen.hashes, report_hashes, "{ctx}: Hash je Tag");

    let rules = &registry.balance;
    let fee_percent = i64::from(rules.rent.late_fee_percent);
    let contract = &seen.contract;
    let arrears = check_chain(&seen.events, contract.id, fee_percent, &ctx);

    // Abrechnung: Die Kaution deckt den Rückstand oder einen Teil davon.
    let from_deposit = arrears.min(contract.deposit);
    let refund = contract.deposit - from_deposit;
    let written_off = arrears - from_deposit;
    let ended = seen.events.iter().rfind(|e| e.contract == contract.id);
    assert_eq!(
        ended.unwrap().kind,
        RentEventKind::Ended {
            cause: EndCause::Eviction,
            household: contract.tenant,
            members: seen.members.clone(),
            arrears,
            from_deposit,
            refund,
            written_off,
        },
        "{ctx}"
    );
    // Mit der Kasse geht der Grundbedarf, den der Wochentakt am selben Montag
    // noch vor der Räumung bucht.
    let basic_need = rules.money.social_benefit.basic_need_per_member;
    let moved = seen.cash_before + basic_need.times(seen.members.len() as u32) + refund;
    let outflow = |day: usize| report.days[day].money.outflows.get("wegzug").copied();
    println!(
        "{ctx}: Rückstand {arrears}, aus der Kaution {from_deposit}, erstattet {refund}, \
         abgeschrieben {written_off}, Wegzug {moved}"
    );

    for (day, metrics) in report.days.iter().enumerate() {
        let (rent, tag) = (&metrics.rent, format!("{ctx}, Tag {day}"));
        let (day, evicted) = (day as u64, day as u64 == EVICTION_DAY);
        assert_eq!(rent.evictions, u64::from(evicted), "{tag}");
        assert_eq!(rent.dissolutions, 0, "{tag}");
        assert_eq!(rent.vacant, if day < EVICTION_DAY { 1 } else { 2 }, "{tag}");
        let wegzug = outflow(day as usize).unwrap_or(Money::ZERO);
        assert_eq!(wegzug, if evicted { moved } else { Money::ZERO }, "{tag}");
        let lost = if evicted { written_off } else { Money::ZERO };
        assert_eq!(rent.written_off, lost, "{tag}");
        let stage = match day {
            0..=7 => Some(DunningStage::None),
            8..=13 => Some(DunningStage::Reminder),
            14..=20 => Some(DunningStage::SecondReminder),
            21..=27 => Some(DunningStage::Terminated),
            _ => None,
        };
        assert_eq!(
            rent.dunning.get(UNIT).copied(),
            stage.map(DunningStage::level)
        );
        // Alle anderen zahlen jede Miete voll am Fälligkeitstag.
        let payday = PAYDAYS.contains(&day);
        let others = if payday { OTHERS as u64 } else { 0 };
        let late = u64::from(payday && !evicted);
        assert_eq!((rent.on_time, rent.late), (others, late), "{tag}");
        let mut arrears = rent.arrears.iter().filter(|(unit, _)| *unit != UNIT);
        assert!(arrears.all(|(_, &a)| a == Money::ZERO), "{tag}");
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn insolvent_tenant_is_dunned_and_evicted() {
    for seed in 1..=3 {
        check_seed(seed);
    }
}

/// Voller Lauf (jeder Tick) und Ereignissprung gleichen sich im ganzen Viertel
/// über die Mahnkette bis nach der Räumung: Hash um Mitternacht, vor und nach
/// dem Miettakt und um 10:00, dazu alle Mietereignisse und Verträge.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn event_jump_equals_full_run_until_after_the_eviction() {
    let trace = |fast: bool| {
        let (registry, config) = load(1);
        let mut sim = SimWorld::new(config.seed, &registry);
        for district in &config.districts {
            sim.populate_district(&registry, district).unwrap();
        }
        let mut hashes = Vec::new();
        for day in 0..config.days {
            let eight = at_eight(day);
            for at in [
                SimTime::at(day, 0, 0),
                eight,
                eight + 1,
                SimTime::at(day, 10, 0),
            ] {
                sim.run_until(at, fast);
                sim.drain_task_events();
                hashes.push((at, sim.state_hash()));
            }
        }
        (hashes, sim.drain_rent_events(), sim.contracts().clone())
    };
    let (full, jump) = std::thread::scope(|s| {
        let full = s.spawn(|| trace(false));
        let jump = trace(true);
        (full.join().unwrap(), jump)
    });
    let differs = full.0.iter().zip(&jump.0).find(|(a, b)| a != b);
    assert_eq!(differs, None, "erste Abweichung");
    assert_eq!(full, jump);
    let ended: Vec<_> = full.2.ended.values().map(|c| c.ended).collect();
    assert_eq!(ended, [Some((at_eight(EVICTION_DAY), EndCause::Eviction))]);
}
