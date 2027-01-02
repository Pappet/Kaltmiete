//! Festhänger-Gate (Issue #121): „LOD 0, 3 Tage“ erfüllt auf den Seeds 1–3 alle
//! Erwartungen, und seine Kamerafahrt kommt an jedem Haus und Außenort vorbei.
//! An jedem Tagesende sind Körper da, sonst vergliche die Determinismus-Prüfung
//! nur, was auch LOD 2 rechnet.
//!
//! Der Lauf ist mit `debug_assertions` ignoriert. CI führt ihn im Job
//! „Simulation“ als eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test lod0_3_tage
//! Die Seeds 1–36 sind eine Messung (PR), kein Test.

use city_content::{Registry, ScenarioDef, ScenarioIntent};
use city_headless::{NavMode, RunConfig, run};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load() -> (Registry, ScenarioDef) {
    let registry = Registry::load_dir(root().join("content")).unwrap();
    let scenario = ScenarioDef::load(root().join("scenarios/lod0_3_tage.ron")).unwrap();
    (registry, scenario)
}

/// Je Haus mindestens ein Ort und jeder Außenort. Ein neues Haus fehlt hier
/// zuerst.
#[test]
fn kamerafahrt_kommt_ueberall_vorbei() {
    let (registry, scenario) = load();
    let layout = registry.district_layout(&scenario.district).unwrap();
    let geometry = city_graybox::registry_nav_geometry(&registry, &scenario.district).unwrap();
    // Haus, sonst der Außenort selbst.
    let spot = |place| {
        let building = &layout.place_meta(place).unwrap().building_id;
        let key = || layout.place_key(place).unwrap().to_owned();
        building.clone().unwrap_or_else(key)
    };
    let all: BTreeSet<String> = geometry.places.iter().map(|p| spot(p.place)).collect();
    let visited: BTreeSet<String> = (scenario.intents.iter())
        .filter_map(|i| match i {
            ScenarioIntent::Focus { place, .. } => Some(spot(layout.place_id(place).unwrap())),
            ScenarioIntent::TimeScale { .. }
            | ScenarioIntent::ReportDefect { .. }
            | ScenarioIntent::DecideRepair { .. }
            | ScenarioIntent::Choose { .. }
            | ScenarioIntent::Autopilot { .. }
            | ScenarioIntent::PayArrears { .. }
            | ScenarioIntent::AdvertiseFlat { .. }
            | ScenarioIntent::AnswerApplicant { .. }
            | ScenarioIntent::StandAt { .. }
            | ScenarioIntent::PayBill { .. } => None,
        })
        .collect();
    assert_eq!(visited, all);
    assert_eq!(all.len(), 17);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn lod0_scenario_meets_expectations() {
    let (mut registry, mut scenario) = load();
    scenario.apply(&mut registry).unwrap();
    for seed in 1..=3 {
        scenario.seed = seed;
        let plain = RunConfig::from_scenario(&scenario);
        let config = RunConfig {
            nav: NavMode::Grid,
            ..plain.clone()
        };
        let report = run(&config, &registry).unwrap();
        let plain = run(&plain, &registry).unwrap();
        for (d, plain) in report.days.iter().zip(&plain.days) {
            println!("Seed {seed}, Tag {}: {:?}", d.day, d.lod);
            assert!(d.lod.promotions > 0, "Seed {seed}, Tag {}", d.day);
            assert_eq!((d.lod.stuck, d.lod.displaced), (0, 0), "Seed {seed}");
            let what = "kein Körper im Hash";
            assert_ne!(d.hash, plain.hash, "Seed {seed}, Tag {}: {what}", d.day);
        }
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {}",
            report.violations[0]
        );
    }
}
