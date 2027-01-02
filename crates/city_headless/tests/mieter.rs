//! Mieter im Haus des Spielers (5.5, Notiz 0100) auf den Seeds 1–5, sechs Wochen nach dem Kauf
//! von Haus C: In zwei Wohnungen geht etwas kaputt.
//!
//! - **Vernachlässigt:** Er tut nichts. Beide Mieter zahlen erst weniger, warnen, kündigen und
//!   ziehen aus, je Schritt ein Brief.
//! - **Gepflegt:** Der Autopilot ruft den Handwerker. Beide bleiben und zahlen voll.
//!
//! In beiden Fällen senkt nur die Miete, die wirklich ankam, seine Sozialleistung (Notiz 0099).
//!
//! Die Szenarien dazu prüft `hauspflege` (Notiz 0103). Mit `debug_assertions` ignoriert; CI führt den Test im
//! Release aus:
//!   cargo test --release -p city_headless --test mieter -- --nocapture

use city_content::{Registry, ScenarioDef, ScenarioIntent};
use city_core::{Money, SimTime};
use city_headless::{RunConfig, build_world};
use city_sim::economy::{BookingPurpose, Party};
use city_sim::player::MessageKind;
use city_sim::{AccountId, SimWorld, object_id};
use std::collections::BTreeMap;
use std::path::PathBuf;

const SEEDS: std::ops::RangeInclusive<u64> = 1..=5;
const FLATS: [&str; 2] = ["mini/c_flat_1", "mini/c_flat_2"];
const BROKEN: [&str; 2] = ["c_flat_1_radiator", "c_flat_2_stove"];
/// Mittwoch nach dem Kauf.
const BREAKS: SimTime = SimTime::at(2, 12, 0);
const DAYS: u64 = 44;
/// 144 € kalt und 24 € Nebenkosten je Woche, zwei Wochen Kaution.
const RENT: Money = Money(16_800);
const DEPOSIT: Money = Money(28_800);
/// Sozialleistung je Woche ohne jedes Einkommen.
const NEED: Money = Money(15_000);

/// `hauskauf_29_tage` ab dem Kauf; `cares`: Danach läuft der Autopilot.
fn world(seed: u64, cares: bool) -> SimWorld {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/hauskauf_29_tage.ron")).unwrap();
    scenario.seed = seed;
    scenario.days = DAYS;
    // Genug für Raten, Steuer und eigene Miete: Es geht um die Mieter.
    let player = scenario.player.as_mut().unwrap();
    player.balance = Some(Money::from_euros(3_000));
    // Lohn zählte gegen die Sozialleistung mit.
    player.no_openings = true;
    if !cares {
        let autopilot = |i: &ScenarioIntent| matches!(i, ScenarioIntent::Autopilot { .. });
        scenario.intents.retain(|i| !autopilot(i));
    }
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.run_until(BREAKS, true);
    assert!(sim.player_house().is_some(), "Seed {seed}: nicht gekauft");
    for object in BROKEN {
        assert!(sim.fail_object_for_test(object_id("mini", object)));
    }
    sim
}

/// Die Briefe über `flat`, mit Zeit und Schritt.
fn letters(sim: &SimWorld, flat: &str) -> Vec<(SimTime, &'static str)> {
    let step = |kind: &MessageKind| match kind {
        MessageKind::RentReduced { unit, .. } => Some((unit.clone(), "mindert")),
        MessageKind::TenantUnhappy { unit, .. } => Some((unit.clone(), "warnt")),
        MessageKind::TenantLeaves { unit, .. } => Some((unit.clone(), "kündigt")),
        MessageKind::TenantMovedOut { unit, .. } => Some((unit.clone(), "ist weg")),
        _ => None,
    };
    let all = sim.player_messages();
    all.filter_map(|m| {
        step(&m.kind)
            .filter(|(unit, _)| unit == flat)
            .map(|(_, s)| (m.at, s))
    })
    .collect()
}

/// Läuft bis zum Ende und liefert je Wohnung die Mieten an den Spieler und die erstatteten
/// Kautionen.
fn finish(sim: &mut SimWorld) -> (BTreeMap<String, Vec<Money>>, Vec<Money>) {
    let units: BTreeMap<_, _> = (sim.contracts().active.values())
        .map(|c| (c.id, c.unit.0.clone()))
        .collect();
    let me = Party::Account(AccountId::Household(sim.player_household().unwrap()));
    sim.drain_bookings();
    let (mut rents, mut refunds) = (BTreeMap::<String, Vec<Money>>::new(), Vec::new());
    // Je Woche ab Montag 08:00: Sozialleistung, und was vom Haus blieb.
    let mut weeks = BTreeMap::<u64, (Money, Money)>::new();
    while sim.now() < SimTime::at(DAYS, 0, 0) {
        sim.run_until(sim.now() + SimTime::TICKS_PER_DAY / 2, true);
        for booking in sim.drain_bookings().iter().filter(|b| b.result.is_ok()) {
            let received = booking.to == me;
            let (benefit, kept) = weeks.entry(booking.at.day() / 7).or_default();
            match &booking.purpose {
                BookingPurpose::SocialBenefit if received => *benefit += booking.amount,
                BookingPurpose::Rent { .. } if received => *kept += booking.amount,
                BookingPurpose::Utilities { .. }
                | BookingPurpose::PropertyTax
                | BookingPurpose::HouseRate
                    if booking.from == me =>
                {
                    *kept -= booking.amount;
                }
                _ => {}
            }
            match &booking.purpose {
                BookingPurpose::Rent { contract, .. } if booking.to == me => {
                    rents
                        .entry(units[contract].clone())
                        .or_default()
                        .push(booking.amount);
                }
                BookingPurpose::RentDepositRefund { contract }
                    if FLATS.contains(&&*units[contract]) =>
                {
                    refunds.push(booking.amount);
                }
                _ => {}
            }
        }
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    }
    for (week, (benefit, _)) in weeks.iter().skip_while(|(week, _)| **week == 0) {
        let kept = weeks
            .get(&(week - 1))
            .map_or(Money::ZERO, |(_, kept)| *kept);
        let want = (NEED - kept.max(Money::ZERO)).max(Money::ZERO);
        assert_eq!(*benefit, want, "Sozialleistung, Woche {week}");
    }
    (rents, refunds)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn vernachlaessigt_ziehen_sie_aus() {
    for seed in SEEDS {
        let mut sim = world(seed, false);
        let (rents, refunds) = finish(&mut sim);
        for flat in FLATS {
            let letters = letters(&sim, flat);
            println!(
                "Seed {seed}, {flat}: {letters:?}, Mieten {:?}",
                rents.get(flat)
            );
            let steps: Vec<_> = letters.iter().map(|&(_, step)| step).collect();
            let mut sorted = steps.clone();
            sorted.sort_unstable();
            assert_eq!(
                sorted,
                ["ist weg", "kündigt", "mindert", "warnt"],
                "Seed {seed}"
            );
            let at = |wanted| letters.iter().find(|(_, step)| *step == wanted).unwrap().0;
            assert!(at("mindert") < at("kündigt") && at("warnt") < at("kündigt"));
            assert!(at("kündigt") < at("ist weg"));
            assert!(rents[flat].iter().all(|&rent| rent < RENT), "{rents:?}");
        }
        assert!(sim.player_tenants().is_empty());
        assert_eq!(refunds, [DEPOSIT; 2], "Seed {seed}");
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn gepflegt_bleiben_sie() {
    for seed in SEEDS {
        let mut sim = world(seed, true);
        let (rents, refunds) = finish(&mut sim);
        for flat in FLATS {
            assert_eq!(letters(&sim, flat), [], "Seed {seed}, {flat}");
            assert_eq!(rents[flat], [RENT; 6], "Seed {seed}, {flat}");
        }
        assert_eq!(sim.player_tenants().len(), 2);
        assert_eq!(refunds, []);
        assert!(sim.player_house_defects().is_empty());
    }
}
