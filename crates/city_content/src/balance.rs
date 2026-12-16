//! Balancing-Profil `content/balance.ron` (Projektplan, „Balancing-Ziele“;
//! Umsetzungsplan M2; Entscheidungsnotiz 0019).
//!
//! Das Profil ist in Abschnitte gegliedert. Jedes Issue, das Balancing-Werte
//! braucht, ergänzt **einen eigenen Abschnitt** als weiteres Feld von
//! [`BalanceDef`] (mit eigenem Typ, eigener Validierung und
//! `#[serde(default)]`, damit ältere Profile weiter laden), statt bestehende
//! Abschnitte umzubauen. Vorgesehen sind u. a. Außentemperatur (2.7,
//! Untermodul `climate`), Verschleiß und Handwerker (2.8) und Miete (2.9).
//!
//! Auch die Strukturen innerhalb eines Abschnitts tragen `#[serde(default)]`
//! auf Containerebene: Fehlende Felder bekommen ihren Standardwert, ein
//! teilweise angegebener Abschnitt lädt also. Ein neues Feld in einem
//! bestehenden Abschnitt braucht deshalb nur einen passenden `Default`.
//!
//! Geldbeträge stehen in ganzen Cent ([`Money`]); Wochenlöhne bleiben als
//! ganze Euro in `roles.ron` (`RoleDef::weekly_wage`).

use crate::registry::ContentError;
use city_core::Money;
use serde::{Deserialize, Serialize};

mod climate;
pub(crate) use climate::check_heat_loss;
pub use climate::{ClimateBalance, ComfortClimateDef, HOURS_PER_DAY, MAX_CLIMATE_RATE_PER_HOUR};

/// Inhalt von `content/balance.ron`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Balance")]
pub struct BalanceDef {
    /// Geld: Startguthaben, Sozialleistung, Lohntakt (2.4).
    #[serde(default)]
    pub money: MoneyBalance,
    /// Raumklima: Außentemperatur-Kurve, Heizen, Wärmeverlust, Komfort (2.7).
    #[serde(default)]
    pub climate: ClimateBalance,
    /// Warteschlangen und Mehrpersonen-Interaktionen: Ungeduld, Wartefrist
    /// auf Mitakteure (2.2).
    #[serde(default)]
    pub queues: QueueBalance,
    /// Waren: Herkunft der Ware bis zur Lieferung (2.3, Issue #49).
    #[serde(default)]
    pub goods: GoodsBalance,
}

/// Abschnitt „Waren“ (2.3, Issue #49).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoodsBalance {
    /// Platzhalter bis 2.5 (Lieferung, Backen, Ausverkauf): Ist eine Auslage
    /// leer, entsteht beim Nehmen genau ein Stück (gezählt als Erzeugung
    /// „Nachfüllen“). Mit `false` ist eine leere Auslage ausverkauft.
    pub restock_on_demand: bool,
}

impl Default for GoodsBalance {
    /// Ohne Abschnitt füllt sich eine Auslage bei Bedarf selbst, damit
    /// Profile und Test-Registries ohne `goods` dasselbe Verhalten haben wie
    /// der ausgelieferte Content.
    fn default() -> Self {
        Self {
            restock_on_demand: true,
        }
    }
}

/// Abschnitt „Geld“ (2.4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyBalance {
    #[serde(default)]
    pub start_balance: StartBalances,
    #[serde(default)]
    pub social_benefit: SocialBenefitDef,
    #[serde(default)]
    pub wages: WagesDef,
}

/// Startguthaben je Kontoart in Cent. Negative Werte sind ungültig.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartBalances {
    /// Haushaltskasse eines Haushalts.
    pub household: Money,
    /// Konto eines Betriebs (Ladeneinheit).
    pub business: Money,
    /// Konto eines NPC-Eigentümers (`BuildingDef::owner`).
    pub owner: Money,
}

/// Sozialleistung, Teil Grundbedarf (2.4). Der Wohnkostenanteil folgt mit
/// den Mieten (2.9).
///
/// Regel: Ein Haushalt, dessen Wocheneinkommen (Löhne und Renten aller
/// Mitglieder) unter `income_threshold_per_member` mal Mitgliederzahl liegt,
/// bekommt die Differenz zum Grundbedarf (`basic_need_per_member` mal
/// Mitgliederzahl) – eine Aufstockung, keine Pauschale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SocialBenefitDef {
    /// Wöchentlicher Grundbedarf je Haushaltsmitglied in Cent.
    pub basic_need_per_member: Money,
    /// Einkommensschwelle je Haushaltsmitglied in Cent pro Woche.
    pub income_threshold_per_member: Money,
}

/// Lohntakt. Die Beträge stehen in `roles.ron`, der Zahltag ist der
/// Wochentakt Montag 08:00 (`PERIODIC_TICKS` in `city_sim`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WagesDef {
    /// Erste Spielwoche mit Zahltag: `0` heißt Tag 0 (Montag 08:00 des
    /// Starttags), `1` heißt Tag 7. Das Startguthaben deckt die Wochen davor.
    pub first_payment_week: u64,
}

impl Default for WagesDef {
    fn default() -> Self {
        Self {
            first_payment_week: 1,
        }
    }
}

/// Abschnitt „Warteschlangen“ (2.2, Issue #48). Alle Werte in Spielminuten.
///
/// Die Ungeduldsgrenze beim Einreihen ist `patience_base_minutes` mal einem
/// Faktor aus Persönlichkeit und Dringlichkeit, begrenzt auf
/// `patience_min_minutes` bis `patience_max_minutes`. Wer bei einer
/// Mehrpersonen-Interaktion zuerst am Slot steht, wartet höchstens
/// `partner_wait_minutes` auf die übrigen Akteure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueBalance {
    /// Grundwert der Ungeduldsgrenze.
    pub patience_base_minutes: u32,
    /// Untergrenze der Ungeduldsgrenze (größer als null).
    pub patience_min_minutes: u32,
    /// Obergrenze der Ungeduldsgrenze (mindestens die Untergrenze).
    pub patience_max_minutes: u32,
    /// Höchste Wartezeit am Slot auf fehlende Mitakteure (größer als null).
    pub partner_wait_minutes: u32,
}

impl Default for QueueBalance {
    /// Startwerte wie im Entwurf zu #48, damit ein Profil ohne diesen
    /// Abschnitt gültige Warteschlangen hat.
    fn default() -> Self {
        Self {
            patience_base_minutes: 8,
            patience_min_minutes: 2,
            patience_max_minutes: 20,
            partner_wait_minutes: 10,
        }
    }
}

impl QueueBalance {
    pub fn validate(&self) -> Result<(), ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.queues.{field}"),
            reason,
        };
        for (field, value) in [
            ("patience_base_minutes", self.patience_base_minutes),
            ("patience_min_minutes", self.patience_min_minutes),
            ("partner_wait_minutes", self.partner_wait_minutes),
        ] {
            if value == 0 {
                return Err(invalid(field, "muss größer als null sein".into()));
            }
        }
        if self.patience_max_minutes < self.patience_min_minutes {
            return Err(invalid(
                "patience_max_minutes",
                format!(
                    "{} liegt unter patience_min_minutes ({})",
                    self.patience_max_minutes, self.patience_min_minutes
                ),
            ));
        }
        Ok(())
    }
}

impl BalanceDef {
    /// Erster Befund aller Abschnitte. Der Validator (`Registry::check`)
    /// prüft die Abschnitte einzeln und meldet alle Befunde.
    pub fn validate(&self) -> Result<(), ContentError> {
        self.money.validate()?;
        self.queues.validate()?;
        self.climate
            .findings()
            .into_iter()
            .next()
            .map_or(Ok(()), Err)
    }
}

impl MoneyBalance {
    pub fn validate(&self) -> Result<(), ContentError> {
        let invalid = |field: &str, value: Money| ContentError::Invalid {
            id: format!("balance.money.{field}"),
            reason: format!("Betrag {value} darf nicht negativ sein"),
        };
        let start = &self.start_balance;
        for (field, value) in [
            ("start_balance.household", start.household),
            ("start_balance.business", start.business),
            ("start_balance.owner", start.owner),
            (
                "social_benefit.basic_need_per_member",
                self.social_benefit.basic_need_per_member,
            ),
            (
                "social_benefit.income_threshold_per_member",
                self.social_benefit.income_threshold_per_member,
            ),
        ] {
            if value.is_negative() {
                return Err(invalid(field, value));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> BalanceDef {
        ron::from_str(text).unwrap()
    }

    #[test]
    fn missing_sections_take_defaults() {
        let def = parse("Balance()");
        assert_eq!(def, BalanceDef::default());
        assert_eq!(def.money.wages.first_payment_week, 1);
        def.validate().unwrap();
    }

    /// Teilweise angegebene Abschnitte laden; fehlende Felder bekommen den
    /// Standardwert.
    #[test]
    fn missing_fields_take_defaults() {
        let def = parse("Balance(money: (start_balance: (household: 100)))");
        assert_eq!(def.money.start_balance.household, Money(100));
        assert_eq!(def.money.start_balance.business, Money::ZERO);
        assert_eq!(def.money.start_balance.owner, Money::ZERO);
        let def = parse("Balance(money: (wages: ()))");
        assert_eq!(def.money.wages, WagesDef::default());
        assert_eq!(def.money.wages.first_payment_week, 1);
        let def = parse("Balance(money: (social_benefit: (basic_need_per_member: 5)))");
        assert_eq!(def.money.social_benefit.basic_need_per_member, Money(5));
        assert_eq!(
            def.money.social_benefit.income_threshold_per_member,
            Money::ZERO
        );
        def.validate().unwrap();
    }

    /// Abnahme #50: Ein negatives Startguthaben wird abgelehnt.
    #[test]
    fn negative_start_balance_is_rejected() {
        let def =
            parse("Balance(money: (start_balance: (household: 100, business: -1, owner: 0)))");
        let err = def.validate().unwrap_err().to_string();
        assert!(
            err.contains("balance.money.start_balance.business"),
            "{err}"
        );
        assert!(err.contains("-0,01 €"), "{err}");
    }

    /// Abschnitt `queues` (#48): Standardwerte ohne Abschnitt, teilweise
    /// Angaben laden, ungültige Werte werden mit Feldnamen gemeldet.
    #[test]
    fn queue_section_defaults_and_validation() {
        let def = parse("Balance()");
        assert_eq!(
            def.queues,
            QueueBalance {
                patience_base_minutes: 8,
                patience_min_minutes: 2,
                patience_max_minutes: 20,
                partner_wait_minutes: 10,
            }
        );
        let def = parse("Balance(queues: (partner_wait_minutes: 5))");
        assert_eq!(def.queues.partner_wait_minutes, 5);
        assert_eq!(def.queues.patience_base_minutes, 8);
        def.validate().unwrap();

        let err = parse("Balance(queues: (partner_wait_minutes: 0))")
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("balance.queues.partner_wait_minutes"), "{err}");
        let err = parse("Balance(queues: (patience_min_minutes: 30))")
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("balance.queues.patience_max_minutes"), "{err}");
    }

    #[test]
    fn negative_social_benefit_is_rejected() {
        let def = parse(
            "Balance(money: (social_benefit: (basic_need_per_member: -5, \
             income_threshold_per_member: 0)))",
        );
        assert!(def.validate().is_err());
    }

    /// Abschnitt `goods` (#49): ohne Abschnitt und ohne Feld füllt sich eine
    /// Auslage bei Bedarf selbst; `false` lässt sich setzen.
    #[test]
    fn goods_section_defaults_to_restock_on_demand() {
        assert!(parse("Balance()").goods.restock_on_demand);
        assert!(parse("Balance(goods: ())").goods.restock_on_demand);
        assert!(BalanceDef::default().goods.restock_on_demand);
        let def = parse("Balance(goods: (restock_on_demand: false))");
        assert!(!def.goods.restock_on_demand);
        def.validate().unwrap();
    }
}
