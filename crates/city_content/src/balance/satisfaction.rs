//! Abschnitte „Mietminderung“ und „Zufriedenheit“ des Balancing-Profils
//! (2.10, Issue #56, Notiz 0047).

use super::{BalanceDef, MINUTES_PER_DAY, check_range};
use crate::registry::ContentError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// So viele Tage müssen behobene Defekte mindestens stehen bleiben: Die
/// Fälligkeit rechnet die Minderung der sieben Tage davor.
const MIN_RETAIN_CLOSED_DAYS: u32 = 8;

/// Obergrenzen gegen Tippfehler. Fristen enden nach einem Jahr; das Gedächtnis
/// einen Tag früher, weil behobene Defekte länger als dieses stehen bleiben.
const MAX_DAYS: u32 = 365;
const MAX_MEMORY_DAYS: u32 = MAX_DAYS - 1;
const MAX_WEIGHT: u32 = 1_000;

/// Mietminderung für gemeldete, nicht behobene Defekte an Pflichtobjekten.
/// Der Standard im Code ist der ausgelieferte Wert; ohne Miete wirkt er nicht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RentReductionBalance {
    /// Tag des Objekttyps → Satz in Prozent der Kaltmiete. Wer eines der Tags
    /// trägt, ist Pflichtobjekt, auch für die Zufriedenheit.
    pub required: BTreeMap<String, u32>,
    /// Ab diesem Tag gilt die Minderung; der Meldetag ist Tag 1.
    pub from_day: u32,
}

impl Default for RentReductionBalance {
    fn default() -> Self {
        Self {
            required: [("heating", 40), ("water", 20), ("cooking", 20)]
                .into_iter()
                .map(|(tag, percent)| (tag.to_owned(), percent))
                .collect(),
            from_day: 3,
        }
    }
}

impl RentReductionBalance {
    /// Alle Befunde der Wertebereiche. Ob es Objekttypen mit den Tags gibt,
    /// meldet der Validator als Warnung.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        for (tag, &percent) in &self.required {
            let field = format!("rent_reduction.required.{tag}");
            check_range(&mut out, &field, percent, 1, 100);
        }
        let from_day = self.from_day;
        check_range(&mut out, "rent_reduction.from_day", from_day, 1, MAX_DAYS);
        out
    }
}

/// Zufriedenheit der Mieter in Punkten von 0 bis 100. Der Standard im Code ist
/// der ausgelieferte Wert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SatisfactionBalance {
    /// Wert eines neuen Mietverhältnisses.
    pub start: u32,
    /// Gewicht der funktionierenden Pflichtobjekte.
    pub weight_objects: u32,
    /// Gewicht der Raumtemperatur in der Wachzeit.
    pub weight_temperature: u32,
    /// Gewicht der Reaktionszeit auf gemeldete Mängel.
    pub weight_reaction: u32,
    /// Höchstens so viele Punkte sinkt der Wert je Tag.
    pub max_drop_per_day: u32,
    /// Höchstens so viele Punkte steigt der Wert je Tag.
    pub max_rise_per_day: u32,
    /// Minuten je Kopf und Tag wach unter der Komfortgrenze
    /// (`climate.comfort.cool_below`) ohne Abzug.
    pub cool_free_minutes: u32,
    /// Ab so vielen Minuten gilt der volle Abzug, dazwischen linear.
    pub cool_full_minutes: u32,
    /// Reaktionszeit in Tagen ohne Abzug.
    pub reaction_free_days: u32,
    /// Ab dieser Reaktionszeit in Tagen gilt der volle Abzug.
    pub reaction_zero_days: u32,
    /// Behobene Mängel zählen noch so viele Tage mit.
    pub reaction_memory_days: u32,
    /// Unter diesem Wert zählt ein Tag als unzufrieden.
    pub notice_below: u32,
    /// Nach so vielen unzufriedenen Tagen in Folge kündigt der Haushalt.
    pub notice_after_days: u32,
    /// Kündigungsfrist des Haushalts in Tagen.
    pub notice_period_days: u32,
}

impl Default for SatisfactionBalance {
    fn default() -> Self {
        Self {
            start: 80,
            weight_objects: 50,
            weight_temperature: 20,
            weight_reaction: 20,
            max_drop_per_day: 12,
            max_rise_per_day: 6,
            cool_free_minutes: 60,
            cool_full_minutes: 120,
            reaction_free_days: 1,
            reaction_zero_days: 7,
            reaction_memory_days: 7,
            notice_below: 25,
            notice_after_days: 7,
            notice_period_days: 7,
        }
    }
}

impl SatisfactionBalance {
    /// Summe der Gewichte, als `u64` ohne Überlauf.
    pub fn weight_sum(&self) -> u64 {
        [
            self.weight_objects,
            self.weight_temperature,
            self.weight_reaction,
        ]
        .into_iter()
        .map(u64::from)
        .sum()
    }

    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.satisfaction.{field}"),
            reason,
        };
        let mut out = Vec::new();
        if self.weight_sum() == 0 {
            out.push(invalid(
                "weight_objects",
                "mindestens ein Gewicht muss größer als 0 sein".into(),
            ));
        }
        for (field, value, min, max) in [
            ("start", self.start, 0, 100),
            ("weight_objects", self.weight_objects, 0, MAX_WEIGHT),
            ("weight_temperature", self.weight_temperature, 0, MAX_WEIGHT),
            ("weight_reaction", self.weight_reaction, 0, MAX_WEIGHT),
            ("max_drop_per_day", self.max_drop_per_day, 1, 100),
            ("max_rise_per_day", self.max_rise_per_day, 1, 100),
            (
                "cool_free_minutes",
                self.cool_free_minutes,
                0,
                MINUTES_PER_DAY,
            ),
            (
                "cool_full_minutes",
                self.cool_full_minutes,
                1,
                MINUTES_PER_DAY,
            ),
            ("reaction_free_days", self.reaction_free_days, 0, MAX_DAYS),
            ("reaction_zero_days", self.reaction_zero_days, 1, MAX_DAYS),
            (
                "reaction_memory_days",
                self.reaction_memory_days,
                0,
                MAX_MEMORY_DAYS,
            ),
            ("notice_below", self.notice_below, 0, 100),
            ("notice_after_days", self.notice_after_days, 1, MAX_DAYS),
            ("notice_period_days", self.notice_period_days, 1, MAX_DAYS),
        ] {
            check_range(&mut out, &format!("satisfaction.{field}"), value, min, max);
        }
        for (field, value, free_field, free) in [
            (
                "cool_full_minutes",
                self.cool_full_minutes,
                "cool_free_minutes",
                self.cool_free_minutes,
            ),
            (
                "reaction_zero_days",
                self.reaction_zero_days,
                "reaction_free_days",
                self.reaction_free_days,
            ),
        ] {
            if value <= free {
                out.push(invalid(
                    field,
                    format!("{value} muss über {free_field} ({free}) liegen"),
                ));
            }
        }
        out
    }
}

impl BalanceDef {
    /// Behobene Defekte bleiben so lange stehen, wie Mietminderung und
    /// Zufriedenheit auf sie zurückblicken. Die Regel verbindet zwei
    /// Abschnitte und steht deshalb in keinem `findings()`.
    pub(crate) fn check_defect_retention(&self) -> Result<(), ContentError> {
        let retain = self.maintenance.retain_closed_days;
        let memory = self.satisfaction.reaction_memory_days;
        let needed = MIN_RETAIN_CLOSED_DAYS.max(memory.saturating_add(1));
        if retain >= needed {
            return Ok(());
        }
        Err(ContentError::Invalid {
            id: "balance.maintenance.retain_closed_days".into(),
            reason: format!(
                "{retain} liegt unter {needed}: Mietminderung (7 Tage) und Zufriedenheit \
                 (reaction_memory_days {memory}) brauchen behobene Defekte so lange"
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Registry;

    const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

    /// Der Standard im Code ist der ausgelieferte Abschnitt; ein Teilabschnitt
    /// nimmt für den Rest die Standards.
    #[test]
    fn balance_satisfaction_defaults_match_shipped() {
        let path = format!("{CONTENT}/balance.ron");
        let text = std::fs::read_to_string(&path).unwrap();
        for section in ["\n    rent_reduction: (", "\n    satisfaction: ("] {
            assert!(text.contains(section), "{section} fehlt in balance.ron");
        }
        let shipped: BalanceDef = crate::registry::read_ron(path.as_ref()).unwrap();
        assert_eq!(shipped.rent_reduction, RentReductionBalance::default());
        assert_eq!(shipped.satisfaction, SatisfactionBalance::default());

        let part: BalanceDef = ron::from_str(
            r#"Balance(rent_reduction: (required: {"heating": 30}), satisfaction: (start: 60))"#,
        )
        .unwrap();
        assert_eq!(part.rent_reduction.required.len(), 1);
        assert_eq!(part.rent_reduction.from_day, 3);
        assert_eq!(part.satisfaction.start, 60);
        assert_eq!(part.satisfaction.notice_below, 25);
        part.validate().unwrap();
    }

    type Change = fn(&mut BalanceDef);

    /// Jede Regel meldet genau einen Befund, beim Laden des Profils und in der
    /// Prüfung des ganzen Contents.
    #[test]
    fn satisfaction_values_are_checked() {
        let cases: &[(Change, &str)] = &[
            (
                |b| *b.rent_reduction.required.get_mut("water").unwrap() = 0,
                "balance.rent_reduction.required.water",
            ),
            (
                |b| *b.rent_reduction.required.get_mut("heating").unwrap() = 101,
                "balance.rent_reduction.required.heating",
            ),
            (
                |b| b.rent_reduction.from_day = 0,
                "balance.rent_reduction.from_day",
            ),
            (
                |b| {
                    b.satisfaction.weight_objects = 0;
                    b.satisfaction.weight_temperature = 0;
                    b.satisfaction.weight_reaction = 0;
                },
                "balance.satisfaction.weight_objects",
            ),
            (|b| b.satisfaction.start = 101, "balance.satisfaction.start"),
            (
                |b| b.satisfaction.notice_below = 101,
                "balance.satisfaction.notice_below",
            ),
            (
                |b| b.satisfaction.max_drop_per_day = 0,
                "balance.satisfaction.max_drop_per_day",
            ),
            (
                |b| b.satisfaction.max_rise_per_day = 0,
                "balance.satisfaction.max_rise_per_day",
            ),
            (
                |b| b.satisfaction.notice_after_days = 0,
                "balance.satisfaction.notice_after_days",
            ),
            (
                |b| b.satisfaction.notice_period_days = 0,
                "balance.satisfaction.notice_period_days",
            ),
            (
                |b| b.satisfaction.cool_full_minutes = 60,
                "balance.satisfaction.cool_full_minutes",
            ),
            (
                |b| b.satisfaction.reaction_zero_days = 1,
                "balance.satisfaction.reaction_zero_days",
            ),
            // Eine Zahlwoche, auch bei kurzem Gedächtnis.
            (
                |b| {
                    b.maintenance.retain_closed_days = 7;
                    b.satisfaction.reaction_memory_days = 0;
                },
                "balance.maintenance.retain_closed_days",
            ),
            // Das Gedächtnis der Zufriedenheit reicht weiter zurück.
            (
                |b| b.satisfaction.reaction_memory_days = 14,
                "balance.maintenance.retain_closed_days",
            ),
        ];
        let mut registry = Registry::load_dir(CONTENT).unwrap();
        let shipped = registry.balance.clone();
        for (change, field) in cases {
            let mut def = BalanceDef::default();
            change(&mut def);
            let error = def.validate().unwrap_err().to_string();
            assert!(error.contains(field), "{field}: {error}");

            registry.balance = shipped.clone();
            change(&mut registry.balance);
            let error = registry.validate().unwrap_err().to_string();
            assert!(error.contains(field), "{field}: {error}");

            let found = def.rent_reduction.findings().len()
                + def.satisfaction.findings().len()
                + usize::from(def.check_defect_retention().is_err());
            assert_eq!(found, 1, "{field}");
        }
    }

    /// Die Grenzen selbst sind erlaubt.
    #[test]
    fn satisfaction_limits_are_allowed() {
        let mut def = BalanceDef::default();
        def.rent_reduction.required = [("heating".to_owned(), 100), ("water".to_owned(), 1)].into();
        def.rent_reduction.from_day = 1;
        def.maintenance.retain_closed_days = 8;
        def.satisfaction = SatisfactionBalance {
            start: 100,
            weight_objects: 1,
            weight_temperature: 0,
            weight_reaction: 0,
            max_drop_per_day: 1,
            max_rise_per_day: 1,
            cool_free_minutes: 0,
            cool_full_minutes: 1,
            reaction_free_days: 0,
            reaction_zero_days: 1,
            reaction_memory_days: 7,
            notice_below: 100,
            notice_after_days: 1,
            notice_period_days: 1,
        };
        def.validate().unwrap();
        def.satisfaction.reaction_memory_days = u32::MAX;
        assert!(def.validate().is_err());
    }
}
