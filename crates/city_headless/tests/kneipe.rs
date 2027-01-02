//! Kneipe über vier Wochen (Notiz 0107): Gäste kommen an jedem offenen Abend, es gibt auch ohne
//! Alkohol etwas, und ein Kater ist selten und kostet weder Schicht noch Lohn.
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als eigenen
//! Release-Schritt aus:
//!   cargo test --release -p city_headless --test kneipe -- --nocapture

use city_content::{ObjectOverride, Registry, ScenarioDef};
use city_core::SimTime;
use city_headless::{Report, RunConfig, build_world, run};
use std::path::PathBuf;

const PUB: &str = "mini/pub";

fn setup(seed: u64, cold: bool) -> (Registry, RunConfig) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/kneipe_28_tage.ron")).unwrap();
    scenario.seed = seed;
    if cold {
        for radiator in ["a_flat_5_radiator", "b_flat_4_radiator"] {
            let broken = ObjectOverride {
                broken: Some(true),
                ..ObjectOverride::default()
            };
            scenario.objects.insert(radiator.into(), broken);
        }
        for owner in ["landlord_a", "landlord_b"] {
            scenario.owners.insert(owner.into(), "nie".into());
        }
    }
    scenario.apply(&mut registry).unwrap();
    (registry, RunConfig::from_scenario(&scenario))
}

fn report(seed: u64, cold: bool) -> Report {
    let (registry, config) = setup(seed, cold);
    run(&config, &registry).unwrap()
}

/// Montag ist Ruhetag.
fn is_open(day: u64) -> bool {
    day % 7 != 1
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn gaeste_kommen_und_ein_kater_bleibt_selten() {
    let mut hangovers = 0;
    for seed in 1..=3 {
        let report = report(seed, false);
        let broken: Vec<String> = report.violations.iter().map(ToString::to_string).collect();
        assert!(broken.is_empty(), "Seed {seed}: {broken:?}");
        let (mut visits, mut cases) = (0, 0);
        for day in &report.days {
            let name = format!("Seed {seed}, Tag {}", day.day);
            if is_open(day.day) {
                assert!(day.pub_visits >= 5, "{name}: {}", day.pub_visits);
                assert!(!day.businesses[PUB].closed_today, "{name}");
            } else {
                assert_eq!(day.pub_visits, 0, "{name}");
            }
            visits += day.pub_visits;
            let started = day.status.started.get("hangover").copied().unwrap_or(0);
            // Nie liegt das halbe Viertel flach.
            assert!(started <= 4, "{name}: {started} Kater");
            cases += started;
            // Krankmeldung und Lohnausfall gibt es nur durch eine Erkältung, und hier wird niemand krank.
            assert!(day.status.sick_shifts.is_empty(), "{name}");
            assert_eq!(day.status.lost_wages.cents(), 0, "{name}");
        }
        let longest = report.days.last().unwrap().status.max_hours.get("hangover");
        assert!(
            longest.is_none_or(|h| *h <= 12.5),
            "Seed {seed}: {longest:?} h"
        );
        println!("Seed {seed}: {visits} Besuche, {cases} Kater, längster {longest:?} h");
        assert!(visits >= 24 * 12, "Seed {seed}: {visits}");
        // Höchstens einer je Bewohner im Monat, im Mittel viel weniger.
        assert!(cases <= 30, "Seed {seed}: {cases}");
        hangovers += cases;
    }
    assert!(hangovers > 0, "nie ein Kater: der Lauf prüfte ihn nicht");
}

/// Beide Angestellten frieren, werden krank und ziehen weg. Die Kneipe öffnet trotzdem.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn kneipe_oeffnet_ohne_stammpersonal() {
    for seed in 1..=3 {
        let report = report(seed, true);
        let mut shifts = 0;
        for day in report.days.iter().filter(|d| is_open(d.day)) {
            let pub_ = &day.businesses[PUB];
            assert!(!pub_.closed_today, "Seed {seed}, Tag {}", day.day);
            shifts += pub_.substitute_shifts;
        }
        println!("Seed {seed}: {shifts} Vertretungen");
        assert!(shifts >= 10, "Seed {seed}: {shifts}");
    }
}

/// Der Lauf mit Ereignissprung ergibt denselben Zustand wie der Lauf Tick für Tick, auch beim
/// Trinken und mit Kater.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn ereignissprung_mit_kneipe() {
    let (registry, config) = setup(1, false);
    let (mut fast, _) = build_world(&config, &registry).unwrap();
    let (mut full, _) = build_world(&config, &registry).unwrap();
    for day in 1..=9 {
        let evening = SimTime::at(day, 22, 0);
        fast.run_until(evening, true);
        full.run_until(evening, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "Tag {day}");
    }
}
