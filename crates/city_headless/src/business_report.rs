//! Betriebs-Kennzahlen (Issue #51): Tagesdifferenzen der Zähler in
//! `BusinessCounters` und der Bestand des Betriebs in `Items` am Tagesende;
//! „heute geschlossen“ liest den Öffnungsplan des Tages. Die Erwartung
//! „Ladenschluss“ und `restkunden_max_min` messen die Kundschaft in der
//! Einheit an zusätzlichen Haltepunkten nach jedem Ladenschluss aus dem
//! Zustand (`SimWorld::business_closings`, `SimWorld::customers_in`). Weil der
//! Lauf mit Ereignissprung gleich dem ohne ist, ändern sie nichts.

use crate::{Violation, account_key};
use city_content::{Expectation, Supply};
use city_core::{AgentId, Money, SimTime};
use city_sim::business::{
    BusinessCatalog, BusinessCounters, Businesses, SubstituteCounters, is_deposit_machine,
};
use city_sim::{AccountId, ItemLocation, ItemStatus, Items, SimWorld};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Kennzahlen eines Betriebs an einem Spieltag (Issue #51, Entwurf 9).
/// Ströme sind Tagesdifferenzen der Zähler in `BusinessCounters` (Zustand);
/// Bestand und „heute geschlossen“ gelten am Tagesende.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BusinessMetrics {
    /// Zufluss von Laufkundschaft (`laufkundschaft_cent`).
    pub walk_in_revenue: Money,
    /// Wareneinkauf: Lieferungen und Zutaten (`wareneinkauf_cent`, O6).
    pub purchase_cost: Money,
    /// Eigener Bestand in Objekten (Auslagen) je Ware am Tagesende
    /// (`bestand_stueck`), jede Ware des Sortiments.
    pub stock: BTreeMap<String, u64>,
    /// Geliefert je Ware (`geliefert_stueck`), nur gelieferte Waren.
    pub delivered: BTreeMap<String, u64>,
    /// Gebacken je Ware (`gebacken_stueck`), nur selbst hergestellte Waren.
    pub produced: BTreeMap<String, u64>,
    /// Abgang an Laufkundschaft je Ware (`laufkundschaft_stueck`).
    pub walk_in_units: BTreeMap<String, u64>,
    /// Ausverkauft-Minuten je Ware bei offenem Fenster (`ausverkauft_min`).
    pub sold_out_minutes: BTreeMap<String, u64>,
    /// Minuten mit offenem Kundenfenster (`geoeffnet_min`).
    pub open_minutes: u64,
    /// Ein Verkaufsraum wäre offen gewesen, hatte aber kein Kundenfenster
    /// (`heute_geschlossen`).
    pub closed_today: bool,
    /// Schichtverlängerung des gehaltenen Personals (`schichtverlaengerung_min`).
    pub extension_minutes: u64,
    /// Kundschaft, die zum Ladenschluss „Laden schließt“ bekam, auch
    /// Untätige ohne Task (`ladenschluss_gekehrt`, bis Issue #100
    /// `ladenschluss_abbrueche`). Echte Abbrüche stehen in `abbrueche` unter
    /// „Laden schließt“.
    pub swept: u64,
    /// Größter Abstand von einem Ladenschluss des Tages bis zum ersten
    /// Haltepunkt ohne Kundschaft in der Einheit (`restkunden_max_min`).
    /// Haltepunkte: der Tick nach dem Schluss und danach jede Minute, bis
    /// die Einheit leer ist (Issue #100), dazu die Prüfticks der Erwartung
    /// „Ladenschluss“.
    pub rest_max_minutes: u64,
    /// An dem Tag beendete Schichten von Vertretungen (`vertretung_schichten`, Notiz 0094).
    pub substitute_shifts: u64,
    /// Lohn dafür vom Konto des Betriebs (`vertretung_lohn_cent`).
    pub substitute_wages: Money,
}

impl BusinessMetrics {
    /// CSV-Zeilen des Betriebs `business` als (Kennzahl, Schlüssel, Wert).
    pub(crate) fn csv_rows(&self, business: &str) -> Vec<(&'static str, String, String)> {
        let of_business = |metric, value: String| (metric, business.to_owned(), value);
        let mut rows = vec![
            of_business(
                "laufkundschaft_cent",
                self.walk_in_revenue.cents().to_string(),
            ),
            of_business("wareneinkauf_cent", self.purchase_cost.cents().to_string()),
        ];
        for (metric, per_good) in [
            ("bestand_stueck", &self.stock),
            ("geliefert_stueck", &self.delivered),
            ("gebacken_stueck", &self.produced),
            ("laufkundschaft_stueck", &self.walk_in_units),
            ("ausverkauft_min", &self.sold_out_minutes),
        ] {
            let goods = per_good.iter();
            rows.extend(
                goods.map(|(good, n)| (metric, format!("{business}/{good}"), n.to_string())),
            );
        }
        for (metric, n) in [
            ("geoeffnet_min", self.open_minutes),
            ("heute_geschlossen", u64::from(self.closed_today)),
            ("schichtverlaengerung_min", self.extension_minutes),
            ("ladenschluss_gekehrt", self.swept),
            ("restkunden_max_min", self.rest_max_minutes),
            ("vertretung_schichten", self.substitute_shifts),
            ("vertretung_lohn_cent", self.substitute_wages.cents() as u64),
        ] {
            rows.push(of_business(metric, n.to_string()));
        }
        rows
    }
}

/// Zähler aller Betriebe (Zustand), für die Tagesdifferenzen.
pub(crate) fn business_counters(sim: &SimWorld) -> BTreeMap<AccountId, BusinessCounters> {
    sim.world()
        .resource::<Businesses>()
        .by_account
        .iter()
        .map(|(account, state)| (account.clone(), state.counters.clone()))
        .collect()
}

/// Betriebs-Kennzahlen am Ende des Spieltags `day` (0-basiert, Issue #51,
/// Entwurf 9); Ströme als Differenz der Zähler zum Vortag (`before`). Nur
/// Konten mit Betriebsdefinition, jede Ware ihres Sortiments.
pub(crate) fn business_metrics(
    before: &BTreeMap<AccountId, BusinessCounters>,
    sim: &SimWorld,
    day: u64,
) -> BTreeMap<String, BusinessMetrics> {
    let world = sim.world();
    let catalog = world.resource::<BusinessCatalog>();
    if catalog.0.is_empty() {
        return BTreeMap::new();
    }
    // Eigener Bestand je Betrieb und Ware in einem Durchlauf, ohne Leergut im
    // Pfandautomaten.
    let mut stock: BTreeMap<(&AccountId, &str), u64> = BTreeMap::new();
    for (_, item) in world.resource::<Items>().iter() {
        if let Some(owner) = &item.owner
            && item.status == ItemStatus::Owned
            && let ItemLocation::InObject { object } = item.location
            && catalog.0.contains_key(owner)
            && !is_deposit_machine(world, object)
        {
            *stock.entry((owner, item.good.as_str())).or_default() += u64::from(item.qty);
        }
    }
    let businesses = world.resource::<Businesses>();
    let empty = BusinessCounters::default();
    catalog
        .0
        .iter()
        .map(|(account, spec)| {
            let now = businesses
                .by_account
                .get(account)
                .map_or(&empty, |s| &s.counters);
            let then = before.get(account).unwrap_or(&empty);
            let per_good = |now: &BTreeMap<String, u64>,
                            then: &BTreeMap<String, u64>,
                            keep: &dyn Fn(&Supply) -> bool| {
                spec.def
                    .assortment
                    .iter()
                    .filter(|o| keep(&o.supply))
                    .map(|o| {
                        let n = now.get(&o.good).copied().unwrap_or(0);
                        let t = then.get(&o.good).copied().unwrap_or(0);
                        (o.good.clone(), n - t)
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let all = |_: &Supply| true;
            let delivered = |s: &Supply| matches!(s, Supply::Delivery { .. });
            let produced = |s: &Supply| matches!(s, Supply::Produced);
            let m = BusinessMetrics {
                walk_in_revenue: now.walk_in_revenue - then.walk_in_revenue,
                purchase_cost: now.purchase_cost - then.purchase_cost,
                stock: spec
                    .def
                    .assortment
                    .iter()
                    .map(|o| {
                        let n = stock.get(&(account, o.good.as_str())).copied().unwrap_or(0);
                        (o.good.clone(), n)
                    })
                    .collect(),
                delivered: per_good(&now.delivered, &then.delivered, &delivered),
                produced: per_good(&now.produced, &then.produced, &produced),
                walk_in_units: per_good(&now.walk_in_units, &then.walk_in_units, &all),
                sold_out_minutes: per_good(&now.sold_out_minutes, &then.sold_out_minutes, &all),
                open_minutes: now.open_minutes - then.open_minutes,
                closed_today: sim.business_closed_on(account, day).unwrap_or(false),
                extension_minutes: now.extension_minutes - then.extension_minutes,
                swept: now.swept - then.swept,
                rest_max_minutes: 0,
                substitute_shifts: 0,
                substitute_wages: Money::ZERO,
            };
            (account_key(account), m)
        })
        .collect()
}

/// Haltepunkte und Prüfungen nach Ladenschlüssen (Issue #51, Entwurf 8 und
/// 9): Erwartung „Ladenschluss“ (`closes + max_minutes_after_close`, nachts
/// um 03:00) und die Kennzahl `restkunden_max_min`.
pub(crate) struct ClosingWatch {
    /// Minuten der Erwartungen „Ladenschluss“ (leer ohne Erwartung).
    checks: Vec<u64>,
    /// Schon erfasste Ladenschlüsse (Konto, Schluss). Zwei Verkaufsräume
    /// mit demselben Schluss zählen einmal.
    seen: BTreeSet<(AccountId, SimTime)>,
    /// Fällige Prüfungen: (Prüftick, Konto, Schluss, Minuten).
    due: BTreeSet<(SimTime, AccountId, SimTime, u64)>,
    /// Schlüsse, nach denen die Einheit noch nicht leer gesehen wurde.
    rest_open: BTreeSet<(AccountId, SimTime)>,
    /// Größter Rest je Spieltag des Schlusses (0-basiert) und Betrieb.
    pub(crate) rest_max: BTreeMap<u64, BTreeMap<String, u64>>,
}

impl ClosingWatch {
    pub(crate) fn new(expectations: &[Expectation]) -> Self {
        let checks = expectations
            .iter()
            .filter_map(|e| match e {
                Expectation::ClosingTime {
                    max_minutes_after_close,
                } => Some(u64::from(*max_minutes_after_close)),
                _ => None,
            })
            .collect();
        Self {
            checks,
            seen: BTreeSet::new(),
            due: BTreeSet::new(),
            rest_open: BTreeSet::new(),
            rest_max: BTreeMap::new(),
        }
    }

    /// Erfasst die Ladenschlüsse, deren Tick vor `target` liegt, und liefert
    /// die Haltepunkte im Abschnitt bis einschließlich `target` (aufsteigend;
    /// der letzte ist `target`). Ein Schluss, den ein Neubau in die
    /// Vergangenheit klemmte, wird am ersten Haltepunkt geprüft.
    pub(crate) fn plan(&mut self, sim: &SimWorld, target: SimTime) -> Vec<SimTime> {
        let now = sim.now();
        for day in now.day().saturating_sub(1)..=target.day() {
            for (account, _, closes) in sim.business_closings(day) {
                if closes >= target || !self.seen.insert((account.clone(), closes)) {
                    continue;
                }
                self.rest_open.insert((account.clone(), closes));
                for &m in &self.checks {
                    let at = closes + m * SimTime::TICKS_PER_MINUTE;
                    self.due.insert((at, account.clone(), closes, m));
                }
            }
        }
        let mut stops: BTreeSet<SimTime> = self
            .rest_open
            .iter()
            .flat_map(|&(_, closes)| {
                // Der Tick nach dem Schluss, dann jede Minute (Issue #100).
                (closes.ticks() + 1..target.ticks())
                    .step_by(SimTime::TICKS_PER_MINUTE as usize)
                    .map(SimTime::from_ticks)
            })
            .chain(self.due.iter().map(|(at, ..)| *at))
            .filter(|&t| t > now && t < target)
            .collect();
        stops.insert(target);
        stops.into_iter().collect()
    }

    /// Prüfungen und Rest-Messung am Haltepunkt `sim.now()`.
    pub(crate) fn observe(
        &mut self,
        sim: &SimWorld,
        label: &dyn Fn(AgentId) -> String,
        violations: &mut Vec<Violation>,
    ) {
        let now = sim.now();
        while let Some(first) = self.due.first()
            && first.0 <= now
        {
            let (at, account, _, minutes) = self.due.pop_first().expect("nicht leer");
            let customers = sim.customers_in(&account);
            if customers.is_empty() {
                continue;
            }
            let n = customers.len();
            let names: Vec<String> = customers.into_iter().map(label).collect();
            violations.push(Violation {
                day: at.day() + 1,
                at: now,
                agent: None,
                rule: "Ladenschluss".into(),
                message: format!(
                    "{n} {} in `{}` {minutes} min nach Schluss (Tag {}, {:02}:{:02}): {}",
                    if n == 1 { "Kunde" } else { "Kunden" },
                    account_key(&account),
                    at.day() + 1,
                    at.hour(),
                    at.minute(),
                    names.join(", ")
                ),
            });
        }
        let done: Vec<(AccountId, SimTime)> = self
            .rest_open
            .iter()
            .filter(|(account, closes)| *closes < now && sim.customers_in(account).is_empty())
            .cloned()
            .collect();
        for (account, closes) in done {
            self.rest_open.remove(&(account.clone(), closes));
            self.record_rest(&account, closes, now);
        }
    }

    /// Rest von `closes` bis zum Haltepunkt `until`. Der Haltepunkt
    /// `closes + 1` zeigt den Zustand direkt nach dem Schluss-Tick: leer heißt
    /// 0 Minuten.
    fn record_rest(&mut self, account: &AccountId, closes: SimTime, until: SimTime) {
        let ticks = (until.ticks() - closes.ticks()).saturating_sub(1);
        let minutes = ticks.div_ceil(SimTime::TICKS_PER_MINUTE);
        let m = self
            .rest_max
            .entry(closes.day())
            .or_default()
            .entry(account_key(account))
            .or_default();
        *m = (*m).max(minutes);
    }

    /// Größter Rest je Spieltag (0-basiert) und Betrieb. Einheiten, die seit ihrem
    /// Schluss nie leer waren, zählen bis zum Laufende `end` (sonst stünde dort 0).
    pub(crate) fn finish(mut self, end: SimTime) -> BTreeMap<u64, BTreeMap<String, u64>> {
        for (account, closes) in std::mem::take(&mut self.rest_open) {
            if closes < end {
                self.record_rest(&account, closes, end);
            }
        }
        self.rest_max
    }

    /// Nachtprüfung um 03:00 (nur mit Erwartung): niemand ohne Dienst in einer
    /// Betriebseinheit (Personal und Spieler zählen nicht).
    pub(crate) fn night(
        &self,
        sim: &SimWorld,
        label: &dyn Fn(AgentId) -> String,
        violations: &mut Vec<Violation>,
    ) {
        if self.checks.is_empty() {
            return;
        }
        let now = sim.now();
        for account in sim.world().resource::<BusinessCatalog>().0.keys() {
            for id in sim.customers_in(account) {
                violations.push(Violation {
                    day: now.day() + 1,
                    at: now,
                    agent: Some(label(id)),
                    rule: "Ladenschluss".into(),
                    message: format!(
                        "um 03:00 in `{}` ohne Dienst (Tag {})",
                        account_key(account),
                        now.day() + 1
                    ),
                });
            }
        }
    }

    /// Vergisst erfasste Schlüsse, die mehr als einen Tag zurückliegen.
    pub(crate) fn forget_before(&mut self, now: SimTime) {
        let keep = |closes: &SimTime| closes.day() + 1 >= now.day();
        self.seen.retain(|(_, c)| keep(c));
    }
}

/// Misst die Betriebe je Tag.
pub(crate) struct BusinessLog {
    /// Zähler am Ende des Vortags.
    pub(crate) before: BTreeMap<AccountId, BusinessCounters>,
    /// Ebenso für die Vertretungen.
    substitutes: BTreeMap<AccountId, SubstituteCounters>,
}

impl BusinessLog {
    pub(crate) fn new(sim: &SimWorld) -> Self {
        let before = business_counters(sim);
        Self {
            before,
            substitutes: BTreeMap::new(),
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet, noch ohne
    /// `rest_max_minutes`: Die letzte Kundschaft geht oft erst nach Mitternacht.
    pub(crate) fn day_end(
        &mut self,
        sim: &SimWorld,
        day: u64,
    ) -> BTreeMap<String, BusinessMetrics> {
        let mut metrics = business_metrics(&self.before, sim, day);
        let substitutes = &sim.world().resource::<Businesses>().substitutes.counters;
        for (account, now) in substitutes {
            if let Some(m) = metrics.get_mut(&account_key(account)) {
                let then = self.substitutes.get(account).copied().unwrap_or_default();
                m.substitute_shifts = now.shifts - then.shifts;
                m.substitute_wages = now.wages - then.wages;
            }
        }
        self.substitutes = substitutes.clone();
        self.before = business_counters(sim);
        metrics
    }
}
