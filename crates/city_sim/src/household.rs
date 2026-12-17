//! Haushalt (Issue #52): Schwellen für Bedingungen, die Balance-Werte
//! brauchen. Die Verteilung der Haushaltsaufgaben folgt in diesem Modul.

use bevy_ecs::prelude::Resource;
use city_content::Registry;
use city_core::Money;

/// Schwellen für Bedingungen mit Balance-Werten (`FoodBankEligible`). Aus
/// dem Content abgeleitet, nicht im Hash (wie `GoodsRules`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EligibilityRules {
    /// Tafelberechtigt ist ein Haushalt mit Kasse unter diesem Betrag mal
    /// der Zahl seiner Mitglieder.
    pub food_bank_threshold_per_member: Money,
}

impl EligibilityRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            food_bank_threshold_per_member: registry
                .balance
                .household
                .food_bank_threshold_per_member,
        }
    }

    /// Ist ein Haushalt mit `members` Mitgliedern und Kasse `balance`
    /// tafelberechtigt? Ohne Haushalt (`balance == None`) oder ohne
    /// Mitglieder nie.
    pub fn food_bank_eligible(&self, balance: Option<Money>, members: u32) -> bool {
        members > 0
            && balance.is_some_and(|b| b < self.food_bank_threshold_per_member.times(members))
    }
}
