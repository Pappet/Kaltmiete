//! Abschnitt „Raumklima“ von `content/balance.ron` (Umsetzungsplan 2.7,
//! Issue #53; Entscheidungsnotiz 0023).
//!
//! Das MVP spielt fest im Spätherbst (Festlegung 24 aus #61): Die
//! Außentemperatur folgt allein einer festen Tageskurve mit einem Stützpunkt
//! je voller Stunde; die Simulation interpoliert linear dazwischen und liest
//! die Jahreszeit nicht.
//!
//! Raten stehen als Anteil der Temperaturdifferenz **pro Spielstunde**. Die
//! Simulation schreibt die Temperaturen alle 5 Spielminuten fort und nimmt
//! davon ein Zwölftel je Schritt (diskrete exponentielle Annäherung).

use crate::registry::ContentError;
use serde::{Deserialize, Serialize};

/// Stützpunkte der Außentemperatur-Kurve: einer je volle Stunde 00:00–23:00.
pub const HOURS_PER_DAY: usize = 24;

/// Höchste erlaubte Rate pro Spielstunde. Ein 5-Minuten-Schritt schließt
/// damit höchstens die ganze Differenz (12 × 5 min = 1 h), nie mehr.
pub const MAX_CLIMATE_RATE_PER_HOUR: f32 = 12.0;

/// Höchster Komfort-Abbau in Punkten je Spielstunde: die ganze Skala.
const MAX_COMFORT_DECAY_PER_HOUR: f32 = 100.0;

/// Plausibler Bereich für Temperaturen in °C (Kurve, Start, Schwellen).
const TEMP_RANGE: std::ops::RangeInclusive<f32> = -50.0..=50.0;

/// Abschnitt „Raumklima“ (2.7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClimateBalance {
    /// Temperatur aller Innenräume beim Bevölkern des Viertels in °C.
    /// Außenzonen und Außenwelt starten mit der Außentemperatur.
    pub start_temp: f32,
    /// Außentemperatur in °C zu jeder vollen Stunde, beginnend um 00:00
    /// ([`HOURS_PER_DAY`] Werte). Dazwischen linear interpoliert; nach 23:00
    /// geht es zurück zum Wert für 00:00.
    pub outside_curve: Vec<f32>,
    /// Bei laufender Heizung nähert sich ein Raum der Solltemperatur des
    /// Heizkörpers: Anteil der Differenz pro Spielstunde.
    pub heating_rate_per_hour: f32,
    /// Standard-Wärmeverlust ohne laufende Heizung: Anteil der Differenz zur
    /// Außentemperatur pro Spielstunde. Gebäude und Räume können ihn im
    /// Viertel überschreiben (`heat_loss_per_hour`).
    pub heat_loss_per_hour: f32,
    /// Wirkung der Raumtemperatur auf das Bedürfnis Komfort.
    pub comfort: ComfortClimateDef,
}

/// Komfort-Abbau nach Raumtemperatur (Projektplan „Raumklima“: unter 16 °C
/// sinkt der Komfort stark). Gilt nur in Innenräumen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComfortClimateDef {
    /// Unter dieser Temperatur (°C) ist ein Raum kalt.
    pub cold_below: f32,
    /// Zusätzlicher Komfort-Abbau pro Spielstunde in einem kalten Raum.
    pub cold_decay_per_hour: f32,
    /// Unter dieser Temperatur (°C, mindestens `cold_below`) ist ein Raum kühl.
    pub cool_below: f32,
    /// Zusätzlicher Komfort-Abbau pro Spielstunde in einem kühlen Raum.
    pub cool_decay_per_hour: f32,
}

impl Default for ClimateBalance {
    /// Spätherbst wie in `content/balance.ron`, damit ein Profil ohne
    /// diesen Abschnitt ein gültiges Raumklima hat.
    fn default() -> Self {
        Self {
            start_temp: 20.0,
            outside_curve: vec![
                4.0, 3.6, 3.2, 2.9, 2.6, 2.4, 2.2, 2.4, 3.2, 4.4, 5.8, 7.0, //
                8.0, 8.6, 8.8, 8.5, 7.8, 6.9, 6.1, 5.5, 5.0, 4.7, 4.4, 4.2,
            ],
            heating_rate_per_hour: 1.0,
            heat_loss_per_hour: 0.055,
            comfort: ComfortClimateDef::default(),
        }
    }
}

impl Default for ComfortClimateDef {
    fn default() -> Self {
        Self {
            cold_below: 16.0,
            cold_decay_per_hour: 6.0,
            cool_below: 18.0,
            cool_decay_per_hour: 1.5,
        }
    }
}

impl ClimateBalance {
    /// Alle Befunde des Abschnitts (leer, wenn er gültig ist). Der Validator
    /// meldet jeden einzeln (Notiz 0020).
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let mut invalid = |field: &str, reason: String| {
            out.push(ContentError::Invalid {
                id: format!("balance.climate.{field}"),
                reason,
            });
        };
        if self.outside_curve.len() != HOURS_PER_DAY {
            invalid(
                "outside_curve",
                format!(
                    "{} Stützpunkte, erwartet genau {HOURS_PER_DAY} (einer je volle Stunde)",
                    self.outside_curve.len()
                ),
            );
        }
        for (hour, &temp) in self.outside_curve.iter().enumerate() {
            if !temp.is_finite() || !TEMP_RANGE.contains(&temp) {
                invalid(
                    "outside_curve",
                    format!("Wert {temp} für {hour:02}:00 liegt nicht in −50 bis 50 °C"),
                );
            }
        }
        let c = &self.comfort;
        for (field, temp) in [
            ("start_temp", self.start_temp),
            ("comfort.cold_below", c.cold_below),
            ("comfort.cool_below", c.cool_below),
        ] {
            if !temp.is_finite() || !TEMP_RANGE.contains(&temp) {
                invalid(field, format!("{temp} °C liegt nicht in −50 bis 50 °C"));
            }
        }
        if !(self.heating_rate_per_hour > 0.0
            && self.heating_rate_per_hour <= MAX_CLIMATE_RATE_PER_HOUR)
        {
            invalid(
                "heating_rate_per_hour",
                format!(
                    "Rate {} liegt nicht in (0, {MAX_CLIMATE_RATE_PER_HOUR}]",
                    self.heating_rate_per_hour
                ),
            );
        }
        if let Err(reason) = check_heat_loss(self.heat_loss_per_hour) {
            invalid("heat_loss_per_hour", reason);
        }
        for (field, decay) in [
            ("comfort.cold_decay_per_hour", c.cold_decay_per_hour),
            ("comfort.cool_decay_per_hour", c.cool_decay_per_hour),
        ] {
            if !(0.0..=MAX_COMFORT_DECAY_PER_HOUR).contains(&decay) {
                invalid(
                    field,
                    format!("{decay}, erlaubt 0 bis {MAX_COMFORT_DECAY_PER_HOUR}"),
                );
            }
        }
        if c.cool_below < c.cold_below {
            invalid(
                "comfort.cool_below",
                format!(
                    "Schwelle „kühl“ {} °C liegt unter der Schwelle „kalt“ {} °C",
                    c.cool_below, c.cold_below
                ),
            );
        }
        out
    }
}

/// Prüft einen Wärmeverlust pro Spielstunde (Profil, Gebäude oder Raum):
/// endlich und in `[0, MAX_CLIMATE_RATE_PER_HOUR]`. `0` heißt perfekt gedämmt.
pub(crate) fn check_heat_loss(rate: f32) -> Result<(), String> {
    if rate.is_finite() && (0.0..=MAX_CLIMATE_RATE_PER_HOUR).contains(&rate) {
        Ok(())
    } else {
        Err(format!(
            "Wärmeverlust {rate} pro Stunde liegt nicht in [0, {MAX_CLIMATE_RATE_PER_HOUR}]"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    fn parse(text: &str) -> BalanceDef {
        ron::from_str(text).unwrap()
    }

    #[test]
    fn missing_section_takes_valid_defaults() {
        let def = parse("Balance()");
        assert_eq!(def.climate, ClimateBalance::default());
        assert_eq!(def.climate.outside_curve.len(), HOURS_PER_DAY);
        assert!(def.climate.findings().is_empty());
        def.validate().unwrap();
    }

    #[test]
    fn partial_section_loads() {
        let def = parse("Balance(climate: (start_temp: 18.5, comfort: (cold_below: 15.0)))");
        assert_eq!(def.climate.start_temp, 18.5);
        assert_eq!(def.climate.comfort.cold_below, 15.0);
        assert_eq!(def.climate.comfort.cool_below, 18.0);
        assert_eq!(def.climate.heat_loss_per_hour, 0.055);
        assert!(def.climate.findings().is_empty());
    }

    /// Alle Befunde auf einmal, nicht nur der erste (sammelnder Validator).
    #[test]
    fn reports_every_invalid_field() {
        let def = parse(
            "Balance(climate: (outside_curve: [1.0, 99.0], heating_rate_per_hour: 0.0, \
             heat_loss_per_hour: -1.0, comfort: (cold_below: 18.0, cool_below: 16.0, \
             cold_decay_per_hour: -2.0)))",
        );
        let messages: Vec<String> = def
            .climate
            .findings()
            .iter()
            .map(ToString::to_string)
            .collect();
        for expected in [
            "2 Stützpunkte",
            "Wert 99 für 01:00",
            "heating_rate_per_hour",
            "heat_loss_per_hour",
            "comfort.cold_decay_per_hour",
            "comfort.cool_below",
        ] {
            assert!(
                messages.iter().any(|m| m.contains(expected)),
                "{expected} fehlt in {messages:#?}"
            );
        }
        assert_eq!(messages.len(), 6, "{messages:#?}");
        assert!(def.validate().is_err());
    }

    #[test]
    fn heat_loss_bounds() {
        assert!(check_heat_loss(0.0).is_ok());
        assert!(check_heat_loss(MAX_CLIMATE_RATE_PER_HOUR).is_ok());
        assert!(check_heat_loss(MAX_CLIMATE_RATE_PER_HOUR + 0.1).is_err());
        assert!(check_heat_loss(f32::NAN).is_err());
        assert!(check_heat_loss(-0.01).is_err());
    }
}
