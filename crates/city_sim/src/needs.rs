//! Bedürfnisse: analytische Fortschreibung für ereignisgetriebene Agenten
//! (Umsetzungsplan M1, Aufgabe 1.4; Projektplan „Bedürfnisse“,
//! „Ereignisgetriebener Scheduler für LOD 2“).
//!
//! Gespeichert werden nur die Werte zum Zeitpunkt `Needs::updated_at`. Der Wert
//! zu einem späteren Zeitpunkt ergibt sich aus der Netto-Rate (laufende Gewinne
//! aus `ChangeNeedOverTime` minus Abbau):
//!
//! `wert(t) = clamp(wert(updated_at) + netto_rate · Δt, 0, 100)`
//!
//! Solange die Netto-Rate konstant ist, ist das exakt dasselbe wie viele kleine
//! Schritte mit Klemmung, weil der Verlauf monoton ist. Deshalb wird bei jeder
//! Änderung der Rate (Interaktion beginnt oder endet) zuerst bis zu diesem
//! Zeitpunkt fortgeschrieben (`advance_needs`). Ein periodisches System gibt es
//! nicht mehr.

use crate::components::Needs;
use bevy_ecs::prelude::*;
use city_core::SimTime;
use std::collections::BTreeMap;

/// Abbauraten pro Spielstunde, aus der Content-Registry übernommen.
#[derive(Resource, Clone, Debug, Default)]
pub struct NeedRates(pub BTreeMap<String, f32>);

/// Zusätzliche Änderungsraten pro Spielstunde (z. B. aus `ChangeNeedOverTime`
/// einer laufenden Interaktion), nach Bedürfnis-ID.
pub type NeedGains = BTreeMap<String, f32>;

/// Schreibt `needs` bis `to` fort. `gains` gelten für den ganzen Zeitraum
/// `updated_at..to`. Zeitpunkte vor `updated_at` ändern nichts.
pub fn advance_needs(needs: &mut Needs, to: SimTime, rates: &NeedRates, gains: &NeedGains) {
    if to <= needs.updated_at {
        return;
    }
    let hours = (to - needs.updated_at) as f64 / SimTime::TICKS_PER_HOUR as f64;
    // Bedürfnisse, die nur über Gewinne bekannt sind, beginnen bei 0
    // (wie bisher bei `ChangeNeedOverTime`).
    for id in gains.keys() {
        needs.values.entry(id.clone()).or_insert(0.0);
    }
    for (id, value) in needs.values.iter_mut() {
        let decay = rates.0.get(id).copied().unwrap_or(0.0);
        let gain = gains.get(id).copied().unwrap_or(0.0);
        let net = f64::from(gain) - f64::from(decay);
        *value = (f64::from(*value) + net * hours).clamp(0.0, 100.0) as f32;
    }
    needs.updated_at = to;
}

/// Wert der Bedürfnisse zum Zeitpunkt `at`, ohne den gespeicherten Zustand zu ändern.
pub fn needs_at(needs: &Needs, at: SimTime, rates: &NeedRates, gains: &NeedGains) -> Needs {
    let mut projected = needs.clone();
    advance_needs(&mut projected, at, rates, gains);
    projected
}

/// Stabile ID des Pseudo-Bedürfnisses „Pflichtdruck“ (Projektplan, „Bedürfnisse“).
pub const DUTY_PRESSURE: &str = "duty";

/// Minuten, bis der Pflichtdruck in einem nicht erfüllten Pflichtblock seine
/// volle Dringlichkeit erreicht.
pub const DUTY_PRESSURE_RAMP_MINUTES: u16 = 30;

/// Dringlichkeit des Pflichtdrucks (0 bis 1).
///
/// `minutes_into_hard_block` ist `Some(m)`, wenn seit `m` Spielminuten ein
/// Pflichtblock (Arbeit, Termin) läuft, sonst `None`. Erfüllt der Agent den
/// Block gerade (`fulfilling`), gibt es keinen Druck. Sonst beginnt der Druck
/// bei 0,5 und steigt über [`DUTY_PRESSURE_RAMP_MINUTES`] linear auf 1.
/// Genutzt wird er ab der Aktionswahl (#10).
pub fn duty_urgency(minutes_into_hard_block: Option<u16>, fulfilling: bool) -> f32 {
    match minutes_into_hard_block {
        Some(_) if fulfilling => 0.0,
        Some(m) => {
            let ramp = f32::from(m.min(DUTY_PRESSURE_RAMP_MINUTES))
                / f32::from(DUTY_PRESSURE_RAMP_MINUTES);
            0.5 + 0.5 * ramp
        }
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn rates(pairs: &[(&str, f32)]) -> NeedRates {
        NeedRates(pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect())
    }

    fn needs(pairs: &[(&str, f32)]) -> Needs {
        Needs {
            values: pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            updated_at: SimTime(0),
        }
    }

    /// Abnahme #7: 8 Stunden in einem Schritt = 96 Schritte zu 5 Minuten.
    #[test]
    fn one_step_equals_many_small_steps() {
        let r = rates(&[("hunger", 6.0), ("thirst", 10.0), ("energy", 4.0)]);
        let g: NeedGains = [("energy".to_owned(), 12.0)].into();
        let start = needs(&[("hunger", 90.0), ("thirst", 85.0), ("energy", 20.0)]);

        let mut once = start.clone();
        advance_needs(&mut once, SimTime::at(0, 8, 0), &r, &g);

        let mut stepped = start;
        for i in 1..=96 {
            advance_needs(&mut stepped, SimTime(i * SimTime::NEEDS_PERIOD), &r, &g);
        }

        assert_eq!(once.updated_at, stepped.updated_at);
        for (id, v) in &once.values {
            assert!(
                (v - stepped.values[id]).abs() < 1e-3,
                "{id}: {v} vs {}",
                stepped.values[id]
            );
        }
        // Durst: 85 − 80 = 5; Energie: 20 + 8·8 = 84; Hunger: 90 − 48 = 42.
        assert!((once.values["thirst"] - 5.0).abs() < 1e-3);
        assert!((once.values["energy"] - 84.0).abs() < 1e-3);
        assert!((once.values["hunger"] - 42.0).abs() < 1e-3);
    }

    #[test]
    fn clamps_at_bounds_and_ignores_the_past() {
        let r = rates(&[("thirst", 10.0)]);
        let mut n = needs(&[("thirst", 30.0)]);
        advance_needs(&mut n, SimTime::at(0, 5, 0), &r, &NeedGains::new());
        assert_eq!(n.values["thirst"], 0.0);
        let before = n.clone();
        advance_needs(&mut n, SimTime::at(0, 4, 0), &r, &NeedGains::new());
        assert_eq!(n.values, before.values);
        assert_eq!(n.updated_at, before.updated_at);
    }

    #[test]
    fn duty_pressure_ramps_while_unfulfilled() {
        assert_eq!(duty_urgency(None, false), 0.0);
        assert_eq!(duty_urgency(Some(10), true), 0.0);
        assert_eq!(duty_urgency(Some(0), false), 0.5);
        assert!((duty_urgency(Some(15), false) - 0.75).abs() < 1e-6);
        assert_eq!(duty_urgency(Some(300), false), 1.0);
    }

    proptest! {
        /// Abnahme #7: Bedürfnisse bleiben immer in 0–100, egal in welchen
        /// Schritten und mit welchen Raten fortgeschrieben wird.
        #[test]
        fn values_stay_in_range(
            start in 0.0f32..=100.0,
            decay in -50.0f32..50.0,
            gain in -50.0f32..50.0,
            steps in prop::collection::vec(0u64..200_000, 1..20),
        ) {
            let r = rates(&[("x", decay)]);
            let g: NeedGains = [("x".to_owned(), gain)].into();
            let mut n = needs(&[("x", start)]);
            let mut t = 0u64;
            for s in steps {
                t += s;
                advance_needs(&mut n, SimTime(t), &r, &g);
                let v = n.values["x"];
                prop_assert!((0.0..=100.0).contains(&v), "{v}");
            }
        }
    }
}
