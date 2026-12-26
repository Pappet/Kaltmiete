//! Jahreslauf mit gebrauchter Einrichtung (Issue #58, Notiz 0048): Der Lauf mit
//! Ereignissprung ergibt an jedem Tag denselben Zustand wie der Lauf Tick für Tick,
//! und es wird wirklich repariert. Die Erwartungen selbst prüft der Szenario-Schritt.
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test jahreslauf

use city_content::{Registry, ScenarioDef};
use city_core::SimTime;
use city_headless::{RunConfig, build_world, run};
use std::path::PathBuf;

/// Weniger behobene Mängel, und das Szenario wäre grün, ohne Reparaturen zu
/// prüfen. Gemessen sind es 15 bis 23 (72 Seeds).
const MIN_REPAIRS: u64 = 10;

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn worn_year_matches_the_run_without_event_skipping() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let file = root.join("scenarios/mini_56_tage_gebraucht.ron");
    let scenario = ScenarioDef::load(file).unwrap();
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);

    // `run` springt von Ereignis zu Ereignis.
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.days.len(), 56);
    let repaired = report.days.last().unwrap().maintenance.jobs_done;
    assert!(repaired >= MIN_REPAIRS, "nur {repaired} behobene Mängel");

    let (mut every_tick, _) = build_world(&config, &registry).unwrap();
    for day in &report.days {
        every_tick.run_until(SimTime::at(day.day, 0, 0), false);
        let hash = format!("{:016x}", every_tick.state_hash());
        assert_eq!(hash, day.hash, "Tag {}", day.day);
    }
}
