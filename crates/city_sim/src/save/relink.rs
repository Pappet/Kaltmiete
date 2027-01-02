//! Verweise im Speicherstand auf die geladene Welt umschreiben (Notiz 0051).
//!
//! Orte stehen als Nummer im Stand, und die Nummer verschiebt sich mit jedem
//! neuen Raum; [`Entity`] steht gar nicht darin. [`Relink`] geht durch den ganzen
//! Zustand und setzt beides neu.
//!
//! Jeder Typ zählt hier **alle** seine Felder auf, auch die ohne Verweis, und
//! nie mit `..`. Ein neues Feld hält so den Compiler an: Trage es ein, dann
//! entscheidet sein Typ, ob etwas umzuschreiben ist.

use super::{
    SavedAgent, SavedContracts, SavedCraft, SavedDefects, SavedItems, SavedObject, SimState,
};
use crate::ai::{KnownPlaces, Location, Personality, VisitedPlaces};
use crate::body::{Body, LegPath};
use crate::business::{
    BusinessCounters, BusinessDay, BusinessState, Businesses, DepositCounters, Hold,
    PendingDelivery, Stint, SubstituteCounters, Substitutes, WindowPhase, WindowState,
};
use crate::climate::ClimateExposure;
use crate::components::Needs;
use crate::craft::{CraftCounters, Job, JobId, JobOrigin, JobPrice, JobStatus};
use crate::day_plan::{BlockHardness, BlockKind, DayPlan, DayPlans, PlanBlock, Role};
use crate::departure::{Departure, DepartureLeg, Departures};
use crate::economy::{AccountId, BenefitStats, Ledger, Party, StandingOrder, StandingOrders};
use crate::events::{Call, CallKey, EventKind, Inbox, Interrupted, SimEvent};
use crate::execution::{AbortReason, CurrentTask, PlaceLocks, TaskPhase};
use crate::goods::{
    CarrySlot, Claim, CreateReason, DepartReason, GoodsCounters, Item, ItemClaims, ItemLocation,
    ItemStatus, LoosePose, ReturnCause,
};
use crate::household::{
    Chore, ChoreCounters, ChoreStatus, DayCover, ExpireReason, HouseholdChores, HouseholdDay,
    TaskOrigin,
};
use crate::intents::{IntentQueue, PlayerCommand, PlayerPose, SimInputs};
use crate::joint::{Joint, JointKey, JointMember};
use crate::maintenance::{Defect, DefectCounters, DefectId, DefectReport, FailureOrigin, UnitKey};
use crate::needs::{ModifierSource, NeedModifiers, RateModifier};
use crate::objects::ActiveInteraction;
use crate::player::autopilot::Autopilot;
use crate::player::gig::CrateGig;
use crate::player::job::{Employment, Post, Record, Shift};
use crate::player::lamp::HandLamp;
use crate::player::till::{Serving, Till};
use crate::player::{
    ActiveLapse, Applicant, ApplicantMember, Bill, Estate, GigBoard, GigKind, HandLamps, House,
    Letting, Listing, Lodging, Mailbox, Message, MessageKind, OpenDoors, PlayerActivity, Promise,
};
use crate::population::{Household, HouseholdMember, Households, Identity};
use crate::queues::{QueueMember, QueueState};
use crate::rent::{
    Charge, Contract, ContractStats, ContractStatus, DunningStage, EndCause, RentCounters,
};
use crate::reservations::{Reservation, ReservationKey, SlotKey};
use crate::satisfaction::{Satisfaction, TenantSatisfaction};
use crate::scheduler::{LodLevel, SimLod, WakeStats};
use crate::status::{ActiveStatus, SickLeave, StatusEffects, StatusSource, TriggerProgress};
use crate::tasks::{
    Binding, CompensationKind, RegisteredCompensation, StepTarget, TaskFrame, TaskPenalties,
};
use bevy_ecs::prelude::Entity;
use city_content::{CustomerWindow, ExecutionMode, Gender, HouseholdKind, StateValue};
use city_core::{
    AgentId, ContractId, HouseholdId, Intent, ItemId, Money, ObjectId, PlaceId, SimTime, TimeScale,
    Vec3, Weekday,
};
use city_nav::TileId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Übersetzung der Verweise und was sich nicht übersetzen ließ.
#[derive(Default)]
pub(super) struct Links {
    /// Ort im Stand → Ort in der geladenen Welt.
    pub places: BTreeMap<PlaceId, PlaceId>,
    pub objects: BTreeMap<ObjectId, Entity>,
    /// Orte, die der Stand nennt und der Content nicht mehr kennt.
    pub lost_places: BTreeSet<PlaceId>,
    /// Objekte, die eine laufende Aktion nennt und der Stand nicht enthält.
    pub lost_objects: BTreeSet<ObjectId>,
}

impl Links {
    /// `ObjectId::NONE` hat keine und gilt nur mit einem Gegenstand (lose oder
    /// getragen) als Ziel.
    fn entity(&mut self, object: ObjectId, item: Option<ItemId>) -> Entity {
        if object == ObjectId::NONE && item.is_some() {
            return Entity::PLACEHOLDER;
        }
        match self.objects.get(&object) {
            Some(&entity) => entity,
            None => {
                self.lost_objects.insert(object);
                Entity::PLACEHOLDER
            }
        }
    }
}

/// Setzt alle Verweise in einem Wert neu.
pub(super) trait Relink {
    fn relink(&mut self, links: &mut Links);
}

impl Relink for PlaceId {
    fn relink(&mut self, links: &mut Links) {
        // Platzhalter eines Tasks ohne Ort (Agent ohne `Location`).
        if self.raw() == u32::MAX {
            return;
        }
        match links.places.get(self) {
            Some(&place) => *self = place,
            None => {
                links.lost_places.insert(*self);
            }
        }
    }
}

impl<T: Relink> Relink for Option<T> {
    fn relink(&mut self, links: &mut Links) {
        if let Some(value) = self {
            value.relink(links);
        }
    }
}

impl<T: Relink> Relink for Vec<T> {
    fn relink(&mut self, links: &mut Links) {
        for value in self {
            value.relink(links);
        }
    }
}

impl<T: Relink> Relink for VecDeque<T> {
    fn relink(&mut self, links: &mut Links) {
        for value in self {
            value.relink(links);
        }
    }
}

impl<T: Relink, const N: usize> Relink for [T; N] {
    fn relink(&mut self, links: &mut Links) {
        for value in self {
            value.relink(links);
        }
    }
}

impl<T: Relink + Ord> Relink for BTreeSet<T> {
    fn relink(&mut self, links: &mut Links) {
        let relinked = std::mem::take(self).into_iter().map(|mut value| {
            value.relink(links);
            value
        });
        *self = relinked.collect();
    }
}

impl<K: Relink + Ord, V: Relink> Relink for BTreeMap<K, V> {
    fn relink(&mut self, links: &mut Links) {
        let relinked = std::mem::take(self)
            .into_iter()
            .map(|(mut key, mut value)| {
                key.relink(links);
                value.relink(links);
                (key, value)
            });
        *self = relinked.collect();
    }
}

impl<A: Relink, B: Relink> Relink for (A, B) {
    fn relink(&mut self, links: &mut Links) {
        self.0.relink(links);
        self.1.relink(links);
    }
}

/// Werte ohne Verweis.
macro_rules! plain {
    ($($ty:ty),* $(,)?) => {$(
        impl Relink for $ty {
            fn relink(&mut self, _: &mut Links) {}
        }
    )*};
}

plain!(
    bool,
    u8,
    u16,
    u32,
    u64,
    i32,
    f32,
    String,
    SimTime,
    Money,
    Vec3,
    TimeScale,
    Weekday,
    Intent,
    AgentId,
    ContractId,
    HouseholdId,
    ItemId,
    ObjectId,
    JobId,
    DefectId,
    UnitKey,
    StateValue,
    Gender,
    ExecutionMode,
    HouseholdKind,
    LodLevel,
    GigKind,
    BlockKind,
    BlockHardness,
    EventKind,
    AbortReason,
    CarrySlot,
    LoosePose,
    CreateReason,
    DepartReason,
    TaskOrigin,
    ExpireReason,
    FailureOrigin,
    ModifierSource,
    CompensationKind,
    WindowPhase,
    DunningStage,
    EndCause,
);
// Private Felder; beide nennen nur Ticks, Intents, Konten und Beträge.
plain!(IntentQueue, Ledger);
// Kacheln und Slots gelten nur mit derselben Nav-Geometrie; `super::keep_bodies`
// prüft sie.
plain!(TileId);

/// Strukturen mit allen Feldern.
macro_rules! relink {
    ($($ty:ident { $($field:ident),* $(,)? })*) => {$(
        impl Relink for $ty {
            fn relink(&mut self, links: &mut Links) {
                let $ty { $($field),* } = self;
                $($field.relink(links);)*
            }
        }
    )*};
}

/// Strukturen um genau einen Wert.
macro_rules! relink_inner {
    ($($ty:ident),* $(,)?) => {$(
        impl Relink for $ty {
            fn relink(&mut self, links: &mut Links) {
                let $ty(inner) = self;
                inner.relink(links);
            }
        }
    )*};
}

relink_inner!(
    Departures,
    HandLamps,
    HouseholdMember,
    Households,
    Inbox,
    ItemClaims,
    NeedModifiers,
    OpenDoors,
    PlaceLocks,
    Satisfaction,
    StandingOrders,
    TaskPenalties,
);

relink! {
    // Der ganze Speicherstand. `places`, `objects` und `temps` hat `super::fill`
    // vorher herausgenommen.
    SimState {
        now, seed, districts, places, nav, definitions, intents, inputs, wakes, wake_counter,
        place_locks, reservations, claims, queues, joints, calls, households, chores, ledger,
        standing_orders, benefits, contracts, departures, satisfaction, mailbox, lapse, gigs, lodging, estate, letting, hand_lamps, open_doors, items, businesses, defects, craft, outside_temp,
        temps, agents, objects,
    }
    SavedObject { id, type_id, place, values, occupied_slots, condition_milli, wear_rng_pos }
    SavedAgent {
        id, needs, lod, rng_pos, wake_stats, personality, player, activity, autopilot, till, employment, role, plans, location,
        known, visited, identity, household, task, active, penalties, inbox, interrupted, modifiers, exposure,
        status, sick_leave, body,
    }
    SavedItems { posts, last_id, counters }
    SavedDefects { open, closed, next_id, counters, with_reporter, unreported }
    SavedContracts { active, ended, counters }
    SavedCraft { active, next_id, counters, staff, shop }
    // Agent
    Needs { values, updated_at }
    SimLod { level, next_wake }
    WakeStats { wakes, last_order }
    Personality { sociability, conscientiousness, activity, thrift, curiosity }
    Role { role_id, workplace }
    DayPlans { current, next }
    DayPlan { day, weekday, blocks }
    PlanBlock { kind, hardness, start_minute, end_minute, allowed_tags }
    Location { place }
    Identity { first_name, last_name, gender, age }
    HandLamp { on, users }
    ClimateExposure { cold_ticks, cool_awake_ticks }
    RateModifier { factor, extra_per_hour }
    StatusEffects { active, progress }
    ActiveStatus { intensity, remaining, since, source, sick_note, asleep }
    TriggerProgress { ticks, sampled }
    SickLeave { days }
    Body { pos_mm, yaw_cdeg, tile, at_slot, leg }
    Departure { identity, role_id, place, leg, until, body }
    DepartureLeg { next, arrival, exit }
    LegPath { depart, arrive, points_mm, cum_len_mm, tiles, end_tile, end_slot }
    // Laufender Task
    CurrentTask {
        task_id, target, place, step, phase, started_at, expected_end, planned_route_ticks,
        is_staff, avoided, frames, compensations, deadline,
    }
    TaskFrame { task_id, index, alternatives, bindings }
    RegisteredCompensation { kind, target, step, discharged }
    // Ereignisse
    CallKey { object, interaction }
    SimEvent { kind, priority, raised_at, object, interaction, slot }
    Interrupted { event, resume_task, resume_bindings }
    Call { kind, place, slot, queue, recipient, raised_at, priority, declined }
    // Reservierungen, Schlangen, Joints
    SlotKey { object, slot }
    Reservation { key, eta, expires_at }
    Claim { items, from }
    QueueMember { agent, joined_at, patience_until }
    QueueState { place, serves, members }
    JointKey { object, interaction }
    JointMember { agent, mode, joined_at }
    Joint { members, opened_at, ends_at }
    // Eingaben
    SimInputs { time_scale, player_pose, focus, pending_choices, last_intent_tick, autopilot }
    PlayerPose { position, yaw, pitch }
    PlayerActivity { last, pose }
    Autopilot { since }
    Till { granted, on_duty, serving, at }
    Serving { since, auto_end, active }
    Employment { post, records }
    Post { business, first_day, shift }
    Shift { start, end, since, worked, served, quality }
    Record { owed, warnings, rehire_at }
    Mailbox { messages, next_id }
    ActiveLapse { since, until, next_message, critical, task, shift }
    GigBoard { day, crates, repair, taken, passed }
    Lodging { last_home, fee_due }
    Estate { listed, house, bills }
    Bill { object, type_id, place, amount, open, fee, issued, due }
    Letting { listings, last_number }
    Listing { since, applicants, promise }
    Promise { applicant, moves_in_at }
    Applicant { number, applied, until, savings, members }
    ApplicantMember { role, identity }
    House {
        building, owner, seller, since, weekly_rate, weekly_tax, debt, open_rates, open_tax,
        overdue_since, own_repair, seen,
    }
    CrateGig { pallet, rack }
    Message { id, at, kind, read }
    // Haushalte und Geld
    Household { id, district, unit, home, members }
    StandingOrder { from, to, amount }
    BenefitStats { recipients, housing }
    // Mietverträge
    Contract {
        id, unit, tenant, landlord, cold_rent, utilities, deposit, start, housing_benefit, status,
        arrears, overdue_since, dunning, last_charge, paid_until, stats, ended,
    }
    Charge { due, cold, reduction, utilities }
    ContractStats {
        charges, on_time, late, charged, paid, fees, utilities_paid, from_deposit, written_off,
    }
    RentCounters { utilities_unpaid, reminders, second_reminders, terminations, settled }
    TenantSatisfaction { value_milli, low_days, cool_seen }
    HouseholdChores { days, counters }
    HouseholdDay { day, current, tried, excluded, done, unreliable, cover }
    Chore { kind, origin, status, since, target, reassigned }
    DayCover { kind, days, full_rate_days, wait }
    ChoreCounters {
        assigned, opened, done, reassigned, duplicate, expired, food_bank_portions,
    }
    // Waren
    Item { good, qty, owner, status, location }
    GoodsCounters { created, consumed, departed, sold, revenue, returned }
    // Betriebe
    Businesses { by_account, pending, suspended, substitutes }
    Substitutes { active, vacant, counters }
    Stint { business, role, start, end, covers, since, worked, left }
    SubstituteCounters { shifts, wages }
    BusinessState { days, held, counters }
    BusinessDay { day, windows, duty, open_minutes, walk_in_done }
    WindowState { window, phase }
    CustomerWindow { opens, last_entry, closes }
    Hold { day, original_end_minute }
    PendingDelivery { due, business, good, qty, ordered_at }
    BusinessCounters {
        closings, closed_days, delivered, produced, deliveries, purchase_cost, sold_out_minutes,
        open_minutes, walk_in_units, walk_in_revenue, swept, extension_minutes,
        deposit,
    }
    DepositCounters {
        initial, paid, collected, accepted, paid_out, picked_up, refunded, returned_units,
        full_minutes,
    }
    // Instandhaltung
    Defect {
        id, object, type_id, place, unit, owner, origin, failed_at, report, fixed_at, job,
        retry_at,
    }
    DefectReport { reported_at, reporter, household, deadline }
    DefectCounters {
        failures, reports, fixes, reported_fixes, reaction_ticks, reaction_max_ticks,
        deferred_for_funds,
    }
    Job {
        id, district, object, type_id, place, unit, payer, origin, defect, ordered_at,
        quoted_start, price, status, attempts,
    }
    JobPrice { call_out, labor, material }
    CraftCounters {
        ordered, done, cancelled, call_outs, requeued, requeued_unreachable, assign_expired,
        gave_up, stale_cancelled, quoted_wait_ticks, cost_by_payer, unpaid, call_out_unpaid,
    }
}

impl Relink for KnownPlaces {
    fn relink(&mut self, links: &mut Links) {
        let Self {
            home,
            recent,
            permanent,
        } = self;
        home.relink(links);
        recent.relink(links);
        permanent.relink(links);
        // Nach `PlaceId` sortiert, `recent` dagegen nach Alter.
        permanent.sort_unstable();
    }
}

impl Relink for VisitedPlaces {
    /// Ein Ort, den der Content nicht mehr kennt, fällt weg: Eine vergessene
    /// Zone verhindert das Laden nicht.
    fn relink(&mut self, links: &mut Links) {
        let Self(visits) = self;
        *visits = std::mem::take(visits)
            .into_iter()
            .filter_map(|(place, at)| Some((*links.places.get(&place)?, at)))
            .collect();
    }
}

impl Relink for StepTarget {
    fn relink(&mut self, links: &mut Links) {
        let Self {
            object_id,
            object_entity,
            interaction_id: _,
            slot: _,
            item,
        } = self;
        *object_entity = links.entity(*object_id, *item);
    }
}

impl Relink for ActiveInteraction {
    fn relink(&mut self, links: &mut Links) {
        let Self {
            object_id,
            object_entity,
            interaction_id: _,
            slot: _,
            item,
            started_at: _,
            ends_at: _,
            quality: _,
        } = self;
        *object_entity = links.entity(*object_id, *item);
    }
}

// Aufzählungen mit Inhalt: jede Variante mit allen Feldern.

impl Relink for TaskPhase {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Travelling {
                next,
                leg_arrival: _,
                remaining,
            } => {
                next.relink(links);
                remaining.relink(links);
            }
            Self::Interacting { ends_at: _ }
            | Self::Waiting { until: _ }
            | Self::AwaitingPartners { until: _ }
            | Self::Queued { queue: _, until: _ } => {}
        }
    }
}

impl Relink for Binding {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Place(place) => place.relink(links),
            Self::Object(ObjectId(_)) | Self::Item(ItemId(_)) => {}
        }
    }
}

impl Relink for PlayerCommand {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Choose {
                object: _,
                interaction: _,
            }
            | Self::Automate
            | Self::Abort
            | Self::Complete {
                quality: _,
                elapsed: _,
            }
            | Self::ReportDefect {
                object: ObjectId(_),
            }
            | Self::PayArrears { amount: Money(_) }
            | Self::PayBill { bill: _ }
            | Self::DecideRepair {
                object: ObjectId(_),
                by: _,
            }
            | Self::AdvertiseFlat { unit: _, on: _ }
            | Self::AnswerApplicant {
                applicant: _,
                accept: _,
            }
            | Self::UseItem {
                item: ItemId(_),
                action: _,
            } => {}
        }
    }
}

impl Relink for MessageKind {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::SocialBenefit { amount: Money(_) }
            | Self::Rent {
                contract: ContractId(_),
                charged: Money(_),
                paid: Money(_),
                arrears: Money(_),
            }
            | Self::Reminder {
                contract: ContractId(_),
                arrears: Money(_),
                next: _,
            }
            | Self::SecondReminder {
                contract: ContractId(_),
                arrears: Money(_),
                fee: Money(_),
                next: _,
            }
            | Self::Termination {
                contract: ContractId(_),
                arrears: Money(_),
                eviction_at: _,
            }
            | Self::Eviction {
                contract: ContractId(_),
                arrears: Money(_),
                refund: Money(_),
            }
            | Self::HouseOffer {
                building: _,
                price: Money(_),
                due_now: Money(_),
                weekly_rate: Money(_),
                weekly_rent: Money(_),
            }
            | Self::HouseBought {
                building: _,
                debt: Money(_),
                weekly_rate: Money(_),
                weekly_tax: Money(_),
            }
            | Self::HouseRateOpen {
                building: _,
                open: Money(_),
                back_at: _,
            }
            | Self::HouseLost { building: _ }
            | Self::HouseTaxOpen {
                building: _,
                open: Money(_),
            }
            | Self::HousePaidOff { building: _ }
            | Self::HouseDefect {
                defect: DefectId(_),
                object: ObjectId(_),
                type_id: _,
                place: PlaceId(_),
            }
            | Self::HouseRepaired {
                defect: DefectId(_),
                object: ObjectId(_),
                type_id: _,
                place: PlaceId(_),
            }
            | Self::Applications { unit: _, count: _ }
            | Self::TenantMovedIn {
                contract: ContractId(_),
                unit: _,
                tenant: _,
                deposit: Money(_),
                rent: Money(_),
            }
            | Self::TenantCancelled { unit: _, tenant: _ }
            | Self::RepairBill {
                job: JobId(_),
                type_id: _,
                place: PlaceId(_),
                amount: Money(_),
                due: SimTime(_),
            }
            | Self::BillOverdue {
                job: JobId(_),
                type_id: _,
                place: PlaceId(_),
                open: Money(_),
                fee: Money(_),
            }
            | Self::RentReduced {
                contract: ContractId(_),
                unit: _,
                defect: DefectId(_),
                type_id: _,
                amount: Money(_),
            }
            | Self::TenantUnhappy {
                contract: ContractId(_),
                unit: _,
                notice_at: SimTime(_),
            }
            | Self::TenantLeaves {
                contract: ContractId(_),
                unit: _,
                moves_out_at: SimTime(_),
                cause: _,
            }
            | Self::TenantMovedOut {
                contract: ContractId(_),
                unit: _,
                cause: _,
                from_deposit: Money(_),
                refund: Money(_),
                written_off: Money(_),
            }
            | Self::BenefitCut {
                amount: Money(_),
                from_house: Money(_),
            }
            | Self::Stored {
                count: _,
                fee: Money(_),
            }
            | Self::MovedIn {
                contract: ContractId(_),
                deposit: Money(_),
                rent: Money(_),
            }
            | Self::Reinstated {
                contract: ContractId(_),
            }
            | Self::Defect {
                defect: DefectId(_),
                object: ObjectId(_),
                type_id: _,
            }
            | Self::Repair {
                defect: DefectId(_),
                object: ObjectId(_),
                type_id: _,
            } => {}
            Self::Hired { business, first: _ }
            | Self::Wage {
                business,
                amount: Money(_),
            }
            | Self::Warning {
                business,
                count: _,
                limit: _,
            }
            | Self::Dismissal {
                business,
                rehire_at: _,
            } => business.relink(links),
            Self::GigCrates {
                shop: place,
                count: _,
                until: _,
            }
            | Self::GigRepair {
                place,
                type_id: _,
                until: _,
            }
            | Self::GigShift {
                shop: place,
                start: _,
                end: _,
            } => place.relink(links),
        }
    }
}

impl Relink for AccountId {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Household(HouseholdId(_)) | Self::Person(AgentId(_)) => {}
            Self::Business(_) | Self::Owner(_) | Self::RentDeposit(ContractId(_)) => {}
        }
    }
}

impl Relink for ContractStatus {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Active
            | Self::Terminated {
                at: _,
                eviction_at: _,
            }
            | Self::NoticeByTenant {
                at: _,
                moves_out_at: _,
            } => {}
        }
    }
}

impl Relink for Party {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Account(account) => account.relink(links),
            Self::OutsideWorld(_) => {}
        }
    }
}

impl Relink for ReservationKey {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Slot(slot) => slot.relink(links),
            Self::Item(ItemId(_)) => {}
        }
    }
}

impl Relink for ItemLocation {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Loose {
                room,
                pose: _,
                since: _,
            } => room.relink(links),
            Self::Carried { agent: _, slot: _ } | Self::InObject { object: _ } => {}
        }
    }
}

impl Relink for ItemStatus {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Owned | Self::Unpaid { display: _ } => {}
        }
    }
}

impl Relink for ReturnCause {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Aborted(_) | Self::AgentRemoved | Self::TaskEnded => {}
        }
    }
}

impl Relink for ChoreStatus {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Open { until: _ }
            | Self::Assigned {
                agent: _,
                from: _,
                deadline: _,
            }
            | Self::InProgress { agent: _, since: _ }
            | Self::Done { agent: _, at: _ }
            | Self::Expired { at: _, reason: _ } => {}
        }
    }
}

impl Relink for StatusSource {
    fn relink(&mut self, links: &mut Links) {
        match self {
            Self::Cold(place) => place.relink(links),
            Self::LowNeed
            | Self::Interaction(ObjectId(_))
            | Self::Test
            | Self::Start
            | Self::Alcohol => {}
        }
    }
}

impl Relink for JobOrigin {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::OwnerPolicy | Self::Task(_) => {}
        }
    }
}

impl Relink for JobStatus {
    fn relink(&mut self, _: &mut Links) {
        match self {
            Self::Queued
            | Self::Assigned { agent: _, at: _ }
            | Self::Underway { agent: _, since: _ } => {}
        }
    }
}
