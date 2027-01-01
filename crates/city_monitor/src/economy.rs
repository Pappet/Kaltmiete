//! Ansicht Wirtschaft: Kontostände, Geldflüsse, Betriebe, Eigentümer und
//! Haushaltskassen, für einen Spieltag oder den ganzen Lauf.
//!
//! Beträge zwischen Viertel und Außenwelt kommen aus den Summen des
//! Kontenbuchs, interne Flüsse aus den aufgezeichneten Buchungen, weil das
//! Kontenbuch sie nicht summiert. Der Kern rechnet auf [`Ledger`] und
//! [`MoneyDay`] und ist ohne Welt testbar.

use crate::history::{FlowKey, FlowKind, FlowSum, History, MoneyDay};
use city_content::Registry;
use city_core::{ContractId, FlowCategory, HouseholdId, Money, SimTime};
use city_sim::business::{BusinessCatalog, BusinessCounters, Businesses, is_deposit_machine};
use city_sim::economy::CITY_OWNER;
use city_sim::{
    AccountId, BookingError, Contract, Households, ItemLocation, ItemStatus, Items, Ledger, Party,
    SimWorld,
};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Zeitraum der Ansicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Ein Spieltag (0-basiert): Stände am Tagesende, am laufenden Tag jetzt.
    Day(u64),
    /// Seit dem Start, Änderungen gegen das Startguthaben.
    Total,
}

/// Alles, was die Ansicht Wirtschaft zeigt. Jedes Konto steht in genau einer
/// der vier Kontentabellen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EconomyView {
    pub conservation: Conservation,
    /// Geldmenge im Viertel am Ende des Zeitraums.
    pub total: Money,
    pub total_change: Money,
    /// Nach Richtung, dann Betrag absteigend, dann Name.
    pub flows: Vec<FlowRow>,
    pub businesses: Vec<BusinessRow>,
    pub owners: Vec<OwnerRow>,
    pub player_house: Option<PlayerHouseRow>,
    /// Nach Wohnung.
    pub households: Vec<HouseholdRow>,
    pub other_accounts: Vec<AccountRow>,
    pub rejected: Vec<RejectedRow>,
    /// Nicht 0: Die internen Flüsse sind unvollständig. Für den ganzen Lauf.
    pub lost_bookings: u64,
}

/// Geld-Erhaltung gegen den Start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conservation {
    /// Abweichung; 0, solange kein Geld entsteht oder verschwindet.
    pub gap: Money,
}

impl EconomyView {
    /// Summe einer Richtung.
    pub fn flow_total(&self, direction: Direction) -> Money {
        let rows = self.flows.iter().filter(|r| r.direction == direction);
        rows.map(|r| r.amount).sum()
    }

    /// Anteil am größten Fluss aller Richtungen, 0 bis 1, für die Balken.
    pub fn flow_share(&self, row: &FlowRow) -> f32 {
        let largest = self.flows.iter().map(|r| r.amount.cents()).max();
        match largest {
            Some(largest) if largest > 0 => {
                (row.amount.cents().max(0) as f64 / largest as f64) as f32
            }
            _ => 0.0,
        }
    }

    /// Summen der Kontentabellen; zusammen die Geldmenge. Ohne „übrige
    /// Konten“, solange es keine gibt.
    pub fn groups(&self) -> Vec<GroupRow> {
        fn group(
            name: &'static str,
            rows: impl ExactSizeIterator<Item = (Money, Money)>,
        ) -> GroupRow {
            let accounts = rows.len();
            let (mut balance, mut change) = (Money::ZERO, Money::ZERO);
            for (row_balance, row_change) in rows {
                balance += row_balance;
                change += row_change;
            }
            GroupRow {
                name,
                accounts,
                balance,
                change,
            }
        }
        let mut groups = vec![
            group(
                "Haushalte",
                self.households.iter().map(|r| (r.balance, r.change)),
            ),
            group(
                "Betriebe",
                self.businesses.iter().map(|r| (r.balance, r.change)),
            ),
            group(
                "Eigentümer",
                self.owners.iter().map(|r| (r.balance, r.change)),
            ),
        ];
        if !self.other_accounts.is_empty() {
            groups.push(group(
                "übrige Konten",
                self.other_accounts.iter().map(|r| (r.balance, r.change)),
            ));
        }
        groups
    }
}

/// Summe einer Kontentabelle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRow {
    pub name: &'static str,
    pub accounts: usize,
    pub balance: Money,
    pub change: Money,
}

/// Betrag mit Vorzeichen, für Änderungen.
pub fn signed(amount: Money) -> String {
    let sign = if amount > Money::ZERO { "+" } else { "" };
    format!("{sign}{amount}")
}

impl Conservation {
    pub fn ok(self) -> bool {
        self.gap == Money::ZERO
    }

    /// Text der Ampel, bei einer Verletzung mit Vorzeichen.
    pub fn text(self) -> String {
        if self.ok() {
            "ERHALTUNG OK · 0 CENT".into()
        } else {
            format!("ERHALTUNG VERLETZT · {:+} CENT", self.gap.cents())
        }
    }
}

/// Richtung eines Flusses, vom Viertel aus gesehen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Direction {
    Inflow,
    Outflow,
    Internal,
}

impl Direction {
    /// Spalten der Ansicht mit ihrer Überschrift.
    pub const ALL: [(Direction, &'static str); 3] = [
        (Direction::Inflow, "Zufluss von außen"),
        (Direction::Outflow, "Abfluss nach außen"),
        (Direction::Internal, "Intern"),
    ];
}

/// Geldfluss einer Kategorie im Zeitraum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowRow {
    pub direction: Direction,
    pub category: String,
    pub amount: Money,
    /// Zahl der Buchungen.
    pub count: u64,
}

/// Ein Betriebskonto. Es gilt
/// `change = sales + walk_in − purchases − wages + other`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessRow {
    pub key: String,
    pub name: String,
    pub balance: Money,
    pub change: Money,
    /// Umsatz mit Bewohnern, ohne Pfand.
    pub sales: Money,
    /// Umsatz mit Laufkundschaft.
    pub walk_in: Money,
    /// Lieferungen und Zutaten, positiv.
    pub purchases: Money,
    /// Gezahlte Löhne, positiv.
    pub wages: Money,
    /// Was in keinen der vier Posten gehört, etwa Pfand.
    pub other: Money,
    /// Sortiment; leer bei einem Laden ohne Betrieb.
    pub stock: Vec<StockCell>,
    /// Minuten mit offenem Kundenfenster im Zeitraum.
    pub open_minutes: u64,
    /// Heute, unabhängig vom Zeitraum; `None` ohne Öffnungsplan.
    pub today: Option<ShopDay>,
}

/// Wie ein Betrieb heute öffnet. Ob er in diesem Moment offen ist, sagt das
/// nicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopDay {
    OnPlan,
    /// Ein Verkaufsraum müsste öffnen, hat aber kein Kundenfenster („heute
    /// geschlossen“).
    Unplanned,
    /// Nach den Öffnungszeiten zu, z. B. sonntags.
    RestDay,
}

impl ShopDay {
    pub const fn label(self) -> &'static str {
        match self {
            ShopDay::OnPlan => "nach Plan",
            ShopDay::Unplanned => "außerplanmäßig zu",
            ShopDay::RestDay => "Ruhetag",
        }
    }
}

/// Bestand einer Ware in den Auslagen eines Betriebs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockCell {
    pub good: String,
    pub name: String,
    /// Stück, jetzt.
    pub qty: u64,
    /// Minuten ohne Bestand bei offenem Kundenfenster, im Zeitraum.
    pub sold_out_minutes: u64,
}

/// Das Konto eines Eigentümers. Es gilt
/// `change = rent + deposits_kept − utilities − repairs + other`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerRow {
    pub key: String,
    /// Namen seiner Gebäude.
    pub buildings: Vec<String>,
    pub balance: Money,
    pub change: Money,
    /// Erhaltene Mieten samt Nachzahlungen, ohne verrechnete Kaution.
    pub rent: Money,
    /// Bei Vertragsende mit dem Rückstand verrechnete Kaution.
    pub deposits_kept: Money,
    /// An den Versorger abgeführte Nebenkosten, positiv.
    pub utilities: Money,
    /// Gezahlte Reparaturen und Anfahrten, positiv.
    pub repairs: Money,
    /// Was in keinen der vier Posten gehört.
    pub other: Money,
    /// Für laufende Aufträge reserviert, jetzt.
    pub committed: Money,
    /// Offene Mängel an seinen Objekten, jetzt.
    pub open_defects: usize,
}

/// Das gekaufte Haus des Spielers, jetzt (Notiz 0093). Sein Geld steht bei den Haushalten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerHouseRow {
    pub name: String,
    pub since: SimTime,
    /// Was er dem Verkäufer noch schuldet.
    pub owed: Money,
    /// Fällige Raten und Grundsteuer, die er nicht gezahlt hat.
    pub open: Money,
    /// Laufende Mietverträge, ihre Bruttomiete je Woche und ihr Rückstand.
    pub tenants: usize,
    pub weekly_rent: Money,
    pub rent_arrears: Money,
}

/// Eine Haushaltskasse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HouseholdRow {
    pub id: HouseholdId,
    /// Wohnung als `<viertel>/<einheit>`, auch nach einem Wegzug.
    pub home: String,
    /// Mitglieder, jetzt; 0 nach einem Wegzug.
    pub members: usize,
    pub balance: Money,
    pub change: Money,
}

/// Ein Konto ohne eigene Tabelle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    pub name: String,
    pub balance: Money,
    pub change: Money,
}

/// Eine abgelehnte Buchung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedRow {
    pub at: SimTime,
    pub category: String,
    pub from: String,
    pub to: String,
    pub amount: Money,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Kern ohne Welt
// ---------------------------------------------------------------------------

/// Tabelle, in die ein Konto gehört.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountGroup {
    Business,
    Owner,
    Household,
    Other,
}

pub fn account_group(id: &AccountId) -> AccountGroup {
    match id {
        AccountId::Business(_) => AccountGroup::Business,
        AccountId::Owner(_) => AccountGroup::Owner,
        AccountId::Household(_) => AccountGroup::Household,
        _ => AccountGroup::Other,
    }
}

pub fn conservation(ledger: &Ledger) -> Conservation {
    Conservation {
        gap: ledger.conservation_gap(),
    }
}

/// Änderung eines Kontos gegen `before`. Ohne `before`, oder wenn es das
/// Konto dort noch nicht gab, gegen sein Startguthaben.
pub fn account_change(before: Option<&Ledger>, after: &Ledger, id: &AccountId) -> Money {
    let Some(account) = after.get(id) else {
        return Money::ZERO;
    };
    let then = before.and_then(|ledger| ledger.balance(id));
    account.balance - then.unwrap_or(account.opening)
}

/// Konten, die in keine der drei anderen Tabellen gehören, nach `AccountId`.
pub fn other_account_rows(before: Option<&Ledger>, after: &Ledger) -> Vec<AccountRow> {
    other_account_rows_named(before, after, &AccountId::to_string)
}

fn other_account_rows_named(
    before: Option<&Ledger>,
    after: &Ledger,
    name: &dyn Fn(&AccountId) -> String,
) -> Vec<AccountRow> {
    after
        .accounts()
        .filter(|(id, _)| account_group(id) == AccountGroup::Other)
        .map(|(id, account)| AccountRow {
            name: name(id),
            balance: account.balance,
            change: account_change(before, after, id),
        })
        .collect()
}

/// Etikett eines Stroms zur Außenwelt; ohne eigenes der Schlüssel der Reporte.
pub fn flow_label(category: FlowCategory) -> &'static str {
    match category {
        FlowCategory::CommuterWage => "Löhne (Pendeljobs)",
        FlowCategory::Pension => "Renten",
        FlowCategory::SocialBenefit => "Sozialleistung",
        FlowCategory::Wholesale => "Großhandel",
        FlowCategory::MovingAway => "Wegzug",
        FlowCategory::MovingIn => "Zuzug",
        FlowCategory::OddJobs => "Gelegenheitsjobs",
        FlowCategory::StorageFee => "Lagergebühr",
        FlowCategory::ClosingCosts => "Kaufnebenkosten",
        FlowCategory::PropertyTax => "Grundsteuer",
        FlowCategory::WalkInCustomers => "Laufkundschaft",
        FlowCategory::CraftServices => "Handwerk",
        FlowCategory::Deposit => "Pfand",
        other => other.as_str(),
    }
}

/// Flüsse je Kategorie zwischen `before` und `after`; `days` sind die
/// Buchungen dazwischen. Ohne `before` seit dem Start.
pub fn flow_rows(before: Option<&Ledger>, after: &Ledger, days: &[&MoneyDay]) -> Vec<FlowRow> {
    let mut counts: BTreeMap<(Direction, FlowCategory), u64> = BTreeMap::new();
    let mut internal: BTreeMap<&FlowKind, FlowSum> = BTreeMap::new();
    for (key, sum) in days.iter().flat_map(|day| &day.flows) {
        match (&key.from, &key.to) {
            (Party::OutsideWorld(category), _) => {
                *counts.entry((Direction::Inflow, *category)).or_default() += sum.count;
            }
            (_, Party::OutsideWorld(category)) => {
                *counts.entry((Direction::Outflow, *category)).or_default() += sum.count;
            }
            (Party::Account(_), Party::Account(_)) => {
                let total = internal.entry(&key.kind).or_default();
                total.amount += sum.amount;
                total.count += sum.count;
            }
        }
    }
    let mut rows = Vec::new();
    let outside = [
        (
            Direction::Inflow,
            after.inflows(),
            before.map(Ledger::inflows),
        ),
        (
            Direction::Outflow,
            after.outflows(),
            before.map(Ledger::outflows),
        ),
    ];
    for (direction, now, then) in outside {
        for (&category, &sum) in now {
            let then = then.and_then(|m| m.get(&category)).copied();
            let amount = sum - then.unwrap_or_default();
            if amount != Money::ZERO {
                rows.push(FlowRow {
                    direction,
                    category: flow_label(category).into(),
                    amount,
                    count: counts.get(&(direction, category)).copied().unwrap_or(0),
                });
            }
        }
    }
    rows.extend(internal.into_iter().map(|(kind, sum)| FlowRow {
        direction: Direction::Internal,
        category: kind.label().into(),
        amount: sum.amount,
        count: sum.count,
    }));
    rows.sort_by(|a, b| {
        (a.direction, Reverse(a.amount), &a.category).cmp(&(
            b.direction,
            Reverse(b.amount),
            &b.category,
        ))
    });
    rows
}

/// Buchungen der Betriebe und Eigentümer im Zeitraum, je Konto und Art. In
/// einem Durchgang summiert: Ein langer Lauf hat zu viele, um sie für jede
/// Zeile neu zu durchsuchen.
#[derive(Default)]
struct Booked<'a> {
    received: BTreeMap<(&'a AccountId, &'a FlowKind), Money>,
    paid: BTreeMap<(&'a AccountId, &'a FlowKind), Money>,
}

impl<'a> Booked<'a> {
    fn new(days: &[&'a MoneyDay]) -> Self {
        let mut booked = Self::default();
        for (FlowKey { kind, from, to }, sum) in days.iter().flat_map(|day| &day.flows) {
            for (party, sums) in [(to, &mut booked.received), (from, &mut booked.paid)] {
                if let Party::Account(id @ (AccountId::Business(_) | AccountId::Owner(_))) = party {
                    *sums.entry((id, kind)).or_default() += sum.amount;
                }
            }
        }
        booked
    }

    fn received(&self, id: &AccountId, kinds: &[FlowKind]) -> Money {
        let sums = kinds
            .iter()
            .filter_map(|kind| self.received.get(&(id, kind)));
        sums.sum()
    }

    fn paid(&self, id: &AccountId, kinds: &[FlowKind]) -> Money {
        let sums = kinds.iter().filter_map(|kind| self.paid.get(&(id, kind)));
        sums.sum()
    }
}

// ---------------------------------------------------------------------------
// Aus der Welt
// ---------------------------------------------------------------------------

/// Stände und Buchungen eines Zeitraums.
struct Period<'a> {
    before: Option<&'a Ledger>,
    after: &'a Ledger,
    days: Vec<&'a MoneyDay>,
    counters_before: Option<&'a BTreeMap<AccountId, BusinessCounters>>,
    counters_after: BTreeMap<&'a AccountId, &'a BusinessCounters>,
}

impl<'a> Period<'a> {
    /// Ein Tag, den die Aufzeichnung nicht kennt, zeigt die jetzigen Stände
    /// ohne Änderung.
    fn new(sim: &'a SimWorld, history: &'a History, scope: Scope) -> Self {
        let live = sim.ledger();
        let live_counters = || {
            let businesses = &sim.world().resource::<Businesses>().by_account;
            businesses.iter().map(|(id, s)| (id, &s.counters)).collect()
        };
        let Scope::Day(day) = scope else {
            return Self {
                before: None,
                after: live,
                days: history.money.values().collect(),
                counters_before: None,
                counters_after: live_counters(),
            };
        };
        let Some(before) = history.ledger_at_day_start.get(&day) else {
            return Self {
                before: Some(live),
                after: live,
                days: Vec::new(),
                counters_before: None,
                counters_after: BTreeMap::new(),
            };
        };
        let next = day + 1;
        Self {
            before: Some(before),
            after: history.ledger_at_day_start.get(&next).unwrap_or(live),
            days: history.money.get(&day).into_iter().collect(),
            counters_before: history.business_at_day_start.get(&day),
            counters_after: match history.business_at_day_start.get(&next) {
                Some(counters) => counters.iter().collect(),
                None => live_counters(),
            },
        }
    }

    fn change(&self, id: &AccountId) -> Money {
        account_change(self.before, self.after, id)
    }

    /// Zuwachs eines Betriebszählers im Zeitraum.
    fn counted(&self, id: &AccountId, read: impl Fn(&BusinessCounters) -> u64) -> u64 {
        let now = self.counters_after.get(id).map_or(0, |c| read(c));
        let then = self.counters_before.and_then(|m| m.get(id)).map_or(0, read);
        now.saturating_sub(then)
    }
}

/// Die Ansicht Wirtschaft für `scope`. Liest nur. Bestand, reserviertes Geld,
/// offene Mängel und Mitglieder gibt es nur für jetzt.
pub fn economy_view(
    sim: &SimWorld,
    registry: &Registry,
    history: &History,
    scope: Scope,
) -> EconomyView {
    let period = Period::new(sim, history, scope);
    let booked = Booked::new(&period.days);
    let homes = household_homes(sim, registry);
    let households = &sim.world().resource::<Households>().0;
    let mut household_rows = Vec::new();
    let mut total_change = Money::ZERO;
    for (id, account) in period.after.accounts() {
        let change = period.change(id);
        total_change += change;
        if let AccountId::Household(household) = id {
            household_rows.push(HouseholdRow {
                id: *household,
                home: home_name(&homes, *household),
                members: households.get(household).map_or(0, |h| h.members.len()),
                balance: account.balance,
                change,
            });
        }
    }
    household_rows.sort_by(|a, b| (&a.home, a.id).cmp(&(&b.home, b.id)));
    EconomyView {
        conservation: conservation(period.after),
        total: period.after.total_balance(),
        total_change,
        flows: flow_rows(period.before, period.after, &period.days),
        businesses: business_rows(sim, registry, &period, &booked),
        owners: owner_rows(sim, registry, &period, &booked),
        player_house: player_house_row(sim, registry),
        households: household_rows,
        other_accounts: other_account_rows_named(period.before, period.after, &|id| {
            other_account_name(sim, id)
        }),
        rejected: rejected_rows(&period.days, &homes),
        lost_bookings: history.lost_bookings,
    }
}

/// Ein Kautionskonto heißt nach der Wohnung statt nach der ID seines
/// Vertrags, auch nach dessen Ende.
fn other_account_name(sim: &SimWorld, id: &AccountId) -> String {
    let contract = match id {
        AccountId::RentDeposit(contract) => find_contract(sim, *contract),
        _ => None,
    };
    contract.map_or_else(|| id.to_string(), |c| format!("Kaution {}", c.unit.0))
}

/// Laufender oder beendeter Vertrag.
pub(crate) fn find_contract(sim: &SimWorld, id: ContractId) -> Option<&Contract> {
    let contracts = sim.contracts();
    let ended = || contracts.ended.get(&id);
    contracts.active.get(&id).or_else(ended)
}

/// Wohnung je Haushalt aus dem Content: `Households` kennt weggezogene nicht
/// mehr, ihr Konto bleibt aber stehen. Wer erst später einzog, steht nur im Mietvertrag.
fn household_homes(sim: &SimWorld, registry: &Registry) -> BTreeMap<HouseholdId, String> {
    let mut homes = BTreeMap::new();
    for (district, def) in registry.districts() {
        for unit in def.buildings.iter().flat_map(|b| &b.units) {
            homes.insert(
                city_sim::household_id(district, &unit.id),
                format!("{district}/{}", unit.id),
            );
        }
    }
    let contracts = sim.contracts();
    for contract in contracts.active.values().chain(contracts.ended.values()) {
        homes.insert(contract.tenant, contract.unit.0.clone());
    }
    homes
}

fn home_name(homes: &BTreeMap<HouseholdId, String>, id: HouseholdId) -> String {
    homes.get(&id).cloned().unwrap_or_else(|| id.to_string())
}

/// Geht von den Konten aus: Ein Laden ohne Betrieb (Maklerbüro) hat ein
/// Konto, steht aber nicht im Betriebskatalog.
fn business_rows(
    sim: &SimWorld,
    registry: &Registry,
    period: &Period,
    booked: &Booked,
) -> Vec<BusinessRow> {
    let world = sim.world();
    let catalog = &world.resource::<BusinessCatalog>().0;
    let mut stock: BTreeMap<(&AccountId, &str), u64> = BTreeMap::new();
    for (_, item) in world.resource::<Items>().iter() {
        if let Some(owner @ AccountId::Business(_)) = &item.owner
            && item.status == ItemStatus::Owned
            && let ItemLocation::InObject { object } = item.location
            && !is_deposit_machine(world, object)
        {
            *stock.entry((owner, item.good.as_str())).or_default() += u64::from(item.qty);
        }
    }
    let mut rows = Vec::new();
    for (id, account) in period.after.accounts() {
        let AccountId::Business(key) = id else {
            continue;
        };
        let change = period.change(id);
        // An der Kasse kommt Pfand mit in dieselbe Buchung; das ist kein Umsatz.
        let collected = period.counted(id, |c| c.deposit.collected.cents().unsigned_abs());
        let at_checkout =
            Money(collected.cast_signed()) - booked.received(id, &[FlowKind::WalkInDeposit]);
        let sales = booked.received(id, &[FlowKind::Purchase]) - at_checkout;
        let walk_in = booked.received(id, &[FlowKind::WalkIn, FlowKind::WalkInDrinks]);
        let purchases = booked.paid(id, &[FlowKind::Wholesale, FlowKind::Ingredients]);
        let wages = booked.paid(id, &[FlowKind::Wage]);
        let spec = catalog.get(id);
        let assortment = spec.map_or(&[][..], |s| &s.def.assortment);
        rows.push(BusinessRow {
            key: key.clone(),
            name: business_name(sim, registry, id),
            balance: account.balance,
            change,
            sales,
            walk_in,
            purchases,
            wages,
            other: change - (sales + walk_in - purchases - wages),
            stock: assortment
                .iter()
                .map(|offer| StockCell {
                    good: offer.good.clone(),
                    name: registry
                        .goods
                        .get(&offer.good)
                        .map_or_else(|| offer.good.clone(), |g| g.name.clone()),
                    qty: stock
                        .get(&(id, offer.good.as_str()))
                        .copied()
                        .unwrap_or_default(),
                    sold_out_minutes: period.counted(id, |c| {
                        c.sold_out_minutes
                            .get(&offer.good)
                            .copied()
                            .unwrap_or_default()
                    }),
                })
                .collect(),
            open_minutes: period.counted(id, |c| c.open_minutes),
            today: shop_day(sim, id),
        });
    }
    rows
}

fn shop_day(sim: &SimWorld, id: &AccountId) -> Option<ShopDay> {
    let day = sim.now().day();
    if sim.business_closed_on(id, day)? {
        return Some(ShopDay::Unplanned);
    }
    let businesses = &sim.world().resource::<Businesses>().by_account;
    let plan = businesses.get(id)?.days.get(&day)?;
    let opens = plan.windows.values().any(|windows| !windows.is_empty());
    Some(if opens {
        ShopDay::OnPlan
    } else {
        ShopDay::RestDay
    })
}

/// Name eines Betriebs, sonst der seiner Einheit oder der Schlüssel.
pub(crate) fn business_name(sim: &SimWorld, registry: &Registry, id: &AccountId) -> String {
    let AccountId::Business(key) = id else {
        return id.to_string();
    };
    let catalog = &sim.world().resource::<BusinessCatalog>().0;
    catalog
        .get(id)
        .map(|s| s.def.name.clone())
        .filter(|name| !name.is_empty())
        .or_else(|| unit_name(registry, key))
        .unwrap_or_else(|| key.clone())
}

/// Name der Einheit `<viertel>/<einheit>`, falls sie einen hat.
fn unit_name(registry: &Registry, key: &str) -> Option<String> {
    let (district, unit) = key.split_once('/')?;
    let buildings = &registry.district(district)?.buildings;
    buildings
        .iter()
        .flat_map(|b| &b.units)
        .find(|u| u.id == unit)
        .map(|u| u.name.clone())
        .filter(|name| !name.is_empty())
}

fn owner_rows(
    sim: &SimWorld,
    registry: &Registry,
    period: &Period,
    booked: &Booked,
) -> Vec<OwnerRow> {
    let mut buildings: BTreeMap<AccountId, Vec<String>> = BTreeMap::new();
    for (district, def) in registry.districts() {
        for building in def.buildings.iter().filter(|b| b.owner != CITY_OWNER) {
            buildings
                .entry(AccountId::owner(district, &building.owner))
                .or_default()
                .push(building.name.clone());
        }
    }
    // Was der Spieler gekauft hat, gehört dem Verkäufer nicht mehr.
    if let Some(house) = sim.player_house()
        && let Some(names) = buildings.get_mut(&house.seller)
    {
        let name = building_name(registry, &house.building);
        names.retain(|n| *n != name);
    }
    let mut open_defects: BTreeMap<&AccountId, usize> = BTreeMap::new();
    for defect in sim.defects().open.values() {
        if let Some(owner) = &defect.owner {
            *open_defects.entry(owner).or_default() += 1;
        }
    }
    let mut rows = Vec::new();
    for (id, account) in period.after.accounts() {
        let AccountId::Owner(key) = id else {
            continue;
        };
        let change = period.change(id);
        let rent = booked.received(id, &[FlowKind::Rent]);
        let deposits_kept = booked.received(id, &[FlowKind::RentDepositSettlement]);
        let utilities = booked.paid(id, &[FlowKind::Utilities]);
        let repairs = booked.paid(id, &[FlowKind::Repair, FlowKind::CallOut]);
        rows.push(OwnerRow {
            key: key.clone(),
            buildings: buildings.remove(id).unwrap_or_default(),
            balance: account.balance,
            change,
            rent,
            deposits_kept,
            utilities,
            repairs,
            other: change - (rent + deposits_kept - utilities - repairs),
            committed: sim.craft_jobs().committed(id),
            open_defects: open_defects.get(id).copied().unwrap_or(0),
        });
    }
    rows
}

fn player_house_row(sim: &SimWorld, registry: &Registry) -> Option<PlayerHouseRow> {
    let house = sim.player_house()?;
    let tenants = sim.player_tenants();
    Some(PlayerHouseRow {
        name: building_name(registry, &house.building),
        since: house.since,
        owed: house.owed(),
        open: house.open(),
        tenants: tenants.len(),
        weekly_rent: tenants.iter().map(|c| c.cold_rent + c.utilities).sum(),
        rent_arrears: tenants.iter().map(|c| c.arrears).sum(),
    })
}

/// Name des Gebäudes `<viertel>/<gebäude>`, sonst der Schlüssel.
fn building_name(registry: &Registry, key: &str) -> String {
    let found = key.split_once('/').and_then(|(district, id)| {
        let mut buildings = registry.district(district)?.buildings.iter();
        buildings.find(|b| b.id == id)
    });
    found.map_or_else(|| key.to_owned(), |b| b.name.clone())
}

fn rejected_rows(days: &[&MoneyDay], homes: &BTreeMap<HouseholdId, String>) -> Vec<RejectedRow> {
    let name = |party: &Party| match party {
        Party::Account(AccountId::Household(id)) => home_name(homes, *id),
        Party::Account(AccountId::Business(key) | AccountId::Owner(key)) => key.clone(),
        Party::Account(other) => other.to_string(),
        Party::OutsideWorld(category) => format!("Außenwelt ({})", flow_label(*category)),
    };
    days.iter()
        .flat_map(|day| &day.rejected)
        .map(|booking| RejectedRow {
            at: booking.at,
            category: crate::history::flow_kind(&booking.purpose).label().into(),
            from: name(&booking.from),
            to: name(&booking.to),
            amount: booking.amount,
            reason: match &booking.result {
                // Das Konto steht schon in der Zeile.
                Err(BookingError::InsufficientFunds { balance, .. }) => {
                    format!("Stand {balance} reicht nicht")
                }
                Err(error) => error.to_string(),
                Ok(()) => String::new(),
            },
        })
        .collect()
}
