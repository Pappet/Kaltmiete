//! Abschnitt „Wahl“ von `balance.ron` (Issue #79): Gewichte der Alternativen
//! eines `WeightedOf`-Schritts nach Persönlichkeit.

use super::check_range;
use crate::registry::ContentError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Größter Betrag eines Werts; hält die Summe der Gewichte klein genug für
/// ganze Zahlen.
const MAX_WEIGHT: f32 = 1_000.0;

/// Gewicht einer Alternative: `max(0, base + thrift * Sparsamkeit +
/// conscientiousness * Gewissenhaftigkeit)`, Eigenschaften von −1 bis +1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChoiceWeight {
    pub base: f32,
    pub thrift: f32,
    pub conscientiousness: f32,
    /// Trägt die Person mehr eigenes Leergut als dieses Volumen (das neue
    /// Stück zählt mit), ist das Gewicht 0.
    pub max_empties_volume: Option<u32>,
}

/// Alle Befunde der Wertebereiche.
pub(crate) fn findings(choices: &BTreeMap<String, Vec<ChoiceWeight>>) -> Vec<ContentError> {
    let mut out = Vec::new();
    for (rule, rows) in choices {
        for (i, row) in rows.iter().enumerate() {
            for (field, value, min) in [
                ("base", row.base, 0.0),
                ("thrift", row.thrift, -MAX_WEIGHT),
                ("conscientiousness", row.conscientiousness, -MAX_WEIGHT),
            ] {
                // Auch NaN liegt in keinem Bereich.
                if !(min..=MAX_WEIGHT).contains(&value) {
                    out.push(ContentError::Invalid {
                        id: format!("balance.choices.{rule}[{i}].{field}"),
                        reason: format!("{value} liegt nicht in {min}–{MAX_WEIGHT}"),
                    });
                }
            }
            if let Some(volume) = row.max_empties_volume {
                let field = format!("choices.{rule}[{i}].max_empties_volume");
                check_range(&mut out, &field, volume, 0, 1_000);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::BalanceDef;

    /// Der ausgelieferte Abschnitt lädt; ohne Abschnitt gibt es keine Regel.
    #[test]
    fn shipped_choices_load() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let shipped: BalanceDef = crate::registry::read_ron(&path.join("balance.ron")).unwrap();
        assert_eq!(shipped.choices["drink"].len(), 3);
        let empties = &shipped.choices["empties"];
        assert_eq!(empties.len(), 4);
        assert_eq!(empties[3].max_empties_volume, Some(4));
        shipped.validate().unwrap();
        let none: BalanceDef = ron::from_str("Balance()").unwrap();
        assert!(none.choices.is_empty());
    }

    #[test]
    fn choice_findings_name_rule_row_and_field() {
        let def: BalanceDef = ron::from_str(
            r#"Balance(choices: { "a": [
                (base: -1), (thrift: inf), (conscientiousness: NaN), (base: 1001), (base: 1, thrift: -5),
            ] })"#,
        )
        .unwrap();
        let found: Vec<String> = super::findings(&def.choices)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(found.len(), 4, "{found:#?}");
        for (text, id) in found.iter().zip([
            "balance.choices.a[0].base",
            "balance.choices.a[1].thrift",
            "balance.choices.a[2].conscientiousness",
            "balance.choices.a[3].base",
        ]) {
            assert!(text.contains(id), "{text}");
        }
        assert!(def.validate().is_err());
    }
}
