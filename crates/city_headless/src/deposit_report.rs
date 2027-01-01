//! Kennzahlen zu Pfand und Leergut (Issue #79, Notiz 0046). Verkauf, Geld und
//! Rückgabe sind Tagesdifferenzen der Zähler; wo Leergut entsteht und was die
//! Leute damit tun, melden die Ereignisse der Simulation.

use crate::business_report::business_counters;
use crate::{Violation, account_key};
use city_content::{Expectation, PlaceCategory, unit_deposit};
use city_core::{Money, SimTime};
use city_sim::business::{
    BusinessCatalog, BusinessCounters, BusinessSpec, Businesses, DepositCounters,
};
use city_sim::goods::empties::{EmptiesEvent, EmptiesEventKind, EmptiesFate};
use city_sim::{
    AccountId, DepartReason, GoodsCatalog, GoodsCounters, Households, Items, PlaceIndex, SimWorld,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

/// Schlüssel von `leergut_neu` für alles, was nicht draußen entsteht.
pub const INDOORS: &str = "innen";

/// Was mit Leergut geschah (`leergut_verbleib`, Stück).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EmptiesFates {
    /// In einen Automaten zurückgegeben.
    pub returned: u64,
    /// Neu entstanden und dann im Mülleimer, daneben, liegen gelassen oder
    /// behalten.
    pub binned: u64,
    pub beside: u64,
    pub left: u64,
    pub kept: u64,
    /// Von der Stadtreinigung mitgenommen, lose oder aus dem Mülleimer.
    pub cleared: u64,
}

/// Pfand und Leergut eines Spieltags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DepositMetrics {
    /// Verkaufte Getränke mit Pfand je Ware, an der Kasse
    /// (`getraenke_bewohner`) und an Laufkundschaft
    /// (`getraenke_laufkundschaft`).
    pub resident_drinks: BTreeMap<String, u64>,
    pub walk_in_drinks: BTreeMap<String, u64>,
    /// Neues Leergut mit Pfand je Außenzone, sonst [`INDOORS`]
    /// (`leergut_neu`).
    pub new_empties: BTreeMap<String, u64>,
    pub fates: EmptiesFates,
    /// Ausgezahltes Pfand je Haushalt (`pfand_ausgezahlt_cent`), ohne den des
    /// Spielers. In `fates.returned` und den Zahlen der Betriebe zählt er mit.
    pub paid_out: BTreeMap<String, Money>,
    /// Je Betrieb mit Pfandware im Sortiment.
    pub businesses: BTreeMap<String, BusinessDeposit>,
}

/// Pfand eines Betriebs an einem Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BusinessDeposit {
    /// Vom Großhandel erstattet (`pfand_erstattet_cent`).
    pub refunded: Money,
    /// Alle Pfandflüsse des Betriebs: eingenommen und erstattet minus an den
    /// Großhandel und an Haushalte gezahlt (`pfand_saldo_cent`).
    pub balance: Money,
    /// Minuten mit vollem Automaten bei offenem Laden (`automat_voll_min`).
    pub machine_full_minutes: u64,
    /// Minuten mit offenem Kundenfenster (für „Neues Leergut“; im CSV steht
    /// `geoeffnet_min`).
    pub open_minutes: u64,
    /// Minuten, die der Laden nach seinen festen Öffnungszeiten offen wäre.
    pub scheduled_minutes: u64,
}

impl BusinessDeposit {
    /// Offen ohne nennenswerte Lücke. Die Laufkundschaft kauft zur vollen
    /// Stunde; fehlt eine Stunde oder mehr, fehlt auch ihr Leergut.
    fn is_full_day(&self) -> bool {
        self.open_minutes > 0 && self.open_minutes + 60 > self.scheduled_minutes
    }
}

/// Sammelt die Leergut-Ereignisse je Spieltag und prüft die Pfanddeckung.
pub(crate) struct DepositLog {
    backed: bool,
    events: BTreeMap<u64, Vec<EmptiesEvent>>,
}

impl DepositLog {
    pub(crate) fn new(expectations: &[Expectation]) -> Self {
        Self {
            backed: expectations.contains(&Expectation::DepositBacked),
            events: BTreeMap::new(),
        }
    }

    pub(crate) fn observe(&mut self, events: Vec<EmptiesEvent>) {
        for event in events {
            self.events.entry(event.at.day()).or_default().push(event);
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet; `goods` und
    /// `businesses` sind die Zähler des Vortags.
    pub(crate) fn day_end(
        &mut self,
        goods: &GoodsCounters,
        businesses: &BTreeMap<AccountId, BusinessCounters>,
        sim: &SimWorld,
        day: u64,
        violations: &mut Vec<Violation>,
    ) -> DepositMetrics {
        if self.backed {
            let found = check_deposit_backed(&business_counters(sim));
            violations.extend(found.into_iter().map(|message| Violation {
                day: day + 1,
                at: sim.now(),
                agent: None,
                rule: Expectation::DepositBacked.rule().into(),
                message,
            }));
        }
        let events = self.events.remove(&day).unwrap_or_default();
        DepositMetrics::measure(goods, businesses, events, sim, day)
    }
}

/// Minuten des Spieltags `day`, an denen ein Verkaufsraum nach den festen
/// Öffnungszeiten offen ist.
fn scheduled_minutes(spec: &BusinessSpec, day: u64) -> u64 {
    let open = |minute: &u64| {
        let at = SimTime::at(day, 0, *minute);
        spec.sales.values().any(|hours| hours.is_open(at))
    };
    (0..24 * 60).filter(open).count() as u64
}

fn sells_deposit_goods(spec: &BusinessSpec, catalog: &GoodsCatalog) -> bool {
    let mut offers = spec.def.assortment.iter();
    offers.any(|o| unit_deposit(&catalog.goods, &o.good).is_positive())
}

impl DepositMetrics {
    /// Misst am Ende des Spieltags `day` (0-basiert); `goods` und `businesses`
    /// sind die Zähler des Vortags, `events` die Ereignisse des Tages.
    fn measure(
        goods: &GoodsCounters,
        businesses: &BTreeMap<AccountId, BusinessCounters>,
        events: Vec<EmptiesEvent>,
        sim: &SimWorld,
        day: u64,
    ) -> Self {
        let world = sim.world();
        let catalog = world.resource::<GoodsCatalog>();
        let deposit = |good: &str| unit_deposit(&catalog.goods, good).is_positive();
        // Ein Getränk hinterlässt Leergut; ein leerer Kasten ist keins.
        let drink = |good: &str| {
            deposit(good) && catalog.goods.get(good).is_some_and(|g| g.remains.is_some())
        };
        let mut m = Self::default();
        let now = world.resource::<Items>().counters();
        for (key, n) in &now.sold {
            let sold = n - goods.sold.get(key).copied().unwrap_or(0);
            if sold > 0 && drink(&key.1) {
                *m.resident_drinks.entry(key.1.clone()).or_default() += sold;
            }
        }
        for (key, n) in &now.departed {
            let (good, reason) = key;
            if *reason == DepartReason::Disposal && deposit(good) && !drink(good) {
                m.fates.cleared += n - goods.departed.get(key).copied().unwrap_or(0);
            }
        }
        let states = &world.resource::<Businesses>().by_account;
        let none = BusinessCounters::default();
        for (account, spec) in &world.resource::<BusinessCatalog>().0 {
            let now = states.get(account).map_or(&none, |s| &s.counters);
            let then = businesses.get(account).unwrap_or(&none);
            for (good, n) in &now.walk_in_units {
                let sold = n - then.walk_in_units.get(good).copied().unwrap_or(0);
                if sold > 0 && drink(good) {
                    *m.walk_in_drinks.entry(good.clone()).or_default() += sold;
                }
            }
            let (d, before) = (&now.deposit, &then.deposit);
            let units = |c: &BusinessCounters| c.deposit.returned_units.values().sum::<u64>();
            m.fates.returned += units(now) - units(then);
            if !sells_deposit_goods(spec, catalog) {
                continue;
            }
            let balance = |c: &BusinessCounters| {
                let d = &c.deposit;
                d.collected + d.refunded - d.paid - d.paid_out
            };
            let row = BusinessDeposit {
                refunded: d.refunded - before.refunded,
                balance: balance(now) - balance(then),
                machine_full_minutes: d.full_minutes - before.full_minutes,
                open_minutes: now.open_minutes - then.open_minutes,
                scheduled_minutes: scheduled_minutes(spec, day),
            };
            m.businesses.insert(account_key(account), row);
        }
        for event in events {
            m.count(sim, event.kind);
        }
        m
    }

    fn count(&mut self, sim: &SimWorld, event: EmptiesEventKind) {
        let world = sim.world();
        match event {
            EmptiesEventKind::New { place, .. } => {
                let meta = world.resource::<PlaceIndex>().meta(place);
                let outdoor = meta.filter(|m| matches!(m.category, PlaceCategory::Outdoor(_)));
                let zone = outdoor.map_or(INDOORS, |m| &m.key);
                *self.new_empties.entry(zone.to_owned()).or_default() += 1;
            }
            EmptiesEventKind::Fate(fate) => {
                let f = &mut self.fates;
                *match fate {
                    EmptiesFate::Bin => &mut f.binned,
                    EmptiesFate::Beside => &mut f.beside,
                    EmptiesFate::Left => &mut f.left,
                    EmptiesFate::Kept => &mut f.kept,
                } += 1;
            }
            EmptiesEventKind::PaidOut {
                household, amount, ..
            } => {
                let AccountId::Household(id) = household else {
                    return;
                };
                if sim.player_household() == Some(id) {
                    return;
                }
                let home = world.resource::<Households>().0.get(&id);
                let key =
                    home.map_or_else(|| id.to_string(), |h| format!("{}/{}", h.district, h.unit));
                *self.paid_out.entry(key).or_default() += amount;
            }
            // Zählt `collector_report`.
            EmptiesEventKind::Collected { .. } => {}
        }
    }

    /// Neues Leergut des Tages, Kästen eingeschlossen.
    pub fn new_total(&self) -> u64 {
        self.new_empties.values().sum()
    }

    /// Hatte heute ein Betrieb mit Pfandware offen?
    pub fn is_open_day(&self) -> bool {
        self.businesses.values().any(|b| b.open_minutes > 0)
    }

    /// Hatte heute ein Betrieb mit Pfandware wie vorgesehen offen? Nur dann gilt
    /// die Untergrenze für neues Leergut.
    pub fn is_full_day(&self) -> bool {
        self.businesses.values().any(BusinessDeposit::is_full_day)
    }

    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert). Der Verbleib steht an jedem
    /// Tag, die übrigen Ströme nur mit Werten, je Betrieb alles.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = Vec::new();
        for (metric, per_key) in [
            ("getraenke_bewohner", &self.resident_drinks),
            ("getraenke_laufkundschaft", &self.walk_in_drinks),
            ("leergut_neu", &self.new_empties),
        ] {
            rows.extend(per_key.iter().map(|(k, n)| (metric, &**k, n.to_string())));
        }
        let f = &self.fates;
        for (key, n) in [
            ("zurueckgegeben", f.returned),
            ("muelleimer", f.binned),
            ("daneben", f.beside),
            ("liegen_gelassen", f.left),
            ("behalten", f.kept),
            ("geraeumt", f.cleared),
        ] {
            rows.push(("leergut_verbleib", key, n.to_string()));
        }
        for (household, sum) in &self.paid_out {
            rows.push(("pfand_ausgezahlt_cent", household, sum.cents().to_string()));
        }
        for (business, b) in &self.businesses {
            for (metric, n) in [
                ("pfand_erstattet_cent", b.refunded.cents()),
                ("pfand_saldo_cent", b.balance.cents()),
            ] {
                rows.push((metric, business, n.to_string()));
            }
            let full = b.machine_full_minutes.to_string();
            rows.push(("automat_voll_min", business, full));
        }
        rows
    }
}

/// Pfanddeckung (Issue #79): Je Betrieb entsprechen die gebuchten Beträge dem
/// Pfandwert der bewegten Gegenstände. Die Ungleichung gilt über alle Betriebe
/// zusammen, denn Leergut darf an einem anderen Kiosk zurückgehen.
pub fn check_deposit_backed(counters: &BTreeMap<AccountId, BusinessCounters>) -> Vec<String> {
    let mut out = Vec::new();
    for (account, c) in counters {
        let d = &c.deposit;
        for (what, booked, value) in [
            ("ausgezahlt", d.paid_out, d.accepted),
            ("vom Großhandel erstattet", d.refunded, d.picked_up),
        ] {
            if booked != value {
                let key = account_key(account);
                out.push(format!("`{key}`: {what} {booked}, Pfandwert {value}"));
            }
        }
    }
    let total = |of: fn(&DepositCounters) -> Money| -> Money {
        counters.values().map(|c| of(&c.deposit)).sum()
    };
    let (refunded, backed) = (total(|d| d.refunded), total(|d| d.paid + d.initial));
    if refunded > backed {
        out.push(format!(
            "alle Betriebe: {refunded} erstattet, aber nur {backed} mit der Ware gekommen"
        ));
    }
    out
}

/// Erwartung „Neues Leergut“ über alle Tage eines Laufs: an jedem Öffnungstag
/// `per_day` Stück (bei verkürzter Öffnung nur höchstens), im ganzen Lauf
/// mindestens `least` Außenzonen und Getränke an der Kasse. Liefert Tag
/// (1-basiert) und Meldung.
pub fn check_new_empties(
    days: &[&DepositMetrics],
    per_day: &RangeInclusive<u64>,
    least: [u64; 2],
) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    for (day, m) in (1..).zip(days) {
        let n = m.new_total();
        let min = if m.is_full_day() { *per_day.start() } else { 0 };
        let max = *per_day.end();
        if m.is_open_day() && !(min..=max).contains(&n) {
            out.push((
                day,
                format!("{n} Stück am Öffnungstag, erwartet {min} bis {max}"),
            ));
        }
    }
    let zones: BTreeSet<&str> = days
        .iter()
        .flat_map(|m| m.new_empties.keys())
        .map(String::as_str)
        .filter(|&zone| zone != INDOORS)
        .collect();
    let drinks: u64 = days.iter().flat_map(|m| m.resident_drinks.values()).sum();
    let last = days.len() as u64;
    for (n, min, what) in [
        (zones.len() as u64, least[0], "Außenzonen mit neuem Leergut"),
        (drinks, least[1], "Getränke mit Pfand an der Kasse"),
    ] {
        if n < min {
            out.push((last, format!("{n} {what}, erwartet mindestens {min}")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::PlayerStartDef;
    use city_core::{AgentId, HouseholdId, PlaceId};
    use city_sim::goods::empties::Buyer;
    use std::path::Path;

    fn mini() -> SimWorld {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = city_content::Registry::load_dir(content).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        sim
    }

    /// Ereignisse zählen zu ihrem Tag, mit Zone, Verbleib und Haushalt; die
    /// Zeilen im CSV nennen dasselbe.
    #[test]
    fn events_become_rows() {
        let sim = mini();
        let place = |key: &str| -> PlaceId {
            let places = sim.world().resource::<PlaceIndex>();
            places.place_id(key).unwrap()
        };
        let new = |key: &str, buyer| EmptiesEventKind::New {
            good: "beer_empty".into(),
            place: place(key),
            buyer,
        };
        let households = &sim.world().resource::<Households>().0;
        let (&id, home) = households.iter().next().unwrap();
        let kinds = [
            new("sidewalk_a", Buyer::WalkIn),
            EmptiesEventKind::Fate(EmptiesFate::Left),
            new("sidewalk_a", Buyer::Resident),
            EmptiesEventKind::Fate(EmptiesFate::Kept),
            new("kiosk_shop", Buyer::Resident),
            EmptiesEventKind::Fate(EmptiesFate::Bin),
            EmptiesEventKind::PaidOut {
                agent: home.members[0],
                household: AccountId::Household(id),
                amount: Money(8),
                value: Money(8),
                units: 1,
            },
        ];
        let mut log = DepositLog::new(&[]);
        let at = SimTime::at(0, 12, 0);
        log.observe(kinds.map(|kind| EmptiesEvent { at, kind }).into());
        // Der nächste Tag zählt für sich.
        let kind = EmptiesEventKind::Fate(EmptiesFate::Beside);
        let at = SimTime::at(1, 0, 0);
        log.observe(vec![EmptiesEvent { at, kind }]);
        let goods = sim.world().resource::<Items>().counters().clone();
        let mut measure = |day| log.day_end(&goods, &BTreeMap::new(), &sim, day, &mut Vec::new());

        let first = measure(0);
        assert_eq!(first.new_total(), 3);
        assert!(!first.is_open_day() && !first.is_full_day());
        let scheduled = |m: &DepositMetrics| m.businesses["mini/kiosk"].scheduled_minutes;
        assert_eq!(scheduled(&first), 600);
        let home = format!("{}/{}", home.district, home.unit);
        let rows = first.csv_rows();
        for row in [
            ("leergut_neu", "sidewalk_a", "2"),
            ("leergut_neu", INDOORS, "1"),
            ("leergut_verbleib", "liegen_gelassen", "1"),
            ("leergut_verbleib", "behalten", "1"),
            ("leergut_verbleib", "muelleimer", "1"),
            ("leergut_verbleib", "daneben", "0"),
            ("pfand_ausgezahlt_cent", &home, "8"),
            ("pfand_saldo_cent", "mini/kiosk", "0"),
            ("automat_voll_min", "mini/kiosk", "0"),
        ] {
            let (metric, key, value) = row;
            let hit = |r: &&(&str, &str, String)| (r.0, r.1, &*r.2) == (metric, key, value);
            assert!(rows.iter().any(|r| hit(&r)), "{row:?}: {rows:?}");
        }
        assert!(rows.iter().all(|r| r.1 != "mini/bakery"));

        let second = measure(1);
        assert_eq!((second.new_total(), second.fates.beside), (0, 1));
        assert_eq!(scheduled(&measure(6)), 0, "sonntags zu");
        // Ein Haushalt, den es nicht mehr gibt, steht mit seiner ID da.
        let gone = HouseholdId(999);
        let mut m = DepositMetrics::default();
        let household = AccountId::Household(gone);
        let amount = Money(25);
        let gone_paid = EmptiesEventKind::PaidOut {
            agent: AgentId(999),
            household,
            amount,
            value: amount,
            units: 1,
        };
        m.count(&sim, gone_paid);
        assert_eq!(m.paid_out, BTreeMap::from([(gone.to_string(), amount)]));
    }

    /// Das Pfand des Spielers steht nicht bei den Haushalten der Bewohner.
    #[test]
    fn payouts_leave_the_player_out() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = city_content::Registry::load_dir(content).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let start = PlayerStartDef::default();
        sim.spawn_player(&registry, "mini", &start).unwrap();
        let player = sim.player_household().unwrap();
        let households = &sim.world().resource::<Households>().0;
        let (&resident, home) = households.iter().find(|(id, _)| **id != player).unwrap();
        let mut m = DepositMetrics::default();
        for (id, amount) in [(player, Money(25)), (resident, Money(8))] {
            let household = AccountId::Household(id);
            let paid = EmptiesEventKind::PaidOut {
                agent: AgentId(999),
                household,
                amount,
                value: amount,
                units: 1,
            };
            m.count(&sim, paid);
        }
        let home = format!("{}/{}", home.district, home.unit);
        assert_eq!(m.paid_out, BTreeMap::from([(home, Money(8))]));
    }

    /// Zu wenig, zu viel, zu wenige Zonen, kein Verkauf an der Kasse; ein Tag
    /// ohne offenen Kiosk zählt nicht, einer mit verkürzter Öffnung nur nach oben.
    #[test]
    fn new_empties_are_checked() {
        let day = |open: u64, zones: &[(&str, u64)], drinks: u64| DepositMetrics {
            new_empties: zones.iter().map(|&(z, n)| (z.to_owned(), n)).collect(),
            resident_drinks: BTreeMap::from([("beer".to_owned(), drinks)]),
            businesses: BTreeMap::from([(
                "mini/kiosk".to_owned(),
                BusinessDeposit {
                    open_minutes: open,
                    scheduled_minutes: 600,
                    ..BusinessDeposit::default()
                },
            )]),
            ..DepositMetrics::default()
        };
        let fair = [
            day(600, &[("a", 30), ("b", 10)], 0),
            day(0, &[], 0),
            day(600, &[("c", 60), (INDOORS, 10)], 1),
        ];
        let check = |days: &[DepositMetrics], zones, drinks| {
            let days: Vec<&DepositMetrics> = days.iter().collect();
            check_new_empties(&days, &(40..=70), [zones, drinks])
        };
        assert_eq!(check(&fair, 3, 1), []);
        let short = [
            day(541, &[("a", 39)], 0),
            day(540, &[("a", 39)], 0),
            day(5, &[], 0),
            day(300, &[("a", 71)], 0),
        ];
        assert_eq!(
            check(&short, 0, 0),
            [
                (1, "39 Stück am Öffnungstag, erwartet 40 bis 70".into()),
                (4, "71 Stück am Öffnungstag, erwartet 0 bis 70".into()),
            ]
        );
        assert_eq!(
            check(&fair, 4, 2),
            [
                (
                    3,
                    "3 Außenzonen mit neuem Leergut, erwartet mindestens 4".into()
                ),
                (
                    3,
                    "1 Getränke mit Pfand an der Kasse, erwartet mindestens 2".into()
                ),
            ]
        );
        let wrong = [day(600, &[("a", 39)], 0), day(600, &[("a", 71)], 0)];
        assert_eq!(
            check(&wrong, 0, 0),
            [
                (1, "39 Stück am Öffnungstag, erwartet 40 bis 70".into()),
                (2, "71 Stück am Öffnungstag, erwartet 40 bis 70".into()),
            ]
        );
    }
}
