//! Mängel-Szenarien (Issue #54, Entwurf 2.7, 15.2): „Mängel, 7 Tage“ (drei
//! Ausfälle ab Start), „Mängel, 14 Tage“ (Ausfälle aus Würfen) und „Heizung
//! Reparatur“ erfüllen auf den Seeds 1–3 alle Erwartungen, „Reparaturzeit“
//! eingeschlossen. In „Mängel, 14 Tage“ führt der Zerfall im Lauf auf jedem
//! dieser Seeds zu mindestens einem Auftrag. „Wasserhahn Bäckerei“ (Issue
//! #189) läuft auf den Seeds 1–12: Nach der Reparatur im Personalraum kommt
//! der Handwerker wieder hinaus.
//!
//! Mit `debug_assertions` sind die Tests ignoriert (wie `ohne_geld`, O14). CI
//! führt sie im Job „Simulation“ als eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test maengel
//! Die Seeds 1–36 sind eine Messung (PR), kein Test.

use city_content::{Registry, ScenarioDef};
use city_headless::{Report, RunConfig, run};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn report(file: &str, seed: u64) -> Report {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root().join("scenarios").join(file)).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    run(&RunConfig::from_scenario(&scenario), &registry).unwrap()
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn maengel_scenarios_meet_expectations() {
    for seed in 1..=3 {
        for file in [
            "maengel_7_tage.ron",
            "maengel_14_tage.ron",
            "heizung_reparatur.ron",
        ] {
            let report = report(file, seed);
            assert!(
                report.violations.is_empty(),
                "{file}, Seed {seed}: {}",
                report.violations[0]
            );
            let last = &report.days.last().unwrap().maintenance;
            println!(
                "{file}, Seed {seed}: Ausfälle {:?}, Aufträge {}, erledigt {}, \
                 größte Reaktion {:?} min",
                last.failures, last.jobs_ordered, last.jobs_done, last.reaction_max_minutes
            );
            assert!(last.jobs_ordered >= 1, "{file}, Seed {seed}: kein Auftrag");
            if file == "maengel_7_tage.ron" {
                // Alle drei Startausfälle sind in der Woche behoben.
                assert_eq!(
                    (last.failures_total(), last.jobs_done, last.open_defects),
                    (3, 3, 0),
                    "Seed {seed}"
                );
            }
        }
    }
}

/// Meldet alle Seeds mit Verstößen auf einmal, nicht nur den ersten.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn craftsman_leaves_bakery_staff_room_after_repair() {
    let mut failed = Vec::new();
    for seed in 1..=12 {
        let report = report("wasserhahn_baeckerei.ron", seed);
        let last = &report.days.last().unwrap().maintenance;
        // Ohne Reparatur sagte der Lauf nichts aus.
        assert_eq!(
            (last.jobs_done, last.open_defects),
            (1, 0),
            "Seed {seed}: Hahn nicht repariert"
        );
        if let Some(first) = report.violations.first() {
            failed.push(format!(
                "Seed {seed}: {} Verstöße, zuerst: {first}",
                report.violations.len()
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
