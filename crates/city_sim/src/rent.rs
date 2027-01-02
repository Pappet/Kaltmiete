//! Mietverträge (Umsetzungsplan 2.9, Issue #55; Projektplan „Mietverträge“
//! und „Mahnwesen und Zahlungsunfähigkeit von Mietern“).
//!
//! Jeder Haushalt in einem Gebäude mit Eigentümerkonto hat einen Vertrag
//! ([`Contract`]) mit eigenem Kautionskonto ([`AccountId::RentDeposit`]).
//! Keinen Vertrag haben leere Wohnungen (auch die Spielerwohnung ohne Spieler),
//! Läden und Gebäude der Stadt. Ein Haushalt ohne Vertrag zahlt keine Miete.
//!
//! Angelegt wird ein Vertrag in zwei Schritten: [`contract_terms`] rechnet die
//! Bedingungen aus dem Content, [`open_contract`] prüft und legt an. Beim
//! Bevölkern ruft `SimWorld::populate_district` beide auf, für den Spieler
//! `SimWorld::spawn_player`.
//!
//! Gezahlt wird in [`rent_tick`], montags 08:00 nach den Löhnen: der Mieter
//! zahlt die Bruttomiete an den Eigentümer, aber nur, was ihm über den
//! Grundbedarf-Rest (`rent.keep_per_member`) hinaus bleibt. Der Rest wird
//! Rückstand, den er täglich um 08:00 nachzahlt. Die Nebenkosten führt der
//! Eigentümer am Zahltag voll an den Versorger ab.
//!
//! Gemeldete Mängel an Pflichtobjekten mindern die Kaltmiete der nächsten
//! Fälligkeit ([`reduction_for`], Issue #56). Fällig wird nur der geminderte
//! Betrag; alte Rückstände bleiben, wie sie sind.
//!
//! Ein Rückstand durchläuft die Mahnstufen ([`DunningStage`]) nach Tagen seit
//! der ersten offenen Fälligkeit: Mahnung, zweite Mahnung mit Säumnisgebühr,
//! Kündigung. Der Vorgang endet nur, wenn der Rückstand vor der Kündigung ganz
//! beglichen ist. Sonst folgt die Räumung: Der Haushalt zieht in die Außenwelt
//! ([`move_out`]), und die Wohnung steht leer.
//!
//! Kündigen kann auch der Mieter ([`give_notice`], Issue #56), wenn er lange
//! genug unzufrieden ist (`crate::satisfaction`). Gekündigt wird nur einmal: Wer
//! zuerst kündigt, gilt. Bis zum Auszug laufen Miete, Mahnungen und Nachzahlung
//! weiter.
//!
//! Jeder Vertrag endet in [`end_contract`]: Die Kaution deckt den Rückstand,
//! was fehlt, schreibt der Eigentümer ab, was übrig ist, geht an den Mieter.
//!
//! [`Contracts`] steht bis auf die beiden Indizes im Hash; Regeln
//! ([`RentRules`]) und Zeitleiste ([`RentEvents`]) nicht. Mängel stehen nicht
//! im Vertrag, sondern ergeben sich aus der Wohnung ([`open_defects_of`]).
//!
//! Für den Spieler gilt zweierlei anders (Issue #171, Notiz 0070): Zahlt er alles, was offen
//! ist, bevor die Räumung kommt, ist die Kündigung vom Tisch ([`credit`]). Und geräumt
//! verlässt er das Viertel nicht (`player::lodging`), sondern kann wieder mieten
//! ([`rent_again`]).
//!
//! Kein Teil dieses Moduls zieht Zufall.

use crate::determinism::StateHasher;
use crate::economy::{
    AccountId, BookingPurpose, Bookings, CITY_OWNER, Ledger, MoneyRules, PAYDAY_OFFSET_TICKS,
    Party, payday_week, post,
};
use crate::execution::{AbortReason, CurrentTask, abort_task};
use crate::maintenance::{DefectId, Defects, UnitKey, hash_time};
use crate::population::{GENERATED_ID_BIT, Households, contract_id};
use crate::scheduler::AgentIndex;
use crate::world::{Clock, despawn_agent_in};
use bevy_ecs::prelude::*;
use city_content::{Registry, RentBalance, StartDunning, UnitKind, cold_rent};
use city_core::{AgentId, ContractId, FlowCategory, HouseholdId, Money, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use thiserror::Error;

pub(crate) mod moving_day;

// ---------------------------------------------------------------------------
// Vertrag
// ---------------------------------------------------------------------------

/// Stand eines Vertrags. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractStatus {
    /// Ungekündigt (0).
    #[default]
    Active,
    /// Vom Vermieter wegen Rückstands gekündigt, Räumung um `eviction_at` (1).
    Terminated { at: SimTime, eviction_at: SimTime },
    /// Vom Mieter wegen Unzufriedenheit gekündigt, Auszug um `moves_out_at` (2).
    NoticeByTenant { at: SimTime, moves_out_at: SimTime },
}

impl ContractStatus {
    /// Zeitpunkt des Auszugs, falls einer feststeht.
    pub const fn moves_out_at(&self) -> Option<SimTime> {
        match self {
            ContractStatus::Active => None,
            ContractStatus::Terminated { eviction_at, .. } => Some(*eviction_at),
            ContractStatus::NoticeByTenant { moves_out_at, .. } => Some(*moves_out_at),
        }
    }

    fn hash_into(&self, h: &mut StateHasher) {
        match self {
            ContractStatus::Active => h.write_u64(0),
            ContractStatus::Terminated { at, eviction_at } => {
                h.write_u64(1);
                h.write_u64(at.ticks());
                h.write_u64(eviction_at.ticks());
            }
            ContractStatus::NoticeByTenant { at, moves_out_at } => {
                h.write_u64(2);
                h.write_u64(at.ticks());
                h.write_u64(moves_out_at.ticks());
            }
        }
    }
}

/// Stufe des laufenden Mahnvorgangs. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DunningStage {
    /// Keine Mahnung (0).
    #[default]
    None,
    /// Erste Mahnung (1).
    Reminder,
    /// Zweite Mahnung, die Säumnisgebühr ist erhoben (2).
    SecondReminder,
    /// Gekündigt (3).
    Terminated,
}

impl DunningStage {
    /// Stufe als Zahl 0–3 (Hash und Report).
    pub const fn level(self) -> u64 {
        match self {
            DunningStage::None => 0,
            DunningStage::Reminder => 1,
            DunningStage::SecondReminder => 2,
            DunningStage::Terminated => 3,
        }
    }
}

/// Warum ein Vertrag endete. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndCause {
    /// Räumung nach der Kündigung (0).
    Eviction,
    /// Das letzte Mitglied wurde ohne geordneten Auszug entfernt (1).
    Dissolved,
    /// Auszug nach der Kündigung durch den Mieter (2).
    TenantNotice,
}

impl EndCause {
    pub(crate) const fn hash_tag(self) -> u64 {
        match self {
            EndCause::Eviction => 0,
            EndCause::Dissolved => 1,
            EndCause::TenantNotice => 2,
        }
    }
}

/// Belastung einer Woche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Charge {
    /// Fälligkeit (Montag 08:00).
    pub due: SimTime,
    pub cold: Money,
    /// Minderung der Kaltmiete (Issue #56).
    pub reduction: Money,
    pub utilities: Money,
}

impl Charge {
    /// Bruttomiete der Woche nach Minderung.
    pub fn total(&self) -> Money {
        self.cold - self.reduction + self.utilities
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.due.ticks());
        hash_money(h, self.cold);
        hash_money(h, self.reduction);
        hash_money(h, self.utilities);
    }
}

/// Summen eines Vertrags seit seinem Beginn. Grundlage des Reports; Einnahmen
/// je Eigentümer sind die Summe über seine laufenden und beendeten Verträge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractStats {
    /// Belastete Wochen, davon voll und nicht voll bei Fälligkeit gezahlt.
    pub charges: u32,
    pub on_time: u32,
    pub late: u32,
    pub charged: Money,
    /// Aus der Haushaltskasse gezahlt, ohne verrechnete Kaution.
    pub paid: Money,
    /// Säumnisgebühren.
    pub fees: Money,
    /// Nebenkosten vom Eigentümer an den Versorger.
    pub utilities_paid: Money,
    /// Am Vertragsende aus der Kaution gedeckter und abgeschriebener Rückstand.
    pub from_deposit: Money,
    pub written_off: Money,
}

impl ContractStats {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.charges));
        h.write_u64(u64::from(self.on_time));
        h.write_u64(u64::from(self.late));
        hash_money(h, self.charged);
        hash_money(h, self.paid);
        hash_money(h, self.fees);
        hash_money(h, self.utilities_paid);
        hash_money(h, self.from_deposit);
        hash_money(h, self.written_off);
    }
}

/// Mietvertrag eines Haushalts über eine Wohnung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contract {
    pub id: ContractId,
    /// Wohnung `<viertel>/<wohnung>`, derselbe Schlüssel wie in `Defect::unit`.
    pub unit: UnitKey,
    pub tenant: HouseholdId,
    /// Eigentümerkonto des Gebäudes, nach einem Hauskauf die Kasse des Spielers (Notiz 0093).
    pub landlord: AccountId,
    /// Kaltmiete und Nebenkostenpauschale je Woche.
    pub cold_rent: Money,
    pub utilities: Money,
    /// Vereinbarte Kaution; das Geld liegt auf [`Contract::deposit_account`].
    pub deposit: Money,
    pub start: SimTime,
    /// Bekommt der Haushalt bei Bedarf den Wohnkostenanteil?
    pub housing_benefit: bool,
    pub status: ContractStatus,
    /// Offener Betrag aus Belastungen und Gebühren.
    pub arrears: Money,
    /// Fälligkeit, seit der ein Rückstand besteht. Mahnfristen zählen ab hier.
    pub overdue_since: Option<SimTime>,
    pub dunning: DunningStage,
    pub last_charge: Option<Charge>,
    /// Bis hierhin ist die Miete im Voraus gezahlt (Notiz 0070): Vorher wird keine Woche
    /// belastet. Nur bei Verträgen, für die beim Einzug eine Woche gezahlt wurde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid_until: Option<SimTime>,
    pub stats: ContractStats,
    /// Zeitpunkt und Grund des Vertragsendes.
    pub ended: Option<(SimTime, EndCause)>,
}

impl Contract {
    /// Kautionskonto des Vertrags.
    pub const fn deposit_account(&self) -> AccountId {
        AccountId::RentDeposit(self.id)
    }

    /// Alle Felder in Deklarationsreihenfolge.
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.id.raw()));
        h.write_str(&self.unit.0);
        h.write_u64(u64::from(self.tenant.raw()));
        self.landlord.hash_into(h);
        hash_money(h, self.cold_rent);
        hash_money(h, self.utilities);
        hash_money(h, self.deposit);
        h.write_u64(self.start.ticks());
        h.write_u64(u64::from(self.housing_benefit));
        self.status.hash_into(h);
        hash_money(h, self.arrears);
        hash_time(h, self.overdue_since);
        h.write_u64(self.dunning.level());
        match &self.last_charge {
            Some(charge) => {
                h.write_u64(1);
                charge.hash_into(h);
            }
            None => h.write_u64(0),
        }
        // Verträge vom Start behalten ihren Hash.
        if let Some(until) = self.paid_until {
            h.write_str("paid_until");
            h.write_u64(until.ticks());
        }
        self.stats.hash_into(h);
        match self.ended {
            Some((at, cause)) => {
                h.write_u64(1);
                h.write_u64(at.ticks());
                h.write_u64(cause.hash_tag());
            }
            None => h.write_u64(0),
        }
    }
}

fn hash_money(h: &mut StateHasher, amount: Money) {
    h.write_u64(amount.cents() as u64);
}

// ---------------------------------------------------------------------------
// Ressourcen
// ---------------------------------------------------------------------------

/// Zähler des Mahnwesens über alle Verträge, im Hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RentCounters {
    /// Nebenkosten, die ein Eigentümer mangels Deckung nicht abführen konnte.
    pub utilities_unpaid: u64,
    pub reminders: u64,
    pub second_reminders: u64,
    pub terminations: u64,
    /// Vor der Kündigung vollständig beglichene Mahnvorgänge.
    pub settled: u64,
}

impl RentCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.utilities_unpaid);
        h.write_u64(self.reminders);
        h.write_u64(self.second_reminders);
        h.write_u64(self.terminations);
        h.write_u64(self.settled);
    }
}

/// Alle Mietverträge, nach ID sortiert. Gehört bis auf die Indizes zum
/// Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Contracts {
    /// Laufende Verträge, auch gekündigte bis zum Auszug.
    pub active: BTreeMap<ContractId, Contract>,
    /// Beendete Verträge, dauerhaft.
    pub ended: BTreeMap<ContractId, Contract>,
    pub counters: RentCounters,
    /// Abgeleitet, nicht im Hash: laufender Vertrag je Haushalt.
    pub by_tenant: BTreeMap<HouseholdId, ContractId>,
    /// Abgeleitet, nicht im Hash: laufender Vertrag je Wohnung.
    pub by_unit: BTreeMap<UnitKey, ContractId>,
}

impl Contracts {
    /// Laufender Vertrag des Haushalts.
    pub fn of_tenant(&self, household: HouseholdId) -> Option<&Contract> {
        self.active.get(self.by_tenant.get(&household)?)
    }

    /// Die abgeleiteten Indizes, aus `active` neu gebaut.
    pub fn rebuilt_indexes(
        &self,
    ) -> (
        BTreeMap<HouseholdId, ContractId>,
        BTreeMap<UnitKey, ContractId>,
    ) {
        (
            self.active.values().map(|c| (c.tenant, c.id)).collect(),
            self.active
                .values()
                .map(|c| (c.unit.clone(), c.id))
                .collect(),
        )
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        for map in [&self.active, &self.ended] {
            h.write_u64(map.len() as u64);
            for contract in map.values() {
                contract.hash_into(h);
            }
        }
        self.counters.hash_into(h);
    }
}

/// Schuldet der Haushalt des Agenten Miete? Solange geht er nicht in die Kneipe
/// (`TaskCondition::NoRentArrears`, Notiz 0107). Ohne Vertrag nein.
pub(crate) fn owes_rent(world: &World, agent: Entity) -> bool {
    let tenant = world
        .get::<crate::population::HouseholdMember>(agent)
        .map(|m| m.0);
    tenant
        .and_then(|tenant| world.get_resource::<Contracts>()?.of_tenant(tenant))
        .is_some_and(|contract| contract.arrears.is_positive())
}

/// Mietregeln aus `balance.ron`, abgeleitet, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RentRules {
    pub rent: RentBalance,
    /// Obergrenze des Wohnkostenanteils je Haushalt und Woche.
    pub housing_cap: Money,
}

impl RentRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let balance = &registry.balance;
        Self {
            rent: balance.rent,
            housing_cap: balance.money.social_benefit.housing_cap_per_household,
        }
    }
}

// ---------------------------------------------------------------------------
// Zeitleiste (Debug-Daten, nicht im Hash)
// ---------------------------------------------------------------------------

/// Höchstens so viele Ereignisse im Puffer; ältere fallen heraus.
pub const RENT_EVENTS_CAP: usize = 4096;

/// Ereignis eines Mietvertrags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RentEvent {
    pub at: SimTime,
    pub contract: ContractId,
    pub kind: RentEventKind,
}

/// `arrears` ist jeweils der Rückstand nach dem Ereignis, außer bei
/// [`RentEventKind::Ended`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RentEventKind {
    /// Wochenmiete belastet, davon `paid` sofort gezahlt.
    Charged {
        charge: Charge,
        paid: Money,
        arrears: Money,
    },
    /// Nachzahlung auf den Rückstand.
    PaidLate {
        amount: Money,
        arrears: Money,
    },
    Reminder {
        arrears: Money,
    },
    SecondReminder {
        arrears: Money,
        fee: Money,
    },
    Terminated {
        arrears: Money,
        eviction_at: SimTime,
    },
    /// Rückstand vor der Kündigung beglichen, der Mahnvorgang ist beendet.
    Settled,
    /// Der Spieler hat nach der Kündigung alles gezahlt, sie ist vom Tisch (Notiz 0070).
    Reinstated,
    /// Der Eigentümer konnte die Nebenkosten nicht abführen.
    UtilitiesUnpaid {
        amount: Money,
    },
    /// Vertragsende, gleich aus welchem Grund. `members` ist leer bei
    /// [`EndCause::Dissolved`]; `arrears` ist der Rückstand vor der
    /// Verrechnung mit der Kaution.
    Ended {
        cause: EndCause,
        household: HouseholdId,
        members: Vec<AgentId>,
        arrears: Money,
        from_deposit: Money,
        refund: Money,
        written_off: Money,
    },
    /// Kündigung durch den Mieter bei `satisfaction_milli` Tausendstelpunkten.
    /// Kommt anders als die übrigen Ereignisse zwischen 04:00 und 05:15.
    NoticeByTenant {
        satisfaction_milli: u32,
        moves_out_at: SimTime,
    },
}

/// Zeitleiste der Mietverträge für Tests, Monitor und Report. Kennzahlen lesen
/// den gehashten Zustand ([`Contracts`]), nie diesen Puffer.
#[derive(Resource, Clone, Debug, Default)]
pub struct RentEvents {
    events: VecDeque<RentEvent>,
    /// Verdrängte Einträge seit dem Start (Statistik).
    pub dropped: u64,
}

impl RentEvents {
    pub fn push(&mut self, event: RentEvent) {
        if self.events.len() >= RENT_EVENTS_CAP {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(event);
    }

    /// Gepufferte Ereignisse, älteste zuerst.
    pub fn iter(&self) -> impl Iterator<Item = &RentEvent> {
        self.events.iter()
    }

    pub fn drain(&mut self) -> Vec<RentEvent> {
        self.events.drain(..).collect()
    }
}

// ---------------------------------------------------------------------------
// Wochenmiete und Wohnkostenanteil
// ---------------------------------------------------------------------------

/// Minderung der Kaltmiete zur Fälligkeit `now` für die sieben Kalendertage
/// davor. Liest nur; die einzige Stelle, an der eine Minderung entsteht.
pub fn reduction_for(world: &World, contract: &Contract, now: SimTime) -> Money {
    crate::satisfaction::reduction::reduction(world, contract, now)
}

/// Belastung des Vertrags zur Fälligkeit `now`. Liest nur. Wohnkostenanteil und
/// Miete rechnen beide damit, eine Minderung trifft also beide.
pub fn weekly_charge(world: &World, contract: &Contract, now: SimTime) -> Charge {
    Charge {
        due: now,
        cold: contract.cold_rent,
        reduction: reduction_for(world, contract, now),
        utilities: contract.utilities,
    }
}

/// Nächste Belastung des Vertrags, wenn der Tick `now` noch aussteht: Montag
/// 08:00, frühestens am ersten Zahltag. Eine Vorschau, denn die Minderung nimmt
/// an, dass offene gemeldete Mängel bis dahin bleiben. `None`, wenn der Mieter
/// vorher oder zugleich auszieht ([`rent_tick`] vollzieht Auszüge zuerst).
pub(crate) fn next_charge(world: &World, contract: &Contract, now: SimTime) -> Option<Charge> {
    let first_week = world.resource::<MoneyRules>().0.wages.first_payment_week;
    let now = contract.paid_until.map_or(now, |until| now.max(until));
    let since_payday = now.ticks().saturating_sub(PAYDAY_OFFSET_TICKS);
    let week = since_payday
        .div_ceil(SimTime::TICKS_PER_WEEK)
        .max(first_week);
    let due = SimTime(week * SimTime::TICKS_PER_WEEK + PAYDAY_OFFSET_TICKS);
    debug_assert_eq!(payday_week(due), Some(week));
    let leaves = contract.status.moves_out_at().is_some_and(|at| at <= due);
    (!leaves).then(|| weekly_charge(world, contract, due))
}

/// Wohnkostenanteil zu einer Bruttomiete `rent`: übernimmt die Miete, soweit
/// `cap` sie anerkennt, abzüglich dessen, was der Haushalt über den Grundbedarf
/// hinaus verdient. Bis zu einer Miete von `cap` bleiben ihm so immer
/// Grundbedarf und Miete.
pub(crate) fn housing_share(rent: Money, income: Money, basic_need: Money, cap: Money) -> Money {
    let own = (income - basic_need).max(Money::ZERO);
    (rent.min(cap) - own).max(Money::ZERO)
}

/// Wohnkostenanteil des Haushalts am Zahltag `now` mit seinem Vertrag, `None`
/// ohne Anspruch: kein Vertrag, Schalter `housing_benefit` aus, Auszug fällig
/// oder das Einkommen reicht.
pub(crate) fn housing_benefit(
    world: &World,
    household: HouseholdId,
    income: Money,
    basic_need: Money,
    now: SimTime,
) -> Option<(ContractId, Money)> {
    let contract = world.resource::<Contracts>().of_tenant(household)?;
    let leaving = contract.status.moves_out_at().is_some_and(|at| at <= now);
    if !contract.housing_benefit || leaving {
        return None;
    }
    let rent = weekly_charge(world, contract, now).total();
    let cap = world.resource::<RentRules>().housing_cap;
    let share = housing_share(rent, income, basic_need, cap);
    share.is_positive().then_some((contract.id, share))
}

// ---------------------------------------------------------------------------
// Miettakt
// ---------------------------------------------------------------------------

/// Miettakt, täglich 08:00 (`SimSet::Periodic`, nach `weekly_payments`), je
/// Schritt in der Reihenfolge der Vertrags-IDs:
///
/// 1. Fällige Auszüge. Wer geht, zahlt nichts mehr und bekommt keine neue Miete.
/// 2. Nachzahlung auf bestehenden Rückstand.
/// 3. Mahnstufen. Wer an einem Fristtag alles nachzahlt, entgeht der Stufe.
/// 4. Montags die Wochenmiete, ab demselben Zahltag wie die Löhne. Die
///    Säumnisgebühr trifft so nur Überfälliges.
///
/// Altes wird vor Neuem getilgt, deshalb genügt je Vertrag eine Summe. Wer
/// jede Woche genau eine Woche zu spät zahlt, bekommt deshalb jede Woche eine
/// Mahnung, aber nie eine Kündigung.
///
/// 08:00 liegt auf dem 5-Minuten-Raster der periodischen Systeme; der
/// Ereignissprung hält dort ohnehin an.
pub fn rent_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if now.tick_of_day() != PAYDAY_OFFSET_TICKS {
        return;
    }
    if world.resource::<Contracts>().active.is_empty() {
        return;
    }
    crate::trace_span!("rent_tick");
    let mut debited = BTreeSet::new();
    // Lohn und Sozialleistung vom selben Morgen retten dem Spieler die Wohnung noch.
    let player = crate::player::household_of_player(world);
    let saved = |c: &Contract| {
        c.status.moves_out_at().is_some_and(|at| at <= now)
            && player == Some(c.tenant)
            && payable(world, c.tenant) >= c.arrears
    };
    let saved = contract_ids(world, saved);
    collect_arrears(world, now, saved, &mut debited);
    move_out_due(world, now);
    let mut open = contract_ids(world, |c| c.arrears.is_positive());
    landlords_last(world, &mut open);
    collect_arrears(world, now, open, &mut debited);
    advance_dunning(world, now);
    let first_week = world.resource::<MoneyRules>().0.wages.first_payment_week;
    if payday_week(now).is_some_and(|week| week >= first_week) {
        charge_week(world, now, &mut debited);
    }
    // Wie im Wochentakt: Belastete Kassen markieren die Schlangen ihrer
    // wartenden Mitglieder, und `settle_queues` lief in diesem Tick schon.
    if !debited.is_empty() {
        for household in debited {
            crate::goods::funds_changed(world, &AccountId::Household(household));
        }
        crate::queues::settle_queues(world);
    }
}

/// Vollzieht jeden Auszug, dessen Zeitpunkt erreicht ist.
fn move_out_due(world: &mut World, now: SimTime) {
    let cause = |contract: &Contract| match contract.status {
        ContractStatus::Active => None,
        ContractStatus::Terminated { .. } => Some(EndCause::Eviction),
        ContractStatus::NoticeByTenant { .. } => Some(EndCause::TenantNotice),
    };
    let due: Vec<(HouseholdId, EndCause)> = world
        .resource::<Contracts>()
        .active
        .values()
        .filter(|c| c.status.moves_out_at().is_some_and(|at| at <= now))
        .filter_map(|c| Some((c.tenant, cause(c)?)))
        .collect();
    for (tenant, cause) in due {
        move_out(world, tenant, cause, now);
    }
}

/// Zahlt für jeden der Verträge `ids` mit Rückstand nach, was die Kasse hergibt.
fn collect_arrears(
    world: &mut World,
    now: SimTime,
    ids: Vec<ContractId>,
    debited: &mut BTreeSet<HouseholdId>,
) {
    for id in ids {
        let contract = &world.resource::<Contracts>().active[&id];
        let (tenant, due) = (contract.tenant, contract.arrears);
        let paid = pay_rent(world, id, due, true, now);
        if paid.is_positive() {
            credit(world, id, paid, now);
            debited.insert(tenant);
        }
    }
}

/// Schreibt eine Nachzahlung gut. Ein vor der Kündigung ganz beglichener Rückstand beendet
/// den Mahnvorgang; danach hält eine Zahlung die Räumung nicht mehr auf. Beim Spieler
/// schon, wenn nichts mehr offen ist (Notiz 0070): Dann läuft der Vertrag weiter.
fn credit(world: &mut World, id: ContractId, paid: Money, now: SimTime) {
    let player = crate::player::household_of_player(world);
    let contract = contract_mut(world, id);
    contract.arrears -= paid;
    contract.stats.paid += paid;
    let arrears = contract.arrears;
    let terminated = matches!(contract.status, ContractStatus::Terminated { .. });
    let settled = arrears == Money::ZERO && (!terminated || player == Some(contract.tenant));
    if settled {
        contract.overdue_since = None;
        contract.dunning = DunningStage::None;
        if terminated {
            contract.status = ContractStatus::Active;
        }
    }
    let amount = paid;
    push_event(world, now, id, RentEventKind::PaidLate { amount, arrears });
    if settled {
        world.resource_mut::<Contracts>().counters.settled += 1;
        let kind = if terminated {
            RentEventKind::Reinstated
        } else {
            RentEventKind::Settled
        };
        push_event(world, now, id, kind);
    }
}

/// Der Mieter `tenant` zahlt von Hand bis zu `amount` auf seinen Rückstand, auch aus dem
/// Rest, den die Abbuchung ihm lässt. Gibt den gezahlten Betrag und den Rückstand danach
/// zurück; `None` ohne Vertrag. Schlangen schließt der Aufrufer ab.
pub(crate) fn pay_by_hand(
    world: &mut World,
    tenant: HouseholdId,
    amount: Money,
    now: SimTime,
) -> Option<(Money, Money)> {
    let contract = world.resource::<Contracts>().of_tenant(tenant)?;
    let (id, landlord, arrears) = (contract.id, contract.landlord.clone(), contract.arrears);
    let account = AccountId::Household(tenant);
    let balance = world.resource::<Ledger>().balance(&account);
    let amount = amount.min(arrears).min(balance.unwrap_or_default());
    let purpose = BookingPurpose::Rent {
        contract: id,
        late: true,
    };
    let to = Party::Account(landlord);
    if !book(world, now, account.clone(), to, amount, purpose) {
        return Some((Money::ZERO, arrears));
    }
    credit(world, id, amount, now);
    crate::goods::funds_changed(world, &account);
    Some((amount, arrears - amount))
}

/// Rückt jeden offenen Mahnvorgang um höchstens eine Stufe vor, nach ganzen
/// Tagen seit der ersten offenen Fälligkeit. Hat der Mieter schon gekündigt,
/// bleibt es bei der zweiten Mahnung.
fn advance_dunning(world: &mut World, now: SimTime) {
    let rules = world.resource::<RentRules>().rent;
    for id in contract_ids(world, |c| c.overdue_since.is_some()) {
        let contract = &world.resource::<Contracts>().active[&id];
        let stage = contract.dunning;
        let since = contract.overdue_since.expect("eben ausgewählt");
        let days = (now.ticks() - since.ticks()) / SimTime::TICKS_PER_DAY;
        let reached = |after: u32| days >= u64::from(after);
        match stage {
            DunningStage::None if reached(rules.reminder_after_days) => {
                let contract = contract_mut(world, id);
                contract.dunning = DunningStage::Reminder;
                let arrears = contract.arrears;
                world.resource_mut::<Contracts>().counters.reminders += 1;
                push_event(world, now, id, RentEventKind::Reminder { arrears });
            }
            DunningStage::Reminder if reached(rules.second_reminder_after_days) => {
                let contract = contract_mut(world, id);
                let fee = contract.arrears.percent(i64::from(rules.late_fee_percent));
                contract.dunning = DunningStage::SecondReminder;
                contract.arrears += fee;
                contract.stats.fees += fee;
                let arrears = contract.arrears;
                world.resource_mut::<Contracts>().counters.second_reminders += 1;
                push_event(
                    world,
                    now,
                    id,
                    RentEventKind::SecondReminder { arrears, fee },
                );
            }
            DunningStage::SecondReminder
                if reached(rules.termination_after_days)
                    && contract.status.moves_out_at().is_none() =>
            {
                let notice = u64::from(rules.eviction_after_days) * SimTime::TICKS_PER_DAY;
                terminate(world, id, now + notice, now);
            }
            _ => {}
        }
    }
}

/// Kündigung durch den Vermieter, die einzige Stelle, die `Terminated` setzt.
pub(crate) fn terminate(world: &mut World, id: ContractId, eviction_at: SimTime, now: SimTime) {
    debug_assert_eq!(eviction_at.tick_of_day(), PAYDAY_OFFSET_TICKS);
    let contract = contract_mut(world, id);
    contract.dunning = DunningStage::Terminated;
    contract.status = ContractStatus::Terminated {
        at: now,
        eviction_at,
    };
    let arrears = contract.arrears;
    world.resource_mut::<Contracts>().counters.terminations += 1;
    push_event(
        world,
        now,
        id,
        RentEventKind::Terminated {
            arrears,
            eviction_at,
        },
    );
    moving_day::on_notice(world, id, now);
}

/// Kündigung durch den Mieter mit der Zufriedenheit `satisfaction_milli`, die
/// einzige Stelle, die `NoticeByTenant` setzt. Nur für einen ungekündigten
/// Vertrag.
pub(crate) fn give_notice(
    world: &mut World,
    id: ContractId,
    moves_out_at: SimTime,
    satisfaction_milli: u32,
    now: SimTime,
) {
    debug_assert_eq!(moves_out_at.tick_of_day(), PAYDAY_OFFSET_TICKS);
    let contract = contract_mut(world, id);
    debug_assert_eq!(contract.status, ContractStatus::Active);
    contract.status = ContractStatus::NoticeByTenant {
        at: now,
        moves_out_at,
    };
    push_event(
        world,
        now,
        id,
        RentEventKind::NoticeByTenant {
            satisfaction_milli,
            moves_out_at,
        },
    );
    // Die Zufriedenheit läuft nach den Betrieben.
    moving_day::on_notice(world, id, now + 1);
}

/// Belastet jeden laufenden Vertrag, auch einen gekündigten, mit der
/// Wochenmiete und lässt den Eigentümer die Nebenkosten abführen.
fn charge_week(world: &mut World, now: SimTime, debited: &mut BTreeSet<HouseholdId>) {
    let mut due = contract_ids(world, |c| c.paid_until.is_none_or(|until| now >= until));
    landlords_last(world, &mut due);
    for id in due {
        let charge = weekly_charge(world, &world.resource::<Contracts>().active[&id], now);
        let total = charge.total();
        let paid = pay_rent(world, id, total, false, now);
        let contract = contract_mut(world, id);
        contract.last_charge = Some(charge);
        contract.stats.charges += 1;
        contract.stats.charged += total;
        contract.stats.paid += paid;
        contract.arrears += total - paid;
        if paid.is_positive() {
            debited.insert(contract.tenant);
        }
        if paid == total {
            contract.stats.on_time += 1;
        } else {
            contract.stats.late += 1;
            if contract.overdue_since.is_none() {
                debug_assert_eq!(now.tick_of_day(), PAYDAY_OFFSET_TICKS);
                contract.overdue_since = Some(now);
            }
        }
        let arrears = contract.arrears;
        push_event(
            world,
            now,
            id,
            RentEventKind::Charged {
                charge,
                paid,
                arrears,
            },
        );
        pay_utilities(world, id, charge.utilities, now);
        // Ein Spieler mit Haus zahlt sie aus seiner Haushaltskasse.
        if let AccountId::Household(landlord) = world.resource::<Contracts>().active[&id].landlord {
            debited.insert(landlord);
        }
    }
}

/// Wer selbst Vermieter ist, zahlt seine Miete nach seinen Mietern: Ihr Geld vom selben Morgen
/// zählt noch. Das ist nur der Spieler mit Haus; ohne ihn bleibt die Reihenfolge.
fn landlords_last(world: &World, ids: &mut [ContractId]) {
    let active = &world.resource::<Contracts>().active;
    let landlords = active.values().filter_map(|c| match c.landlord {
        AccountId::Household(household) => Some(household),
        _ => None,
    });
    let landlords: BTreeSet<HouseholdId> = landlords.collect();
    ids.sort_by_key(|id| (landlords.contains(&active[id].tenant), *id));
}

/// Bucht vom Mieter an den Eigentümer bis zu `amount`, höchstens aber, was über
/// dem Grundbedarf-Rest seiner Mitglieder in der Kasse liegt. Gibt den
/// gezahlten Betrag zurück.
fn pay_rent(world: &mut World, id: ContractId, amount: Money, late: bool, now: SimTime) -> Money {
    let contract = &world.resource::<Contracts>().active[&id];
    let (tenant, landlord) = (contract.tenant, contract.landlord.clone());
    let payment = amount.min(payable(world, tenant));
    let booked = book(
        world,
        now,
        AccountId::Household(tenant),
        Party::Account(landlord),
        payment,
        BookingPurpose::Rent { contract: id, late },
    );
    if booked { payment } else { Money::ZERO }
}

/// Nebenkosten vom Eigentümer an den Versorger, unabhängig davon, ob der Mieter
/// gezahlt hat. Fehlt dem Eigentümer die Deckung, zählt das nur.
fn pay_utilities(world: &mut World, id: ContractId, amount: Money, now: SimTime) {
    if !amount.is_positive() {
        return;
    }
    let landlord = world.resource::<Contracts>().active[&id].landlord.clone();
    let booked = book(
        world,
        now,
        landlord,
        Party::OutsideWorld(FlowCategory::Utilities),
        amount,
        BookingPurpose::Utilities { contract: id },
    );
    if booked {
        contract_mut(world, id).stats.utilities_paid += amount;
    } else {
        world.resource_mut::<Contracts>().counters.utilities_unpaid += 1;
        push_event(world, now, id, RentEventKind::UtilitiesUnpaid { amount });
    }
}

/// Was der Haushalt für die Miete aufbringen kann: die Kasse ohne den
/// Grundbedarf-Rest je Mitglied.
pub(crate) fn payable(world: &World, household: HouseholdId) -> Money {
    let members = world
        .resource::<Households>()
        .0
        .get(&household)
        .map_or(0, |h| u32::try_from(h.members.len()).unwrap_or(u32::MAX));
    let keep = world.resource::<RentRules>().rent.keep_per_member;
    let balance = world
        .resource::<Ledger>()
        .balance(&AccountId::Household(household))
        .unwrap_or_default();
    (balance - keep.times(members)).max(Money::ZERO)
}

/// Bucht einen positiven Betrag und meldet, ob das gelang; 0 bucht nichts.
pub(crate) fn book(
    world: &mut World,
    now: SimTime,
    from: AccountId,
    to: Party,
    amount: Money,
    purpose: BookingPurpose,
) -> bool {
    book_from(world, now, Party::Account(from), to, amount, purpose)
}

/// [`book`], auch aus der Außenwelt.
pub(crate) fn book_from(
    world: &mut World,
    now: SimTime,
    from: Party,
    to: Party,
    amount: Money,
    purpose: BookingPurpose,
) -> bool {
    if !amount.is_positive() {
        return false;
    }
    world.resource_scope(|world, mut ledger: Mut<Ledger>| {
        let mut log = world.resource_mut::<Bookings>();
        post(&mut ledger, &mut log, now, from, to, amount, purpose).is_ok()
    })
}

/// IDs der laufenden Verträge mit `pick`, aufsteigend.
fn contract_ids(world: &World, pick: impl Fn(&Contract) -> bool) -> Vec<ContractId> {
    let active = &world.resource::<Contracts>().active;
    active.values().filter(|c| pick(c)).map(|c| c.id).collect()
}

/// Laufender Vertrag `id`; er muss bestehen.
fn contract_mut(world: &mut World, id: ContractId) -> &mut Contract {
    let contracts = world.resource_mut::<Contracts>().into_inner();
    contracts.active.get_mut(&id).expect("laufender Vertrag")
}

/// Die einzige Stelle für Ereignisse eines Vertrags. Sie schreibt die Zeitleiste
/// (Debug-Daten) und ändert Zustand: Den Spieler erreicht sein Ereignis als
/// Nachricht im Postfach.
fn push_event(world: &mut World, at: SimTime, contract: ContractId, kind: RentEventKind) {
    crate::player::mailbox::note_rent(world, contract, &kind, at);
    world
        .resource_mut::<RentEvents>()
        .push(RentEvent { at, contract, kind });
}

// ---------------------------------------------------------------------------
// Auszug und Vertragsende
// ---------------------------------------------------------------------------

/// Auszug eines ganzen Haushalts, sofort und wo immer seine Mitglieder gerade
/// sind:
///
/// 1. Alle laufenden Tasks brechen ab ([`AbortReason::MovedOut`]) und räumen
///    dabei auf: unbezahlte Ware zurück, eigene Aufträge storniert, Mitakteure
///    frei.
/// 2. Der Mietvertrag endet mit `cause` ([`end_contract`]). Ohne Vertrag
///    entfällt das.
/// 3. Die Mitglieder sind keine Agenten mehr ([`despawn_agent_in`]). Mit dem
///    letzten gehen die Kasse samt erstatteter Kaution („Wegzug“) und alle
///    Waren; nur lose liegende bleiben herrenlos zurück (Notiz 0046).
/// 4. Zu sehen sind sie noch auf dem Weg zur Tram ([`crate::departure`], Issue
///    #206). Am Auszug ändert das nichts mehr.
///
/// Wird der Spieler geräumt, bleibt er statt der Schritte 3 und 4 ohne Wohnung im Viertel
/// (`player::lodging::evict`).
///
/// Außerhalb von `SimSet::Execute` erlaubt; die Schlangen sind danach
/// abgeschlossen.
pub(crate) fn move_out(world: &mut World, household: HouseholdId, cause: EndCause, now: SimTime) {
    let mut members = match world.resource::<Households>().0.get(&household) {
        Some(household) => household.members.clone(),
        None => return,
    };
    members.sort_unstable();
    let stays =
        cause == EndCause::Eviction && crate::player::household_of_player(world) == Some(household);
    let asleep = stays
        .then(|| crate::player::lodging::interaction(world))
        .flatten();
    crate::household::on_household_leaving(world, household);
    for &member in &members {
        let Some(&entity) = world.resource::<AgentIndex>().0.get(&member) else {
            continue;
        };
        // Frisch gelesen: Der Abbruch eines anderen Mitglieds kann seinen Task
        // schon beendet haben („Mitakteur fehlt“).
        if let Some(task) = world.get::<CurrentTask>(entity).cloned() {
            abort_task(world, member, entity, &task, AbortReason::MovedOut);
        }
    }
    let contract = world.resource::<Contracts>().by_tenant.get(&household);
    if let Some(&contract) = contract {
        end_contract(world, contract, cause, members.clone(), now);
    }
    if stays {
        crate::player::lodging::evict(world, household, asleep, now);
        crate::queues::settle_queues(world);
        return;
    }
    let mut leaving = Vec::new();
    for member in members {
        let entity = world.resource::<AgentIndex>().0.get(&member).copied();
        let departure = entity.and_then(|e| crate::departure::of_agent(world, e, now));
        leaving.extend(departure.map(|departure| (member, departure)));
        despawn_agent_in(world, member);
    }
    for (member, departure) in leaving {
        crate::departure::begin(world, member, departure, now);
    }
}

/// Das letzte Mitglied von `household` wurde einzeln entfernt
/// ([`despawn_agent_in`]). Hat der Haushalt noch einen Vertrag, endet der hier;
/// nach [`move_out`] gibt es keinen mehr. Vor dem Schließen der Kasse zu rufen.
pub(crate) fn on_household_dissolved(world: &mut World, household: HouseholdId, now: SimTime) {
    crate::player::estate::on_household_dissolved(world, household);
    let contract = world.resource::<Contracts>().by_tenant.get(&household);
    if let Some(&contract) = contract {
        end_contract(world, contract, EndCause::Dissolved, Vec::new(), now);
    }
}

/// Beendet einen laufenden Vertrag, die einzige Stelle dafür. Die Kaution geht
/// bis zur Höhe des Rückstands an den Eigentümer, der Rest in die Kasse des
/// Mieters. Was die Kaution nicht deckt, wird abgeschrieben; die Kasse wird
/// dafür nicht belastet.
///
/// Status, Mahnstufe und `overdue_since` behält der beendete Vertrag. `members`
/// steht nur im Ereignis.
pub(crate) fn end_contract(
    world: &mut World,
    id: ContractId,
    cause: EndCause,
    members: Vec<AgentId>,
    now: SimTime,
) {
    let contract = &world.resource::<Contracts>().active[&id];
    let (tenant, landlord) = (contract.tenant, contract.landlord.clone());
    let (deposit, arrears) = (contract.deposit_account(), contract.arrears);
    let held = world
        .resource::<Ledger>()
        .balance(&deposit)
        .unwrap_or_default();
    let from_deposit = arrears.min(held);
    let refund = held - from_deposit;
    let written_off = arrears - from_deposit;
    for (to, amount, purpose) in [
        (
            landlord,
            from_deposit,
            BookingPurpose::RentDepositSettlement { contract: id },
        ),
        (
            AccountId::Household(tenant),
            refund,
            BookingPurpose::RentDepositRefund { contract: id },
        ),
    ] {
        let booked = book(
            world,
            now,
            deposit.clone(),
            Party::Account(to),
            amount,
            purpose,
        );
        debug_assert_eq!(booked, amount.is_positive(), "Kaution {id}");
    }
    let contracts = world.resource_mut::<Contracts>().into_inner();
    let mut contract = contracts.active.remove(&id).expect("laufender Vertrag");
    contracts.by_tenant.remove(&tenant);
    contracts.by_unit.remove(&contract.unit);
    contract.arrears = Money::ZERO;
    contract.stats.from_deposit = from_deposit;
    contract.stats.written_off = written_off;
    contract.ended = Some((now, cause));
    contracts.ended.insert(id, contract);
    push_event(
        world,
        now,
        id,
        RentEventKind::Ended {
            cause,
            household: tenant,
            members,
            arrears,
            from_deposit,
            refund,
            written_off,
        },
    );
    crate::satisfaction::forget(world, id);
}

// ---------------------------------------------------------------------------
// Vertrag anlegen
// ---------------------------------------------------------------------------

/// Bedingungen eines Vertrags, rein aus dem Content ([`contract_terms`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContractTerms {
    pub id: ContractId,
    pub unit: UnitKey,
    pub landlord: AccountId,
    pub cold_rent: Money,
    pub utilities: Money,
    pub deposit: Money,
}

impl ContractTerms {
    /// Bruttomiete je Woche ohne Minderung.
    pub fn weekly(&self) -> Money {
        self.cold_rent + self.utilities
    }

    /// Was ein Einzug nach einer Räumung sofort kostet: Kaution und erste Woche.
    pub fn move_in_cost(&self) -> Money {
        self.deposit + self.weekly()
    }
}

/// Warum [`open_contract`] ablehnt. Die Welt bleibt dann unverändert.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(crate) enum ContractError {
    #[error("Vertrag {0} gibt es schon")]
    DuplicateContract(ContractId),
    #[error("Konto {0} existiert bereits")]
    AccountExists(AccountId),
    #[error("Wohnung `{}` ist schon vermietet ({contract})", .unit.0)]
    UnitLet { unit: UnitKey, contract: ContractId },
    #[error("unbekannter Haushalt {0}")]
    UnknownHousehold(HouseholdId),
    #[error("Haushalt {tenant} hat schon den Vertrag {contract}")]
    TenantHasContract {
        tenant: HouseholdId,
        contract: ContractId,
    },
    #[error("Vermieterkonto {0} fehlt")]
    UnknownLandlord(AccountId),
    #[error("Kaution und erste Miete kosten {0}")]
    CannotAfford(Money),
}

/// Bedingungen für die Wohnung `unit` im Viertel `district`: Kaltmiete aus
/// `UnitDef::rent` oder der Fläche, Nebenkosten immer aus der Fläche. `None`,
/// wenn es keine Wohnung ist oder das Gebäude der Stadt gehört. Die Belegung
/// zählt nicht, die Funktion gilt also auch für die Spielerwohnung.
pub(crate) fn contract_terms(
    registry: &Registry,
    district: &str,
    unit: &str,
) -> Option<ContractTerms> {
    let (building, def) = registry
        .district(district)?
        .buildings
        .iter()
        .flat_map(|b| b.units.iter().map(move |u| (b, u)))
        .find(|(_, u)| u.id == unit)?;
    if def.kind != UnitKind::Apartment || building.owner == CITY_OWNER {
        return None;
    }
    let rules = &registry.balance.rent;
    let cells = def.floor_cells();
    let cold = def
        .rent
        .unwrap_or_else(|| cold_rent(cells, rules.cold_cents_per_sqm));
    Some(ContractTerms {
        id: contract_id(district, unit),
        unit: UnitKey(format!("{district}/{unit}")),
        landlord: AccountId::owner(district, &building.owner),
        cold_rent: cold,
        utilities: cold_rent(cells, rules.utilities_cents_per_sqm),
        deposit: cold.times(rules.deposit_weeks),
    })
}

/// Der Teil der Prüfung aus [`open_contract`], der weder Mieter noch
/// Vermieterkonto braucht: ID, Kautionskonto und Wohnung sind frei.
/// `populate_district` prüft damit vor dem ersten Spawn.
pub(crate) fn check_terms_free(world: &World, terms: &ContractTerms) -> Result<(), ContractError> {
    let contracts = world.resource::<Contracts>();
    if contracts.active.contains_key(&terms.id) || contracts.ended.contains_key(&terms.id) {
        return Err(ContractError::DuplicateContract(terms.id));
    }
    let account = AccountId::RentDeposit(terms.id);
    if world.resource::<Ledger>().get(&account).is_some() {
        return Err(ContractError::AccountExists(account));
    }
    if let Some(&contract) = contracts.by_unit.get(&terms.unit) {
        return Err(ContractError::UnitLet {
            unit: terms.unit.clone(),
            contract,
        });
    }
    Ok(())
}

/// Der Teil der Prüfung aus [`open_contract`] zum Vermieterkonto.
pub(crate) fn check_landlord(world: &World, terms: &ContractTerms) -> Result<(), ContractError> {
    let landlord = &terms.landlord;
    match world.resource::<Ledger>().get(landlord) {
        Some(_) => Ok(()),
        None => Err(ContractError::UnknownLandlord(landlord.clone())),
    }
}

/// Vertrag für einen Haushalt anlegen: Kautionskonto mit der Kaution als
/// Startguthaben, Vertrag, Indizes. Prüft zuerst alles; bei einem Fehler bleibt
/// die Welt unverändert. Der Haushalt und das Vermieterkonto müssen schon
/// bestehen.
///
/// Auch mitten im Lauf erlaubt: Die Geld-Erhaltung rechnet neue Startguthaben
/// heraus.
pub(crate) fn open_contract(
    world: &mut World,
    terms: ContractTerms,
    tenant: HouseholdId,
    housing_benefit: bool,
    start: SimTime,
) -> Result<ContractId, ContractError> {
    check_terms_free(world, &terms)?;
    if !world.resource::<Households>().0.contains_key(&tenant) {
        return Err(ContractError::UnknownHousehold(tenant));
    }
    if let Some(&contract) = world.resource::<Contracts>().by_tenant.get(&tenant) {
        return Err(ContractError::TenantHasContract { tenant, contract });
    }
    let deposit = terms.deposit;
    sign(world, terms, tenant, housing_benefit, deposit, start)
}

/// Legt Kautionskonto mit dem Startguthaben `opening`, Vertrag und Indizes an, nach den
/// Prüfungen aus [`open_contract`].
fn sign(
    world: &mut World,
    terms: ContractTerms,
    tenant: HouseholdId,
    housing_benefit: bool,
    opening: Money,
    start: SimTime,
) -> Result<ContractId, ContractError> {
    check_landlord(world, &terms)?;
    let id = terms.id;
    world
        .resource_mut::<Ledger>()
        .open_account(AccountId::RentDeposit(id), opening, false)
        .expect("Kautionskonto wurde vorab geprüft");
    let mut contracts = world.resource_mut::<Contracts>();
    contracts.by_tenant.insert(tenant, id);
    contracts.by_unit.insert(terms.unit.clone(), id);
    contracts.active.insert(
        id,
        Contract {
            id,
            unit: terms.unit,
            tenant,
            landlord: terms.landlord,
            cold_rent: terms.cold_rent,
            utilities: terms.utilities,
            deposit: terms.deposit,
            start,
            housing_benefit,
            status: ContractStatus::Active,
            arrears: Money::ZERO,
            overdue_since: None,
            dunning: DunningStage::None,
            last_charge: None,
            paid_until: None,
            stats: ContractStats::default(),
            ended: None,
        },
    );
    Ok(id)
}

/// Bedingungen, zu denen der geräumte Haushalt `tenant` seine letzte Wohnung wieder mieten
/// kann: die des alten Vertrags, solange sie leer steht (Notiz 0070). Der Vertrag bekommt
/// die nächste freie Nummer ohne [`GENERATED_ID_BIT`]; aus der Wohnung abgeleitet ist nur
/// die ID des ersten.
pub(crate) fn terms_again(world: &World, tenant: HouseholdId) -> Option<ContractTerms> {
    let contracts = world.resource::<Contracts>();
    let of_tenant = contracts.ended.values().filter(|c| c.tenant == tenant);
    let last = of_tenant.max_by_key(|c| (c.ended.map(|(at, _)| at), c.id))?;
    if contracts.by_unit.contains_key(&last.unit) {
        return None;
    }
    Some(ContractTerms {
        id: next_contract_id(contracts),
        unit: last.unit.clone(),
        landlord: last.landlord.clone(),
        cold_rent: last.cold_rent,
        utilities: last.utilities,
        deposit: last.deposit,
    })
}

/// Die nächste freie Vertragsnummer ohne [`GENERATED_ID_BIT`], für jeden Vertrag außer dem ersten
/// einer Wohnung.
pub(crate) fn next_contract_id(contracts: &Contracts) -> ContractId {
    let all = contracts.active.keys().chain(contracts.ended.keys());
    let numbers = all
        .map(|id| id.raw())
        .filter(|id| id & GENERATED_ID_BIT == 0);
    ContractId(numbers.max().unwrap_or(0) + 1)
}

/// Der Haushalt mietet aus eigener Tasche: Kaution auf ein neues Kautionskonto, die erste
/// Wochenmiete an den Eigentümer. Belastet wird erst wieder am ersten Zahltag, der
/// mindestens eine Woche später liegt. Die Nebenkosten der ersten Woche führt der Eigentümer
/// gleich ab. Prüft zuerst alles; reicht das Geld nicht, bleibt die Welt unverändert.
pub(crate) fn rent_again(
    world: &mut World,
    terms: ContractTerms,
    tenant: HouseholdId,
    now: SimTime,
) -> Result<ContractId, ContractError> {
    let until = now + SimTime::TICKS_PER_WEEK;
    sign_and_pay(world, terms, tenant, false, until, now)
}

/// Ein neuer Mieter zieht am Tag eines Zahltags ein (Notiz 0098): wie [`rent_again`], aber die
/// erste Woche endet schon mit dem nächsten Zahltag, und er bekommt bei Bedarf den
/// Wohnkostenanteil.
pub(crate) fn rent_first_week(
    world: &mut World,
    terms: ContractTerms,
    tenant: HouseholdId,
    now: SimTime,
) -> Result<ContractId, ContractError> {
    let since = now.ticks().saturating_sub(PAYDAY_OFFSET_TICKS);
    let week = since / SimTime::TICKS_PER_WEEK + 1;
    let until = SimTime(week * SimTime::TICKS_PER_WEEK + PAYDAY_OFFSET_TICKS);
    sign_and_pay(world, terms, tenant, true, until, now)
}

/// Kaution und eine Woche, gezahlt bis `paid_until`.
fn sign_and_pay(
    world: &mut World,
    terms: ContractTerms,
    tenant: HouseholdId,
    housing_benefit: bool,
    paid_until: SimTime,
    now: SimTime,
) -> Result<ContractId, ContractError> {
    check_terms_free(world, &terms)?;
    let account = AccountId::Household(tenant);
    let needed = terms.move_in_cost();
    let balance = world.resource::<Ledger>().balance(&account);
    if balance.is_none_or(|balance| balance < needed) {
        return Err(ContractError::CannotAfford(needed));
    }
    let (deposit, rent, utilities) = (terms.deposit, terms.weekly(), terms.utilities);
    let landlord = terms.landlord.clone();
    let charge = Charge {
        due: now,
        cold: terms.cold_rent,
        reduction: Money::ZERO,
        utilities,
    };
    let id = sign(world, terms, tenant, housing_benefit, Money::ZERO, now)?;
    let paid = BookingPurpose::RentDepositPaid { contract: id };
    let to = Party::Account(AccountId::RentDeposit(id));
    let booked = book(world, now, account.clone(), to, deposit, paid);
    debug_assert_eq!(booked, deposit.is_positive(), "Kaution {id}");
    let purpose = BookingPurpose::Rent {
        contract: id,
        late: false,
    };
    let to = Party::Account(landlord);
    let booked = book(world, now, account.clone(), to, rent, purpose);
    debug_assert_eq!(booked, rent.is_positive(), "erste Miete {id}");
    let contract = contract_mut(world, id);
    contract.paid_until = Some(paid_until);
    contract.last_charge = Some(charge);
    contract.stats.charges = 1;
    contract.stats.on_time = 1;
    contract.stats.charged = rent;
    contract.stats.paid = rent;
    pay_utilities(world, id, utilities, now);
    crate::goods::funds_changed(world, &account);
    Ok(id)
}

/// Bringt den eben geschlossenen Vertrag des Spielers in Rückstand: `arrears` ist seit
/// der Fälligkeit `since` offen, `stage` ist die Mahnstufe dazu (Notiz 0060). Der
/// Vertrag gilt dann seit Spielbeginn, und die Fristen laufen weiter wie bei jedem.
/// Gezahlt ist nichts; ab der zweiten Mahnung steckt die Säumnisgebühr im Rückstand.
pub(crate) fn start_in_arrears(
    world: &mut World,
    id: ContractId,
    arrears: Money,
    stage: Option<StartDunning>,
    since: SimTime,
    now: SimTime,
) {
    let rules = world.resource::<RentRules>().rent;
    let contract = &world.resource::<Contracts>().active[&id];
    let fee = match stage {
        None | Some(StartDunning::Reminder) => Money::ZERO,
        // Die Gebühr fällt nach einer Woche an, also auf höchstens eine Wochenmiete.
        Some(StartDunning::SecondReminder | StartDunning::Terminated) => {
            let percent = i64::from(rules.late_fee_percent);
            let week = (contract.cold_rent + contract.utilities).percent(percent);
            week.min(Money(arrears.0 * percent / (100 + percent)))
        }
    };
    // Belastet sind alle Montage seit der ersten offenen Fälligkeit.
    let weeks = (now.ticks() - since.ticks()).div_ceil(SimTime::TICKS_PER_WEEK);
    let weeks = u32::try_from(weeks).unwrap_or(u32::MAX);
    let contract = contract_mut(world, id);
    contract.start = SimTime::ZERO;
    contract.arrears = arrears;
    contract.overdue_since = Some(since);
    contract.stats = ContractStats {
        charges: weeks,
        late: weeks,
        charged: arrears - fee,
        fees: fee,
        ..ContractStats::default()
    };
    let (dunning, reminders, second_reminders) = match stage {
        None => return,
        Some(StartDunning::Reminder) => (DunningStage::Reminder, 1, 0),
        Some(_) => (DunningStage::SecondReminder, 1, 1),
    };
    contract.dunning = dunning;
    let counters = &mut world.resource_mut::<Contracts>().counters;
    counters.reminders += reminders;
    counters.second_reminders += second_reminders;
    // Nur die letzte Stufe kommt ins Postfach, mit der Zeit des Einzugs.
    match stage {
        Some(StartDunning::Terminated) => {
            let days = u64::from(rules.termination_after_days + rules.eviction_after_days);
            terminate(world, id, since + days * SimTime::TICKS_PER_DAY, now);
        }
        Some(StartDunning::SecondReminder) => {
            push_event(
                world,
                now,
                id,
                RentEventKind::SecondReminder { arrears, fee },
            );
        }
        _ => push_event(world, now, id, RentEventKind::Reminder { arrears }),
    }
}

/// Offene Defekte in der Wohnung eines laufenden Vertrags, nach ID. Leer bei
/// einem beendeten oder unbekannten Vertrag.
pub fn open_defects_of(world: &World, contract: ContractId) -> Vec<DefectId> {
    let Some(contract) = world.resource::<Contracts>().active.get(&contract) else {
        return Vec::new();
    };
    world
        .resource::<Defects>()
        .open
        .values()
        .filter(|d| d.unit.as_ref() == Some(&contract.unit))
        .map(|d| d.id)
        .collect()
}

#[cfg(test)]
mod tests;
