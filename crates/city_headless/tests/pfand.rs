//! Szenario „Flaschensammler, 7 Tage“ (Issue #79, Notiz 0046): Ein Bewohner lebt
//! eine Woche lang auch vom Pfand. Er sucht jeden Außenbereich ab und bekommt fast
//! täglich genau den Pfandwert dessen, was er zurückbringt.
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test pfand

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{HouseholdId, Money, SimTime};
use city_headless::{Report, RunConfig, build_world, run};
use city_sim::business::Businesses;
use city_sim::goods::empties::EmptiesEventKind;
use city_sim::{AccountId, BookingPurpose, Households, Party, PlaceIndex, SimWorld};
use std::collections::BTreeSet;
use std::path::PathBuf;

const UNIT: &str = "a_flat_4";
const KIOSK: &str = "mini/kiosk";
/// Öffentliche Außenbereiche in `mini`.
const ZONES: usize = 11;

/// Was der Report nicht zeigt, aus einem zweiten Lauf mit Sim-Zugriff.
#[derive(Default)]
struct Observed {
    /// Zustands-Hash um Mitternacht je Spieltag.
    hashes: Vec<String>,
    /// Auszahlungen an den Sammler: Zeit, gebuchter Betrag, Pfandwert.
    payouts: Vec<(SimTime, Money, Money)>,
    /// Buchungen „Pfand“ an seinen Haushalt: Zeit, Zahler, Betrag.
    bookings: Vec<(SimTime, Party, Money)>,
    /// Orte, an denen er `area.collect_deposit` beendet hat.
    zones: BTreeSet<String>,
    /// Auszahlungen an alle im Viertel, zusammen.
    paid_out: Money,
    /// Pfandwert aller Stücke, die der Automat angenommen hat.
    accepted: Money,
}

fn home(sim: &SimWorld) -> HouseholdId {
    let households = &sim.world().resource::<Households>().0;
    let home = households.values().find(|h| h.unit == UNIT).unwrap();
    assert_eq!(home.members.len(), 1);
    home.id
}

fn observe(registry: &Registry, config: &RunConfig) -> Observed {
    let (mut sim, _) = build_world(config, registry).unwrap();
    let household = home(&sim);
    let collector = sim.world().resource::<Households>().0[&household].members[0];
    let own = AccountId::Household(household);
    let mut seen = Observed::default();
    for hour in 1..=config.days * 24 {
        sim.run_until(SimTime::from_ticks(hour * SimTime::TICKS_PER_HOUR), true);
        for event in sim.drain_empties_events() {
            if let EmptiesEventKind::PaidOut { amount, .. } = event.kind {
                seen.paid_out += amount;
            }
            match event.kind {
                EmptiesEventKind::PaidOut {
                    agent,
                    household,
                    amount,
                    value,
                    ..
                } if agent == collector => {
                    assert_eq!(household, own);
                    seen.payouts.push((event.at, amount, value));
                }
                EmptiesEventKind::Collected { agent, place, .. } if agent == collector => {
                    let places = sim.world().resource::<PlaceIndex>();
                    seen.zones.insert(places.meta(place).unwrap().key.clone());
                }
                _ => {}
            }
        }
        for booking in sim.drain_bookings() {
            if booking.purpose == BookingPurpose::DepositPayout
                && booking.to == Party::Account(own.clone())
            {
                assert_eq!(booking.result, Ok(()));
                let row = (booking.at, booking.from, booking.amount);
                seen.bookings.push(row);
            }
        }
        if sim.now().tick_of_day() == 0 {
            seen.hashes.push(format!("{:016x}", sim.state_hash()));
        }
    }
    let businesses = &sim.world().resource::<Businesses>().by_account;
    let kiosk = &businesses[&AccountId::business("mini", "kiosk")];
    seen.accepted = kiosk.counters.deposit.accepted;
    seen
}

fn check(report: &Report, seen: &Observed, ctx: &str) {
    if let Some(first) = report.violations.first() {
        panic!("{ctx}: {first}");
    }
    let hashes: Vec<&str> = report.days.iter().map(|d| &*d.hash).collect();
    assert_eq!(seen.hashes, hashes, "{ctx}: anderer Lauf");

    // Offen von Montag bis Samstag; Pfand gibt es an fünf dieser Tage.
    let deposit = |day: usize| &report.days[day].deposit;
    let open: Vec<usize> = (0..7).filter(|&d| deposit(d).is_open_day()).collect();
    assert_eq!(open, [0, 1, 2, 3, 4, 5], "{ctx}");
    let paid: BTreeSet<usize> = seen
        .payouts
        .iter()
        .map(|p| usize::try_from(p.0.day()).unwrap())
        .collect();
    assert!(paid.len() >= 5, "{ctx}: Auszahlungen nur an {paid:?}");

    // Jede Auszahlung ist eine Buchung vom Kiosk an seinen Haushalt, auf den
    // Cent der Pfandwert.
    let kiosk = Party::Account(AccountId::business("mini", "kiosk"));
    let mut total = Money::ZERO;
    let mut expected = Vec::new();
    for &(at, amount, value) in &seen.payouts {
        assert!(amount.is_positive(), "{ctx}, {at}");
        assert_eq!(amount, value, "{ctx}, {at}");
        expected.push((at, kiosk.clone(), value));
        total += amount;
    }
    assert_eq!(seen.bookings, expected, "{ctx}");
    // Der Zähler des Automaten kommt aus den Stücken, nicht aus der Buchung.
    assert_eq!(seen.paid_out, seen.accepted, "{ctx}");

    // Der Report nennt denselben Ertrag; im Band prüft ihn die Erwartung.
    let [week] = &report.collector_weeks[..] else {
        panic!("{ctx}: {:?}", report.collector_weeks);
    };
    assert_eq!((week.week, week.paid_out), (1, total), "{ctx}");
    assert!(week.per_hour.is_some_and(Money::is_positive), "{ctx}");

    for day in &report.days {
        let kiosk = &day.deposit.businesses[KIOSK];
        assert_eq!(kiosk.machine_full_minutes, 0, "{ctx}, Tag {}", day.day);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn collector_lives_on_deposits_for_a_week() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for seed in 1..=3 {
        let ctx = format!("Seed {seed}");
        let mut registry = Registry::load_dir(root.join("content")).unwrap();
        let mut scenario = ScenarioDef::load(root.join("scenarios/pfand_7_tage.ron")).unwrap();
        scenario.seed = seed;
        scenario.apply(&mut registry).unwrap();
        for required in [
            Expectation::MoneyConservation,
            Expectation::ItemConservation,
            Expectation::DepositBacked,
            Expectation::CollectorIncome {
                min: Money::from_euros(20),
                max: Money::from_euros(75),
            },
        ] {
            assert!(scenario.expectations.contains(&required), "{required:?}");
        }
        let config = RunConfig::from_scenario(&scenario);
        let seen = observe(&registry, &config);
        check(&run(&config, &registry).unwrap(), &seen, &ctx);

        let (sim, _) = build_world(&config, &registry).unwrap();
        assert_eq!(seen.zones, public_zones(&registry, &sim), "{ctx}");
    }
}

/// Alle Orte mit einem Außenbereich zum Absuchen.
fn public_zones(registry: &Registry, sim: &SimWorld) -> BTreeSet<String> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    let layout = registry.district_layout("mini").unwrap();
    let areas = layout.placed_objects().iter();
    let areas = areas.filter(|o| {
        let object_type = &registry.objects[&o.object_type];
        object_type.tags.iter().any(|t| t == "public_outdoor")
    });
    let zones: BTreeSet<String> = areas
        .map(|o| places.meta(o.place).unwrap().key.clone())
        .collect();
    assert_eq!(zones.len(), ZONES);
    zones
}
