//! Konten, Buchungen und Wochentakt (Umsetzungsplan M2, Aufgabe 2.4;
//! Projektplan „Wirtschaft, Mieten und Immobilien“; Entscheidungsnotiz 0019).
//!
//! Geld fließt nur zwischen Konten im Viertel ([`Ledger`]) oder über
//! protokollierte Ströme zur Außenwelt ([`FlowCategory`]). Die Außenwelt hat
//! kein Konto; ihre Zu- und Abflüsse werden je Kategorie summiert. Damit gilt
//! jederzeit, auf den Cent genau:
//!
//! ```text
//! Σ Konten − Σ Startguthaben = Σ Zuflüsse − Σ Abflüsse
//! ```
//!
//! Kontostände und Außenwelt-Summen gehören zum Zustand (Hash). Der
//! Ringpuffer der Buchungen ([`Bookings`]) ist Debug-Datum für Monitor und
//! Report und geht weder in den Hash noch in den Speicherstand.
//!
//! **Wochentakt** Montag 08:00 ([`weekly_payments`]): erst alle Zuflüsse
//! (Löhne, Renten, Sozialleistung mit Wohnkostenanteil) nach Haushalt und
//! Mitglied sortiert, dann alle Abbuchungen ([`StandingOrders`]) nach ID. Der
//! erste Zahltag ist `balance.ron` → `money.wages.first_payment_week`
//! (Standard: Tag 7). Die Miete ist kein Dauerauftrag: Sie folgt im selben Takt
//! danach (`rent::rent_tick`), weil der Mieter nur zahlt, was ihm über den
//! Grundbedarf-Rest hinaus bleibt.
//!
//! Kein Teil dieses Moduls zieht Zufall.

use crate::day_plan::{Role, RoleCatalog};
use crate::determinism::StateHasher;
use crate::execution::AbortReason;
use crate::goods::GoodsPlan;
use crate::objects::SmartObject;
use crate::player::{Recap, job};
use crate::population::{HouseholdMember, Households};
use crate::scheduler::AgentIndex;
use crate::status::{StatusEventKind, StatusEvents, wage_after_sick_leave};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{
    DecisionBalance, HouseholdStartDef, IncomeKind, MoneyBalance, Registry, UnitKind,
};
use city_core::rules::{Effect, MoneyParty};
use city_core::{AgentId, ContractId, FlowCategory, HouseholdId, Money, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use thiserror::Error;

/// Einträge im Ringpuffer [`Bookings`].
pub const BOOKING_LOG_CAPACITY: usize = 4096;

/// Versatz des Wochentakts: Montag 08:00 (Tag 0 ist ein Montag), wie in
/// [`crate::scheduler::PERIODIC_TICKS`].
pub const PAYDAY_OFFSET_TICKS: u64 = 8 * SimTime::TICKS_PER_HOUR;

// ---------------------------------------------------------------------------
// Konten
// ---------------------------------------------------------------------------

/// Stabiler Schlüssel eines Kontos im Viertel. Die Reihenfolge der Varianten
/// bestimmt die Sortierung im Kontenbuch; nur anhängen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccountId {
    /// Haushaltskasse. Löhne, Renten und Sozialleistung gehen hierher.
    Household(HouseholdId),
    /// Betrieb: `<viertel>/<einheit>` der Ladeneinheit (z. B. `mini/bakery`).
    Business(String),
    /// NPC-Eigentümer: `<viertel>/<owner>` aus `BuildingDef::owner`.
    Owner(String),
    /// Personenkonto. Angelegt wird es in M2 nicht (Geld liegt in der
    /// Haushaltskasse); der Spieler bekommt es in M4.
    Person(AgentId),
    /// Kaution eines Mietvertrags (Issue #55), darf nicht ins Minus. Mit
    /// Pfand hat das Konto nichts zu tun.
    RentDeposit(ContractId),
}

impl AccountId {
    /// Betriebskonto der Ladeneinheit `unit` im Viertel `district`.
    pub fn business(district: &str, unit: &str) -> Self {
        Self::Business(format!("{district}/{unit}"))
    }

    /// Konto des Eigentümers `owner` im Viertel `district`. Kopien eines
    /// Viertels haben eigene, unabhängige Eigentümer.
    pub fn owner(district: &str, owner: &str) -> Self {
        Self::Owner(format!("{district}/{owner}"))
    }

    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        match self {
            AccountId::Household(id) => {
                h.write_u64(0);
                h.write_u64(u64::from(id.raw()));
            }
            AccountId::Business(key) => {
                h.write_u64(1);
                h.write_str(key);
            }
            AccountId::Owner(key) => {
                h.write_u64(2);
                h.write_str(key);
            }
            AccountId::Person(id) => {
                h.write_u64(3);
                h.write_u64(u64::from(id.raw()));
            }
            AccountId::RentDeposit(id) => {
                h.write_u64(4);
                h.write_u64(u64::from(id.raw()));
            }
        }
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountId::Household(id) => write!(f, "Haushalt {id}"),
            AccountId::Business(key) => write!(f, "Betrieb {key}"),
            AccountId::Owner(key) => write!(f, "Eigentümer {key}"),
            AccountId::Person(id) => write!(f, "Person {id}"),
            AccountId::RentDeposit(id) => write!(f, "Kaution {id}"),
        }
    }
}

/// Ein Konto: Stand, Startguthaben und ob es ins Minus darf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub balance: Money,
    /// Startguthaben beim Anlegen; Basis der Erhaltungsprüfung.
    pub opening: Money,
    /// Darf der Stand negativ werden? Nur für ausdrücklich erlaubte Fälle
    /// (Betriebe, Entscheidungsnotiz 0019).
    pub overdraft: bool,
}

/// Seite einer Buchung: ein Konto im Viertel oder die Außenwelt mit
/// Kategorie des Stroms.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Party {
    Account(AccountId),
    OutsideWorld(FlowCategory),
}

impl fmt::Display for Party {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Party::Account(id) => id.fmt(f),
            Party::OutsideWorld(cat) => write!(f, "Außenwelt ({})", cat.as_str()),
        }
    }
}

/// Warum eine Buchung abgelehnt wurde. Eine abgelehnte Buchung ändert nichts.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BookingError {
    #[error("Betrag {0} ist nicht positiv")]
    NonPositiveAmount(Money),
    #[error("unbekanntes Konto {0}")]
    UnknownAccount(AccountId),
    #[error("Konto {0} existiert bereits")]
    DuplicateAccount(AccountId),
    #[error("Buchung von {0} an sich selbst")]
    SameParty(Party),
    #[error("Buchung zwischen zwei Außenwelt-Strömen")]
    OutsideToOutside,
    #[error("{account}: Stand {balance} reicht nicht für {amount}")]
    InsufficientFunds {
        account: AccountId,
        balance: Money,
        amount: Money,
    },
    #[error("Überlauf bei der Buchung von {0}")]
    Overflow(Money),
}

/// Das Kontenbuch: alle Konten nach stabiler ID sortiert plus die
/// Außenwelt-Summen. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    accounts: BTreeMap<AccountId, Account>,
    /// Zuflüsse aus der Außenwelt ins Viertel, je Kategorie.
    inflows: BTreeMap<FlowCategory, Money>,
    /// Abflüsse aus dem Viertel in die Außenwelt, je Kategorie.
    outflows: BTreeMap<FlowCategory, Money>,
    /// Rückblick des Spielers, von [`post`] mitgezählt; ohne ihn nichts, auch nicht im
    /// Stand. Fehlt in Ständen vor Issue #174.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recap: Option<Recap>,
}

impl Ledger {
    /// Legt ein Konto mit Startguthaben an.
    pub fn open_account(
        &mut self,
        id: AccountId,
        opening: Money,
        overdraft: bool,
    ) -> Result<(), BookingError> {
        if self.accounts.contains_key(&id) {
            return Err(BookingError::DuplicateAccount(id));
        }
        self.accounts.insert(
            id,
            Account {
                balance: opening,
                opening,
                overdraft,
            },
        );
        Ok(())
    }

    /// **Die einzige Buchungsfunktion**: überweist `amount` von `from` an
    /// `to`. Konto → Konto, Außenwelt → Konto (Zufluss) oder Konto →
    /// Außenwelt (Abfluss). Bei einem Fehler ändert sich nichts; ein Konto
    /// ohne Überziehungsrecht wird nie negativ. Nur für [`post`], das auch den Rückblick
    /// des Spielers mitzählt.
    fn transfer(&mut self, from: &Party, to: &Party, amount: Money) -> Result<(), BookingError> {
        if !amount.is_positive() {
            return Err(BookingError::NonPositiveAmount(amount));
        }
        if from == to {
            return Err(BookingError::SameParty(from.clone()));
        }
        let overflow = || BookingError::Overflow(amount);
        // Erst alles prüfen und neu berechnen, dann übernehmen.
        let debit = match from {
            Party::Account(id) => {
                let account = self.account(id)?;
                let balance = account.balance.checked_sub(amount).ok_or_else(overflow)?;
                if balance.is_negative() && !account.overdraft {
                    return Err(BookingError::InsufficientFunds {
                        account: id.clone(),
                        balance: account.balance,
                        amount,
                    });
                }
                Some((id, balance))
            }
            Party::OutsideWorld(_) => None,
        };
        let credit = match to {
            Party::Account(id) => {
                let account = self.account(id)?;
                Some((
                    id,
                    account.balance.checked_add(amount).ok_or_else(overflow)?,
                ))
            }
            Party::OutsideWorld(_) => None,
        };
        let inflow = match from {
            Party::OutsideWorld(cat) => Some((
                *cat,
                self.inflow(*cat).checked_add(amount).ok_or_else(overflow)?,
            )),
            Party::Account(_) => None,
        };
        let outflow = match to {
            Party::OutsideWorld(cat) => Some((
                *cat,
                self.outflow(*cat)
                    .checked_add(amount)
                    .ok_or_else(overflow)?,
            )),
            Party::Account(_) => None,
        };
        if inflow.is_some() && outflow.is_some() {
            return Err(BookingError::OutsideToOutside);
        }
        if let Some((id, balance)) = debit {
            self.accounts.get_mut(id).expect("geprüft").balance = balance;
        }
        if let Some((id, balance)) = credit {
            self.accounts.get_mut(id).expect("geprüft").balance = balance;
        }
        if let Some((cat, sum)) = inflow {
            self.inflows.insert(cat, sum);
        }
        if let Some((cat, sum)) = outflow {
            self.outflows.insert(cat, sum);
        }
        Ok(())
    }

    fn account(&self, id: &AccountId) -> Result<&Account, BookingError> {
        self.accounts
            .get(id)
            .ok_or_else(|| BookingError::UnknownAccount(id.clone()))
    }

    pub fn get(&self, id: &AccountId) -> Option<&Account> {
        self.accounts.get(id)
    }

    pub fn balance(&self, id: &AccountId) -> Option<Money> {
        self.accounts.get(id).map(|a| a.balance)
    }

    /// Alle Konten, nach ID sortiert.
    pub fn accounts(&self) -> impl Iterator<Item = (&AccountId, &Account)> {
        self.accounts.iter()
    }

    pub fn inflow(&self, category: FlowCategory) -> Money {
        self.inflows.get(&category).copied().unwrap_or_default()
    }

    pub fn outflow(&self, category: FlowCategory) -> Money {
        self.outflows.get(&category).copied().unwrap_or_default()
    }

    /// Zuflüsse je Kategorie (nur Kategorien mit Buchungen).
    pub fn inflows(&self) -> &BTreeMap<FlowCategory, Money> {
        &self.inflows
    }

    /// Abflüsse je Kategorie (nur Kategorien mit Buchungen).
    pub fn outflows(&self) -> &BTreeMap<FlowCategory, Money> {
        &self.outflows
    }

    /// Geldmenge im Viertel: Summe aller Kontostände.
    pub fn total_balance(&self) -> Money {
        self.accounts.values().map(|a| a.balance).sum()
    }

    pub fn total_opening(&self) -> Money {
        self.accounts.values().map(|a| a.opening).sum()
    }

    pub fn total_inflow(&self) -> Money {
        self.inflows.values().sum()
    }

    pub fn total_outflow(&self) -> Money {
        self.outflows.values().sum()
    }

    /// `(Σ Konten − Σ Startguthaben) − (Σ Zuflüsse − Σ Abflüsse)`. Null,
    /// solange das Geld erhalten bleibt.
    pub fn conservation_gap(&self) -> Money {
        (self.total_balance() - self.total_opening()) - (self.total_inflow() - self.total_outflow())
    }

    /// Bucht `amount` auf `account`, **ohne** Gegenbuchung. Bricht absichtlich
    /// die Geld-Erhaltung, nur für Tests der Erhaltungsprüfung.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn credit_without_counter_booking(
        &mut self,
        account: &AccountId,
        amount: Money,
    ) -> Result<(), BookingError> {
        let entry = self
            .accounts
            .get_mut(account)
            .ok_or_else(|| BookingError::UnknownAccount(account.clone()))?;
        entry.balance += amount;
        Ok(())
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.accounts.len() as u64);
        for (id, account) in &self.accounts {
            id.hash_into(h);
            h.write_u64(account.balance.cents() as u64);
            h.write_u64(account.opening.cents() as u64);
            h.write_u64(u64::from(account.overdraft));
        }
        for flows in [&self.inflows, &self.outflows] {
            h.write_u64(flows.len() as u64);
            for (cat, sum) in flows {
                h.write_u64(*cat as u64);
                h.write_u64(sum.cents() as u64);
            }
        }
        if let Some(recap) = &self.recap {
            recap.hash_into(h);
        }
    }
}

// ---------------------------------------------------------------------------
// Buchungsprotokoll (Debug-Daten, nicht im Hash)
// ---------------------------------------------------------------------------

/// Anlass einer Buchung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BookingPurpose {
    /// Wochenlohn eines Haushaltsmitglieds.
    Wage(AgentId),
    /// Rente eines Haushaltsmitglieds.
    Pension(AgentId),
    /// Sozialleistung (Grundbedarf) eines Haushalts.
    SocialBenefit,
    /// Wöchentliche Abbuchung aus [`StandingOrders`].
    StandingOrder(String),
    /// Effekt `TransferMoney` einer Interaktion.
    Interaction(String),
    /// Restguthaben eines Haushalts, der das Viertel verlässt.
    MovingAway,
    /// Bezahlte Ware (`PayForGoods`) an der Interaktion `interaction`, eine
    /// Buchung je Abschluss (Issue #49).
    Purchase { interaction: String },
    /// Lieferung des Großhandels an einen Betrieb: `qty` Stück `good` zum
    /// Einkaufspreis (Issue #51).
    Wholesale { good: String, qty: u32 },
    /// Zutaten einer Herstellung (`ProduceGoods`) an der Interaktion
    /// `interaction`, gezahlt vom Betrieb an den Großhandel (Issue #51).
    Ingredients { interaction: String },
    /// Laufkundschaft von außerhalb: Tageszufluss an einen Betrieb
    /// (Issue #51).
    WalkIn,
    /// Reparatur bei Abschluss, vom Zahler des Auftrags an den
    /// Handwerksbetrieb (Issue #54).
    Repair {
        job: crate::craft::JobId,
        object: city_core::ObjectId,
    },
    /// Anfahrt eines nach der Abfahrt stornierten Auftrags (Issue #54).
    CallOut { job: crate::craft::JobId },
    /// Wohnkostenanteil der Stadt für den Mieter des Vertrags (Issue #55).
    HousingBenefit { contract: ContractId },
    /// Miete vom Mieter an den Eigentümer (Issue #55); `late`: Nachzahlung auf
    /// den Rückstand.
    Rent { contract: ContractId, late: bool },
    /// Nebenkosten vom Eigentümer an den Versorger.
    Utilities { contract: ContractId },
    /// Kaution an den Eigentümer, bis zur Höhe des Rückstands bei Vertragsende.
    RentDepositSettlement { contract: ContractId },
    /// Rest der Kaution zurück an den Mieter.
    RentDepositRefund { contract: ContractId },
    /// Pfand einer Lieferung, vom Betrieb an den Großhandel (Issue #79).
    DepositDelivery { good: String, qty: u32 },
    /// Pfand für zurückgegebenes Leergut, vom Betrieb an den Haushalt.
    DepositPayout,
    /// Pfand für abgeholtes Leergut, vom Großhandel an den Betrieb.
    DepositRefund,
    /// Getränke an Laufkundschaft, ohne Pfand.
    WalkInDrinks,
    /// Pfand auf Getränke an Laufkundschaft.
    WalkInDeposit,
    /// Lohn des Spielers für einen Gelegenheitsjob (Issue #170): aus der Außenwelt für die
    /// Kisten, vom Eigentümer für die Reparatur.
    Gig,
    /// Kaution des Mieters auf das Kautionskonto, wenn der Spieler nach einer Räumung wieder
    /// mietet (Issue #171). Verträge vom Start haben sie als Startguthaben.
    RentDepositPaid { contract: ContractId },
    /// Gebühr des Spielers für die eingelagerten Sachen, an die Stadt (Issue #171).
    StorageFee,
    /// Anzahlung und Nebenkosten eines Hauskaufs (Notiz 0093).
    HousePurchase,
    /// Wochenrate des Spielers an den Verkäufer seines Hauses.
    HouseRate,
    /// Grundsteuer des Spielers an die Stadt.
    PropertyTax,
    /// Erspartes eines Haushalts, der neu ins Viertel zieht (Notiz 0098).
    MovingIn,
}

/// Eine Buchung im Protokoll, auch abgelehnte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Booking {
    pub at: SimTime,
    pub from: Party,
    pub to: Party,
    pub amount: Money,
    pub purpose: BookingPurpose,
    pub result: Result<(), BookingError>,
}

/// Ringpuffer der letzten Buchungen für Monitor und Report. Wie
/// `TaskEvents` außerhalb von Hash und Speicherstand; Kennzahlen und die
/// Erhaltungsprüfung lesen die Summen im [`Ledger`], nicht diesen Puffer.
#[derive(Resource, Debug, Default)]
pub struct Bookings {
    entries: VecDeque<Booking>,
    /// Verdrängte Einträge seit dem Start (Statistik).
    pub dropped: u64,
}

impl Bookings {
    pub fn push(&mut self, booking: Booking) {
        if self.entries.len() == BOOKING_LOG_CAPACITY {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(booking);
    }

    /// Gepufferte Buchungen, älteste zuerst.
    pub fn iter(&self) -> impl Iterator<Item = &Booking> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn drain(&mut self) -> Vec<Booking> {
        self.entries.drain(..).collect()
    }
}

/// Bucht über [`Ledger::transfer`] und protokolliert das Ergebnis.
pub fn post(
    ledger: &mut Ledger,
    log: &mut Bookings,
    at: SimTime,
    from: Party,
    to: Party,
    amount: Money,
    purpose: BookingPurpose,
) -> Result<(), BookingError> {
    let result = ledger.transfer(&from, &to, amount);
    if result.is_ok()
        && let Some(recap) = &mut ledger.recap
    {
        recap.count(&from, &to, amount, &purpose);
    }
    log.push(Booking {
        at,
        from,
        to,
        amount,
        purpose,
        result: result.clone(),
    });
    result
}

// ---------------------------------------------------------------------------
// Verzeichnis, Daueraufträge, Regeln
// ---------------------------------------------------------------------------

/// Welche Orte zu welchem Betriebskonto gehören (alle Räume einer
/// Ladeneinheit). Aus dem Content abgeleitet, daher nicht im Hash.
#[derive(Resource, Debug, Default)]
pub struct AccountDirectory {
    pub business_by_place: BTreeMap<PlaceId, AccountId>,
}

/// Wöchentliche Abbuchung (Dauerauftrag), gebucht im Wochentakt nach allen
/// Zuflüssen, ganz oder gar nicht. Miete und Nebenkosten laufen nicht darüber,
/// sondern über `rent::rent_tick` (Issue #55).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingOrder {
    pub from: AccountId,
    pub to: Party,
    pub amount: Money,
}

/// Alle Daueraufträge nach stabiler String-ID. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingOrders(pub BTreeMap<String, StandingOrder>);

impl StandingOrders {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (id, order) in &self.0 {
            h.write_str(id);
            order.from.hash_into(h);
            match &order.to {
                Party::Account(to) => {
                    h.write_u64(0);
                    to.hash_into(h);
                }
                Party::OutsideWorld(cat) => {
                    h.write_u64(1);
                    h.write_u64(*cat as u64);
                }
            }
            h.write_u64(order.amount.cents() as u64);
        }
    }
}

/// Bezieher der Sozialleistung (Issue #52, Entwurf 8.1) und des
/// Wohnkostenanteils (Issue #55), im Hash. Das
/// Buchungsprotokoll [`Bookings`] verdrängt alte Einträge und liegt außerhalb
/// des Hashes, taugt also nicht. Gezählt wird nur eine angenommene Buchung;
/// die Summen stehen im [`Ledger`] (`inflow(SocialBenefit)`,
/// `inflow(HousingBenefit)`).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenefitStats {
    /// Zahltag (Spieltag, 0-basiert) → Haushalte mit Sozialleistung an diesem
    /// Zahltag.
    pub recipients: BTreeMap<u64, BTreeSet<HouseholdId>>,
    /// Zahltag → Haushalte mit Wohnkostenanteil an diesem Zahltag (Issue #55).
    pub housing: BTreeMap<u64, BTreeSet<HouseholdId>>,
}

impl BenefitStats {
    /// Trägt `household` als Bezieher am Tag `day` ein.
    pub fn record(&mut self, household: HouseholdId, day: u64) {
        self.recipients.entry(day).or_default().insert(household);
    }

    /// Trägt `household` als Bezieher des Wohnkostenanteils am Tag `day` ein.
    pub fn record_housing(&mut self, household: HouseholdId, day: u64) {
        self.housing.entry(day).or_default().insert(household);
    }

    /// Bezieher am Tag `day` (0 ohne Zahltag).
    pub fn count_on(&self, day: u64) -> usize {
        self.recipients.get(&day).map_or(0, BTreeSet::len)
    }

    /// Je Leistung: Länge, dann je Zahltag (aufsteigend) der Tag und die
    /// Haushalte.
    pub fn hash_into(&self, h: &mut StateHasher) {
        for days in [&self.recipients, &self.housing] {
            h.write_u64(days.len() as u64);
            for (day, households) in days {
                h.write_u64(*day);
                h.write_u64(households.len() as u64);
                for hh in households {
                    h.write_u64(u64::from(hh.raw()));
                }
            }
        }
    }
}

/// Geldregeln aus `balance.ron` (Abschnitt `money`).
#[derive(Resource, Clone, Debug, Default)]
pub struct MoneyRules(pub MoneyBalance);

impl MoneyRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.money.clone())
    }
}

/// Eigentümer-Kennung der Stadt: Ihre Gebäude gehören zur Außenwelt und
/// bekommen kein Konto. Dieselbe Kennung prüft der Validator (Issue #55).
pub const CITY_OWNER: &str = city_content::CITY_OWNER;

/// Ein Konto, das `populate_district` anlegt.
pub(crate) struct AccountPlan {
    pub id: AccountId,
    pub opening: Money,
    pub overdraft: bool,
    /// Orte, die zu diesem Betriebskonto gehören (leer für andere Konten).
    pub places: Vec<PlaceId>,
}

/// Konten eines Viertels: je Haushalt eine Kasse, je Ladeneinheit ein
/// Betrieb (darf ins Minus), je Eigentümer außer der Stadt ein Konto.
/// Startguthaben aus `balance.ron`; eine Wohnung mit `start.balance`
/// (Issue #52, Szenario-Überschreibung) bekommt diesen Betrag. Nach
/// `AccountId` sortiert.
pub(crate) fn plan_accounts<'a>(
    registry: &Registry,
    district_id: &str,
    households: impl IntoIterator<Item = (HouseholdId, &'a HouseholdStartDef)>,
) -> Vec<AccountPlan> {
    let start = registry.balance.money.start_balance;
    let mut plans: BTreeMap<AccountId, AccountPlan> = BTreeMap::new();
    let mut add = |id: AccountId, opening, overdraft, places| {
        plans.entry(id.clone()).or_insert(AccountPlan {
            id,
            opening,
            overdraft,
            places,
        });
    };
    for (hh, unit_start) in households {
        let opening = unit_start.balance.unwrap_or(start.household);
        add(AccountId::Household(hh), opening, false, Vec::new());
    }
    let (Some(def), Some(layout)) = (
        registry.district(district_id),
        registry.district_layout(district_id),
    ) else {
        return plans.into_values().collect();
    };
    for building in &def.buildings {
        if building.owner != CITY_OWNER {
            add(
                AccountId::owner(district_id, &building.owner),
                start.owner,
                false,
                Vec::new(),
            );
        }
        for unit in building.units.iter().filter(|u| u.kind == UnitKind::Shop) {
            let places = unit
                .rooms
                .iter()
                .filter_map(|r| layout.place_id(&r.id))
                .collect();
            add(
                AccountId::business(district_id, &unit.id),
                start.business,
                true,
                places,
            );
        }
    }
    plans.into_values().collect()
}

/// Spielwoche, wenn `now` ein Zahltag (Montag 08:00) ist, sonst `None`. Der
/// Zahltag liegt auf einem absoluten Takt (`SimTime::is_aligned`).
pub fn payday_week(now: SimTime) -> Option<u64> {
    let since = now.ticks().checked_sub(PAYDAY_OFFSET_TICKS)?;
    SimTime(since)
        .is_aligned(SimTime::TICKS_PER_WEEK)
        .then_some(since / SimTime::TICKS_PER_WEEK)
}

/// Geldkosten-Term der Aktionswahl: Anteil des Preises an der Haushaltskasse
/// (höchstens 1) mal `money_cost_points`, gewichtet mit Sparsamkeit (volle
/// Ausprägung ändert ihn um den Anteil `money_cost_thrift`).
/// Ohne Preis immer 0; ohne Kasse oder bei leerer Kasse zählt der volle Term.
pub fn money_cost(
    price: Money,
    balance: Option<Money>,
    thrift: f32,
    rules: &DecisionBalance,
) -> f32 {
    if !price.is_positive() {
        return 0.0;
    }
    let share = match balance {
        Some(b) if b.is_positive() => (price.cents() as f64 / b.cents() as f64).min(1.0) as f32,
        _ => 1.0,
    };
    rules.money_cost_points * (1.0 + rules.money_cost_thrift * thrift).max(0.0) * share
}

/// Was die Haushaltskasse des Akteurs für eine Interaktion zahlt
/// (`TransferMoney` mit `from: ActorHousehold`).
pub fn interaction_price(effects: &[Effect]) -> Money {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::TransferMoney {
                from: MoneyParty::ActorHousehold,
                amount,
                ..
            } => Some(*amount),
            _ => None,
        })
        .sum()
}

/// Geldbedingung `MoneyAtLeast(min)` bei Kassenstand `balance` (`None`: der
/// Akteur hat keine Haushaltskasse und zählt als mittellos). Ausgewertet in
/// `objects::check_interaction_conditions`.
pub fn money_condition_met(min: Money, balance: Option<Money>) -> bool {
    balance.unwrap_or_default() >= min
}

/// Haushaltskasse eines Agenten, falls er zu einem Haushalt gehört.
pub fn household_account(world: &World, agent: Entity) -> Option<AccountId> {
    world
        .get::<HouseholdMember>(agent)
        .map(|m| AccountId::Household(m.0))
}

/// Mitglieder des Haushalts eines Agenten (Issue #52), 0 ohne Haushalt.
pub fn household_members(world: &World, agent: Entity) -> u32 {
    world
        .get::<HouseholdMember>(agent)
        .and_then(|m| world.resource::<Households>().0.get(&m.0))
        .map_or(0, |h| u32::try_from(h.members.len()).unwrap_or(u32::MAX))
}

/// Kassenstand der Haushaltskasse eines Agenten.
pub fn household_balance(world: &World, agent: Entity) -> Option<Money> {
    household_account(world, agent).and_then(|id| world.resource::<Ledger>().balance(&id))
}

/// Bucht die Geldeffekte einer abgeschlossenen Interaktion (Entwurf #49,
/// 3.3): zuerst den Warenpreis `plan.price` als **eine** Buchung Haushalt →
/// Betrieb (`BookingPurpose::Purchase`, nur bei Preis > 0), dann das Pfand für
/// Leergut (`plan.payout`), danach die `TransferMoney`-Effekte. Wird die
/// Warenbuchung abgelehnt, bucht die Funktion nichts weiter und gibt den Grund
/// zurück; die Ware wechselt dann nicht den Besitzer. Abgelehnte `TransferMoney`-Buchungen ändern wie bisher
/// nichts am Ablauf (stehen nur im Protokoll). Parteien, die sich nicht
/// auflösen lassen (kein Haushalt, Objekt nicht in einem Betrieb), werden
/// bei `TransferMoney` übersprungen.
pub(crate) fn apply_money_effects(
    world: &mut World,
    agent: Entity,
    object: Entity,
    interaction: &city_content::Interaction,
    plan: &GoodsPlan,
    now: SimTime,
) -> Result<(), BookingError> {
    crate::player::gig::pay(world, agent, interaction, now)?;
    if let Some((payer, payee)) = plan.payment.as_ref().filter(|_| plan.price.is_positive()) {
        world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(payer.clone()),
                Party::Account(payee.clone()),
                plan.price,
                BookingPurpose::Purchase {
                    interaction: interaction.id.clone(),
                },
            )
        })?;
        // Wartende Mitglieder merken die kleinere Kasse sofort (Entwurf 6.3);
        // `settle_queues` folgt in der Kette `SimSet::Execute`.
        crate::goods::funds_changed(world, payer);
    }
    // Pfand für zurückgegebenes Leergut (Issue #79): der Betrieb an die
    // Haushaltskasse. Betriebe dürfen ins Minus.
    if let Some((payer, payee, amount)) = plan.payout.as_ref().filter(|p| p.2.is_positive()) {
        world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(payer.clone()),
                Party::Account(payee.clone()),
                *amount,
                BookingPurpose::DepositPayout,
            )
        })?;
    }
    // Zutaten der Herstellung (Issue #51, Entwurf 3.2): der Betrieb an den
    // Großhandel, nur ein positiver Betrag. Betriebe dürfen ins Minus.
    if let Some(producer) = plan
        .producer
        .as_ref()
        .filter(|_| plan.production_cost.is_positive())
    {
        world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(producer.clone()),
                Party::OutsideWorld(city_core::FlowCategory::Wholesale),
                plan.production_cost,
                BookingPurpose::Ingredients {
                    interaction: interaction.id.clone(),
                },
            )
        })?;
    }
    let place = world.get::<SmartObject>(object).map(|o| o.place);
    let resolve = |world: &World, party: MoneyParty| -> Option<Party> {
        match party {
            MoneyParty::ActorHousehold => household_account(world, agent).map(Party::Account),
            MoneyParty::ObjectBusiness => place
                .and_then(|p| {
                    world
                        .resource::<AccountDirectory>()
                        .business_by_place
                        .get(&p)
                        .cloned()
                })
                .map(Party::Account),
            MoneyParty::OutsideWorld(cat) => Some(Party::OutsideWorld(cat)),
        }
    };
    for effect in &interaction.effects {
        let Effect::TransferMoney { from, to, amount } = effect else {
            continue;
        };
        let (Some(from), Some(to)) = (resolve(world, *from), resolve(world, *to)) else {
            continue;
        };
        let debited = match &from {
            Party::Account(account) => Some(account.clone()),
            Party::OutsideWorld(_) => None,
        };
        let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                from,
                to,
                *amount,
                BookingPurpose::Interaction(interaction.id.clone()),
            )
            .is_ok()
        });
        if booked && let Some(account) = debited {
            crate::goods::funds_changed(world, &account);
        }
    }
    Ok(())
}

/// Abbruchgrund, wenn die Warenbuchung im Abschluss abgelehnt wird (Entwurf
/// #49, 3.3): Nur ein Fehlbetrag heißt „Geld reicht nicht“. Jeder andere
/// Grund (unbekanntes Konto, Überlauf, …) hätte der Vertrag verhindern
/// müssen und zählt als „Bedingung nicht erfüllt“.
pub(crate) fn purchase_abort_reason(err: &BookingError) -> AbortReason {
    match err {
        BookingError::InsufficientFunds { .. } => AbortReason::InsufficientFunds,
        _ => AbortReason::ContractFailed,
    }
}

/// Grundbedarf eines Haushalts mit `members` Mitgliedern und was ihm die Stadt bei `income`
/// dazugibt.
pub(crate) fn basic_top_up(
    rules: &city_content::SocialBenefitDef,
    income: Money,
    members: usize,
) -> (Money, Money) {
    let n = members as i64;
    let basic_need = Money(rules.basic_need_per_member.cents() * n);
    let below = income < Money(rules.income_threshold_per_member.cents() * n);
    let top_up = if below {
        (basic_need - income).max(Money::ZERO)
    } else {
        Money::ZERO
    };
    (basic_need, top_up)
}

/// Wochentakt (Montag 08:00, `SimSet::Periodic`): Zuflüsse vor Abbuchungen.
///
/// 1. Für jeden Haushalt nach `HouseholdId`, darin je Mitglied nach
///    `AgentId`: Lohn vom Betrieb des Arbeitsorts oder aus der Außenwelt
///    (Pendler), Rente aus der Außenwelt. Der Lohn ist um krankgemeldete
///    Schichten gekürzt, wenn die Rolle keine Lohnfortzahlung hat; der Spieler
///    bekommt den Lohn seiner Schichten (`player::job`). Danach die
///    Sozialleistung des Haushalts, falls sein Einkommen unter der Schwelle
///    liegt (beim Spieler mit Haus samt dem, was ihm davon blieb, `player::house_income`), und der Wohnkostenanteil zu seinem Mietvertrag
///    (`rent::housing_benefit`).
/// 2. Alle Daueraufträge nach ID.
///
/// Abgelehnte Buchungen (z. B. Dauerauftrag ohne Deckung) ändern nichts und
/// stehen im Protokoll.
///
/// Belastete Haushaltskassen markieren die Schlangen ihrer wartenden
/// Mitglieder (`goods::funds_changed`, Issue #49). Weil der Wochentakt in
/// `SimSet::Periodic` nach `settle_queues` läuft, schließt er die Schlangen
/// danach selbst ab, wie `despawn_agent`; sonst bliebe am Tickende ein
/// markierter Ort stehen.
pub fn weekly_payments(world: &mut World) {
    let now = world.resource::<Clock>().now;
    let Some(week) = payday_week(now) else {
        return;
    };
    let rules = world.resource::<MoneyRules>().0.clone();
    if week < rules.wages.first_payment_week {
        return;
    }
    let landlord = crate::player::house_income::take(world);
    // Um wie viel dieser Ertrag seine Sozialleistung senkt.
    let mut benefit_cut = Money::ZERO;
    let mut inflows: Vec<(Party, Party, Money, BookingPurpose)> = Vec::new();
    // Lohnausfall durch Krankmeldung (Issue #57), geschrieben nach der Leihe.
    let mut wages_lost: Vec<(AgentId, StatusEventKind)> = Vec::new();
    {
        let households = world.resource::<Households>();
        let index = world.resource::<AgentIndex>();
        let catalog = world.resource::<RoleCatalog>();
        let directory = world.resource::<AccountDirectory>();
        let without_benefit = crate::player::lodging::household_without_benefit(world);
        for (&hh_id, household) in &households.0 {
            let account = Party::Account(AccountId::Household(hh_id));
            let mut members = household.members.clone();
            members.sort_unstable();
            let mut income = Money::ZERO;
            for member in &members {
                let Some(&entity) = index.0.get(member) else {
                    continue;
                };
                // Der Spieler bekommt, was er seit dem letzten Zahltag verdient hat, auch
                // nach dem Ende seiner Stelle (Notiz 0063).
                for (business, amount) in job::owed(world, entity) {
                    income += amount;
                    let payer = Party::Account(business);
                    let purpose = BookingPurpose::Wage(*member);
                    inflows.push((payer, account.clone(), amount, purpose));
                }
                if job::has_post(world, entity) {
                    continue;
                }
                let Some(role) = world.get::<Role>(entity) else {
                    continue;
                };
                let Some(def) = catalog.roles.get(&role.role_id) else {
                    continue;
                };
                let amount = def.weekly_income();
                if !amount.is_positive() {
                    continue;
                }
                let (amount, lost) = wage_after_sick_leave(world, entity, def, week);
                wages_lost.extend(lost.map(|lost| (*member, lost)));
                if !amount.is_positive() {
                    continue;
                }
                let (payer, purpose) = match def.income {
                    IncomeKind::Pension => (
                        Party::OutsideWorld(FlowCategory::Pension),
                        BookingPurpose::Pension(*member),
                    ),
                    IncomeKind::Wage => (
                        role.workplace
                            .and_then(|w| directory.business_by_place.get(&w).cloned())
                            .map_or(
                                Party::OutsideWorld(FlowCategory::CommuterWage),
                                Party::Account,
                            ),
                        BookingPurpose::Wage(*member),
                    ),
                };
                income += amount;
                inflows.push((payer, account.clone(), amount, purpose));
            }
            let benefit = &rules.social_benefit;
            let earned = income;
            if let Some((_, from_house)) = landlord.filter(|(hh, _)| *hh == hh_id) {
                income += from_house;
            }
            let (basic_need, top_up) = basic_top_up(benefit, income, members.len());
            if income > earned && without_benefit != Some(hh_id) {
                benefit_cut = basic_top_up(benefit, earned, members.len()).1 - top_up;
            }
            if top_up.is_positive() && without_benefit != Some(hh_id) {
                inflows.push((
                    Party::OutsideWorld(FlowCategory::SocialBenefit),
                    account.clone(),
                    top_up,
                    BookingPurpose::SocialBenefit,
                ));
            }
            if let Some((contract, share)) =
                crate::rent::housing_benefit(world, hh_id, income, basic_need, now)
            {
                inflows.push((
                    Party::OutsideWorld(FlowCategory::HousingBenefit),
                    account,
                    share,
                    BookingPurpose::HousingBenefit { contract },
                ));
            }
        }
    }
    for (agent, lost) in wages_lost {
        world.resource_mut::<StatusEvents>().push(now, agent, lost);
    }
    let debits: Vec<(Party, Party, Money, BookingPurpose)> = world
        .resource::<StandingOrders>()
        .0
        .iter()
        .map(|(id, order)| {
            (
                Party::Account(order.from.clone()),
                order.to.clone(),
                order.amount,
                BookingPurpose::StandingOrder(id.clone()),
            )
        })
        .collect();
    let mut wages = Vec::new();
    let (debited, mut recipients, housed) =
        world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            let mut debited = Vec::new();
            let mut recipients = Vec::new();
            let mut housed = Vec::new();
            for (from, to, amount, purpose) in inflows.into_iter().chain(debits) {
                let account = match &from {
                    Party::Account(account) => Some(account.clone()),
                    Party::OutsideWorld(_) => None,
                };
                // Bezieher der Leistungen (Issue #52, #55): nur angenommene Buchungen.
                let recipient = match (&purpose, &to) {
                    (BookingPurpose::SocialBenefit, Party::Account(AccountId::Household(hh))) => {
                        Some((&mut recipients, *hh))
                    }
                    (
                        BookingPurpose::HousingBenefit { .. },
                        Party::Account(AccountId::Household(hh)),
                    ) => Some((&mut housed, *hh)),
                    _ => None,
                };
                let wage = match (&purpose, &from) {
                    (BookingPurpose::Wage(member), Party::Account(business)) => {
                        Some((*member, business.clone()))
                    }
                    _ => None,
                };
                if post(&mut ledger, &mut log, now, from, to, amount, purpose).is_err() {
                    continue;
                }
                wages.extend(wage.map(|(member, business)| (member, business, amount)));
                if let Some(account) = account {
                    debited.push(account);
                }
                if let Some((list, hh)) = recipient {
                    list.push((hh, amount));
                }
            }
            (debited, recipients, housed)
        });
    {
        let mut stats = world.resource_mut::<BenefitStats>();
        for &(hh, _) in &recipients {
            stats.record(hh, now.day());
        }
        for (hh, _) in housed {
            stats.record_housing(hh, now.day());
        }
    }
    for (member, business, amount) in wages {
        job::paid(world, member, business, amount);
    }
    if let Some((hh, from_house)) = landlord.filter(|_| benefit_cut.is_positive()) {
        let amount = recipients.iter().find(|(to, _)| *to == hh);
        let amount = amount.map_or(Money::ZERO, |&(_, amount)| amount);
        recipients.retain(|(to, _)| *to != hh);
        crate::player::mailbox::note_benefit_cut(world, amount, from_house, now);
    }
    for (hh, amount) in recipients {
        crate::player::mailbox::note_benefit(world, hh, amount, now);
    }
    for account in &debited {
        crate::goods::funds_changed(world, account);
    }
    crate::queues::settle_queues(world);
}

#[cfg(test)]
mod tests;
