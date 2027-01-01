//! Was dem Spieler von den Mieten aus seinem Haus bleibt, zählt gegen seine Sozialleistung
//! (Notiz 0099).
//!
//! - **Gezählt** wird nur, was gebucht ist: eingegangene Miete, auch nachgezahlte, minus
//!   Nebenkosten, Grundsteuer und Raten. Kaution, Kaufpreis und Reparaturen zählen nicht.
//! - **Zeitraum:** seit dem letzten Zahltag, wie beim Lohn. Die Sozialleistung kommt montags vor
//!   den Mieten; die vom selben Morgen zählen also eine Woche später, und jede genau einmal.
//! - **Nie negativ:** Blieb weniger als nichts, gilt 0, und ein Minus wandert nicht in die nächste
//!   Woche.

use super::household_of_player;
use super::recap::RecapKind;
use crate::determinism::StateHasher;
use crate::economy::Ledger;
use bevy_ecs::prelude::*;
use city_core::{HouseholdId, Money};
use serde::{Deserialize, Serialize};

/// Mieten minus Kosten seines Hauses seit dem letzten Zahltag. Steht am Rückblick, weil dort
/// jede seiner Buchungen ankommt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HouseIncome(Money);

impl HouseIncome {
    /// Zählt eine gelungene Buchung in seine Kasse (`received`) oder aus ihr.
    pub(super) fn count(&mut self, kind: RecapKind, received: bool, amount: Money) {
        match (kind, received) {
            (RecapKind::Rent | RecapKind::RentArrears, true) => self.0 += amount,
            (RecapKind::Utilities | RecapKind::PropertyTax | RecapKind::HouseRate, false) => {
                self.0 -= amount;
            }
            _ => {}
        }
    }

    /// Schreibt nichts, solange nichts gezählt ist: Ohne Haus bleibt jeder Hash gleich.
    pub(super) fn hash_into(self, h: &mut StateHasher) {
        if self.0 != Money::ZERO {
            h.write_str("house_income");
            h.write_u64(self.0.cents() as u64);
        }
    }
}

/// Der Haushalt des Spielers und was ihm seit dem letzten Zahltag aus dem Haus blieb. Danach
/// beginnt die nächste Woche.
pub(crate) fn take(world: &mut World) -> Option<(HouseholdId, Money)> {
    let household = household_of_player(world)?;
    let recap = world
        .resource_mut::<Ledger>()
        .into_inner()
        .recap
        .as_mut()
        .filter(|recap| recap.household == household)?;
    let HouseIncome(net) = std::mem::take(&mut recap.house);
    Some((household, net.max(Money::ZERO)))
}
