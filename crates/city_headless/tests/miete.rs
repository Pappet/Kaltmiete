//! Szenario „Mini-Viertel, zwei Zahltage“ (Issue #55, Notiz 0031): Mit dem
//! normalen Balancing zahlt jeder Haushalt jede Miete voll und pünktlich.
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test miete

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::Money;
use city_headless::{RunConfig, run};
use std::path::PathBuf;

/// NPC-Haushalte in `mini`, jeder mit Vertrag.
const CONTRACTS: u64 = 13;
/// Zahltage (0-basiert), montags 08:00.
const PAYDAYS: [u64; 2] = [7, 14];

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn every_rent_is_paid_in_full_and_on_time() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for seed in 1..=3 {
        let mut registry = Registry::load_dir(root.join("content")).unwrap();
        let mut scenario = ScenarioDef::load(root.join("scenarios/mini_14_tage.ron")).unwrap();
        scenario.seed = seed;
        scenario.apply(&mut registry).unwrap();
        assert!(scenario.expectations.contains(&Expectation::RentOnTime));
        let report = run(&RunConfig::from_scenario(&scenario), &registry).unwrap();
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {}",
            report.violations[0]
        );
        // Dass es Mieten gab, sagt die Erwartung nicht.
        for (day, metrics) in (0..).zip(&report.days) {
            let rent = &metrics.rent;
            let due = if PAYDAYS.contains(&day) { CONTRACTS } else { 0 };
            assert_eq!(
                (rent.charges, rent.on_time, rent.late, rent.reminders),
                (due, due, 0, 0),
                "Seed {seed}, Tag {day}"
            );
            assert_eq!(rent.paid.is_positive(), due > 0, "Seed {seed}, Tag {day}");
            assert_eq!(rent.arrears.len() as u64, CONTRACTS);
            assert!(rent.arrears.values().all(|&a| a == Money::ZERO));
        }
    }
}
