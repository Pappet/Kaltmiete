//! Raumklima-Kennzahlen (2.7): die Wohnungstemperaturen im Messraster (Stand des
//! letzten 5-Minuten-Takts).

use serde::Serialize;
use std::collections::BTreeMap;

/// Raumklima-Kennzahlen eines Spieltags (2.7).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ClimateMetrics {
    /// Je Wohnung (`<viertel>/<einheit>`): Mittel der Raumtemperaturen.
    pub apartments: BTreeMap<String, ApartmentClimate>,
    /// Außentemperatur zu jeder vollen Stunde 00–23, berechnet aus der Kurve
    /// in `balance.ron` (nicht gemessen). Dass die Simulation dieselbe Kurve
    /// führt, prüfen `city_sim::climate` und der Report-Test.
    pub outside_hourly: Vec<f32>,
}

impl ClimateMetrics {
    /// CSV-Zeilen der Wohnungen als (Kennzahl, Schlüssel, Wert).
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = Vec::new();
        for (flat, c) in &self.apartments {
            rows.push(("temp_min_wohnung", flat, format!("{:.1}", c.min)));
            rows.push(("temp_mittel_wohnung", flat, format!("{:.1}", c.mean)));
            let hours = format!("{:.2}", c.hours_below_cold);
            rows.push(("stunden_unter_16_wohnung", flat, hours));
        }
        rows
    }

    /// `aussentemperatur` je Stunde; steht im CSV weiter hinten.
    pub(crate) fn outside_rows(&self) -> impl Iterator<Item = (&'static str, String, String)> {
        let hours = self.outside_hourly.iter().enumerate();
        hours.map(|(h, temp)| ("aussentemperatur", format!("{h:02}"), format!("{temp:.1}")))
    }
}

/// Temperatur einer Wohnung über einen Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ApartmentClimate {
    /// Niedrigster gemessener Wert in °C.
    pub min: f32,
    /// Mittel der Messungen in °C.
    pub mean: f32,
    /// Stunden unter der Kälteschwelle (16 °C, `comfort.cold_below`).
    pub hours_below_cold: f64,
}

/// Laufende Messung einer Wohnung.
#[derive(Default)]
pub(crate) struct ClimateSamples {
    pub(crate) min: f32,
    pub(crate) sum: f64,
    pub(crate) count: u32,
    pub(crate) below: u32,
}
