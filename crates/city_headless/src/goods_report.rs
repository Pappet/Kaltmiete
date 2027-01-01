//! Waren-Kennzahlen und die Waren-Erhaltung (Issue #49): am Ende jedes Tages die
//! Zähler in `GoodsCounters` und die Posten in `Items` (Zustand), nicht die
//! Waren-Ereignisse.

use crate::{LooseMetrics, Violation, account_key};
use city_content::{Expectation, Registry};
use city_core::{Money, SimTime};
use city_sim::{AccountId, GoodsCounters, ItemLocation, Items, ReturnCause, SimWorld};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Waren-Kennzahlen eines Spieltags (Issue #49). Ströme sind Tagesdifferenzen
/// der Zähler in `GoodsCounters` (Zustand), Bestände gelten am Tagesende.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GoodsMetrics {
    /// Einkäufe (Stück) je `<betrieb>/<ware>`, z. B. `mini/bakery/bread`.
    pub purchases: BTreeMap<String, u64>,
    /// Umsatz je Betrieb (`<viertel>/<einheit>`).
    pub revenue: BTreeMap<String, Money>,
    /// Zurückgegebene Ware (Stück) je Grund („Ungeduld“, „Wegzug“ …).
    pub returned: BTreeMap<String, u64>,
    /// Verzehr (Stück) je Warentyp.
    pub consumed: BTreeMap<String, u64>,
    /// Eigene Ware der Haushalte in Objekten (Kühlschrank) je Warentyp am
    /// Tagesende (Stück).
    pub stock_households: BTreeMap<String, u64>,
    /// Posten ohne Eigentümer am Tagesende, die weder lose liegen noch in
    /// einem öffentlichen Behälter stecken (immer 0).
    pub ownerless: u64,
    /// Unbezahlte Posten bei Agenten ohne Task am Tagesende (immer 0).
    pub unpaid_without_task: u64,
    /// Lose Gegenstände (Issue #79).
    pub loose: LooseMetrics,
}

impl GoodsMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert): Ströme und Vorrat nur mit Werten,
    /// die beiden Invarianten immer.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = Vec::new();
        for (key, n) in &self.purchases {
            rows.push(("einkaeufe", key, n.to_string()));
        }
        for (business, sum) in &self.revenue {
            rows.push(("umsatz_cent", business, sum.cents().to_string()));
        }
        for (metric, per_key) in [
            ("rueckgaben", &self.returned),
            ("verzehr", &self.consumed),
            ("vorrat_stueck", &self.stock_households),
        ] {
            rows.extend(per_key.iter().map(|(k, n)| (metric, &**k, n.to_string())));
        }
        rows.push(("ware_ohne_eigentuemer", "", self.ownerless.to_string()));
        let unpaid = self.unpaid_without_task.to_string();
        rows.push(("unbezahlt_ohne_task", "", unpaid));
        let loose = self.loose.csv_rows().into_iter();
        rows.extend(loose.map(|(metric, key, n)| (metric, key, n.to_string())));
        rows
    }
}

/// Waren-Kennzahlen am Ende eines Tages; Ströme als Differenz der Zähler zum
/// Vortag (`before`).
pub(crate) fn goods_metrics(before: &GoodsCounters, sim: &SimWorld) -> GoodsMetrics {
    let world = sim.world();
    let items = world.resource::<Items>();
    let after = items.counters();
    fn diff<K: Ord + Clone>(now: &BTreeMap<K, u64>, then: &BTreeMap<K, u64>) -> Vec<(K, u64)> {
        now.iter()
            .filter_map(|(k, n)| {
                let d = n - then.get(k).copied().unwrap_or(0);
                (d > 0).then(|| (k.clone(), d))
            })
            .collect()
    }
    let mut m = GoodsMetrics::default();
    for ((business, good), n) in diff(&after.sold, &before.sold) {
        *m.purchases
            .entry(format!("{}/{good}", account_key(&business)))
            .or_default() += n;
    }
    for (business, sum) in &after.revenue {
        let d = *sum - before.revenue.get(business).copied().unwrap_or_default();
        if d != Money::ZERO {
            *m.revenue.entry(account_key(business)).or_default() += d;
        }
    }
    for ((_, cause), n) in diff(&after.returned, &before.returned) {
        *m.returned.entry(cause.as_str().to_owned()).or_default() += n;
    }
    m.consumed = diff(&after.consumed, &before.consumed)
        .into_iter()
        .collect();
    for (_, item) in items.iter() {
        if matches!(item.location, ItemLocation::InObject { .. })
            && matches!(item.owner, Some(AccountId::Household(_)))
        {
            *m.stock_households.entry(item.good.clone()).or_default() += u64::from(item.qty);
        }
    }
    m.ownerless = city_sim::goods::loose::ownerless_misplaced(world) as u64;
    m.unpaid_without_task = city_sim::goods::unpaid_without_task(world) as u64;
    m.loose = LooseMetrics::measure(before, sim);
    m
}

/// Waren-Erhaltung am Ende des Tages `day` (1-basiert, Issue #49): je
/// Warentyp die Erhaltungslücke, gemeldet an dem Tag, an dem sie sich ändert
/// (`gaps` hält die Lücke vom Vortag; eine bleibende Lücke wird nicht jeden
/// Tag neu gemeldet), dazu herrenlose Ware, unbezahlte Ware ohne Task, die
/// Welt-Invarianten und das Sicherheitsnetz (Rückgabe bei Taskende).
pub fn check_item_conservation(
    registry: &Registry,
    sim: &SimWorld,
    before: &GoodsCounters,
    metrics: &GoodsMetrics,
    gaps: &mut BTreeMap<String, i64>,
    day: u64,
) -> Vec<Violation> {
    let world = sim.world();
    let items = world.resource::<Items>();
    let violation = |message: String| Violation {
        day,
        at: SimTime::at(day, 0, 0),
        agent: None,
        rule: Expectation::ItemConservation.rule().into(),
        message,
    };
    let mut goods: BTreeSet<String> = registry.goods.keys().cloned().collect();
    goods.extend(items.iter().map(|(_, item)| item.good.clone()));
    let mut out = Vec::new();
    for good in goods {
        let gap = items.conservation_gap(&good);
        let previous = gaps.insert(good.clone(), gap).unwrap_or(0);
        if gap != previous {
            out.push(violation(format!("Ware `{good}`: Lücke {gap} (Tag {day})")));
        }
    }
    if metrics.ownerless > 0 {
        out.push(violation(format!(
            "{} Posten ohne Eigentümer, weder lose noch im öffentlichen Behälter",
            metrics.ownerless
        )));
    }
    // Enthält „unbezahlte Ware ohne Task“.
    for v in city_sim::goods::world_invariant_violations(world) {
        out.push(violation(v));
    }
    let net = |c: &GoodsCounters| -> u64 {
        c.returned
            .iter()
            .filter(|((_, cause), _)| *cause == ReturnCause::TaskEnded)
            .map(|(_, n)| n)
            .sum()
    };
    let caught = net(items.counters()) - net(before);
    if caught > 0 {
        out.push(violation(format!(
            "{caught} Stück zurückgegeben, weil ein Task mit unbezahlter Ware endete"
        )));
    }
    out
}

/// Misst die Waren je Tag und prüft die Waren-Erhaltung.
pub(crate) struct GoodsLog {
    conserve: bool,
    /// Zähler am Ende des Vortags.
    pub(crate) before: GoodsCounters,
    /// Erhaltungslücke am Ende des Vortags je Warentyp.
    gaps: BTreeMap<String, i64>,
}

impl GoodsLog {
    pub(crate) fn new(expectations: &[Expectation], sim: &SimWorld) -> Self {
        Self {
            conserve: expectations.contains(&Expectation::ItemConservation),
            before: sim.world().resource::<Items>().counters().clone(),
            gaps: BTreeMap::new(),
        }
    }

    pub(crate) fn day_end(
        &mut self,
        registry: &Registry,
        sim: &SimWorld,
        violations: &mut Vec<Violation>,
    ) -> GoodsMetrics {
        let metrics = goods_metrics(&self.before, sim);
        if self.conserve {
            let (before, gaps, day) = (&self.before, &mut self.gaps, sim.now().day());
            let found = check_item_conservation(registry, sim, before, &metrics, gaps, day);
            violations.extend(found);
        }
        self.before = sim.world().resource::<Items>().counters().clone();
        metrics
    }
}
