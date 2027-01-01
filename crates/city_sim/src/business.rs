//! Betriebe (Issue #51, Umsetzungsplan 2.5): Kundenfenster aus Öffnungszeiten
//! und Dienst des Personals, Fahrplan der Betriebsereignisse und der
//! periodische Takt `business_tick`.
//!
//! Ein Betrieb ist eine Ladeneinheit mit Verweis auf einen Betriebstyp
//! (`UnitDef::business`). Je Spieltag (höchstens heute und morgen) hält
//! [`Businesses`] die Kundenfenster jedes Verkaufsraums mit ihrer Phase und
//! die Dienstzeiten des passenden Personals; das geht in den Zustands-Hash.
//! Abgeleitet und **nicht** im Hash sind [`BusinessCatalog`] (aus dem
//! Content), [`CustomerHoursView`] (liest jede Zugangsprüfung mit Uhrzeit)
//! und [`BusinessSchedule`] (früher Ausstieg von [`business_tick`]); beide
//! letzteren werden nach jeder Änderung an `Businesses` neu gebaut und sind
//! deshalb im vollen Lauf und mit Ereignissprung gleich.
//!
//! Bestand ist Ware aus [`Items`] in den Auslagen des Betriebs (Objekte der
//! Einheit, deren Typ `TakeGoods(ware)` anbietet; gelesen bei Bedarf aus
//! `ObjectsByPlace`, Entwurf 1.2, W6). Er entsteht durch den Startbestand
//! beim Bevölkern, durch Lieferungen des Großhandels (Entwurf 1.5) und durch
//! eigene Herstellung (`ProduceGoods`, Entwurf 3).
//!
//! Fenster entstehen aus den **unverlängerten** Plänen
//! ([`generate_day_plan`]), nicht aus den lebenden `DayPlans`: Ein späteres
//! Halten des Personals verlängert lebende Pläne, und das Fenster soll nicht
//! mitwachsen (Entwurf 1.3). Krankgemeldete zählen am Krankheitstag nicht
//! (Issue #57).

use crate::ai::{Location, PlaceIndex, agent_access, agent_is_staff_at, agent_role};
use crate::day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_SPREAD_TICKS, DAY_PLAN_START_TICK_OF_DAY, DayPlans,
    MAX_WORK_END_MINUTE, Role, RoleCatalog, generate_day_plan,
};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, BookingPurpose, Bookings, Ledger, Party, post};
use crate::events::{EventKind, SHOP_CLOSING_PRIORITY};
use crate::execution::{
    AbortReason, CurrentTask, TaskEventKind, TaskPhase, abort_task, emit, schedule_wake,
};
use crate::goods::{
    BusinessStaff, CreateReason, DepartReason, GoodsCatalog, Item, ItemChange, ItemLocation,
    ItemStatus, Items, carry::container_load,
};
use crate::objects::{
    FULL_FLAG, ObjectCatalog, ObjectIndex, ObjectState, ObjectsByPlace, SmartObject,
};
use crate::scheduler::AgentIndex;
use crate::tasks::{CompensationKind, binding_place, task_spec};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{
    AccessPurpose, AccessRule, BusinessDef, CustomerHours, CustomerWindow, Interaction,
    OpeningHours, Registry, SHOP_LEAVE_TASK, Supply, TaskCondition, UnitKind, WalkInDef,
    WalkInDrinksDef, returns_deposit, taken_good,
};
use city_core::rules::Effect;
use city_core::{AgentId, FlowCategory, ItemId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod drinks;
pub(crate) mod substitute;
pub(crate) use drinks::{drinking_spots, sold_for_hours};
pub use substitute::{Stint, SubstituteCounters, Substitutes};

// ---------------------------------------------------------------------------
// Abgeleitet aus dem Content (nicht im Hash)
// ---------------------------------------------------------------------------

/// Betriebe nach Konto, beim Bevölkern aus `UnitDef::business` gebaut.
#[derive(Resource, Clone, Debug, Default)]
pub struct BusinessCatalog(pub BTreeMap<AccountId, BusinessSpec>);

/// Ein Betrieb im Viertel: Betriebstyp, Einheit und ihre Orte.
#[derive(Clone, Debug)]
pub struct BusinessSpec {
    pub def: BusinessDef,
    /// ID der Ladeneinheit.
    pub unit: String,
    /// Alle Orte der Einheit, nach `PlaceId`.
    pub places: Vec<PlaceId>,
    /// Verkaufsräume (öffentlich mit Öffnungszeiten) mit ihren Öffnungszeiten.
    pub sales: BTreeMap<PlaceId, OpeningHours>,
    /// Laufkundschaft des Betriebstyps (`balance.ron`, leer ohne Eintrag).
    pub walk_in: WalkInDef,
    /// Getränke der Laufkundschaft (`balance.ron`, leer ohne Eintrag).
    pub walk_in_drinks: WalkInDrinksDef,
}

/// Balance-Werte der Betriebe in Ticks (`balance.ron`, Abschnitt `businesses`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusinessRules {
    /// Letzter Einlass vor Ladenschluss.
    pub last_entry_ticks: u64,
    /// Toleranz beim Öffnen (Entwurf 1.3, M7).
    pub open_tolerance_ticks: u64,
    /// So lange über die aufgerundete Minute hinaus gilt gehaltenes Personal
    /// als im Dienst (Entwurf 6.3).
    pub hold_minutes: u16,
    /// So lange im Voraus wird eine Aushilfe gefragt (Notiz 0094).
    pub substitute_lead_ticks: u64,
    /// Fehlt der Spieler in einer übernommenen Schicht so lange am Stück, ist sie weg.
    pub substitute_wait_ticks: u64,
}

impl BusinessRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let b = &registry.balance.businesses;
        Self {
            last_entry_ticks: u64::from(b.last_entry_minutes) * SimTime::TICKS_PER_MINUTE,
            open_tolerance_ticks: u64::from(b.open_tolerance_minutes) * SimTime::TICKS_PER_MINUTE,
            hold_minutes: b.hold_minutes,
            substitute_lead_ticks: u64::from(b.substitute_lead_minutes) * SimTime::TICKS_PER_MINUTE,
            substitute_wait_ticks: u64::from(b.substitute_wait_minutes) * SimTime::TICKS_PER_MINUTE,
        }
    }
}

/// Kundenfenster aller Betriebe, abgeleitet aus [`Businesses`] und **nicht**
/// im Hash. Wird nach jeder Änderung der Betriebstage neu gebaut; das `Arc`
/// macht das Klonen eines `AccessContext` je Kandidatenort billig.
#[derive(Resource, Clone, Debug, Default)]
pub struct CustomerHoursView(pub Arc<CustomerHours>);

impl CustomerHoursView {
    /// Für einen Zugangskontext: `None`, solange es keinen Betrieb gibt.
    pub(crate) fn for_access(&self) -> Option<Arc<CustomerHours>> {
        (!self.0.is_empty()).then(|| Arc::clone(&self.0))
    }
}

/// Nächster Tick mit Betriebsereignis ab der letzten Änderung: früher
/// Ausstieg von [`business_tick`] (Entwurf 1.4) und Sprungziel des
/// Ereignissprungs (`SimWorld::next_due_tick`, Issue #100). Abgeleitet: nach jeder
/// Änderung an [`Businesses`] neu berechnet.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusinessSchedule {
    pub next: Option<SimTime>,
}

// ---------------------------------------------------------------------------
// Zustand (im Hash)
// ---------------------------------------------------------------------------

/// Zustand aller Betriebe, nach Konto. Geht in den Zustands-Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Businesses {
    pub by_account: BTreeMap<AccountId, BusinessState>,
    /// Offene Bestellungen beim Großhandel, nach (Fälligkeit, Betrieb, Ware).
    pub pending: BTreeSet<PendingDelivery>,
    /// Ausgesetzte Lieferungen je (Betrieb, Ware): Lieferausfall, für den
    /// nicht bestellt wird. Gesetzt nur über einen Testhaken (Entwurf 1.5,
    /// I8); Zustand, deshalb im Hash.
    pub suspended: BTreeSet<(AccountId, String)>,
    /// Vertretungen für ausgefallenes Personal; leer in Ständen vor Notiz 0094.
    #[serde(default)]
    pub substitutes: Substitutes,
}

/// Eine offene Bestellung beim Großhandel (Entwurf 1.5). Bezahlt wird bei
/// Lieferung im Tick `due`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PendingDelivery {
    pub due: SimTime,
    pub business: AccountId,
    pub good: String,
    pub qty: u32,
    pub ordered_at: SimTime,
}

/// Zustand eines Betriebs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessState {
    /// Öffnungsplan je Spieltag (höchstens heute und morgen).
    pub days: BTreeMap<u64, BusinessDay>,
    /// Personal, das über sein Planende hinaus gehalten wird (Entwurf 6.3).
    pub held: BTreeMap<AgentId, Hold>,
    /// Kennzahlen, nur hochzählend.
    pub counters: BusinessCounters,
}

/// Ein gehaltener Arbeitsblock (Entwurf 6.3): Spieltag und Ende vor dem
/// ersten Halten, für die Freigabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub day: u64,
    /// Ende des harten Arbeitsblocks im lebenden Plan vor dem ersten Halten
    /// (Minute des Tages).
    pub original_end_minute: u16,
}

/// Öffnungsplan eines Betriebs für einen Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessDay {
    pub day: u64,
    /// Kundenfenster je Verkaufsraum mit Phase, nach Beginn sortiert.
    pub windows: BTreeMap<PlaceId, Vec<WindowState>>,
    /// Unverlängerte Dienstzeiten des passenden Personals (harte
    /// Arbeitsblöcke), je Agent nach Beginn sortiert.
    pub duty: BTreeMap<AgentId, Vec<(SimTime, SimTime)>>,
    /// Minuten mit offenem Kundenfenster an diesem Tag (5-Minuten-Raster,
    /// Entwurf 5.2). Ein Neubau mitten im Tag behält den Wert.
    pub open_minutes: u64,
    /// Laufkundschaft dieses Tages gebucht (Entwurf 4, W4). Ein Neubau
    /// mitten im Tag behält den Wert.
    pub walk_in_done: bool,
}

impl BusinessDay {
    /// Hat jetzt ein Verkaufsraum ein Kundenfenster in Phase `Open`?
    fn is_open(&self, now: SimTime) -> bool {
        self.windows
            .values()
            .flatten()
            .any(|w| w.phase == WindowPhase::Open && w.window.opens <= now && now < w.window.closes)
    }
}

/// Ein Kundenfenster mit seiner Phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    pub window: CustomerWindow,
    pub phase: WindowPhase,
}

/// Phase eines Kundenfensters. Varianten nur anhängen; Hash über
/// [`WindowPhase::hash_tag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowPhase {
    /// Vor dem Ladenschluss.
    Open,
    /// Ladenschluss ist gelaufen; es gibt noch Kundschaft zu bedienen
    /// (Schlange oder Kasse in der Einheit).
    Closing,
    /// Abgeschlossen: niemand mehr zu bedienen.
    Done,
}

impl WindowPhase {
    pub const fn hash_tag(self) -> u64 {
        match self {
            WindowPhase::Open => 0,
            WindowPhase::Closing => 1,
            WindowPhase::Done => 2,
        }
    }
}

/// Pfandzähler eines Betriebs (Issue #79; Zustand, nur hochzählend).
/// `accepted` und `picked_up` zählen den Pfandwert der bewegten Gegenstände,
/// `paid_out` und `refunded` die gebuchten Beträge. Aus derselben Quelle
/// gefüllt, prüfte die Erwartung „Pfanddeckung“ nichts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepositCounters {
    /// Pfandwert des Startbestands, ohne Buchung.
    pub initial: Money,
    /// An den Großhandel mit Lieferungen gezahlt.
    pub paid: Money,
    /// Von Kundschaft an der Kasse und Laufkundschaft eingenommen.
    pub collected: Money,
    /// Pfandwert des zurückgegebenen Leerguts.
    pub accepted: Money,
    /// Für zurückgegebenes Leergut ausgezahlt.
    pub paid_out: Money,
    /// Pfandwert des abgeholten Leerguts.
    pub picked_up: Money,
    /// Vom Großhandel für abgeholtes Leergut erstattet.
    pub refunded: Money,
    /// Zurückgegebene Stück je Warentyp.
    pub returned_units: BTreeMap<String, u64>,
    /// Minuten mit vollem Automaten bei offenem Laden (5-Minuten-Raster).
    pub full_minutes: u64,
}

impl DepositCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        for amount in [
            self.initial,
            self.paid,
            self.collected,
            self.accepted,
            self.paid_out,
            self.picked_up,
            self.refunded,
        ] {
            h.write_u64(amount.cents() as u64);
        }
        hash_counts(h, &self.returned_units);
        h.write_u64(self.full_minutes);
    }
}

/// Kennzahlen eines Betriebs (Zustand, nur hochzählend).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessCounters {
    /// Abgeschlossene Kundenfenster (Ladenschlüsse).
    pub closings: u64,
    /// Tage, an denen ein Verkaufsraum offen gewesen wäre, aber kein
    /// Kundenfenster hatte („heute geschlossen“).
    pub closed_days: u64,
    /// Gelieferte Stück je Ware.
    pub delivered: BTreeMap<String, u64>,
    /// Selbst hergestellte Stück je Ware (`ProduceGoods`).
    pub produced: BTreeMap<String, u64>,
    /// Anzahl der Lieferungen.
    pub deliveries: u64,
    /// Wareneinkauf beim Großhandel: Lieferungen und Zutaten (O6).
    pub purchase_cost: Money,
    /// Je Ware Minuten mit leerem Bestand in allen Auslagen bei offenem
    /// Kundenfenster (5-Minuten-Raster, Entwurf 5.2).
    pub sold_out_minutes: BTreeMap<String, u64>,
    /// Minuten mit offenem Kundenfenster (5-Minuten-Raster).
    pub open_minutes: u64,
    /// Pauschaler Abgang an Laufkundschaft, Stück je Ware.
    pub walk_in_units: BTreeMap<String, u64>,
    /// Zufluss von Laufkundschaft (Außenwelt `WalkInCustomers`).
    pub walk_in_revenue: Money,
    /// Kundschaft, die zum Ladenschluss „Laden schließt“ bekam (Entwurf
    /// 7.2): abgebrochen oder, ohne Task, geweckt.
    pub swept: u64,
    /// Summe der Minuten, die gehaltenes Personal über sein Planende hinaus
    /// blieb, gemessen bei der Freigabe (Entwurf 6.3).
    pub extension_minutes: u64,
    /// Pfand (Issue #79).
    #[serde(default)]
    pub deposit: DepositCounters,
}

impl Businesses {
    /// Frühester Tick ab `now` (einschließlich) mit Betriebsereignis:
    /// fällige Lieferung, Schichtbeginn des Personals (Ruf, Entwurf 6.4),
    /// letzter Einlass (Beginn des Haltens, Entwurf 6.3) und Ladenschluss
    /// eines Fensters in Phase `Open` und der Bau des morgigen
    /// Tages (letzter Tick des 04:00-Planfensters). Nur Terme `>= now` aus
    /// nicht erledigten Fristen (W5). `None` ohne Betriebe. Bestellung (volle
    /// Stunde) und Messung (5 Minuten) liegen auf absoluten Takten, die
    /// ohnehin Haltepunkte sind.
    ///
    /// Steht ein Fenster in Phase `Closing`, ist es `now`: [`business_tick`]
    /// prüft die Freigabe dann jeden Tick, und auch ein Eingriff außerhalb
    /// des Zeitplans (Wegzug, Testhaken) kann die letzte Kundschaft
    /// entfernen. So springt der Ereignissprung nicht über eine Freigabe
    /// hinweg (Review #51). Die Phase dauert nur, solange noch jemand zu
    /// bedienen ist.
    pub fn next_event_tick(&self, now: SimTime) -> Option<SimTime> {
        if self.by_account.is_empty() {
            return None;
        }
        let days = || self.by_account.values().flat_map(|s| s.days.values());
        if days()
            .flat_map(|d| d.windows.values().flatten())
            .any(|w| w.phase == WindowPhase::Closing)
        {
            return Some(now);
        }
        let open = || {
            days()
                .flat_map(|d| d.windows.values().flatten())
                .filter(|w| w.phase == WindowPhase::Open)
        };
        let closes = open().map(|w| w.window.closes).filter(|&t| t >= now).min();
        let last_entry = open()
            .map(|w| w.window.last_entry)
            .filter(|&t| t >= now)
            .min();
        let shift = days()
            .flat_map(|d| d.duty.values().flatten())
            .map(|&(from, _)| from)
            .filter(|&from| from >= now)
            .min();
        let delivery = self.pending.iter().map(|p| p.due).find(|&due| due >= now);
        let build = next_build_tick(now);
        Some(
            [closes, last_entry, shift, delivery]
                .into_iter()
                .flatten()
                .fold(build, SimTime::min),
        )
    }

    /// Summe der offenen Bestellungen des Betriebs für `good`.
    pub fn pending_qty(&self, business: &AccountId, good: &str) -> u32 {
        self.pending
            .iter()
            .filter(|p| &p.business == business && p.good == good)
            .map(|p| p.qty)
            .sum()
    }

    /// Testhaken Lieferausfall (Entwurf 1.5, I8): Für `good` bestellt der
    /// Betrieb nicht mehr (`true`) bzw. wieder (`false`). Bestellungen
    /// unterwegs kommen an.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn suspend_deliveries_for_test(&mut self, business: &AccountId, good: &str, on: bool) {
        let key = (business.clone(), good.to_owned());
        if on {
            self.suspended.insert(key);
        } else {
            self.suspended.remove(&key);
        }
    }

    /// Schreibt den Zustand in den Hash: je Betrieb nach Konto die Tage
    /// (Fenster mit Phase, Dienstzeiten, Öffnungsminuten), das gehaltene
    /// Personal und die Zähler,
    /// danach die offenen Bestellungen und die ausgesetzten Lieferungen.
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_account.len() as u64);
        for (account, state) in &self.by_account {
            account.hash_into(h);
            h.write_u64(state.days.len() as u64);
            for (day, plan) in &state.days {
                h.write_u64(*day);
                h.write_u64(plan.day);
                h.write_u64(plan.windows.len() as u64);
                for (place, windows) in &plan.windows {
                    h.write_u64(u64::from(place.raw()));
                    h.write_u64(windows.len() as u64);
                    for w in windows {
                        h.write_u64(w.window.opens.ticks());
                        h.write_u64(w.window.last_entry.ticks());
                        h.write_u64(w.window.closes.ticks());
                        h.write_u64(w.phase.hash_tag());
                    }
                }
                h.write_u64(plan.duty.len() as u64);
                for (agent, spans) in &plan.duty {
                    h.write_u64(u64::from(agent.raw()));
                    h.write_u64(spans.len() as u64);
                    for (from, to) in spans {
                        h.write_u64(from.ticks());
                        h.write_u64(to.ticks());
                    }
                }
                h.write_u64(plan.open_minutes);
                h.write_u64(u64::from(plan.walk_in_done));
            }
            h.write_u64(state.held.len() as u64);
            for (agent, hold) in &state.held {
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(hold.day);
                h.write_u64(u64::from(hold.original_end_minute));
            }
            let c = &state.counters;
            h.write_u64(c.closings);
            h.write_u64(c.closed_days);
            hash_counts(h, &c.delivered);
            hash_counts(h, &c.produced);
            h.write_u64(c.deliveries);
            h.write_u64(c.purchase_cost.cents() as u64);
            hash_counts(h, &c.sold_out_minutes);
            h.write_u64(c.open_minutes);
            hash_counts(h, &c.walk_in_units);
            h.write_u64(c.walk_in_revenue.cents() as u64);
            h.write_u64(c.swept);
            h.write_u64(c.extension_minutes);
            c.deposit.hash_into(h);
        }
        h.write_u64(self.pending.len() as u64);
        for p in &self.pending {
            h.write_u64(p.due.ticks());
            p.business.hash_into(h);
            h.write_str(&p.good);
            h.write_u64(u64::from(p.qty));
            h.write_u64(p.ordered_at.ticks());
        }
        h.write_u64(self.suspended.len() as u64);
        for (business, good) in &self.suspended {
            business.hash_into(h);
            h.write_str(good);
        }
        self.substitutes.hash_into(h);
    }
}

/// Zähler je Ware in den Hash, mit vorangestellter Länge.
fn hash_counts(h: &mut StateHasher, counts: &BTreeMap<String, u64>) {
    h.write_u64(counts.len() as u64);
    for (good, n) in counts {
        h.write_str(good);
        h.write_u64(*n);
    }
}

// ---------------------------------------------------------------------------
// Fenster
// ---------------------------------------------------------------------------

/// Tick des Baus von morgen an Tag `day`: letzter Tick des 04:00-Planfensters.
/// Dann haben alle Agenten ihren Plan für morgen.
pub(crate) const fn build_tick(day: u64) -> SimTime {
    SimTime::from_ticks(
        day * SimTime::TICKS_PER_DAY + DAY_PLAN_START_TICK_OF_DAY + DAY_PLAN_SPREAD_TICKS - 1,
    )
}

/// Nächster Bau-Tick ab `now` (einschließlich).
fn next_build_tick(now: SimTime) -> SimTime {
    let today = build_tick(now.day());
    if now <= today {
        today
    } else {
        build_tick(now.day() + 1)
    }
}

/// Beginn des Spieltags `day` plus `minute` Spielminuten.
fn at_minute(day: u64, minute: u16) -> SimTime {
    SimTime::from_ticks(
        day * SimTime::TICKS_PER_DAY + u64::from(minute) * SimTime::TICKS_PER_MINUTE,
    )
}

/// Rein: Kundenfenster eines Verkaufsraums an `day` aus seinen Öffnungszeiten
/// und den Dienstzeiten des Personals (Schnitt der Öffnungszeit mit der
/// Vereinigung der Dienste; jedes zusammenhängende Stück ist ein Fenster).
/// Beginnt das erste Dienststück höchstens `open_tolerance` Ticks nach der
/// Öffnung, beginnt das erste Fenster mit der Öffnung. Öffnungszeiten über
/// Mitternacht weist die Ladeprüfung bei Betrieben ab.
pub(crate) fn customer_windows(
    hours: &OpeningHours,
    duty: &BTreeMap<AgentId, Vec<(SimTime, SimTime)>>,
    day: u64,
    last_entry: u64,
    open_tolerance: u64,
) -> Vec<CustomerWindow> {
    let weekday = SimTime::at(day, 0, 0).weekday();
    if !(hours.days.is_empty() || hours.days.contains(&weekday))
        || hours.open_minute >= hours.close_minute
    {
        return Vec::new();
    }
    let open = at_minute(day, hours.open_minute);
    let close = at_minute(day, hours.close_minute);
    // Vereinigung der Dienstzeiten.
    let mut spans: Vec<(SimTime, SimTime)> = duty.values().flatten().copied().collect();
    spans.sort();
    let mut union: Vec<(SimTime, SimTime)> = Vec::new();
    for (from, to) in spans {
        match union.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => union.push((from, to)),
        }
    }
    // Toleranz beim Öffnen: nur für das erste Stück, das in die Öffnungszeit
    // reicht.
    if let Some(first) = union.iter_mut().find(|(_, to)| *to > open)
        && first.0 > open
        && first.0.ticks() <= open.ticks() + open_tolerance
    {
        first.0 = open;
    }
    union
        .into_iter()
        .filter_map(|(from, to)| {
            let opens = from.max(open);
            let closes = to.min(close);
            (opens < closes).then(|| CustomerWindow {
                opens,
                last_entry: SimTime::from_ticks(
                    closes.ticks().saturating_sub(last_entry).max(opens.ticks()),
                ),
                closes,
            })
        })
        .collect()
}

/// Personal eines Betriebs: Rolle aus `staff_roles` **und** Arbeitsort in
/// der Einheit (M2; sonst mischte `BusinessStaff` die Kopien eines Viertels,
/// die dieselben Einheits-IDs haben). Nach `AgentId`.
fn business_staff(world: &World, spec: &BusinessSpec) -> Vec<(AgentId, Entity)> {
    let staff = world.resource::<BusinessStaff>();
    let index = &world.resource::<AgentIndex>().0;
    let candidates: BTreeSet<AgentId> = spec.sales.keys().flat_map(|&p| staff.at(p)).collect();
    candidates
        .into_iter()
        .filter_map(|agent| {
            let entity = *index.get(&agent)?;
            let role = world.get::<Role>(entity)?;
            let matches = spec.def.staff_roles.contains(&role.role_id)
                && role.workplace.is_some_and(|w| spec.places.contains(&w));
            matches.then_some((agent, entity))
        })
        .collect()
}

/// Fällt die Schicht von `entity` an `day` aus, weil er krankgemeldet ist oder auszieht?
fn is_absent(world: &World, entity: Entity, day: u64) -> bool {
    crate::status::on_sick_leave(world, entity, day)
        || crate::rent::moving_day::moves_on(world, entity, day)
}

/// Rein bis auf das Lesen der Welt: Dienstzeiten und Kundenfenster des
/// Betriebs `account` an `day` aus den **unverlängerten** Plänen, ohne
/// Ausgefallene ([`is_absent`]), mit eingeteilten Aushilfen. Alle Fenster in Phase `Open`.
pub(crate) fn plan_business_day(world: &World, account: &AccountId, day: u64) -> BusinessDay {
    plan_day(world, account, day, true)
}

/// [`plan_business_day`], auf Wunsch nur mit der Stammbelegschaft.
fn plan_day(world: &World, account: &AccountId, day: u64, substitutes: bool) -> BusinessDay {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account) else {
        return BusinessDay {
            day,
            ..BusinessDay::default()
        };
    };
    let seed = world.resource::<WorldSeed>().0;
    let roles = &world.resource::<RoleCatalog>().roles;
    let rules = *world.resource::<BusinessRules>();
    let mut duty = BTreeMap::new();
    for (agent, entity) in business_staff(world, spec) {
        if is_absent(world, entity, day) {
            continue;
        }
        let Some(def) = world
            .get::<Role>(entity)
            .and_then(|r| roles.get(&r.role_id))
        else {
            continue;
        };
        let plan = generate_day_plan(seed, agent, day, def);
        let spans: Vec<(SimTime, SimTime)> = plan
            .blocks
            .iter()
            .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
            .map(|b| (at_minute(day, b.start_minute), at_minute(day, b.end_minute)))
            .collect();
        if !spans.is_empty() {
            duty.insert(agent, spans);
        }
    }
    if substitutes {
        for (agent, span) in substitute::duty(world, account, day) {
            duty.entry(agent).or_insert_with(Vec::new).push(span);
        }
    }
    let windows = spec
        .sales
        .iter()
        .map(|(&place, hours)| {
            let windows = customer_windows(
                hours,
                &duty,
                day,
                rules.last_entry_ticks,
                rules.open_tolerance_ticks,
            )
            .into_iter()
            .map(|window| WindowState {
                window,
                phase: WindowPhase::Open,
            })
            .collect();
            (place, windows)
        })
        .collect();
    BusinessDay {
        day,
        windows,
        duty,
        open_minutes: 0,
        walk_in_done: false,
    }
}

/// Wäre an `day` einer der Verkaufsräume offen gewesen, hat aber kein Fenster?
fn closed_today(spec: &BusinessSpec, plan: &BusinessDay) -> bool {
    let weekday = SimTime::at(plan.day, 0, 0).weekday();
    spec.sales.iter().any(|(place, hours)| {
        (hours.days.is_empty() || hours.days.contains(&weekday))
            && plan.windows.get(place).is_none_or(Vec::is_empty)
    })
}

/// Erstbau eines Tages (Bevölkern, Bau von morgen): Fenster, die schon vor
/// `now` endeten, sind erledigt; zählt „heute geschlossen“.
fn build_day(world: &mut World, account: &AccountId, day: u64, now: SimTime) {
    substitute::cover(world, account, day);
    let mut plan = plan_business_day(world, account, day);
    for w in plan.windows.values_mut().flatten() {
        if w.window.closes < now {
            w.phase = WindowPhase::Done;
        }
    }
    let closed = world
        .resource::<BusinessCatalog>()
        .0
        .get(account)
        .is_some_and(|spec| closed_today(spec, &plan));
    let mut businesses = world.resource_mut::<Businesses>();
    let state = businesses.by_account.entry(account.clone()).or_default();
    if closed {
        state.counters.closed_days += 1;
    }
    state.days.insert(day, plan);
}

/// Neubau mitten im Tag (Spawn oder Wegzug von Personal, Entwurf 1.3, W4,
/// W5): Fenster in `Closing` oder `Done` bleiben. Neu berechnete Fenster, die
/// schon geendet haben, entfallen; endet dadurch das laufende Fenster, bleibt
/// es bis `now + 1` offen und schließt im Folgetick über den normalen
/// Ladenschluss. Fristen liegen danach nie vor `now`.
fn merge_rebuild(
    old: &[WindowState],
    fresh: Vec<CustomerWindow>,
    now: SimTime,
) -> Vec<WindowState> {
    let next = now + 1;
    let mut out: Vec<WindowState> = old
        .iter()
        .filter(|w| w.phase != WindowPhase::Open)
        .copied()
        .collect();
    let boundary = out.iter().map(|w| w.window.closes).max();
    let running = old
        .iter()
        .find(|w| w.phase == WindowPhase::Open && w.window.opens <= now);
    let mut covers_now = false;
    for mut w in fresh.into_iter().filter(|w| w.closes > now) {
        if let Some(b) = boundary {
            w.opens = w.opens.max(b);
            w.last_entry = w.last_entry.max(w.opens);
        }
        covers_now |= w.opens <= now;
        out.push(WindowState {
            window: w,
            phase: WindowPhase::Open,
        });
    }
    if let Some(run) = running
        && !covers_now
    {
        out.push(WindowState {
            window: CustomerWindow {
                opens: run.window.opens,
                last_entry: run.window.last_entry.min(next),
                closes: next,
            },
            phase: WindowPhase::Open,
        });
    }
    out.sort_by_key(|w| (w.window.opens, w.window.closes));
    out
}

/// Baut alle bekannten Tage des Betriebs `account` neu (Personal kam, ging
/// oder meldete sich krank). Dienstzeiten gelten neu, Fenster nach [`merge_rebuild`].
fn rebuild_business(world: &mut World, account: &AccountId) {
    let now = world.resource::<Clock>().now;
    let days: Vec<u64> = world
        .resource::<Businesses>()
        .by_account
        .get(account)
        .map(|s| s.days.keys().copied().collect())
        .unwrap_or_default();
    for day in days {
        substitute::cover(world, account, day);
        let fresh = plan_business_day(world, account, day);
        let mut businesses = world.resource_mut::<Businesses>();
        let Some(plan) = businesses
            .by_account
            .get_mut(account)
            .and_then(|s| s.days.get_mut(&day))
        else {
            continue;
        };
        let windows = fresh
            .windows
            .into_iter()
            .map(|(place, list)| {
                let old = plan.windows.get(&place).map_or(&[][..], Vec::as_slice);
                let list = list.into_iter().map(|w| w.window).collect();
                (place, merge_rebuild(old, list, now))
            })
            .collect();
        plan.windows = windows;
        plan.duty = fresh.duty;
    }
}

/// Personal hat sich geändert (`spawn_agent_with_role`, `despawn_agent`):
/// Baut jeden Betrieb neu, zu dessen Personal `agent` gehört oder in dessen
/// Dienstplänen er steht. Ohne Betrieb nichts.
pub(crate) fn staff_changed(world: &mut World, agent: AgentId) {
    if world.resource::<BusinessCatalog>().0.is_empty() {
        return;
    }
    let affected = businesses_of(world, agent);
    rebuild_all(world, affected);
}

/// `agent` ist weggezogen; `posts` sind die Betriebe, zu deren Stammpersonal er gehörte
/// ([`posts_of`], vor dem Wegzug gelesen: Ein Kranker steht in keinem Dienstplan).
pub(crate) fn staff_left(world: &mut World, agent: AgentId, posts: Vec<AccountId>) {
    for account in &posts {
        substitute::note_vacancy(world, account);
    }
    let mut affected = businesses_of(world, agent);
    affected.extend(posts);
    affected.sort();
    affected.dedup();
    rebuild_all(world, affected);
}

/// Betriebe, zu deren Stammpersonal `agent` gehört.
pub(crate) fn posts_of(world: &World, agent: AgentId) -> Vec<AccountId> {
    let catalog = world.resource::<BusinessCatalog>().0.iter();
    catalog
        .filter(|(_, spec)| business_staff(world, spec).iter().any(|&(a, _)| a == agent))
        .map(|(account, _)| account.clone())
        .collect()
}

fn rebuild_all(world: &mut World, affected: Vec<AccountId>) {
    if affected.is_empty() {
        return;
    }
    for account in &affected {
        rebuild_business(world, account);
    }
    let now = world.resource::<Clock>().now;
    refresh_derived(world, now);
}

/// Betriebe, zu deren Personal `agent` gehört oder in deren Dienstplänen er
/// steht, nach Konto.
fn businesses_of(world: &World, agent: AgentId) -> Vec<AccountId> {
    let businesses = world.resource::<Businesses>();
    world
        .resource::<BusinessCatalog>()
        .0
        .iter()
        .filter(|(account, spec)| {
            let listed = businesses
                .by_account
                .get(*account)
                .is_some_and(|s| s.days.values().any(|d| d.duty.contains_key(&agent)));
            listed || business_staff(world, spec).iter().any(|&(a, _)| a == agent)
        })
        .map(|(account, _)| account.clone())
        .collect()
}

/// Personal hat sich krankgemeldet (Issue #57) oder zieht an dem Tag aus (Notiz 0080);
/// [`is_absent`] gilt schon. Baut die Betriebe der Fehlenden `absent` (Agent, Spieltag) neu
/// und zählt „heute geschlossen“ für jeden solchen Tag, an dem der Laden dadurch zubleibt;
/// der Bau des Tages hat ihn noch als offen gezählt.
///
/// `from` wie in [`refresh_derived`]. `settle_queues` am Ende ist Vorsorge wie nach jedem
/// Eingriff außerhalb von `SimSet::Execute`; heute markiert der Neubau keinen Ort.
pub(crate) fn staff_absent(world: &mut World, absent: &[(AgentId, u64)], from: SimTime) {
    if world.resource::<BusinessCatalog>().0.is_empty() {
        return;
    }
    let mut affected: BTreeMap<AccountId, BTreeSet<u64>> = BTreeMap::new();
    for &(agent, day) in absent {
        for account in businesses_of(world, agent) {
            affected.entry(account).or_default().insert(day);
        }
        // Erst danach: Auch eine Aushilfe steht im Dienstplan.
        substitute::called_off(world, agent, day);
    }
    if affected.is_empty() {
        return;
    }
    for (account, days) in &affected {
        let open_days = |world: &World| -> BTreeSet<u64> {
            days.iter()
                .copied()
                .filter(|&day| closed_on(world, account, day) == Some(false))
                .collect()
        };
        let before = open_days(world);
        rebuild_business(world, account);
        let closed = before.difference(&open_days(world)).count();
        if let Some(state) = world
            .resource_mut::<Businesses>()
            .by_account
            .get_mut(account)
        {
            state.counters.closed_days += closed as u64;
        }
    }
    refresh_derived(world, from);
    crate::queues::settle_queues(world);
}

/// Trägt die Betriebe des Viertels in den [`BusinessCatalog`] ein und liefert
/// ihre Konten, sortiert. Allein aus dem Content; das Laden eines Speicherstands
/// (Notiz 0051) braucht nur diesen Teil.
pub(crate) fn add_catalog(
    world: &mut World,
    registry: &Registry,
    district: &str,
) -> Vec<AccountId> {
    let (Some(def), Some(layout)) = (
        registry.district(district),
        registry.district_layout(district),
    ) else {
        return Vec::new();
    };
    let mut added = Vec::new();
    for unit in def.buildings.iter().flat_map(|b| &b.units) {
        if unit.kind != UnitKind::Shop {
            continue;
        }
        let Some(business) = unit
            .business
            .as_ref()
            .and_then(|id| registry.businesses.get(id))
        else {
            continue;
        };
        let mut places: Vec<PlaceId> = unit
            .rooms
            .iter()
            .filter_map(|r| layout.place_id(&r.id))
            .collect();
        places.sort_unstable();
        let sales = unit
            .rooms
            .iter()
            .filter(|r| r.access == AccessRule::Public)
            .filter_map(|r| Some((layout.place_id(&r.id)?, r.opening_hours.clone()?)))
            .collect();
        let account = AccountId::business(district, &unit.id);
        let balance = &registry.balance.businesses;
        let walk_in = balance.walk_in.get(&business.id);
        let walk_in_drinks = balance.walk_in_drinks.get(&business.id);
        world.resource_mut::<BusinessCatalog>().0.insert(
            account.clone(),
            BusinessSpec {
                def: business.clone(),
                unit: unit.id.clone(),
                places,
                sales,
                walk_in: walk_in.cloned().unwrap_or_default(),
                walk_in_drinks: walk_in_drinks.cloned().unwrap_or_default(),
            },
        );
        added.push(account);
    }
    added.sort();
    added
}

/// Nimmt die Betriebe des Viertels auf (nach den Konten in
/// `populate_district`), baut heute, nach dem Bau-Tick auch morgen, und legt
/// den Startbestand in die Auslagen (nach Konto und Ware in
/// Sortiment-Reihenfolge).
pub(crate) fn add_district(world: &mut World, registry: &Registry, district: &str) {
    let added = add_catalog(world, registry, district);
    if added.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    for account in &added {
        world
            .resource_mut::<Businesses>()
            .by_account
            .entry(account.clone())
            .or_default();
        build_day(world, account, now.day(), now);
        if now > build_tick(now.day()) {
            build_day(world, account, now.day() + 1, now);
        }
        initial_stock(world, account);
    }
    refresh_derived(world, now);
}

/// Baut [`CustomerHoursView`] und [`BusinessSchedule`] aus [`Businesses`]
/// neu. Nach jeder Änderung an `Businesses` aufrufen: außerhalb des
/// Zeitplans (Bevölkern, Spawn, Wegzug; der Tick `now` läuft noch) mit
/// `from = now`, in [`business_tick`] mit `from = now + 1` (der Tick ist
/// abgearbeitet). So steht in `BusinessSchedule` im vollen Lauf und mit
/// Ereignissprung derselbe Wert.
pub(crate) fn refresh_derived(world: &mut World, from: SimTime) {
    let mut hours = CustomerHours::default();
    {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        for (index, (account, spec)) in catalog.iter().enumerate() {
            let unit = u32::try_from(index).expect("weniger als 2^32 Betriebe");
            for &place in &spec.places {
                hours.unit_of.insert(place, unit);
            }
            for &place in spec.sales.keys() {
                hours.windows.entry(place).or_default();
            }
            let Some(state) = businesses.by_account.get(account) else {
                continue;
            };
            for (&day, plan) in &state.days {
                for (&place, windows) in &plan.windows {
                    hours
                        .windows
                        .entry(place)
                        .or_default()
                        .insert(day, windows.iter().map(|w| w.window).collect());
                }
            }
        }
    }
    let next = world.resource::<Businesses>().next_event_tick(from);
    world.insert_resource(CustomerHoursView(Arc::new(hours)));
    world.insert_resource(BusinessSchedule { next });
}

// ---------------------------------------------------------------------------
// Bestand, Bestellung, Lieferung (Entwurf 1.5)
// ---------------------------------------------------------------------------

/// Bietet der Objekttyp `type_id` eine Interaktion an, auf die `wanted` passt?
fn offers(catalog: &ObjectCatalog, type_id: &str, wanted: impl Fn(&Interaction) -> bool) -> bool {
    catalog.objects.get(type_id).is_some_and(|def| {
        def.interactions
            .iter()
            .filter_map(|id| catalog.interactions.get(id))
            .any(wanted)
    })
}

/// Objekte an den Orten der Einheit, deren Typ eine Interaktion mit `wanted`
/// anbietet, nach `ObjectId`. Gelesen aus dem gepflegten Index
/// `ObjectsByPlace` (W6): Objekte, die nach dem Bevölkern gespawnt werden, sind
/// sofort dabei.
fn unit_objects(
    world: &World,
    spec: &BusinessSpec,
    wanted: impl Fn(&Interaction) -> bool,
) -> Vec<ObjectId> {
    let by_place = &world.resource::<ObjectsByPlace>().0;
    let catalog = world.resource::<ObjectCatalog>();
    let mut out: Vec<ObjectId> = spec
        .places
        .iter()
        .filter_map(|p| by_place.get(p))
        .flatten()
        .filter(|&&(_, entity)| {
            world
                .get::<SmartObject>(entity)
                .is_some_and(|o| offers(catalog, &o.type_id, &wanted))
        })
        .map(|&(id, _)| id)
        .collect();
    out.sort_unstable();
    out
}

/// Pfandautomaten des Betriebs (Issue #79), nach `ObjectId`.
pub(crate) fn deposit_machines(world: &World, spec: &BusinessSpec) -> Vec<ObjectId> {
    unit_objects(world, spec, returns_deposit)
}

/// Ist `object` ein Pfandautomat? Leergut darin gehört dem Betrieb, ist aber kein
/// Bestand, den er verkauft.
pub fn is_deposit_machine(world: &World, object: ObjectId) -> bool {
    let entity = world.resource::<ObjectIndex>().0.get(&object);
    entity
        .and_then(|&e| world.get::<SmartObject>(e))
        .is_some_and(|o| {
            offers(
                world.resource::<ObjectCatalog>(),
                &o.type_id,
                returns_deposit,
            )
        })
}

/// Auslagen des Betriebs für `good`: Objekte der Einheit, deren Typ
/// `TakeGoods(good)` oder `TakeGoodsForPantry` (Issue #52) anbietet, nach
/// `ObjectId`.
pub(crate) fn displays(world: &World, spec: &BusinessSpec, good: &str) -> Vec<ObjectId> {
    unit_objects(world, spec, |i| {
        i.effects.iter().any(|e| taken_good(e) == Some(good))
    })
}

/// Bestand des Betriebs `business` an `good` im Objekt `object` (Status
/// `Owned`).
pub(crate) fn display_stock(
    items: &Items,
    object: ObjectId,
    business: &AccountId,
    good: &str,
) -> u32 {
    items
        .in_object(object)
        .filter(|(_, i)| {
            i.good == good && i.owner.as_ref() == Some(business) && i.status == ItemStatus::Owned
        })
        .map(|(_, i)| i.qty)
        .sum()
}

/// Rein: verteilt `qty` Stück einzeln auf die Auslage mit dem kleinsten
/// Bestand (Gleichstand: kleinste `ObjectId`; `stocks` ist nach `ObjectId`
/// sortiert). Liefert je Auslage die Zugabe (> 0), nach `ObjectId`.
/// Startbestand, Lieferung und Backen verteilen so (Entwurf 1.5, O13).
pub(crate) fn distribute(stocks: &[(ObjectId, u32)], qty: u32) -> Vec<(ObjectId, u32)> {
    let mut now: Vec<(ObjectId, u32, u32)> = stocks.iter().map(|&(o, s)| (o, s, 0)).collect();
    if now.is_empty() {
        return Vec::new();
    }
    for _ in 0..qty {
        let target = now
            .iter_mut()
            .min_by_key(|(object, stock, _)| (*stock, *object))
            .expect("nicht leer");
        target.1 += 1;
        target.2 += 1;
    }
    now.into_iter()
        .filter(|&(_, _, add)| add > 0)
        .map(|(object, _, add)| (object, add))
        .collect()
}

/// Rein: Fehlbestand des Betriebs `business` an `good`: Zielbestand minus
/// alles, was der Betrieb von der Ware besitzt (Bestand in den Auslagen und
/// unbezahlt Getragenes), minus `pending` (offene Bestellungen; bei eigener
/// Herstellung 0). Nie negativ. Leergut in den Pfandautomaten `machines` zählt
/// nicht, sonst verhinderte ein zurückgegebener Kasten die Bestellung.
/// Backen und Bestellung nutzen dieselbe Rechnung (Entwurf 1.5, W1).
pub(crate) fn business_shortfall(
    items: &Items,
    business: &AccountId,
    machines: &[ObjectId],
    good: &str,
    target: u32,
    pending: u32,
) -> u32 {
    let empties = |i: &Item| matches!(i.location, ItemLocation::InObject { object } if machines.contains(&object));
    let held: u64 = items
        .iter()
        .filter(|(_, i)| i.good == good && i.owner.as_ref() == Some(business) && !empties(i))
        .map(|(_, i)| u64::from(i.qty))
        .sum();
    let have = held.saturating_add(u64::from(pending));
    u32::try_from(u64::from(target).saturating_sub(have)).expect("kleiner als das Ziel")
}

/// Bestand des Betriebs je Auslage für `good`, nach `ObjectId`.
fn display_stocks(
    world: &World,
    spec: &BusinessSpec,
    business: &AccountId,
    good: &str,
) -> Vec<(ObjectId, u32)> {
    let items = world.resource::<Items>();
    displays(world, spec, good)
        .into_iter()
        .map(|object| (object, display_stock(items, object, business, good)))
        .collect()
}

/// Änderungen, die `qty` Stück `good` verteilt in die Auslagen legen
/// (Eigentümer der Betrieb, `Owned`). Leer ohne Auslage.
fn stock_changes(
    world: &World,
    spec: &BusinessSpec,
    business: &AccountId,
    good: &str,
    qty: u32,
    reason: CreateReason,
) -> Vec<ItemChange> {
    distribute(&display_stocks(world, spec, business, good), qty)
        .into_iter()
        .map(|(object, add)| ItemChange::Create {
            good: good.to_owned(),
            qty: add,
            owner: Some(business.clone()),
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object },
            reason,
        })
        .collect()
}

/// Startbestand beim Bevölkern (Entwurf 1.5): je Ware des Sortiments bis zum
/// Zielbestand, verteilt auf die Auslagen, `CreateReason::Initial`, ohne
/// Buchung (Startvermögen wie das Startguthaben). Ohne Auslage für eine Ware
/// entsteht nichts. Den Pfandwert hält `DepositCounters::initial` fest.
fn initial_stock(world: &mut World, business: &AccountId) {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(business).cloned() else {
        return;
    };
    let machines = deposit_machines(world, &spec);
    for offer in &spec.def.assortment {
        let missing = business_shortfall(
            world.resource::<Items>(),
            business,
            &machines,
            &offer.good,
            offer.target,
            0,
        );
        let changes = stock_changes(
            world,
            &spec,
            business,
            &offer.good,
            missing,
            CreateReason::Initial,
        );
        if changes.is_empty() {
            continue;
        }
        let applied = world.resource_mut::<Items>().apply(&changes);
        debug_assert!(applied.is_ok(), "Startbestand abgelehnt: {applied:?}");
        let deposit = world.resource::<GoodsCatalog>().unit_deposit(&offer.good);
        let mut businesses = world.resource_mut::<Businesses>();
        if let Some(state) = businesses.by_account.get_mut(business) {
            state.counters.deposit.initial += deposit.times(missing);
        }
    }
}

/// Bestellungen zur vollen Stunde (Entwurf 1.5): je Betrieb nach Konto und
/// je Ware mit `Supply::Delivery`, deren Rhythmus zur Stunde passt, bis zum
/// Zielbestand. Kein Geld bei der Bestellung. Ohne Auslage und bei
/// ausgesetzter Lieferung wird nicht bestellt. `true`, wenn bestellt wurde.
fn place_orders(world: &mut World, now: SimTime) -> bool {
    let hour = now.hour();
    let mut orders = Vec::new();
    {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        let items = world.resource::<Items>();
        for (account, spec) in catalog {
            let machines = deposit_machines(world, spec);
            for offer in &spec.def.assortment {
                let Supply::Delivery {
                    every_hours,
                    lead_minutes,
                } = offer.supply
                else {
                    continue;
                };
                if every_hours == 0
                    || !hour.is_multiple_of(u64::from(every_hours))
                    || businesses
                        .suspended
                        .contains(&(account.clone(), offer.good.clone()))
                    || displays(world, spec, &offer.good).is_empty()
                {
                    continue;
                }
                let pending = businesses.pending_qty(account, &offer.good);
                let qty = business_shortfall(
                    items,
                    account,
                    &machines,
                    &offer.good,
                    offer.target,
                    pending,
                );
                if qty > 0 {
                    orders.push(PendingDelivery {
                        due: now + u64::from(lead_minutes) * SimTime::TICKS_PER_MINUTE,
                        business: account.clone(),
                        good: offer.good.clone(),
                        qty,
                        ordered_at: now,
                    });
                }
            }
        }
    }
    let placed = !orders.is_empty();
    world.resource_mut::<Businesses>().pending.extend(orders);
    placed
}

/// Lieferung einer fälligen Bestellung (Entwurf 1.5): verteilt auf die
/// Auslagen (`CreateReason::Delivery`), prüft den Batch, bucht den
/// Einkaufspreis an den Großhandel (nur einen positiven Betrag, K2) und
/// übernimmt dann die Ware, wie der Abschluss in #49. Pfand ist eine eigene
/// Buchung (Issue #79) und kein Wareneinkauf. Ohne Auslage oder Betrieb
/// entfällt die Bestellung ohne Ware und Buchung. Markiert die Orte der
/// Auslagen für `settle_queues`. `true`, wenn geliefert wurde.
fn deliver(world: &mut World, order: &PendingDelivery, now: SimTime) -> bool {
    let Some(spec) = world
        .resource::<BusinessCatalog>()
        .0
        .get(&order.business)
        .cloned()
    else {
        return false;
    };
    let changes = stock_changes(
        world,
        &spec,
        &order.business,
        &order.good,
        order.qty,
        CreateReason::Delivery,
    );
    if changes.is_empty() {
        return false;
    }
    if let Err(err) = world.resource::<Items>().check(&changes) {
        debug_assert!(false, "Lieferung abgelehnt: {err}");
        return false;
    }
    let catalog = world.resource::<GoodsCatalog>();
    let unit = catalog
        .goods
        .get(&order.good)
        .map_or(Money::ZERO, |g| g.purchase_price);
    let cost = unit.times(order.qty);
    let deposit = catalog.unit_deposit(&order.good).times(order.qty);
    let (good, qty) = (order.good.clone(), order.qty);
    let bookings = [
        (
            cost,
            FlowCategory::Wholesale,
            BookingPurpose::Wholesale {
                good: good.clone(),
                qty,
            },
        ),
        (
            deposit,
            FlowCategory::Deposit,
            BookingPurpose::DepositDelivery { good, qty },
        ),
    ];
    for (amount, category, purpose) in bookings {
        if !amount.is_positive() {
            continue;
        }
        let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(order.business.clone()),
                Party::OutsideWorld(category),
                amount,
                purpose,
            )
        });
        // Betriebskonten dürfen ins Minus (Notiz 0019); scheitern kann die
        // Buchung nur an einem fehlenden Konto.
        if let Err(err) = booked {
            debug_assert!(false, "Lieferbuchung abgelehnt: {err}");
            return false;
        }
    }
    world
        .resource_mut::<Items>()
        .apply(&changes)
        .expect("Lieferung vorher geprüft");
    if let Some(state) = world
        .resource_mut::<Businesses>()
        .by_account
        .get_mut(&order.business)
    {
        let c = &mut state.counters;
        *c.delivered.entry(order.good.clone()).or_default() += u64::from(order.qty);
        c.deliveries += 1;
        c.purchase_cost += cost;
        c.deposit.paid += deposit;
    }
    touch_displays(world, &changes);
    true
}

/// Zählt das an der Kasse von `business` eingenommene Pfand (Issue #79).
pub(crate) fn record_collected_deposit(world: &mut World, business: &AccountId, amount: Money) {
    if !amount.is_positive() {
        return;
    }
    let mut businesses = world.resource_mut::<Businesses>();
    if let Some(state) = businesses.by_account.get_mut(business) {
        state.counters.deposit.collected += amount;
    }
}

/// Nach dem Abschluss einer Leergutrückgabe an `machine` (Issue #79): Zähler am
/// Betrieb und Flag `full`, wenn nichts mehr hineinpasst. Der Pfandwert kommt aus
/// den Posten, die im Automaten angekommen sind (`ids`), der Betrag aus der
/// Buchung; nur so prüft `DepositBacked` etwas. Liefert den Pfandwert.
pub(crate) fn record_returned_deposit(
    world: &mut World,
    machine: Entity,
    plan: &crate::goods::GoodsPlan,
    ids: &[ItemId],
) -> Money {
    let Some((business, _, paid_out)) = plan.payout.as_ref() else {
        return Money::ZERO;
    };
    let Some(machine_id) = world.get::<SmartObject>(machine).map(|o| o.id) else {
        return Money::ZERO;
    };
    let items = world.resource::<Items>();
    let catalog = world.resource::<GoodsCatalog>();
    let mut accepted = Money::ZERO;
    let mut units: BTreeMap<String, u64> = BTreeMap::new();
    for (change, id) in plan.changes.iter().zip(ids) {
        if let ItemChange::Move { qty, to, .. } = change
            && *to == (ItemLocation::InObject { object: machine_id })
            && let Some(item) = items.get(*id)
        {
            accepted += catalog.unit_deposit(&item.good).times(*qty);
            *units.entry(item.good.clone()).or_default() += u64::from(*qty);
        }
    }
    let used = container_load(
        items.in_object(machine_id).map(|(_, i)| (&*i.good, i.qty)),
        catalog,
    );
    let full = crate::goods::loose::container_of(world, machine_id)
        .is_some_and(|(_, def)| used >= def.volume);
    let mut businesses = world.resource_mut::<Businesses>();
    if let Some(state) = businesses.by_account.get_mut(business) {
        let d = &mut state.counters.deposit;
        d.accepted += accepted;
        d.paid_out += *paid_out;
        for (good, n) in units {
            *d.returned_units.entry(good).or_default() += n;
        }
    }
    if full && let Some(mut state) = world.get_mut::<ObjectState>(machine) {
        state.set_flag(FULL_FLAG, true);
    }
    accepted
}

/// Der Großhandel nimmt mit einer Lieferung alles Leergut aus den Automaten des
/// Betriebs mit und erstattet das Pfand in einer Buchung (Issue #79). Danach ist
/// kein Automat mehr voll. Leere Automaten buchen nichts.
fn pick_up_empties(world: &mut World, account: &AccountId, now: SimTime) {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account).cloned() else {
        return;
    };
    let machines = deposit_machines(world, &spec);
    let items = world.resource::<Items>();
    let mut found: Vec<(ItemId, &Item)> = machines
        .iter()
        .flat_map(|&object| items.in_object(object))
        .filter(|(_, i)| i.owner.as_ref() == Some(account))
        .collect();
    found.sort_unstable_by_key(|(id, _)| *id);
    let catalog = world.resource::<GoodsCatalog>();
    let refund: Money = found
        .iter()
        .map(|(_, i)| catalog.unit_deposit(&i.good).times(i.qty))
        .sum();
    let changes: Vec<ItemChange> = found
        .iter()
        .map(|&(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::Wholesale,
        })
        .collect();
    if !changes.is_empty() {
        if let Err(err) = items.check(&changes) {
            debug_assert!(false, "Abholung abgelehnt: {err}");
            return;
        }
        let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::OutsideWorld(FlowCategory::Deposit),
                Party::Account(account.clone()),
                refund,
                BookingPurpose::DepositRefund,
            )
        });
        if let Err(err) = booked {
            debug_assert!(false, "Pfanderstattung abgelehnt: {err}");
            return;
        }
        // Der Pfandwert zählt, was wirklich abging, nicht den gebuchten Betrag.
        let before = wholesale_value(world);
        world
            .resource_mut::<Items>()
            .apply(&changes)
            .expect("Abholung vorher geprüft");
        let picked_up = wholesale_value(world) - before;
        let mut businesses = world.resource_mut::<Businesses>();
        if let Some(state) = businesses.by_account.get_mut(account) {
            state.counters.deposit.picked_up += picked_up;
            state.counters.deposit.refunded += refund;
        }
    }
    for machine in machines {
        let Some(&entity) = world.resource::<ObjectIndex>().0.get(&machine) else {
            continue;
        };
        if let Some(mut state) = world.get_mut::<ObjectState>(entity)
            && state.flag(FULL_FLAG)
        {
            state.set_flag(FULL_FLAG, false);
        }
        crate::queues::touch_object(world, machine);
    }
}

/// Pfandwert allen Leerguts, das je an den Großhandel ging (Warenzähler).
fn wholesale_value(world: &World) -> Money {
    let catalog = world.resource::<GoodsCatalog>();
    let departed = &world.resource::<Items>().counters().departed;
    departed
        .iter()
        .filter(|((_, reason), _)| *reason == DepartReason::Wholesale)
        .map(|((good, _), &n)| Money(catalog.unit_deposit(good).cents() * n as i64))
        .sum()
}

/// Produktionssicht des Betriebs `business` für die Waren aus
/// `ProduceGoods` der Interaktion (Entwurf 3.1): Fehlbestand ohne offene
/// Bestellungen und Auslagen mit Bestand. `None`, wenn das Konto kein
/// Betrieb mit Betriebsdefinition ist.
pub(crate) fn production_view(
    world: &World,
    business: &AccountId,
    interaction: &city_content::Interaction,
) -> Option<crate::goods::ProductionView> {
    let spec = world.resource::<BusinessCatalog>().0.get(business)?;
    let items = world.resource::<Items>();
    let machines = deposit_machines(world, spec);
    let mut shortfall = BTreeMap::new();
    let mut displays = BTreeMap::new();
    for effect in &interaction.effects {
        let Effect::ProduceGoods { good, .. } = effect else {
            continue;
        };
        if shortfall.contains_key(good) {
            continue;
        }
        let target = spec.def.offer(good).map_or(0, |o| o.target);
        shortfall.insert(
            good.clone(),
            business_shortfall(items, business, &machines, good, target, 0),
        );
        displays.insert(good.clone(), display_stocks(world, spec, business, good));
    }
    Some(crate::goods::ProductionView {
        business: business.clone(),
        shortfall,
        displays,
    })
}

/// Nach dem Abschluss einer Herstellung (Entwurf 3.2): Zähler `produced` und
/// `purchase_cost` am Betrieb, Orte der Auslagen für `settle_queues`
/// markiert. Ohne erzeugte Ware nichts.
pub(crate) fn record_production(world: &mut World, plan: &crate::goods::GoodsPlan) {
    let Some(producer) = plan.producer.as_ref() else {
        return;
    };
    if let Some(state) = world
        .resource_mut::<Businesses>()
        .by_account
        .get_mut(producer)
    {
        for (good, n) in &plan.produced {
            *state.counters.produced.entry(good.clone()).or_default() += u64::from(*n);
        }
        state.counters.purchase_cost += plan.production_cost;
    }
    touch_displays(world, &plan.changes);
}

/// Markiert die Orte der Auslagen in `changes` für `settle_queues`: Wartende
/// Kundschaft kann mit neuem Bestand wieder zulässige Ziele haben.
pub(crate) fn touch_displays(world: &mut World, changes: &[ItemChange]) {
    let objects: BTreeSet<ObjectId> = changes
        .iter()
        .filter_map(|c| match c {
            ItemChange::Create {
                at: ItemLocation::InObject { object },
                ..
            } => Some(*object),
            _ => None,
        })
        .collect();
    for object in objects {
        crate::queues::touch_object(world, object);
    }
}

/// Messung an jedem 5-Minuten-Takt (Entwurf 5.2): Hat ein Verkaufsraum des
/// Betriebs gerade ein Fenster in Phase `Open` mit `opens <= now < closes`,
/// zählen 5 Öffnungsminuten (Betrieb und Tag), je Ware ohne Bestand in
/// allen Auslagen 5 Ausverkauft-Minuten und, wenn ein Pfandautomat voll ist,
/// 5 Minuten „Automat voll“.
fn measure(world: &mut World, now: SimTime) {
    const STEP: u64 = SimTime::NEEDS_PERIOD / SimTime::TICKS_PER_MINUTE;
    let today = now.day();
    let mut updates: Vec<(AccountId, Vec<String>, bool)> = Vec::new();
    {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        let items = world.resource::<Items>();
        let by_place = &world.resource::<ObjectsByPlace>().0;
        let object_catalog = world.resource::<ObjectCatalog>();
        for (account, spec) in catalog {
            let Some(plan) = businesses
                .by_account
                .get(account)
                .and_then(|s| s.days.get(&today))
            else {
                continue;
            };
            if !plan.is_open(now) {
                continue;
            }
            // Ein Gang über die Objekte für alle Angebote: Auslagen wie in
            // [`displays`], Automaten wie in [`deposit_machines`].
            let mut shelves: Vec<(&str, ObjectId)> = Vec::new();
            let mut machine_full = false;
            for &(object, entity) in spec.places.iter().filter_map(|p| by_place.get(p)).flatten() {
                let def = (world.get::<SmartObject>(entity))
                    .and_then(|o| object_catalog.objects.get(&o.type_id));
                let ids = def.into_iter().flat_map(|d| &d.interactions);
                for interaction in ids.filter_map(|id| object_catalog.interactions.get(id)) {
                    let goods = interaction.effects.iter().filter_map(taken_good);
                    shelves.extend(goods.map(|good| (good, object)));
                    machine_full |= returns_deposit(interaction)
                        && (world.get::<ObjectState>(entity)).is_some_and(|s| s.flag(FULL_FLAG));
                }
            }
            let sold_out = (spec.def.assortment.iter())
                .map(|offer| &offer.good)
                .filter(|good| {
                    (shelves.iter().filter(|(taken, _)| taken == good))
                        .all(|&(_, o)| display_stock(items, o, account, good) == 0)
                })
                .cloned()
                .collect();
            updates.push((account.clone(), sold_out, machine_full));
        }
    }
    let mut businesses = world.resource_mut::<Businesses>();
    for (account, sold_out, machine_full) in updates {
        let Some(state) = businesses.by_account.get_mut(&account) else {
            continue;
        };
        state.counters.open_minutes += STEP;
        if machine_full {
            state.counters.deposit.full_minutes += STEP;
        }
        if let Some(plan) = state.days.get_mut(&today) {
            plan.open_minutes += STEP;
        }
        for good in sold_out {
            *state.counters.sold_out_minutes.entry(good).or_default() += STEP;
        }
    }
}

// ---------------------------------------------------------------------------
// Laufkundschaft (Entwurf 4)
// ---------------------------------------------------------------------------

/// Tick der Laufkundschaft im Tag: 23:00, ein absoluter Takt im
/// 5-Minuten-Raster (immer Haltepunkt).
const WALK_IN_TICK_OF_DAY: u64 = 23 * SimTime::TICKS_PER_HOUR;

/// Ein Posten in einer Auslage beim Abgang: ID, Menge, davon genommen.
type Shelved = (ItemId, u32, u32);

/// Bestand einer Ware in den Auslagen eines Betriebs, aus dem Laufkundschaft
/// Stück für Stück nimmt: je Auslage (nach `ObjectId`) die Posten nach `ItemId`.
struct Shelves(Vec<(ObjectId, Vec<Shelved>)>);

impl Shelves {
    fn new(world: &World, spec: &BusinessSpec, business: &AccountId, good: &str) -> Self {
        let items = world.resource::<Items>();
        let posts = |object| {
            items
                .in_object(object)
                .filter(|(_, i)| {
                    i.good == good
                        && i.owner.as_ref() == Some(business)
                        && i.status == ItemStatus::Owned
                })
                .map(|(id, i)| (id, i.qty, 0))
                .collect()
        };
        let objects = displays(world, spec, good).into_iter();
        Self(objects.map(|o| (o, posts(o))).collect())
    }

    /// Nimmt ein Stück aus der Auslage mit dem größten Bestand (Gleichstand:
    /// kleinste `ObjectId`), darin aus dem Posten mit der kleinsten `ItemId`.
    /// `None`: ausverkauft.
    fn take(&mut self) -> Option<(ObjectId, ItemId)> {
        let left =
            |posts: &[Shelved]| -> u32 { posts.iter().map(|&(_, qty, taken)| qty - taken).sum() };
        let (object, posts) = self
            .0
            .iter_mut()
            .filter(|(_, posts)| left(posts) > 0)
            .max_by_key(|(object, posts)| (left(posts), std::cmp::Reverse(*object)))?;
        let post = posts
            .iter_mut()
            .find(|(_, qty, taken)| taken < qty)
            .expect("Auslage hat Bestand");
        post.2 += 1;
        Some((*object, post.0))
    }
}

/// Rein bis auf das Lesen der Welt: pauschaler Abgang je Ware aus
/// `units` (höchstens der Bestand), gewählt von [`Shelves::take`]. Ganze Posten
/// gehen als `Depart`, Teile als `DepartPart`, beide mit
/// `DepartReason::WalkIn`. Liefert die Änderungen, die Stück je Ware und die
/// berührten Auslagen.
fn walk_in_changes(
    world: &World,
    spec: &BusinessSpec,
    business: &AccountId,
) -> (Vec<ItemChange>, BTreeMap<String, u32>, BTreeSet<ObjectId>) {
    let mut changes = Vec::new();
    let mut units = BTreeMap::new();
    let mut touched = BTreeSet::new();
    for (good, &want) in &spec.walk_in.units {
        let mut shelves = Shelves::new(world, spec, business, good);
        let mut taken_total = 0;
        while taken_total < want
            && let Some((object, _)) = shelves.take()
        {
            touched.insert(object);
            taken_total += 1;
        }
        for (_, posts) in &shelves.0 {
            for &(item, qty, taken) in posts.iter().filter(|p| p.2 > 0) {
                changes.push(if taken == qty {
                    ItemChange::Depart {
                        item,
                        reason: DepartReason::WalkIn,
                    }
                } else {
                    ItemChange::DepartPart {
                        item,
                        qty: taken,
                        reason: DepartReason::WalkIn,
                    }
                });
            }
        }
        if taken_total > 0 {
            units.insert(good.clone(), taken_total);
        }
    }
    (changes, units, touched)
}

/// Laufkundschaft um 23:00 (Entwurf 4): je Betrieb nach Konto, dessen Tag
/// heute Öffnungsminuten hat und noch nicht gebucht ist, ein fester Zufluss
/// `daily_cents` aus der Außenwelt (`WalkInCustomers`, nur positiv) und der
/// pauschale Abgang aus dem Bestand. Reihenfolge wie bei der Lieferung:
/// prüfen, buchen, übernehmen. Danach `walk_in_done`.
fn walk_in(world: &mut World, now: SimTime) {
    let today = now.day();
    let due: Vec<AccountId> = {
        let businesses = world.resource::<Businesses>();
        world
            .resource::<BusinessCatalog>()
            .0
            .keys()
            .filter(|account| {
                businesses
                    .by_account
                    .get(*account)
                    .and_then(|s| s.days.get(&today))
                    .is_some_and(|d| d.open_minutes > 0 && !d.walk_in_done)
            })
            .cloned()
            .collect()
    };
    for account in due {
        if let Some(plan) = world
            .resource_mut::<Businesses>()
            .by_account
            .get_mut(&account)
            .and_then(|s| s.days.get_mut(&today))
        {
            plan.walk_in_done = true;
        }
        let Some(spec) = world.resource::<BusinessCatalog>().0.get(&account).cloned() else {
            continue;
        };
        let (changes, units, touched) = walk_in_changes(world, &spec, &account);
        if let Err(err) = world.resource::<Items>().check(&changes) {
            debug_assert!(false, "Abgang an Laufkundschaft abgelehnt: {err}");
            continue;
        }
        let amount = Money::from_cents(i64::from(spec.walk_in.daily_cents));
        if amount.is_positive() {
            let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
                let mut log = world.resource_mut::<Bookings>();
                post(
                    &mut ledger,
                    &mut log,
                    now,
                    Party::OutsideWorld(FlowCategory::WalkInCustomers),
                    Party::Account(account.clone()),
                    amount,
                    BookingPurpose::WalkIn,
                )
            });
            if let Err(err) = booked {
                debug_assert!(false, "Buchung der Laufkundschaft abgelehnt: {err}");
                continue;
            }
        }
        if !changes.is_empty() {
            world
                .resource_mut::<Items>()
                .apply(&changes)
                .expect("Abgang vorher geprüft");
        }
        if let Some(state) = world
            .resource_mut::<Businesses>()
            .by_account
            .get_mut(&account)
        {
            let c = &mut state.counters;
            for (good, n) in &units {
                *c.walk_in_units.entry(good.clone()).or_default() += u64::from(*n);
            }
            if amount.is_positive() {
                c.walk_in_revenue += amount;
            }
        }
        for object in touched {
            crate::queues::touch_object(world, object);
        }
    }
}

// ---------------------------------------------------------------------------
// Ruf bei Schichtbeginn (Entwurf 6.4)
// ---------------------------------------------------------------------------

/// Schichtbeginn des Personals (Entwurf 6.4, Lücke aus Notiz 0024): Beginnt
/// jetzt ein Dienst aus `BusinessDay::duty` und steht der Agent schon in der
/// Einheit, markiert [`crate::queues::touch_unit`] ihre Orte. Das folgende
/// `settle_queues` ruft ihn dann für Wartende, wie beim Betreten durch
/// Personal. Schichtbeginne liegen auf ganzen Minuten, nicht im
/// 5-Minuten-Raster; deshalb stehen sie im Fahrplan.
fn call_on_shift_start(world: &mut World, now: SimTime) {
    let present: Vec<PlaceId> = {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        let index = &world.resource::<AgentIndex>().0;
        let mut present = Vec::new();
        for (account, state) in &businesses.by_account {
            let Some(spec) = catalog.get(account) else {
                continue;
            };
            let starting: BTreeSet<AgentId> = state
                .days
                .values()
                .flat_map(|d| &d.duty)
                .filter(|(_, spans)| spans.iter().any(|&(from, _)| from == now))
                .map(|(&agent, _)| agent)
                .collect();
            for agent in starting {
                let place = index
                    .get(&agent)
                    .and_then(|&e| world.get::<Location>(e))
                    .map(|l| l.place);
                if let Some(place) = place.filter(|p| spec.places.contains(p)) {
                    present.push(place);
                }
            }
        }
        present
    };
    for place in present {
        crate::queues::touch_unit(world, place);
    }
}

// ---------------------------------------------------------------------------
// Halten des Personals (Entwurf 6.3)
// ---------------------------------------------------------------------------

/// Minute des Tages, auf die `now` aufgerundet wird.
fn minute_ceil(now: SimTime) -> u16 {
    u16::try_from(now.tick_of_day().div_ceil(SimTime::TICKS_PER_MINUTE))
        .expect("Minute des Tages passt in u16")
}

/// Hält dieses Fenster jetzt Personal? Im Tick des letzten Einlasses
/// (Fahrplan) und an jedem 5-Minuten-Takt danach bis zur Freigabe.
fn holds_now(w: &WindowState, now: SimTime, five_minutes: bool) -> bool {
    match w.phase {
        WindowPhase::Open => {
            now >= w.window.last_entry && (five_minutes || now == w.window.last_entry)
        }
        WindowPhase::Closing => five_minutes,
        WindowPhase::Done => false,
    }
}

/// Schritt 3: Halten (Entwurf 6.3). Für jeden Betrieb mit einem Fenster ab
/// dem letzten Einlass und mit Kundschaft in der Einheit (`Location`,
/// Schlange oder Joint): Personal aus `duty`, dessen **lebender** harter
/// Arbeitsblock jetzt läuft und vor `minute_ceil(now) + hold_minutes` endet,
/// bekommt dieses Ende; beim ersten Mal merkt `held` das alte Ende. Keine
/// Ortsbedingung: Wer auf der Toilette ist, wird mitgehalten. Nach einer
/// Änderung `touch_unit`, weil Rufe nicht gepollt werden.
fn hold_staff(world: &mut World, now: SimTime, five_minutes: bool) -> bool {
    let rules = *world.resource::<BusinessRules>();
    let target = (minute_ceil(now) + rules.hold_minutes).min(MAX_WORK_END_MINUTE);
    let minute = u16::try_from(now.tick_of_day() / SimTime::TICKS_PER_MINUTE)
        .expect("Minute des Tages passt in u16");
    let due: Vec<(AccountId, Vec<AgentId>, PlaceId)> = {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        businesses
            .by_account
            .iter()
            .filter_map(|(account, state)| {
                let spec = catalog.get(account)?;
                let staff: BTreeSet<AgentId> = state
                    .days
                    .values()
                    .filter(|d| {
                        d.windows
                            .values()
                            .flatten()
                            .any(|w| holds_now(w, now, five_minutes))
                    })
                    .flat_map(|d| d.duty.keys().copied())
                    .collect();
                let present = !staff.is_empty()
                    && (!unit_customers(world, spec).is_empty() || anyone_to_serve(world, spec));
                let place = *spec.places.first()?;
                present.then(|| (account.clone(), staff.into_iter().collect(), place))
            })
            .collect()
    };
    let mut changed = false;
    for (account, staff, place) in due {
        let mut touched = false;
        for agent in staff {
            let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
                continue;
            };
            let old = world.get_mut::<DayPlans>(entity).and_then(|mut plans| {
                let plan = plans.for_day_mut(now.day())?;
                let block = plan.block_at(now)?;
                let held = block.kind == BlockKind::Work
                    && block.hardness == BlockHardness::Hard
                    && block.end_minute < target;
                if held {
                    plan.set_work_end(minute, target)
                } else {
                    None
                }
            });
            let Some(old) = old else {
                continue;
            };
            if let Some(state) = world
                .resource_mut::<Businesses>()
                .by_account
                .get_mut(&account)
            {
                state.held.entry(agent).or_insert(Hold {
                    day: now.day(),
                    original_end_minute: old,
                });
            }
            touched = true;
        }
        if touched {
            crate::queues::touch_unit(world, place);
            changed = true;
        }
    }
    changed
}

/// Freigabe des gehaltenen Personals eines Betriebs (Entwurf 6.3): Ende auf
/// `max(altes Ende, minute_ceil(now))`, Folgeblöcke aus dem erzeugten Plan
/// zurück, `extension_minutes` am tatsächlichen Ende gemessen, Eintrag
/// entfernt. Eine laufende Pflicht endet mit dem neuen Blockende (Issue
/// #100, [`crate::objects::end_duty_at_block_end`]). Ein Weckruf im
/// Folgetick (K4) setzt Untätige und Wartende neu an; wer gerade in einer
/// Interaktion steht, wird nicht geweckt, ihr Ende weckt ohnehin.
fn release_holds(world: &mut World, account: &AccountId, now: SimTime) {
    let held = match world
        .resource_mut::<Businesses>()
        .by_account
        .get_mut(account)
    {
        Some(state) => std::mem::take(&mut state.held),
        None => return,
    };
    let seed = world.resource::<WorldSeed>().0;
    let mut extension = 0u64;
    for (agent, hold) in held {
        let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
            continue;
        };
        let Some(def) = agent_role(world, entity).map(|(_, def)| def.clone()) else {
            continue;
        };
        let generated = generate_day_plan(seed, agent, hold.day, &def);
        let ceil = if now.day() == hold.day {
            minute_ceil(now)
        } else {
            MAX_WORK_END_MINUTE
        };
        let at = hold.original_end_minute.saturating_sub(1);
        let end = world.get_mut::<DayPlans>(entity).and_then(|mut plans| {
            let plan = plans.for_day_mut(hold.day)?;
            plan.set_work_end(at, hold.original_end_minute.max(ceil))?;
            let end = plan.block_at(SimTime::from_ticks(
                hold.day * SimTime::TICKS_PER_DAY + u64::from(at) * SimTime::TICKS_PER_MINUTE,
            ))?;
            let end = end.end_minute;
            plan.restore_after(&generated, end);
            Some(end)
        });
        let Some(end) = end else {
            continue;
        };
        extension += u64::from(end.saturating_sub(hold.original_end_minute));
        crate::objects::end_duty_at_block_end(world, entity, at_minute(hold.day, end));
        let interacting = world
            .get::<CurrentTask>(entity)
            .is_some_and(|t| matches!(t.phase, TaskPhase::Interacting { .. }));
        if !interacting {
            schedule_wake(world, agent, entity, now + 1);
        }
    }
    if let Some(state) = world
        .resource_mut::<Businesses>()
        .by_account
        .get_mut(account)
    {
        state.counters.extension_minutes += extension;
    }
}

/// Ein Agent ist weggezogen: Er wird nicht mehr gehalten (Entwurf 6.3, K4).
pub(crate) fn forget_held(world: &mut World, agent: AgentId) {
    if let Some(mut businesses) = world.get_resource_mut::<Businesses>() {
        for state in businesses.by_account.values_mut() {
            state.held.remove(&agent);
        }
    }
}

// ---------------------------------------------------------------------------
// Ladenschluss und Weg hinaus (Entwurf 7.2, 7.3)
// ---------------------------------------------------------------------------

/// Steht `entity` als Kundschaft am Betriebsort `here`, an dem jetzt nichts
/// Neues mehr beginnen darf (Kundenfenster aus Sicht der Anwesenden zu,
/// Entwurf 7.3)? Personal am Ort und der von Hand gesteuerte Spieler sind
/// ausgenommen, ebenso ein Handwerker mit Auftrag in dieser Betriebseinheit (Issue #54, Entwurf 7.3).
/// Hängt an der Uhr, nicht an der Phase des Fensters: `Execute` läuft vor
/// `business_tick`.
pub(crate) fn closed_for_customer(
    world: &World,
    entity: Entity,
    here: PlaceId,
    now: SimTime,
) -> bool {
    let view = &world.resource::<CustomerHoursView>().0;
    view.admits(here, now, Some(here), AccessPurpose::Activity) == Some(false)
        && !crate::player::by_hand(world, entity)
        && !agent_is_staff_at(world, entity, here)
        && !commission_in_business(world, entity, |p| same_business_unit(world, here, p))
}

/// Hat der Agent `entity` einen Auftrag (Assigned oder Underway) an einem
/// Ort, für den `in_unit` gilt (Issue #54, Entwurf 7.3)? Dann ist er dort
/// keine Kundschaft: kein Vorabbruch, kein `shop.leave`, und er hält das
/// Personal nicht. Ohne Aufträge sofort `false`.
fn commission_in_business(
    world: &World,
    entity: Entity,
    in_unit: impl Fn(PlaceId) -> bool,
) -> bool {
    world
        .get::<crate::components::Agent>(entity)
        .is_some_and(|a| crate::craft::has_commission_in(world, a.id, in_unit))
}

/// Steht `entity` als Personal auf Kundenbesuch am Betriebsort `here`, an dem
/// jetzt nichts Neues mehr beginnen darf (Issue #65, Notiz 0030)? Ein
/// Kundenbesuch ist ein Task, dessen Rahmen `AdmissionOpenOnArrival($x)` mit
/// `$x` in der Einheit von `here` trägt. Dann gilt der Vorabbruch wie für
/// Kundschaft ([`closed_for_customer`]): Sonst fände die Zielwahl am
/// Kunden-Slot nichts, und der Task bräche mit Malus ab. Pflichten,
/// `staff.meal` und andere Tasks des Personals bleiben unberührt.
pub(crate) fn staff_visit_closed(
    world: &World,
    entity: Entity,
    task: &CurrentTask,
    here: PlaceId,
    now: SimTime,
) -> bool {
    let view = &world.resource::<CustomerHoursView>().0;
    view.admits(here, now, Some(here), AccessPurpose::Activity) == Some(false)
        && !crate::player::by_hand(world, entity)
        && agent_is_staff_at(world, entity, here)
        && customer_visit_in_unit(world, task, here)
}

/// Trägt ein Rahmen von `task` `AdmissionOpenOnArrival($x)` mit `$x` in der
/// Einheit von `here`? Alle Rahmen zählen: Die Bedingung kann am Elterntask
/// hängen, während ein Untertask läuft.
fn customer_visit_in_unit(world: &World, task: &CurrentTask, here: PlaceId) -> bool {
    task.frames.iter().any(|frame| {
        task_spec(world, &frame.task_id).is_some_and(|spec| {
            spec.def.conditions.iter().any(|c| match c {
                TaskCondition::AdmissionOpenOnArrival(shop) => frame
                    .resolve(shop)
                    .and_then(|b| binding_place(world, b))
                    .is_some_and(|p| same_business_unit(world, here, p)),
                _ => false,
            })
        })
    })
}

/// Liegen `a` und `b` in derselben Betriebseinheit?
pub(crate) fn same_business_unit(world: &World, a: PlaceId, b: PlaceId) -> bool {
    let unit_of = &world.resource::<CustomerHoursView>().0.unit_of;
    unit_of.get(&a).is_some_and(|u| unit_of.get(&b) == Some(u))
}

/// Ist `place` ein Ort eines Betriebs (Schlange ohne Uhr, Entwurf 1.3, F1)?
pub(crate) fn is_business_place(world: &World, place: PlaceId) -> bool {
    world
        .resource::<CustomerHoursView>()
        .0
        .unit_of
        .contains_key(&place)
}

/// Muss `entity` den Laden verlassen (Entwurf 7.3)? Kundschaft ohne Task in
/// einer Betriebseinheit, in der jetzt nichts Neues mehr beginnen darf, nicht
/// in einer Schlange und nicht in einem Joint. Liefert den Ausgang: unter den
/// Ausgängen der Einheit mit Weg der nächste (Gleichstand: kleinste
/// `PlaceId`). Ohne Ausgang mit Weg `None` (alte Untätigkeit).
pub(crate) fn must_leave(world: &World, id: AgentId, entity: Entity) -> Option<PlaceId> {
    let here = world.get::<Location>(entity)?.place;
    let now = world.resource::<Clock>().now;
    if !closed_for_customer(world, entity, here, now)
        || world
            .resource::<crate::queues::Queues>()
            .queue_of(id)
            .is_some()
        || world.resource::<crate::joint::Joints>().contains(id)
    {
        return None;
    }
    let places = world.resource::<PlaceIndex>();
    let access = agent_access(world, entity);
    places
        .unit_exits(here)
        .into_iter()
        .filter_map(|exit| Some((places.route(here, exit, &access)?.cost_ticks, exit)))
        .min()
        .map(|(_, exit)| exit)
}

/// Objekt-ID → Ort (über den Objektindex).
fn object_place(world: &World, object: ObjectId) -> Option<PlaceId> {
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place)
}

/// Personal des Betriebs, das jetzt im Dienst ist: aus `duty` des Tages, mit
/// einem Eintrag in `held` oder einem harten Arbeitsblock im **lebenden**
/// Plan, der `now` enthält (Entwurf 7.2, W3; gemessen am Plan, nicht am Ort).
pub(crate) fn staffed_now(world: &World, account: &AccountId, now: SimTime) -> bool {
    let businesses = world.resource::<Businesses>();
    let index = &world.resource::<AgentIndex>().0;
    let Some(state) = businesses.by_account.get(account) else {
        return false;
    };
    let Some(plan) = state.days.get(&now.day()) else {
        return false;
    };
    plan.duty.keys().any(|agent| {
        state.held.contains_key(agent)
            || index
                .get(agent)
                .and_then(|&e| world.get::<DayPlans>(e))
                .is_some_and(|p| working_at(p, now))
    })
}

/// Liegt `now` in einem harten Arbeitsblock des lebenden Plans?
pub(crate) fn working_at(plans: &DayPlans, now: SimTime) -> bool {
    plans
        .block_at(now)
        .is_some_and(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
}

/// Joint an einem Objekt der Einheit, in dem `agent` Mitglied ist?
fn in_unit_joint(world: &World, spec: &BusinessSpec, agent: AgentId) -> bool {
    world
        .resource::<crate::joint::Joints>()
        .of_agent(agent)
        .and_then(|(key, _)| object_place(world, key.object))
        .is_some_and(|p| spec.places.contains(&p))
}

/// Kundschaft in der Einheit: Agenten mit `Location` an einem ihrer Orte,
/// die dort nicht Personal sind, ohne den von Hand gesteuerten Spieler
/// und ohne Handwerker mit Auftrag in der Einheit (Issue #54, Entwurf 7.3); nach `AgentId`.
fn unit_customers(world: &World, spec: &BusinessSpec) -> Vec<(AgentId, Entity)> {
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .filter(|&(&id, &e)| {
            world.get::<Location>(e).is_some_and(|l| {
                spec.places.contains(&l.place) && !agent_is_staff_at(world, e, l.place)
            }) && !crate::player::by_hand(world, e)
                && !crate::craft::has_commission_in(world, id, |p| spec.places.contains(&p))
        })
        .map(|(&id, &e)| (id, e))
        .collect()
}

// ---------------------------------------------------------------------------
// Lese-API für Report und Erwartungen (Entwurf 8, 9)
// ---------------------------------------------------------------------------

/// Ladenschlüsse des Spieltags `day`: je Betrieb und Verkaufsraum das Ende
/// jedes Kundenfensters des Tages, wie es im Zustand steht (nach einem
/// Neubau die geklemmten Werte); nach Konto, Ort und Zeit. Leer für Tage, die
/// nicht (mehr) gespeichert sind.
pub(crate) fn closings(world: &World, day: u64) -> Vec<(AccountId, PlaceId, SimTime)> {
    let mut out: Vec<_> = world
        .resource::<Businesses>()
        .by_account
        .iter()
        .filter_map(|(account, state)| Some((account, state.days.get(&day)?)))
        .flat_map(|(account, plan)| {
            plan.windows.iter().flat_map(move |(&place, windows)| {
                windows
                    .iter()
                    .map(move |w| (account.clone(), place, w.window.closes))
            })
        })
        .collect();
    out.sort();
    out
}

/// Kundschaft in der Einheit des Betriebs `account`: Agenten mit `Location`
/// an einem Ort der Einheit, die dort nicht Personal sind, ohne den von Hand
/// gesteuerten Spieler; nach `AgentId`. Leer für unbekannte Konten.
pub(crate) fn customers_in(world: &World, account: &AccountId) -> Vec<AgentId> {
    world
        .resource::<BusinessCatalog>()
        .0
        .get(account)
        .map(|spec| {
            unit_customers(world, spec)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        })
        .unwrap_or_default()
}

/// Hatte der Betrieb `account` am Spieltag `day` „heute geschlossen“: ein
/// Verkaufsraum wäre nach seinen Öffnungszeiten offen gewesen, hatte aber
/// kein Kundenfenster (Entwurf 6.2)? `None`, wenn der Tag nicht (mehr)
/// gespeichert ist.
pub(crate) fn closed_on(world: &World, account: &AccountId, day: u64) -> Option<bool> {
    let spec = world.resource::<BusinessCatalog>().0.get(account)?;
    let plan = world
        .resource::<Businesses>()
        .by_account
        .get(account)?
        .days
        .get(&day)?;
    Some(closed_today(spec, plan))
}

/// Ladenschluss am Verkaufsraum `place` des Betriebs `account` (Entwurf
/// 7.2). Kundschaft in der Einheit (nicht Personal, nicht von Hand
/// gesteuert, nach `AgentId`) bekommt „Laden schließt“: mit Task `InterruptedBy` und
/// `Aborted(ShopClosing)` (Rückgabe unbezahlter Ware über die Kompensation,
/// kein Malus), ohne Task eine Weckung im Folgetick (dann `shop.leave`).
/// Ausgenommen: wer schon `shop.leave` ausführt (K3), wer auf dem Weg hinaus
/// ist und nichts zurückzugeben hat (M4), und, solange Personal im Dienst
/// ist, wer in einer Schlange der Einheit steht oder an einem ihrer Objekte
/// in einem Joint ist (Kasse). Wen der Spieler bedient, der bezahlt immer zu Ende
/// (Notiz 0061). Liefert die Zahl der Betroffenen.
pub(crate) fn close_shop(world: &mut World, account: &AccountId, now: SimTime) -> u64 {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account).cloned() else {
        return 0;
    };
    let staffed = staffed_now(world, account, now);
    let customers = unit_customers(world, &spec);
    let mut swept = 0;
    for (id, entity) in customers {
        if crate::player::till::attends(world, id) {
            continue;
        }
        swept += u64::from(sweep(world, &spec, (id, entity), staffed, now));
    }
    swept
}

/// Kehrt `entity` aus dem geschlossenen Laden, siehe [`close_shop`]. `false`: ausgenommen.
fn sweep(
    world: &mut World,
    spec: &BusinessSpec,
    (id, entity): (AgentId, Entity),
    staffed: bool,
    now: SimTime,
) -> bool {
    let task = world.get::<CurrentTask>(entity).cloned();
    if let Some(task) = &task {
        if task.task_id == SHOP_LEAVE_TASK {
            return false;
        }
        let returns_open = task
            .compensations
            .iter()
            .any(|c| c.kind == CompensationKind::ReturnGoods && !c.discharged);
        if task.is_travelling() && !spec.places.contains(&task.place) && !returns_open {
            return false;
        }
    }
    if staffed {
        let queued = world
            .resource::<crate::queues::Queues>()
            .place_of(id)
            .is_some_and(|p| spec.places.contains(&p));
        if queued || in_unit_joint(world, spec, id) {
            return false;
        }
    }
    match task {
        Some(task) => {
            emit(
                world,
                id,
                &task,
                TaskEventKind::InterruptedBy {
                    kind: EventKind::ShopClosing,
                    priority: SHOP_CLOSING_PRIORITY,
                },
            );
            abort_task(world, id, entity, &task, AbortReason::ShopClosing);
        }
        None => schedule_wake(world, id, entity, now + 1),
    }
    true
}

/// Die Schicht des Spielers bei `account` ist um, und mit ihr seine Personalrechte. Hat der
/// Laden schon zu, hat ihn [`close_shop`] als Personal übergangen. Er geht also jetzt wie die
/// Kundschaft. Bedient er noch jemanden, bringt er das zu Ende.
pub(crate) fn shift_over(world: &mut World, account: &AccountId, id: AgentId, entity: Entity) {
    let now = world.resource::<Clock>().now;
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account).cloned() else {
        return;
    };
    let day = world.resource::<Businesses>().by_account.get(account);
    let day = day.and_then(|state| state.days.get(&now.day()));
    if day.is_some_and(|day| day.is_open(now))
        || !unit_customers(world, &spec).contains(&(id, entity))
        || in_unit_joint(world, &spec, id)
    {
        return;
    }
    let staffed = staffed_now(world, account, now);
    sweep(world, &spec, (id, entity), staffed, now);
}

/// Schritt 4: Jedes Fenster in Phase `Open` mit `closes == now` geht in
/// `Closing` (`closings += 1`), dann läuft [`close_shop`] für seinen
/// Betrieb (einmal je Betrieb, auch bei zwei Verkaufsräumen im selben Tick).
fn close_due_windows(world: &mut World, now: SimTime) -> bool {
    let mut closing: Vec<AccountId> = Vec::new();
    {
        let mut businesses = world.resource_mut::<Businesses>();
        for (account, state) in &mut businesses.by_account {
            let mut closed = 0;
            for w in state
                .days
                .values_mut()
                .flat_map(|d| d.windows.values_mut().flatten())
            {
                if w.phase == WindowPhase::Open && w.window.closes == now {
                    w.phase = WindowPhase::Closing;
                    closed += 1;
                }
            }
            if closed > 0 {
                state.counters.closings += closed;
                closing.push(account.clone());
            }
        }
    }
    for account in &closing {
        let swept = close_shop(world, account, now);
        if let Some(state) = world
            .resource_mut::<Businesses>()
            .by_account
            .get_mut(account)
        {
            state.counters.swept += swept;
        }
    }
    !closing.is_empty()
}

/// Gibt es in der Einheit noch Kundschaft zu bedienen: jemand in einer
/// Schlange an einem ihrer Orte oder Nicht-Personal in einem Joint an einem
/// ihrer Objekte (`checkout.pay` läuft noch)? Wen der Spieler bedient, der hält das
/// Personal nicht auf: Das kann beliebig lange dauern (Notiz 0066).
fn anyone_to_serve(world: &World, spec: &BusinessSpec) -> bool {
    let queues = world.resource::<crate::queues::Queues>();
    if spec.places.iter().any(|&p| queues.nonempty_at(p)) {
        return true;
    }
    let index = &world.resource::<AgentIndex>().0;
    world
        .resource::<crate::joint::Joints>()
        .iter()
        .filter_map(|(key, joint)| Some((object_place(world, key.object)?, joint)))
        .filter(|(place, _)| spec.places.contains(place))
        .any(|(place, joint)| {
            joint.members.values().any(|m| {
                index
                    .get(&m.agent)
                    .is_some_and(|&e| !agent_is_staff_at(world, e, place))
                    && !crate::player::till::attends(world, m.agent)
            })
        })
}

/// Hat der Betrieb in `place` gerade geöffnet?
pub(crate) fn open_at(world: &World, place: PlaceId, now: SimTime) -> bool {
    let directory = world.resource::<crate::economy::AccountDirectory>();
    let state = directory
        .business_by_place
        .get(&place)
        .and_then(|account| world.resource::<Businesses>().by_account.get(account));
    state
        .and_then(|s| s.days.get(&now.day()))
        .is_some_and(|day| day.is_open(now))
}

/// Schritt 7: Fenster in Phase `Closing` werden `Done`, sobald in der
/// Einheit niemand mehr zu bedienen ist; dann wird das gehaltene Personal
/// freigegeben ([`release_holds`]). Läuft während `Closing` jeden Tick;
/// der Fahrplan nennt dann jeden Tick ([`Businesses::next_event_tick`]),
/// so gleich mit und ohne Ereignissprung, auch wenn ein Eingriff außerhalb
/// des Zeitplans die letzte Kundschaft entfernt.
fn release_closing_windows(world: &mut World, now: SimTime) -> bool {
    let done: Vec<AccountId> = {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        businesses
            .by_account
            .iter()
            .filter(|(_, state)| {
                state
                    .days
                    .values()
                    .flat_map(|d| d.windows.values().flatten())
                    .any(|w| w.phase == WindowPhase::Closing)
            })
            .filter(|(account, _)| {
                catalog
                    .get(*account)
                    .is_none_or(|spec| !anyone_to_serve(world, spec))
            })
            .map(|(account, _)| account.clone())
            .collect()
    };
    for account in &done {
        if let Some(state) = world
            .resource_mut::<Businesses>()
            .by_account
            .get_mut(account)
        {
            for w in state
                .days
                .values_mut()
                .flat_map(|d| d.windows.values_mut().flatten())
            {
                if w.phase == WindowPhase::Closing {
                    w.phase = WindowPhase::Done;
                }
            }
        }
        release_holds(world, account, now);
    }
    !done.is_empty()
}

// ---------------------------------------------------------------------------
// Periodischer Takt
// ---------------------------------------------------------------------------

/// Periodisches System der Betriebe (`SimSet::Periodic`, nach den
/// Wochenzahlungen). Handelt nur an Ticks aus dem eigenen Fahrplan
/// ([`Businesses::next_event_tick`]) und an absoluten Takten, die immer
/// Haltepunkte sind; so sind voller Lauf und Ereignissprung gleich.
///
/// In dieser Reihenfolge: fällige Lieferungen (nach Fälligkeit, Betrieb,
/// Ware) samt Abholung des Leerguts, der Ruf bei Schichtbeginn, das Halten des
/// Personals ab dem letzten Einlass, der Ladenschluss (Fenster `Open` →
/// `Closing` bei `closes`), zur vollen Stunde die Getränke der Laufkundschaft
/// und die Bestellungen, an jedem 5-Minuten-Takt die Öffnungs- und
/// Ausverkauft-Minuten, die Freigabe (`Closing` → `Done`), um 23:00 die
/// Laufkundschaft und am letzten Tick des Planfensters der Bau von morgen.
/// Jeder Schritt läuft über alle Betriebe nach Konto. Am Ende schließt es die Schlangen selbst ab
/// (Lieferungen markieren Orte; `step()` verlangt abgeschlossene Schlangen).
pub fn business_tick(world: &mut World) {
    if world.resource::<BusinessCatalog>().0.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    let at_build = now == build_tick(now.day());
    let five_minutes = now.is_aligned(SimTime::NEEDS_PERIOD);
    let any_closing = |world: &World| {
        let businesses = world.resource::<Businesses>();
        (businesses.by_account.values())
            .flat_map(|s| s.days.values())
            .flat_map(|d| d.windows.values().flatten())
            .any(|w| w.phase == WindowPhase::Closing)
    };
    let due = world
        .resource::<BusinessSchedule>()
        .next
        .is_some_and(|next| now >= next);
    if !(due || at_build || five_minutes) {
        // Solange ein Fenster in `Closing` steht, ist der Fahrplan in jedem Tick
        // fällig ([`Businesses::next_event_tick`]).
        debug_assert!(!any_closing(world), "Fahrplan der Betriebe veraltet");
        return;
    }
    let closing = any_closing(world);
    crate::trace_span!("business_tick");
    let mut changed = false;
    // Fällige Lieferungen (Schritt 1).
    let arrived: Vec<PendingDelivery> = {
        let mut businesses = world.resource_mut::<Businesses>();
        let due: Vec<PendingDelivery> = businesses
            .pending
            .iter()
            .take_while(|p| p.due <= now)
            .cloned()
            .collect();
        for p in &due {
            businesses.pending.remove(p);
        }
        due
    };
    let mut supplied: BTreeSet<AccountId> = BTreeSet::new();
    for order in &arrived {
        if deliver(world, order, now) {
            supplied.insert(order.business.clone());
        }
    }
    // Jede Lieferung nimmt das Leergut mit, je Betrieb einmal.
    for account in &supplied {
        pick_up_empties(world, account, now);
    }
    changed |= !arrived.is_empty();
    // Schichtbeginne: Ruf für Anwesende (Schritt 2).
    call_on_shift_start(world, now);
    // Halten ab dem letzten Einlass (Schritt 3).
    changed |= hold_staff(world, now, five_minutes);
    // Ladenschluss je Fenster (Schritt 4).
    changed |= close_due_windows(world, now);
    // Zur vollen Stunde die Getränke der Laufkundschaft und danach die
    // Bestellungen (Schritt 5).
    if now.is_aligned(SimTime::TICKS_PER_HOUR) {
        drinks::walk_in_drinks(world, now);
        changed |= place_orders(world, now);
    }
    // Öffnungs- und Ausverkauft-Minuten (Schritt 6).
    if five_minutes {
        measure(world, now);
    }
    // Freigabe der Fenster in Phase `Closing` (Schritt 7).
    if closing || changed {
        changed |= release_closing_windows(world, now);
    }
    // Laufkundschaft um 23:00 (Schritt 8).
    if now.tick_of_day() == WALK_IN_TICK_OF_DAY {
        walk_in(world, now);
    }
    // Bau von morgen (Schritt 9); der Vortag fällt heraus.
    if at_build {
        let accounts: Vec<AccountId> = world
            .resource::<BusinessCatalog>()
            .0
            .keys()
            .cloned()
            .collect();
        let today = now.day();
        for account in &accounts {
            build_day(world, account, today + 1, now);
            if let Some(state) = world
                .resource_mut::<Businesses>()
                .by_account
                .get_mut(account)
            {
                state.days.retain(|&d, _| d >= today);
            }
        }
        changed = true;
    }
    if changed || due {
        refresh_derived(world, now + 1);
    }
    crate::queues::settle_queues(world);
}

#[cfg(test)]
mod closing_tests;
#[cfg(test)]
mod deposit_machine_tests;
#[cfg(test)]
mod deposit_tests;
#[cfg(test)]
mod stock_tests;
#[cfg(test)]
mod tests;
