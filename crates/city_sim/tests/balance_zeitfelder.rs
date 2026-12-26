//! Issue #58: Zeiten aus `balance.ron`, die nicht im 5-Minuten-Raster liegen,
//! wirken im Lauf mit und ohne Ereignissprung gleich.

use city_content::{BalanceDef, Registry};
use city_core::SimTime;
use city_sim::SimWorld;

const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

/// Hash alle sechs Stunden über anderthalb Tage im Mini-Viertel.
fn hashes(change: impl Fn(&mut BalanceDef), fast_path: bool) -> Vec<u64> {
    let mut registry = Registry::load_dir(CONTENT).unwrap();
    change(&mut registry.balance);
    registry.validate().unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    (1..=6)
        .map(|i| {
            sim.run_until(SimTime(i * 6 * SimTime::TICKS_PER_HOUR + 7), fast_path);
            sim.state_hash()
        })
        .collect()
}

#[test]
fn odd_minutes_survive_the_event_jump() {
    // Die Rampe entscheidet selten etwas: Zu Schichtbeginn gibt es meist nur eine
    // Pflicht. Mit Anfang 0 und 53 statt 23 Minuten ändert sich der Verlauf.
    let ramp = |minutes| {
        move |b: &mut BalanceDef| {
            b.decision.duty_ramp_start = 0.0;
            b.decision.duty_ramp_minutes = minutes;
        }
    };
    let cooldown = |b: &mut BalanceDef| b.decision.abort_cooldown_minutes = 113;
    // Jeder Wert wirkt, der Vergleich darunter prüft also etwas.
    assert_ne!(hashes(ramp(23), true), hashes(ramp(53), true), "Rampe");
    assert_ne!(hashes(cooldown, true), hashes(|_| {}, true), "Sperre");
    for minutes in [23, 53] {
        let all = |b: &mut BalanceDef| {
            ramp(minutes)(b);
            cooldown(b);
        };
        assert_eq!(hashes(all, false), hashes(all, true), "Rampe {minutes}");
    }
}
