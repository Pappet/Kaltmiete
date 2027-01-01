//! Abschnitt „Gegenstände“ von `balance.ron` (Issue #79): Taschen,
//! Räumfrist und Obergrenzen loser Gegenstände, Leerungstage der Mülleimer.

use super::check_range;
use crate::registry::ContentError;
use city_core::{Money, Weekday};
use serde::{Deserialize, Serialize};

/// Der Standard im Code ist der ausgelieferte Wert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ItemsBalance {
    /// Volumen der Tasche.
    pub bag_volume: u32,
    /// Volumen der Tasche mit Rollen-Ausrüstung (`RoleDef::gear_bag`).
    pub bag_volume_gear: u32,
    /// Räumfrist loser Gegenstände in Spieltagen.
    pub clear_after_days: u32,
    /// Höchstens so viele lose Gegenstände je öffentlichem Raum …
    pub max_loose_public_room: u32,
    /// … je privatem Raum …
    pub max_loose_private_room: u32,
    /// … und in allen öffentlichen Räumen zusammen.
    pub max_loose_public_total: u32,
    /// Abstand abgelegter Gegenstände zur Raumkante in cm.
    pub drop_margin_cm: u32,
    /// Wochentage, an denen die Stadtreinigung öffentliche Behälter leert,
    /// jeder höchstens einmal; leer: nie.
    pub bin_days: Vec<Weekday>,
    /// Ab diesem Volumen an eigenem Leergut geht jemand eigens zum
    /// Pfandautomaten.
    pub return_empties_from: u32,
    /// Flaschensammler in der Schicht: ab diesem Volumen zum Automaten.
    pub collector_return_from: u32,
    /// So viele Minuten vor Schichtende bringt er auch weniger weg.
    pub collector_last_call_minutes: u32,
    /// So oft sieht er in der Schicht mit eigenem Leergut untätig nach, ob der
    /// Laden offen ist.
    pub collector_idle_recheck_minutes: u32,
    /// Spieler im Autopilot (Notiz 0081): Ab diesem Volumen an Leergut sammelt er nicht
    /// weiter, sondern gibt es ab oder lagert es zu Hause.
    pub forage_return_from: u32,
    /// Denselben Außenbereich sucht er erst wieder ab, wenn seit dem Besuch zu so vielen vollen
    /// Stunden Getränke verkauft wurden. Nachts und sonntags kommt nichts Neues dazu.
    pub forage_rest_hours: u32,
    /// Dasselbe nach Ladenschluss: Warten bringt dann nichts mehr, also lohnt eine letzte Runde
    /// früher. Was er findet, lagert er bis zum Morgen zu Hause.
    pub forage_evening_hours: u32,
    /// Mit Stelle sammelt er in der Freizeit nur, wenn weniger als das in der Kasse ist.
    pub forage_money_below: Money,
}

impl Default for ItemsBalance {
    fn default() -> Self {
        Self {
            bag_volume: 6,
            bag_volume_gear: 20,
            clear_after_days: 3,
            max_loose_public_room: 40,
            max_loose_private_room: 100,
            max_loose_public_total: 400,
            drop_margin_cm: 20,
            bin_days: vec![Weekday::Monday, Weekday::Wednesday, Weekday::Friday],
            return_empties_from: 3,
            collector_return_from: 12,
            collector_last_call_minutes: 30,
            collector_idle_recheck_minutes: 10,
            forage_return_from: 6,
            forage_rest_hours: 5,
            forage_evening_hours: 2,
            forage_money_below: Money::from_euros(100),
        }
    }
}

impl ItemsBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.items.{field}"),
            reason,
        };
        let mut out = Vec::new();
        for (field, value, max) in [
            ("bag_volume", self.bag_volume, 1_000),
            ("bag_volume_gear", self.bag_volume_gear, 1_000),
            ("clear_after_days", self.clear_after_days, 365),
            ("max_loose_public_room", self.max_loose_public_room, 10_000),
            (
                "max_loose_private_room",
                self.max_loose_private_room,
                10_000,
            ),
            (
                "max_loose_public_total",
                self.max_loose_public_total,
                100_000,
            ),
            ("drop_margin_cm", self.drop_margin_cm, 100),
            ("return_empties_from", self.return_empties_from, 1_000),
            ("collector_return_from", self.collector_return_from, 1_000),
            (
                "collector_last_call_minutes",
                self.collector_last_call_minutes,
                1_440,
            ),
            (
                "collector_idle_recheck_minutes",
                self.collector_idle_recheck_minutes,
                1_440,
            ),
            ("forage_return_from", self.forage_return_from, 1_000),
            ("forage_rest_hours", self.forage_rest_hours, 168),
            ("forage_evening_hours", self.forage_evening_hours, 168),
        ] {
            check_range(&mut out, &format!("items.{field}"), value, 1, max);
        }
        check_range(
            &mut out,
            "items.forage_money_below",
            self.forage_money_below,
            Money::ZERO,
            super::MAX_FEE,
        );
        // Mehr Leergut, als in die Tasche passt, sammelt niemand an.
        for (field, value, bag_field, bag) in [
            (
                "return_empties_from",
                self.return_empties_from,
                "bag_volume",
                self.bag_volume,
            ),
            (
                "collector_return_from",
                self.collector_return_from,
                "bag_volume_gear",
                self.bag_volume_gear,
            ),
            (
                "forage_return_from",
                self.forage_return_from,
                "bag_volume",
                self.bag_volume,
            ),
        ] {
            if bag > 0 && value > bag {
                out.push(invalid(
                    field,
                    format!("{value} liegt über {bag_field} ({bag})"),
                ));
            }
        }
        for (field, value, floor_field, floor) in [
            (
                "bag_volume_gear",
                self.bag_volume_gear,
                "bag_volume",
                self.bag_volume,
            ),
            (
                "max_loose_public_total",
                self.max_loose_public_total,
                "max_loose_public_room",
                self.max_loose_public_room,
            ),
        ] {
            // Eine 0 meldet schon die Schleife oben.
            if value > 0 && value < floor {
                out.push(invalid(
                    field,
                    format!("{value} liegt unter {floor_field} ({floor})"),
                ));
            }
        }
        for (i, day) in self.bin_days.iter().enumerate() {
            if self.bin_days[..i].contains(day) {
                out.push(invalid("bin_days", format!("{day:?} steht mehrfach")));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    /// Der Standard im Code ist der ausgelieferte Abschnitt; ein Teilabschnitt
    /// nimmt für den Rest die Standards.
    #[test]
    fn balance_items_defaults_match_shipped() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let path = path.join("balance.ron");
        let shipped: BalanceDef = crate::registry::read_ron(&path).unwrap();
        assert_eq!(shipped.items, ItemsBalance::default());
        // Der Abschnitt steht wirklich in der Datei, nicht nur der Standard.
        assert!(std::fs::read_to_string(&path).unwrap().contains("items: ("));
        let def: BalanceDef = ron::from_str("Balance(items: (bag_volume: 8))").unwrap();
        assert_eq!(def.items.bag_volume, 8);
        assert_eq!(def.items.bag_volume_gear, 20);
        def.validate().unwrap();
    }

    #[test]
    fn items_balance_findings() {
        let found = |def: ItemsBalance| -> Vec<String> {
            def.findings().iter().map(ToString::to_string).collect()
        };
        let all_zero = ItemsBalance {
            bag_volume: 0,
            bag_volume_gear: 0,
            clear_after_days: 0,
            max_loose_public_room: 0,
            max_loose_private_room: 0,
            max_loose_public_total: 0,
            drop_margin_cm: 0,
            bin_days: Vec::new(),
            return_empties_from: 0,
            collector_return_from: 0,
            collector_last_call_minutes: 0,
            collector_idle_recheck_minutes: 0,
            forage_return_from: 0,
            forage_rest_hours: 0,
            forage_evening_hours: 0,
            forage_money_below: Money(-1),
        };
        assert_eq!(found(all_zero).len(), 15);
        let texts = found(ItemsBalance {
            bag_volume: 21,
            max_loose_public_total: 39,
            ..ItemsBalance::default()
        });
        assert_eq!(texts.len(), 2, "{texts:#?}");
        assert!(texts[0].contains("balance.items.bag_volume_gear"));
        assert!(texts[0].contains("20 liegt unter bag_volume (21)"));
        assert!(texts[1].contains("39 liegt unter max_loose_public_room (40)"));
        let texts = found(ItemsBalance {
            return_empties_from: 7,
            collector_return_from: 21,
            forage_return_from: 8,
            ..ItemsBalance::default()
        });
        assert_eq!(texts.len(), 3, "{texts:#?}");
        assert!(texts[0].contains("return_empties_from`: 7 liegt über bag_volume (6)"));
        assert!(texts[1].contains("collector_return_from`: 21 liegt über bag_volume_gear (20)"));
        assert!(texts[2].contains("forage_return_from`: 8 liegt über bag_volume (6)"));
        let texts = found(ItemsBalance {
            bin_days: vec![Weekday::Monday, Weekday::Friday, Weekday::Monday],
            ..ItemsBalance::default()
        });
        assert_eq!(texts.len(), 1, "{texts:#?}");
        assert!(texts[0].contains("balance.items.bin_days"));
        assert!(texts[0].contains("Monday steht mehrfach"));
    }
}
