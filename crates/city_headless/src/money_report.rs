//! Geld-Kennzahlen und die Geld-Erhaltung (2.4): Summen des Kontenbuchs (Zustand)
//! am Ende jedes Tages, nicht der Ringpuffer der Buchungen.

use crate::Violation;
use city_content::Expectation;
use city_core::{FlowCategory, HouseholdId, Money, SimTime};
use city_sim::{AccountId, Households, Ledger, SimWorld};
use serde::Serialize;
use std::collections::BTreeMap;

/// Geld-Kennzahlen eines Spieltags (2.4), alle Beträge in ganzen Cent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MoneyMetrics {
    /// Geldmenge im Viertel: Summe aller Konten am Ende des Tages.
    pub total: Money,
    /// Wachstum der Geldmenge in der Woche, die mit diesem Tag endet, vom Ende
    /// des ersten Zahltags an (`geldmenge_woche`, in Cent; Issue #58). An allen
    /// anderen Tagen fehlt der Schlüssel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_growth: Option<Money>,
    /// Zuflüsse aus der Außenwelt an diesem Tag, je Kategorie.
    pub inflows: BTreeMap<String, Money>,
    /// Abflüsse in die Außenwelt an diesem Tag, je Kategorie.
    pub outflows: BTreeMap<String, Money>,
    /// Kleinster Kontostand einer Haushaltskasse.
    pub household_min: Money,
    /// Median der Haushaltskassen (bei gerader Anzahl der untere).
    pub household_median: Money,
    /// Kontostand je Betrieb (`<viertel>/<einheit>`).
    pub businesses: BTreeMap<String, Money>,
    /// Kontostand je NPC-Eigentümer (`<viertel>/<eigentümer>`, Issue #54).
    pub owners: BTreeMap<String, Money>,
}

impl MoneyMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert), ohne Eigentümer und
    /// Wochenwachstum: Die hängen weiter hinten an.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let cents = |amount: &Money| amount.cents().to_string();
        let mut rows = vec![("geldmenge_cent", "", cents(&self.total))];
        for (metric, flows) in [
            ("zufluss_cent", &self.inflows),
            ("abfluss_cent", &self.outflows),
        ] {
            rows.extend(flows.iter().map(|(cat, sum)| (metric, &**cat, cents(sum))));
        }
        rows.push(("haushalt_min_cent", "", cents(&self.household_min)));
        rows.push(("haushalt_median_cent", "", cents(&self.household_median)));
        let businesses = self.businesses.iter();
        rows.extend(businesses.map(|(key, balance)| ("betrieb_cent", &**key, cents(balance))));
        rows
    }

    /// `eigentuemer_cent` je NPC-Eigentümer.
    pub(crate) fn owner_rows(&self) -> impl Iterator<Item = (&'static str, &str, i64)> {
        let owners = self.owners.iter();
        owners.map(|(owner, balance)| ("eigentuemer_cent", owner.as_str(), balance.cents()))
    }

    /// `geldmenge_woche`, nur am Ende einer Woche.
    pub(crate) fn week_row(&self) -> Option<(&'static str, &'static str, i64)> {
        let growth = self.week_growth?;
        Some(("geldmenge_woche", "", growth.cents()))
    }
}

/// Geld-Erhaltung über einen Spieltag (`day` ist der 1-basierte Tag, der
/// gerade endete): Die Geldmenge darf sich nur um die protokollierten
/// Außenwelt-Ströme des Tages ändern, auf den Cent genau.
pub fn check_money_conservation(before: &Ledger, after: &Ledger, day: u64) -> Option<Violation> {
    let change = after.total_balance() - before.total_balance();
    let net = |l: &Ledger| l.total_inflow() - l.total_outflow();
    let flows = net(after) - net(before);
    let opened = after.total_opening() - before.total_opening();
    let gap = change - flows - opened;
    (gap != Money::ZERO).then(|| Violation {
        day,
        at: SimTime::at(day, 0, 0),
        agent: None,
        rule: Expectation::MoneyConservation.rule().into(),
        message: format!(
            "Geldmenge änderte sich um {change}, protokollierte Außenwelt-Ströme um {flows}: \
             {gap} ohne Gegenbuchung"
        ),
    })
}

/// Geld-Kennzahlen am Ende eines Tages; Ströme als Differenz zum Vortag.
/// Minimum und Median zählen nur Kassen bestehender Haushalte: Die Kasse
/// eines weggezogenen Haushalts bleibt mit Stand null im Kontenbuch stehen
/// (Entscheidungsnotiz 0019). Der Haushalt `player` des Spielers zählt dabei nicht
/// mit, in der Geldmenge schon (Notiz 0050).
pub(crate) fn money_metrics(
    before: &Ledger,
    after: &Ledger,
    current: &Households,
    player: Option<HouseholdId>,
) -> MoneyMetrics {
    let diff = |now: &BTreeMap<FlowCategory, Money>, then: &BTreeMap<FlowCategory, Money>| {
        now.iter()
            .map(|(cat, sum)| {
                let previous = then.get(cat).copied().unwrap_or_default();
                (cat.as_str().to_owned(), *sum - previous)
            })
            .filter(|(_, d)| *d != Money::ZERO)
            .collect()
    };
    let mut households: Vec<Money> = Vec::new();
    let mut businesses = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for (id, account) in after.accounts() {
        match id {
            AccountId::Household(hh) if current.0.contains_key(hh) && Some(*hh) != player => {
                households.push(account.balance);
            }
            AccountId::Business(key) => {
                businesses.insert(key.clone(), account.balance);
            }
            AccountId::Owner(key) => {
                owners.insert(key.clone(), account.balance);
            }
            _ => {}
        }
    }
    households.sort_unstable();
    MoneyMetrics {
        total: after.total_balance(),
        week_growth: None,
        inflows: diff(after.inflows(), before.inflows()),
        outflows: diff(after.outflows(), before.outflows()),
        household_min: households.first().copied().unwrap_or_default(),
        household_median: households
            .get(households.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or_default(),
        businesses,
        owners,
    }
}

/// Misst das Geld je Tag und prüft die Geld-Erhaltung.
pub(crate) struct MoneyLog {
    conserve: bool,
    /// Kontenbuch am Ende des Vortags.
    before: Ledger,
}

impl MoneyLog {
    pub(crate) fn new(expectations: &[Expectation], sim: &SimWorld) -> Self {
        Self {
            conserve: expectations.contains(&Expectation::MoneyConservation),
            before: sim.ledger().clone(),
        }
    }

    pub(crate) fn day_end(
        &mut self,
        sim: &SimWorld,
        violations: &mut Vec<Violation>,
    ) -> MoneyMetrics {
        let ledger = sim.ledger().clone();
        if self.conserve {
            let day = sim.now().day();
            violations.extend(check_money_conservation(&self.before, &ledger, day));
        }
        let households = sim.world().resource::<Households>();
        let player = sim.player_household();
        let metrics = money_metrics(&self.before, &ledger, households, player);
        self.before = ledger;
        metrics
    }
}
