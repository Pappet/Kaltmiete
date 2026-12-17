//! Szenarien für den Szenario-Runner `city_headless --scenario` (Issue #14).
//!
//! Ein Szenario legt Viertel, Seed, Dauer und die zu prüfenden festen
//! Szenario-Erwartungen fest (Projektplan, „Feste Szenario-Erwartungen“).
//! Absichtlich kaputte Szenarien verändern den Content vor dem Start, z. B.
//! eine Bäckerei ohne Personal über [`ScenarioDef::role_replacements`].

use crate::registry::{ContentError, Registry, read_ron};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Ein Szenario in RON (z. B. `scenarios/mini_7_tage.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Scenario")]
pub struct ScenarioDef {
    /// Lesbarer Name für Meldungen und Reports.
    pub name: String,
    pub district: String,
    pub seed: u64,
    /// Anzahl der simulierten Spieltage ab Tag 0, 00:00.
    pub days: u64,
    /// Ersetzt vor dem Start in allen Haushalten des Viertels eine Rolle durch
    /// eine andere (z. B. `{"baker": "unemployed"}` für eine Bäckerei ohne
    /// Personal).
    #[serde(default)]
    pub role_replacements: BTreeMap<String, String>,
    /// Anzahl der Exemplare des Viertels (Original eingeschlossen), z. B.
    /// `10` für den Lasttest mit 300 Bewohnern. Die Kopien heißen `<id>_2` …
    /// und sind voneinander unabhängig.
    #[serde(default = "one")]
    pub copies: u32,
    #[serde(default)]
    pub expectations: Vec<Expectation>,
}

/// Feste Szenario-Erwartung mit ihren Parametern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Expectation {
    /// Kein Agent ist länger als `max_minutes` im selben Task (ohne die
    /// geplante Reisezeit), außer der Task trägt einen der `allowed_tags`
    /// (Schlaf, Arbeit, Pendelschicht).
    TaskDuration {
        max_minutes: u32,
        allowed_tags: Vec<String>,
    },
    /// Jeder Erwerbstätige ist an Arbeitstagen mindestens `min_share` seiner
    /// Schichtzeit mit Pflichtaufgaben beschäftigt (Weg dorthin eingeschlossen).
    ShiftAttendance { min_share: f32 },
    /// Kein Bedürfnis aus `needs` liegt länger als `max_minutes` am Stück
    /// unter `below`.
    CriticalNeeds {
        needs: Vec<String>,
        below: f32,
        max_minutes: u32,
    },
    /// Jeder Betrieb, für den eine Rolle Personal stellt, hat an jedem
    /// Öffnungstag spätestens `max_delay_minutes` nach Öffnung Personal im
    /// Dienst.
    OpeningTime { max_delay_minutes: u32 },
    /// Die Summe aller Konten im Viertel ändert sich an jedem Spieltag nur um
    /// die protokollierten Ströme zur und von der Außenwelt (geprüft am Ende
    /// jedes Spieltags, auf den Cent genau; Entscheidungsnotiz 0019).
    MoneyConservation,
    /// Waren entstehen und verschwinden nur über die gezählten Wege (Issue
    /// #49): An jedem Tagesende ist je Warentyp die Erhaltungslücke 0, kein
    /// Posten ist herrenlos, niemand ohne Task trägt unbezahlte Ware, die
    /// Welt-Invarianten der Waren gelten, und das Sicherheitsnetz (Rückgabe
    /// bei Taskende) griff nie.
    ItemConservation,
    /// Kein Kunde ist `max_minutes_after_close` Spielminuten nach einem
    /// Ladenschluss noch in der Einheit eines Betriebs, und um 03:00 ist
    /// niemand ohne Dienst in einer Betriebseinheit (über Nacht
    /// eingeschlossen). Ladenschluss ist das Ende eines Kundenfensters aus dem
    /// Simulationszustand (Issue #51). Spieler zählen nicht.
    ClosingTime { max_minutes_after_close: u32 },
}

impl Expectation {
    /// Kurzer Name der Regel für Meldungen.
    pub const fn rule(&self) -> &'static str {
        match self {
            Expectation::TaskDuration { .. } => "Task-Dauer",
            Expectation::ShiftAttendance { .. } => "Schichtzeit",
            Expectation::CriticalNeeds { .. } => "kritische Bedürfnisse",
            Expectation::OpeningTime { .. } => "Öffnungszeit",
            Expectation::MoneyConservation => "Geld-Erhaltung",
            Expectation::ItemConservation => "Waren-Erhaltung",
            Expectation::ClosingTime { .. } => "Ladenschluss",
        }
    }
}

impl ScenarioDef {
    /// Liest ein Szenario aus einer RON-Datei.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ContentError> {
        read_ron(path.as_ref())
    }

    /// Wendet die Content-Änderungen des Szenarios auf `registry` an und
    /// prüft das Ergebnis.
    pub fn apply(&self, registry: &mut Registry) -> Result<(), ContentError> {
        if registry.district(&self.district).is_none() {
            return Err(ContentError::Invalid {
                id: self.district.clone(),
                reason: format!("Szenario `{}`: unbekanntes Viertel", self.name),
            });
        }
        for (from, to) in &self.role_replacements {
            registry.replace_household_role(&self.district, from, to)?;
        }
        // Kopien nach den Ersetzungen, damit sie für alle Exemplare gelten.
        registry.copy_district(&self.district, self.copies)?;
        registry.validate()
    }

    /// IDs aller Exemplare des Viertels in Reihenfolge (Original zuerst),
    /// wie sie [`ScenarioDef::apply`] anlegt.
    pub fn districts(&self) -> Vec<String> {
        std::iter::once(self.district.clone())
            .chain((2..=self.copies).map(|k| format!("{}_{k}", self.district)))
            .collect()
    }

    /// Szenario ohne Erwartungen für Läufe von der Kommandozeile.
    pub fn ad_hoc(district: impl Into<String>, seed: u64, days: u64) -> Self {
        Self {
            name: "ad hoc".into(),
            district: district.into(),
            seed,
            days,
            role_replacements: BTreeMap::new(),
            copies: 1,
            expectations: Vec::new(),
        }
    }
}

fn one() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ClosingTime` liest sich aus RON wie in den Szenarien (Issue #51).
    #[test]
    fn closing_time_parses_from_ron() {
        let e: Expectation = ron::from_str("ClosingTime(max_minutes_after_close: 15)").unwrap();
        assert_eq!(
            e,
            Expectation::ClosingTime {
                max_minutes_after_close: 15
            }
        );
        assert_eq!(e.rule(), "Ladenschluss");
    }
}
