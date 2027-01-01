//! Raumklima-Kennzahlen (2.7): die Wohnungstemperaturen im Messraster (Stand des
//! letzten 5-Minuten-Takts).

use crate::SAMPLE_MINUTES;
use city_content::Registry;
use city_core::SimTime;
use city_sim::SimWorld;
use city_sim::climate::outside_temperature;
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
struct ClimateSamples {
    min: f32,
    sum: f64,
    count: u32,
    below: u32,
}

/// Misst die Wohnungen am laufenden Tag.
#[derive(Default)]
pub(crate) struct ClimateLog {
    flats: BTreeMap<String, ClimateSamples>,
}

impl ClimateLog {
    /// Misst am Ende eines Abschnitts; er zählt zum Tag davor.
    pub(crate) fn sample(&mut self, registry: &Registry, sim: &SimWorld) {
        let cold_below = registry.balance.climate.comfort.cold_below;
        let climate = sim.room_climate();
        for key in climate.apartments().keys() {
            let Some(temp) = climate.apartment_temperature(key) else {
                continue;
            };
            let s = self.flats.entry(key.clone()).or_insert(ClimateSamples {
                min: temp,
                ..Default::default()
            });
            s.min = s.min.min(temp);
            s.sum += f64::from(temp);
            s.count += 1;
            s.below += u32::from(temp < cold_below);
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet.
    pub(crate) fn day_end(&mut self, registry: &Registry, day: u64) -> ClimateMetrics {
        let curve = &registry.balance.climate.outside_curve;
        let flats = std::mem::take(&mut self.flats).into_iter();
        ClimateMetrics {
            apartments: flats
                .map(|(flat, s)| {
                    let c = ApartmentClimate {
                        min: s.min,
                        mean: (s.sum / f64::from(s.count.max(1))) as f32,
                        hours_below_cold: f64::from(s.below) * SAMPLE_MINUTES as f64 / 60.0,
                    };
                    (flat, c)
                })
                .collect(),
            outside_hourly: (0..24)
                .map(|hour| outside_temperature(curve, SimTime::at(day, hour, 0)))
                .collect(),
        }
    }
}
