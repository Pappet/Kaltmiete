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
//!
//! **Abbauraten-Modifikatoren je Agent** ([`NeedModifiers`], Raumklima 2.7,
//! Notiz 0023): Die Abbaurate eines Agenten ist die Grundrate aus
//! `needs.ron`, verändert durch Modifikatoren je Quelle (Raumtemperatur,
//! Status-Effekte). Jede Änderung läuft über
//! [`set_rate_modifier`]: erst bis jetzt mit den alten Raten fortschreiben,
//! dann die neuen setzen. So bleibt die analytische Fortschreibung exakt.

use crate::components::{Agent, Needs};
use crate::determinism::StateHasher;
use crate::objects::{ActiveInteraction, ObjectCatalog, active_gains};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::DecisionBalance;
use city_core::SimTime;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Abbauraten pro Spielstunde, aus der Content-Registry übernommen.
#[derive(Resource, Clone, Debug, Default)]
pub struct NeedRates(pub BTreeMap<String, f32>);

/// Herkunft eines Abbauraten-Modifikators. Varianten nur anhängen; die
/// Reihenfolge bestimmt die Rechenreihenfolge (deterministisch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ModifierSource {
    /// Temperatur des Raums, in dem der Agent ist (Raumklima 2.7).
    RoomClimate,
    /// Laufende Status-Effekte (`status::refresh_modifiers`). Ihr
    /// Faktor gilt auch für den Zuschlag aus dem Raumklima.
    StatusEffects,
}

impl ModifierSource {
    const fn hash_tag(self) -> u64 {
        match self {
            ModifierSource::RoomClimate => 1,
            ModifierSource::StatusEffects => 2,
        }
    }
}

/// Veränderung der Abbaurate eines Bedürfnisses:
/// `rate = grundrate · factor + extra_per_hour`. Komfort hat die Grundrate 0,
/// braucht also den additiven Teil; Status-Effekte (z. B. Energie ×1,5)
/// nutzen den Faktor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateModifier {
    pub factor: f32,
    pub extra_per_hour: f32,
}

impl RateModifier {
    /// Nur zusätzlicher Abbau pro Spielstunde.
    pub const fn extra(per_hour: f32) -> Self {
        Self {
            factor: 1.0,
            extra_per_hour: per_hour,
        }
    }

    /// Nur ein Faktor auf den Abbau.
    pub const fn factor(factor: f32) -> Self {
        Self {
            factor,
            extra_per_hour: 0.0,
        }
    }
}

/// Abbauraten-Modifikatoren eines Agenten je Quelle und Bedürfnis. Gehört
/// zum Zustand und geht in den Hash. Ohne Komponente gelten die Grundraten.
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NeedModifiers(pub BTreeMap<ModifierSource, BTreeMap<String, RateModifier>>);

impl NeedModifiers {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (source, needs) in &self.0 {
            h.write_u64(source.hash_tag());
            h.write_u64(needs.len() as u64);
            for (need, m) in needs {
                h.write_str(need);
                h.write_f32(m.factor);
                h.write_f32(m.extra_per_hour);
            }
        }
    }
}

/// Abbauraten eines Agenten: Grundraten mit allen Modifikatoren, Quellen in
/// fester Reihenfolge. Ohne Modifikatoren die Grundraten selbst.
pub fn effective_rates<'a>(
    base: &'a NeedRates,
    mods: Option<&NeedModifiers>,
) -> Cow<'a, NeedRates> {
    let Some(mods) = mods.filter(|m| !m.0.is_empty()) else {
        return Cow::Borrowed(base);
    };
    let mut rates = base.clone();
    for needs in mods.0.values() {
        for (need, m) in needs {
            let rate = rates.0.entry(need.clone()).or_insert(0.0);
            *rate = *rate * m.factor + m.extra_per_hour;
        }
    }
    Cow::Owned(rates)
}

/// Abbauraten des Agenten `entity` (Grundraten aus der Welt plus seine
/// Modifikatoren).
pub fn agent_rates(world: &World, entity: Entity) -> Cow<'_, NeedRates> {
    effective_rates(
        world.resource::<NeedRates>(),
        world.get::<NeedModifiers>(entity),
    )
}

/// Setzt die Modifikatoren der Quelle `source` für `entity` (leer heißt
/// entfernen). Ändert sich etwas, werden die Bedürfnisse zuerst mit den
/// alten Raten und den Gewinnen der laufenden Interaktion bis jetzt
/// fortgeschrieben; danach gelten die neuen Raten ab diesem Tick. Der
/// Weckreiz einer laufenden Interaktion wird neu berechnet
/// ([`crate::objects::rewake_after_rate_change`]). `true`, wenn sich etwas
/// geändert hat.
pub(crate) fn set_rate_modifier(
    world: &mut World,
    entity: Entity,
    source: ModifierSource,
    modifier: BTreeMap<String, RateModifier>,
) -> bool {
    let current = world
        .get::<NeedModifiers>(entity)
        .and_then(|m| m.0.get(&source));
    let unchanged = match current {
        Some(old) => *old == modifier,
        None => modifier.is_empty(),
    };
    if unchanged || world.get::<Agent>(entity).is_none() {
        return false;
    }
    let now = world.resource::<Clock>().now;
    let gains = active_gains(
        world.resource::<ObjectCatalog>(),
        world.get::<ActiveInteraction>(entity),
    );
    let old_rates = agent_rates(world, entity).into_owned();
    if let Some(mut needs) = world.get_mut::<Needs>(entity) {
        advance_needs(&mut needs, now, &old_rates, &gains);
    }
    let mut mods = world
        .get::<NeedModifiers>(entity)
        .cloned()
        .unwrap_or_default();
    if modifier.is_empty() {
        mods.0.remove(&source);
    } else {
        mods.0.insert(source, modifier);
    }
    world.entity_mut(entity).insert(mods);
    if !crate::player::by_hand(world, entity) {
        crate::objects::rewake_after_rate_change(world, entity);
    }
    true
}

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
        let gain = gains.get(id).copied().unwrap_or(0.0);
        *value = advanced(id, *value, hours, rates, gain);
    }
    needs.updated_at = to;
}

/// Wert `value` des Bedürfnisses `id` nach `hours` Spielstunden.
fn advanced(id: &str, value: f32, hours: f64, rates: &NeedRates, gain: f32) -> f32 {
    let decay = rates.0.get(id).copied().unwrap_or(0.0);
    let net = f64::from(gain) - f64::from(decay);
    (f64::from(value) + net * hours).clamp(0.0, 100.0) as f32
}

/// Wert eines einzelnen Bedürfnisses zum Zeitpunkt `at`, wie [`needs_at`], aber
/// ohne die übrigen zu kopieren. `None`, wenn der Agent es nicht hat.
pub fn need_value_at(
    needs: &Needs,
    id: &str,
    at: SimTime,
    rates: &NeedRates,
    gains: &NeedGains,
) -> Option<f32> {
    let gain = gains.get(id).copied().unwrap_or(0.0);
    need_value_with_gain(needs, id, at, rates, gain)
}

/// [`need_value_at`] mit dem Gewinn `gain` für genau dieses Bedürfnis.
pub(crate) fn need_value_with_gain(
    needs: &Needs,
    id: &str,
    at: SimTime,
    rates: &NeedRates,
    gain: f32,
) -> Option<f32> {
    let value = *needs.values.get(id)?;
    if at <= needs.updated_at {
        return Some(value);
    }
    let hours = (at - needs.updated_at) as f64 / SimTime::TICKS_PER_HOUR as f64;
    Some(advanced(id, value, hours, rates, gain))
}

/// Wert der Bedürfnisse zum Zeitpunkt `at`, ohne den gespeicherten Zustand zu ändern.
pub fn needs_at(needs: &Needs, at: SimTime, rates: &NeedRates, gains: &NeedGains) -> Needs {
    let mut projected = needs.clone();
    advance_needs(&mut projected, at, rates, gains);
    projected
}

/// Stabile ID des Pseudo-Bedürfnisses „Pflichtdruck“ (Projektplan, „Bedürfnisse“).
pub const DUTY_PRESSURE: &str = "duty";

/// Stabile ID des Pseudo-Bedürfnisses „Haushalt“ (Issue #52, Entwurf 5.8):
/// Werbung der Haushaltsaufgaben, gewichtet mit Gewissenhaftigkeit und der
/// Dringlichkeit der Aufgabe statt mit einem Bedürfnis des Agenten.
pub const HOUSEHOLD_PRESSURE: &str = "household";

/// Dringlichkeit des Pflichtdrucks (0 bis 1).
///
/// `minutes_into_hard_block` ist `Some(m)`, wenn seit `m` Spielminuten ein
/// Pflichtblock (Arbeit, Termin) läuft, sonst `None`. Erfüllt der Agent den
/// Block gerade (`fulfilling`), gibt es keinen Druck. Sonst beginnt der Druck
/// bei `duty_ramp_start` und steigt über `duty_ramp_minutes` linear auf 1
/// (`balance.ron`, Abschnitt `decision`).
/// Genutzt wird er ab der Aktionswahl (#10).
pub fn duty_urgency(
    minutes_into_hard_block: Option<u16>,
    fulfilling: bool,
    rules: &DecisionBalance,
) -> f32 {
    match minutes_into_hard_block {
        Some(_) if fulfilling => 0.0,
        Some(m) => {
            let full = rules.duty_ramp_minutes;
            let ramp = f32::from(m.min(full)) / f32::from(full);
            let start = rules.duty_ramp_start;
            start + (1.0 - start) * ramp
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

    /// Der Einzelwert ist bitgleich mit der Fortschreibung aller Bedürfnisse.
    #[test]
    fn single_value_matches_the_full_projection() {
        let r = rates(&[("energy", 4.0), ("thirst", 10.0)]);
        let g: NeedGains = [("energy".to_owned(), 12.0)].into();
        let mut n = needs(&[("energy", 20.3), ("thirst", 85.7)]);
        n.updated_at = SimTime(1234);
        for at in [0, 1234, 1235, 9_999, 700_000].map(SimTime) {
            let all = needs_at(&n, at, &r, &g);
            for (id, value) in &all.values {
                assert_eq!(need_value_at(&n, id, at, &r, &g), Some(*value), "{id}");
            }
            assert_eq!(need_value_at(&n, "hunger", at, &r, &g), None);
        }
    }

    #[test]
    fn duty_pressure_ramps_while_unfulfilled() {
        let rules = DecisionBalance::default();
        let urgency = |minutes, fulfilling| duty_urgency(minutes, fulfilling, &rules);
        assert_eq!(urgency(None, false), 0.0);
        assert_eq!(urgency(Some(10), true), 0.0);
        assert_eq!(urgency(Some(0), false), 0.5);
        assert!((urgency(Some(15), false) - 0.75).abs() < 1e-6);
        assert_eq!(urgency(Some(300), false), 1.0);
        // Issue #58: Anfang und Länge der Rampe kommen aus `balance.ron`.
        let slow = DecisionBalance {
            duty_ramp_start: 0.25,
            duty_ramp_minutes: 60,
            ..rules
        };
        let slow = [0, 30, 60, 61].map(|m| duty_urgency(Some(m), false, &slow));
        assert_eq!(slow, [0.25, 0.625, 1.0, 1.0]);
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
