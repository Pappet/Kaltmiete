//! Balance-Profile (M5, Notiz 0099): `content/balance_<name>.ron` nennt nur, was anders ist als
//! in `balance.ron`. Ein Szenario wählt eines mit `balance: Some("<name>")`.

use super::BalanceDef;
use city_core::Money;
use serde::{Deserialize, Serialize};

/// Abweichungen von `balance.ron`. Was fehlt, bleibt. Nur die Werte, die den Weg zum ersten
/// Haus bestimmen: Mehr Regler böten an, was niemand gemessen hat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BalanceProfile {
    pub player: PlayerProfile,
    pub estate: EstateProfile,
}

/// Siehe [`super::PlayerBalance`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerProfile {
    pub balance: Option<Money>,
}

/// Siehe [`super::EstateBalance`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EstateProfile {
    pub price: Option<Money>,
    pub down_payment: Option<Money>,
    pub closing_cost_percent: Option<u32>,
    pub weekly_rate: Option<Money>,
    pub weekly_tax: Option<Money>,
}

impl BalanceProfile {
    /// Setzt die genannten Werte in `balance`.
    pub fn apply(&self, balance: &mut BalanceDef) {
        fn set<T: Copy>(target: &mut T, change: Option<T>) {
            *target = change.unwrap_or(*target);
        }
        let Self { player, estate } = self;
        set(&mut balance.player.balance, player.balance);
        let to = &mut balance.estate;
        set(&mut to.price, estate.price);
        set(&mut to.down_payment, estate.down_payment);
        set(&mut to.closing_cost_percent, estate.closing_cost_percent);
        set(&mut to.weekly_rate, estate.weekly_rate);
        set(&mut to.weekly_tax, estate.weekly_tax);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registry, ScenarioDef};

    const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

    fn scenario(balance: Option<&str>) -> ScenarioDef {
        ScenarioDef {
            balance: balance.map(str::to_owned),
            ..ScenarioDef::ad_hoc("mini", 1, 1)
        }
    }

    /// Nur was in der Datei steht, ändert sich, auch beim Laden eines Spielstands. Ohne
    /// Profil gilt `balance.ron`.
    #[test]
    fn profil_aendert_nur_seine_werte() {
        let normal = Registry::load_dir(CONTENT).unwrap().balance;
        let mut wanted = normal.clone();
        wanted.estate.down_payment = Money::ZERO;
        for (name, balance) in [(None, &normal), (Some("mvp"), &wanted)] {
            for scenario in [scenario(name), scenario(name).for_restore()] {
                let mut registry = Registry::load_dir(CONTENT).unwrap();
                scenario.apply(&mut registry).unwrap();
                assert_eq!(&registry.balance, balance, "{name:?}");
            }
        }
    }

    /// Jedes Feld kommt an seiner Stelle an.
    #[test]
    fn jedes_feld_wirkt() {
        let profile: BalanceProfile = ron::from_str(
            "(player: (balance: Some(1)), estate: (price: Some(2), down_payment: Some(3), \
             closing_cost_percent: Some(4), weekly_rate: Some(5), weekly_tax: Some(6)))",
        )
        .unwrap();
        let mut balance = BalanceDef::default();
        profile.apply(&mut balance);
        let mut wanted = BalanceDef::default();
        wanted.player.balance = Money(1);
        wanted.estate.price = Money(2);
        wanted.estate.down_payment = Money(3);
        wanted.estate.closing_cost_percent = 4;
        wanted.estate.weekly_rate = Money(5);
        wanted.estate.weekly_tax = Money(6);
        assert_eq!(balance, wanted);
    }

    /// Ein Tippfehler im Namen oder im Feld und ein unmöglicher Wert fallen auf, der Wert
    /// schon beim Prüfen des Contents, auch wenn kein Szenario das Profil nutzt.
    #[test]
    fn fehler_fallen_auf() {
        let mut registry = Registry::load_dir(CONTENT).unwrap();
        let error = scenario(Some("mpv")).apply(&mut registry).unwrap_err();
        let error = error.to_string();
        assert!(error.contains("mpv") && error.contains("`mvp`"), "{error}");
        assert!(ron::from_str::<BalanceProfile>("(estate: (prize: Some(1)))").is_err());

        let profile = registry.balance_profiles.get_mut("mvp").unwrap();
        profile.estate.price = Some(Money::ZERO);
        let error = registry.validate().unwrap_err().to_string();
        assert!(error.contains("balance.estate.price"), "{error}");
    }
}
