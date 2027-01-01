//! Vertretung über vier Wochen (Issue #170 Teil B, Notiz 0094): Im Kiosk ist das ganze Personal
//! immer wieder krank und zieht dann weg. Er öffnet trotzdem jeden Tag.
//!
//! Mit `debug_assertions` ist der Test ignoriert (wie `ohne_geld`, O14). CI führt ihn im Job
//! „Simulation“ als eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test vertretung -- --nocapture

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::Money;
use city_headless::{DayMetrics, Report, RunConfig, run};
use std::path::PathBuf;

const KIOSK: &str = "mini/kiosk";
/// Wochenlohn 520 € durch sechs Schichten: mehr gibt es für keine.
const SHIFT: Money = Money(8_667);

fn report(seed: u64) -> Report {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let file = root.join("scenarios/vertretung_28_tage.ron");
    let mut scenario = ScenarioDef::load(file).unwrap();
    scenario.seed = seed;
    assert!(
        scenario
            .expectations
            .contains(&Expectation::MoneyConservation)
    );
    scenario.apply(&mut registry).unwrap();
    run(&RunConfig::from_scenario(&scenario), &registry).unwrap()
}

/// Öffnungstag des Kiosks: alle außer Sonntag.
fn is_opening_day(day: &DayMetrics) -> bool {
    day.day % 7 != 0
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn kiosk_oeffnet_ohne_stammpersonal() {
    for seed in 1..=3 {
        let report = report(seed);
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {}",
            report.violations[0]
        );
        let (mut sick_days, mut vacant_days, mut wages) = (0, 0, Money::ZERO);
        let moved = (report.days.iter())
            .find(|d| d.satisfaction.move_outs > 0)
            .map(|d| d.day)
            .expect("beide Haushalte ziehen weg");
        for day in report.days.iter().filter(|d| is_opening_day(d)) {
            let kiosk = &day.businesses[KIOSK];
            let sick = day.status.sick_shifts.get("shopkeeper").copied();
            let name = format!("Seed {seed}, Tag {}", day.day);
            assert!(!kiosk.closed_today, "{name}: geschlossen");
            if day.day < moved {
                // Krank oder nicht: pünktlich auf und bis zum Schluss.
                assert!(kiosk.open_minutes >= 585, "{name}: {}", kiosk.open_minutes);
            } else {
                // Am Tag des Auszugs fehlt höchstens gut eine Stunde.
                assert!(kiosk.open_minutes >= 525, "{name}: {}", kiosk.open_minutes);
            }
            let all_sick = sick == Some(2);
            let vacant = day.day > moved;
            assert_eq!(
                kiosk.substitute_shifts,
                u64::from(all_sick || vacant || day.day == moved),
                "{name}"
            );
            // Ganz pünktlich muss niemand sein, und einen Lohn ohne Arbeit gibt es nicht.
            let pay = kiosk.substitute_wages;
            if kiosk.substitute_shifts > 0 {
                assert!(pay > Money(7_000) && pay <= SHIFT, "{name}: {pay}");
            } else {
                assert_eq!(pay, Money::ZERO, "{name}");
            }
            sick_days += u64::from(all_sick);
            vacant_days += u64::from(vacant);
            wages += pay;
        }
        println!("Seed {seed}: {sick_days} Tage krank, {vacant_days} verwaist, Lohn {wages}");
        assert!(sick_days >= 3 && vacant_days >= 5, "Seed {seed}");
    }
}
