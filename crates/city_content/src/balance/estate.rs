//! Abschnitt „Hauskauf“ des Balancing-Profils (M5, Notiz 0093).

use super::check_range;
use crate::UnitKind;
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::Money;
use serde::{Deserialize, Serialize};

/// Das eine Haus, das der Makler dem Spieler anbietet, und wie er es bezahlt. Der Standard im
/// Code bietet nichts an.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EstateBalance {
    /// Gebäude im Viertel des Spielers (`BuildingDef::id`); `None`: kein Angebot.
    pub building: Option<String>,
    /// Kaufpreis. Was nach der Anzahlung bleibt, zahlt er in Wochenraten an den Verkäufer.
    pub price: Money,
    pub down_payment: Money,
    /// Kaufnebenkosten in Prozent des Kaufpreises, beim Kauf fällig.
    pub closing_cost_percent: u32,
    pub weekly_rate: Money,
    /// Grundsteuer je Woche.
    pub weekly_tax: Money,
    /// Bei der wievielten Fälligkeit mit offenem Rückstand das Haus zurückgeht.
    pub max_open_rates: u32,
    /// Frist einer Handwerkerrechnung in Tagen (Notiz 0097).
    pub bill_days: u32,
    /// So viele Reparaturen dürfen zugleich unbezahlt sein, wenn das Geld nicht für alle reicht.
    pub max_unpaid_repairs: u32,
    /// Mahngebühr in Prozent auf das, was nach der Abbuchung am Ende der Frist offen ist.
    pub bill_late_fee_percent: u32,
}

impl Default for EstateBalance {
    fn default() -> Self {
        Self {
            building: None,
            price: Money::from_euros(4_000),
            down_payment: Money::from_euros(1_000),
            closing_cost_percent: 8,
            weekly_rate: Money::from_euros(100),
            weekly_tax: Money::from_euros(20),
            max_open_rates: 3,
            bill_days: 3,
            max_unpaid_repairs: 1,
            bill_late_fee_percent: 5,
        }
    }
}

impl EstateBalance {
    pub fn closing_costs(&self) -> Money {
        self.price.percent(i64::from(self.closing_cost_percent))
    }

    /// Was er beim Kauf auf einmal braucht.
    pub fn due_at_purchase(&self) -> Money {
        self.down_payment + self.closing_costs()
    }

    /// Was danach in Raten offen ist.
    pub fn financed(&self) -> Money {
        self.price - self.down_payment
    }

    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let most = Money::from_euros(1_000_000);
        let mut money = |field: &str, value, min, max| {
            check_range(&mut out, &format!("estate.{field}"), value, min, max);
        };
        money("price", self.price, Money(1), most);
        // Sonst wäre etwas zu viel gezahlt.
        money("down_payment", self.down_payment, Money::ZERO, self.price);
        money("weekly_rate", self.weekly_rate, Money(1), most);
        money("weekly_tax", self.weekly_tax, Money::ZERO, most);
        let percent = self.closing_cost_percent;
        check_range(&mut out, "estate.closing_cost_percent", percent, 0, 100);
        let open = self.max_open_rates;
        check_range(&mut out, "estate.max_open_rates", open, 1, 52);
        check_range(&mut out, "estate.bill_days", self.bill_days, 0, 28);
        let unpaid = self.max_unpaid_repairs;
        check_range(&mut out, "estate.max_unpaid_repairs", unpaid, 0, 100);
        let fee = self.bill_late_fee_percent;
        check_range(&mut out, "estate.bill_late_fee_percent", fee, 0, 100);
        out
    }
}

/// Das Haus gibt es in jedem Viertel mit Spielerwohnung, und der Spieler wohnt nicht darin zur
/// Miete: Sonst zahlte er sich selbst. Gehört es der Stadt, gibt es dort kein Angebot.
pub(crate) fn check_estate(registry: &Registry, issues: &mut Issues) {
    let Some(wanted) = &registry.balance.estate.building else {
        return;
    };
    for (id, district) in registry.districts() {
        let Some((home, _)) = district.player_unit() else {
            continue;
        };
        let found = district.buildings.iter().find(|b| &b.id == wanted);
        let problem = match found {
            None => "gibt es nicht",
            Some(b) if b.id == home.id => "enthält die Wohnung des Spielers",
            Some(b) if !b.units.iter().any(|u| u.kind == UnitKind::Apartment) => {
                "hat keine Wohnung"
            }
            Some(_) => continue,
        };
        let error = ContentError::Invalid {
            id: "balance.estate.building".into(),
            reason: format!("`{wanted}` im Viertel `{id}` {problem}"),
        };
        issues.push(Rule::References, "balance.ron", error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

    /// Ausgeliefert ist der Standard im Code, dazu das Haus. Unmögliche Werte lehnt das Laden
    /// mit dem Namen des Felds ab.
    #[test]
    fn standard_und_bereiche() {
        let registry = Registry::load_dir(CONTENT).unwrap();
        let shipped = &registry.balance.estate;
        let standard = EstateBalance {
            building: Some("house_c".into()),
            ..EstateBalance::default()
        };
        assert_eq!(shipped, &standard);
        let sums = [shipped.due_at_purchase(), shipped.financed()];
        assert_eq!(sums, [1_320, 3_000].map(Money::from_euros));
        for (part, field) in [
            ("price: 0", "estate.price"),
            ("down_payment: -1", "estate.down_payment"),
            ("price: 100, down_payment: 101", "estate.down_payment"),
            ("weekly_rate: 0", "estate.weekly_rate"),
            ("weekly_tax: -1", "estate.weekly_tax"),
            ("closing_cost_percent: 101", "estate.closing_cost_percent"),
            ("max_open_rates: 0", "estate.max_open_rates"),
        ] {
            let def: BalanceDef = ron::from_str(&format!("Balance(estate: ({part}))")).unwrap();
            let error = def.validate().unwrap_err().to_string();
            assert!(error.contains(field), "{part}: {error}");
        }
    }

    /// Nur ein Haus, das es gibt und das jemand verkaufen kann.
    #[test]
    fn haus_passt_zum_viertel() {
        for (building, problem) in [
            ("house_z", "gibt es nicht"),
            ("house_a", "enthält die Wohnung des Spielers"),
            ("kiosk_house", "hat keine Wohnung"),
        ] {
            let mut registry = Registry::load_dir(CONTENT).unwrap();
            registry.balance.estate.building = Some(building.into());
            let mut issues = Issues::default();
            check_estate(&registry, &mut issues);
            let found: Vec<String> = issues.0.iter().map(|i| i.error.to_string()).collect();
            assert!(
                matches!(&found[..], [only] if only.contains(problem)),
                "{building}: {found:?}"
            );
        }
    }
}
