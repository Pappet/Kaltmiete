//! Szenarien für den Szenario-Runner `city_headless --scenario` (Issue #14).
//!
//! Ein Szenario legt Viertel, Seed, Dauer und die zu prüfenden festen
//! Szenario-Erwartungen fest (Projektplan, „Feste Szenario-Erwartungen“).
//! Absichtlich kaputte Szenarien verändern den Content vor dem Start, z. B.
//! eine Bäckerei ohne Personal über [`ScenarioDef::role_replacements`].

use crate::district::Occupancy;
use crate::registry::{ContentError, Registry, read_ron};
use city_core::Money;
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
    /// Überschreibungen je Wohnung (Einheits-ID im Viertel, Issue #52, #55
    /// Q34), angewandt nach den Rollenersetzungen und vor dem Kopieren des
    /// Viertels: Kopien erben die Werte.
    #[serde(default)]
    pub households: BTreeMap<String, HouseholdOverride>,
}

/// Überschreibung einer Wohnung im Szenario (Issue #52, #55 Q34).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdOverride {
    /// Neue Rollen der Mitglieder, gleiche Anzahl wie im Viertel (Betten =
    /// Mitglieder). Einkommen folgt den Rollen; ein Haushalt ohne Einkommen
    /// bekommt Rollen ohne Einkommen (z. B. `unemployed`).
    #[serde(default)]
    pub members: Option<Vec<String>>,
    /// Startguthaben in Cent (wie [`crate::HouseholdStartDef::balance`]).
    #[serde(default)]
    pub balance: Option<Money>,
    /// Startvorrat je Mitglied in Portionen (wie
    /// [`crate::HouseholdStartDef::pantry_per_member`]).
    #[serde(default)]
    pub pantry_per_member: Option<u32>,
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
        for (unit, change) in &self.households {
            self.apply_household(registry, unit, change)?;
        }
        // Kopien nach den Ersetzungen, damit sie für alle Exemplare gelten.
        registry.copy_district(&self.district, self.copies)?;
        registry.validate()
    }

    /// Überschreibung einer Wohnung (Issue #52): erst die Rollen, dann die
    /// gesetzten Startwerte.
    fn apply_household(
        &self,
        registry: &mut Registry,
        unit_id: &str,
        change: &HouseholdOverride,
    ) -> Result<(), ContentError> {
        let invalid = |reason: String| ContentError::Invalid {
            id: unit_id.to_owned(),
            reason: format!("Szenario `{}`: {reason}", self.name),
        };
        if let Some(members) = &change.members
            && let Some(unknown) = members.iter().find(|m| !registry.roles.contains_key(*m))
        {
            return Err(invalid(format!("unbekannte Rolle `{unknown}`")));
        }
        if change.balance.is_some_and(Money::is_negative) {
            return Err(invalid("`balance` darf nicht negativ sein".into()));
        }
        let unit = registry
            .unit_mut(&self.district, unit_id)
            .ok_or_else(|| invalid("unbekannte Wohnung im Viertel".into()))?;
        let Some(Occupancy::Household { members }) = &mut unit.occupancy else {
            return Err(invalid("Wohnung hat keinen NPC-Haushalt".into()));
        };
        if let Some(new) = &change.members {
            if new.len() != members.len() {
                return Err(invalid(format!(
                    "{} Rollen statt {} (Mitgliederzahl bleibt)",
                    new.len(),
                    members.len()
                )));
            }
            members.clone_from(new);
        }
        if change.balance.is_some() {
            unit.start.balance = change.balance;
        }
        if change.pantry_per_member.is_some() {
            unit.start.pantry_per_member = change.pantry_per_member;
        }
        Ok(())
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
            households: BTreeMap::new(),
        }
    }
}

fn one() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    fn members<'a>(reg: &'a Registry, district: &str, unit: &str) -> &'a crate::UnitDef {
        reg.district(district)
            .unwrap()
            .buildings
            .iter()
            .flat_map(|b| &b.units)
            .find(|u| u.id == unit)
            .unwrap()
    }

    fn without_money(members: Option<Vec<String>>) -> ScenarioDef {
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.copies = 2;
        scenario.households.insert(
            "c_flat_2".into(),
            HouseholdOverride {
                members,
                balance: Some(Money::ZERO),
                pantry_per_member: Some(6),
            },
        );
        scenario
    }

    /// Issue #52 (Entwurf 1.9): Die Überschreibung gilt vor dem Kopieren,
    /// also auch in jeder Kopie; andere Wohnungen bleiben unberührt.
    #[test]
    fn households_override_applies_before_copy() {
        let mut reg = content();
        let unemployed = vec!["unemployed".to_owned(), "unemployed".to_owned()];
        without_money(Some(unemployed.clone()))
            .apply(&mut reg)
            .unwrap();
        for district in ["mini", "mini_2"] {
            let unit = members(&reg, district, "c_flat_2");
            assert_eq!(
                unit.occupancy,
                Some(Occupancy::Household {
                    members: unemployed.clone()
                })
            );
            assert_eq!(unit.start.balance, Some(Money::ZERO));
            assert_eq!(unit.start.pantry_per_member, Some(6));
            // Andere Wohnungen bleiben unberührt.
            assert!(members(&reg, district, "c_flat_1").start.is_default());
            assert!(matches!(
                &members(&reg, district, "a_flat_3").occupancy,
                Some(Occupancy::Household { members }) if members == &["retiree", "retiree"]
            ));
        }
    }

    /// Ohne `members` bleiben die Rollen; nur gesetzte Startwerte wirken.
    #[test]
    fn override_without_members_keeps_roles() {
        let mut reg = content();
        without_money(None).apply(&mut reg).unwrap();
        let unit = members(&reg, "mini", "c_flat_2");
        assert!(matches!(
            &unit.occupancy,
            Some(Occupancy::Household { members }) if members == &["retiree", "unemployed"]
        ));
        assert_eq!(unit.start.balance, Some(Money::ZERO));
    }

    /// Gleiche Anzahl Rollen (Betten = Mitglieder), nur bekannte Rollen,
    /// kein negatives Guthaben.
    #[test]
    fn override_members_keeps_count() {
        let reason = |scenario: ScenarioDef| match scenario.apply(&mut content()).unwrap_err() {
            ContentError::Invalid { id, reason } => format!("{id}: {reason}"),
            other => panic!("{other}"),
        };
        assert_eq!(
            reason(without_money(Some(vec!["unemployed".into()]))),
            "c_flat_2: Szenario `ad hoc`: 1 Rollen statt 2 (Mitgliederzahl bleibt)"
        );
        assert_eq!(
            reason(without_money(Some(vec![
                "unemployed".into(),
                "pirat".into()
            ]))),
            "c_flat_2: Szenario `ad hoc`: unbekannte Rolle `pirat`"
        );
        let mut negative = without_money(None);
        negative.households.get_mut("c_flat_2").unwrap().balance = Some(Money(-1));
        assert_eq!(
            reason(negative),
            "c_flat_2: Szenario `ad hoc`: `balance` darf nicht negativ sein"
        );
    }

    /// Unbekannte Wohnung, Laden und Spielerwohnung werden abgewiesen.
    #[test]
    fn unknown_household_unit_is_rejected() {
        for (unit, expected) in [
            ("z_flat_9", "unbekannte Wohnung im Viertel"),
            ("estate_agency", "Wohnung hat keinen NPC-Haushalt"),
            ("a_flat_2", "Wohnung hat keinen NPC-Haushalt"),
        ] {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario
                .households
                .insert(unit.into(), HouseholdOverride::default());
            let err = scenario.apply(&mut content()).unwrap_err();
            assert!(err.to_string().contains(expected), "{unit}: {err}");
        }
    }

    /// Das RON-Format aus dem Entwurf (9.1) liest sich.
    #[test]
    fn households_parse_from_ron() {
        let scenario: ScenarioDef = ron::from_str(
            r#"Scenario(name: "x", district: "mini", seed: 1, days: 14,
                households: {
                    "a_flat_4": (balance: Some(0), pantry_per_member: Some(6)),
                    "c_flat_2": (members: Some(["unemployed", "unemployed"]), balance: Some(0)),
                })"#,
        )
        .unwrap();
        assert_eq!(scenario.households.len(), 2);
        assert_eq!(scenario.households["a_flat_4"].members, None);
        assert_eq!(scenario.households["a_flat_4"].pantry_per_member, Some(6));
        assert_eq!(
            scenario.households["c_flat_2"].members.as_deref(),
            Some(&["unemployed".to_owned(), "unemployed".to_owned()][..])
        );
    }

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
