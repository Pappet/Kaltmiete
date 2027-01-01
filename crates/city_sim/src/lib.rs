//! Die Simulation. Kennt weder Fenster noch Meshes noch Kamera
//! (Leitprinzip 1) und läuft headless schneller als Echtzeit.
//!
//! Feature `trace` (Profiling, Issue #42): Spans pro System über
//! `bevy_ecs/trace` und [`trace_span!`] für Abschnitte großer Systeme. Ohne
//! das Feature entfällt beides vollständig, ohne Abhängigkeit und ohne
//! Laufzeitkosten.

/// Öffnet einen Profiling-Span bis zum Ende des umgebenden Blocks. Nur mit
/// Feature `trace`; sonst wird das Makro zu nichts.
#[cfg(feature = "trace")]
macro_rules! trace_span {
    ($name:literal) => {
        let _trace_span = ::tracing::info_span!($name).entered();
    };
}

#[cfg(not(feature = "trace"))]
macro_rules! trace_span {
    ($name:literal) => {};
}

pub(crate) use trace_span;

pub mod access;
pub mod ai;
pub mod body;
pub mod business;
pub mod choice;
pub mod cleaning;
pub mod climate;
pub mod components;
pub mod craft;
pub mod day_plan;
pub mod departure;
pub mod determinism;
pub mod economy;
pub mod events;
pub mod execution;
pub mod goods;
pub mod household;
pub mod intents;
pub mod item_actions;
pub mod joint;
pub mod maintenance;
pub mod nav;
pub mod needs;
pub mod objects;
pub mod pastime;
pub mod player;
pub mod population;
pub mod queues;
pub mod rent;
pub mod reservations;
pub mod satisfaction;
pub mod save;
pub mod scheduler;
pub mod status;
pub mod tasks;
pub mod world;

#[cfg(test)]
mod collector_tests;
#[cfg(test)]
mod test_support;

pub use ai::{
    CandidateScore, CandidateTier, Decision, DecisionLog, DecisionLogging, DecisionOutcome,
    DecisionRules, DecisionTrigger, KnownPlaces, Location, NeedTerm, Personality, PlaceIndex,
    VisitedPlaces,
};
pub use body::{Body, LegPath};
pub use business::CustomerHoursView;
pub use climate::{ClimateExposure, ClimateRules, PlaceClimate, RoomClimate};
pub use day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_HOUR, DAY_PLAN_SPREAD_TICKS, DayPlan, DayPlanTracker,
    DayPlans, PlanBlock, Role, RoleCatalog, RoleError,
};
pub use departure::{Departure, DepartureLeg, Departures};
pub use economy::{
    Account, AccountId, BenefitStats, Booking, BookingError, BookingPurpose, Bookings, Ledger,
    Party, StandingOrder, StandingOrders,
};
pub use events::EventKind;
pub use execution::{
    AbortReason, CurrentTask, PlaceLocks, TaskEvent, TaskEventKind, TaskEvents, TaskPhase,
};
pub use goods::{
    Applied, BusinessStaff, CarryCapacity, CarrySlot, CreateReason, DepartReason, GoodsCatalog,
    GoodsCounters, GoodsRules, Item, ItemChange, ItemError, ItemLocation, ItemStatus, Items,
    LoosePose, ReturnCause,
};
pub use household::{
    Chore, ChoreCounters, ChoreRules, ChoreStatus, EligibilityRules, ExpireReason, HouseholdChores,
    HouseholdDay, ShelterNeeds, TaskOrigin, home_lacking,
};
pub use intents::{IntentError, SimInputs};
pub use joint::{Joint, JointKey, JointMember, Joints, QueueRules};
pub use nav::{
    LATE_TICKS, LOD0_BUDGET, LOD0_RADIUS_MM, LOD0_RELEASE_MM, LegEnd, LodError, LodStats,
    NavSetupError, NavStats, Stuck, StuckKind,
};
pub use needs::{ModifierSource, NeedModifiers, RateModifier};
pub use objects::{
    ActiveInteraction, InteractionContext, InteractionError, InteractionSchedule, ObjectCatalog,
    ObjectIndex, ObjectState, SmartObject,
};
pub use population::{
    GENERATED_ID_BIT, Household, HouseholdMember, Households, Identity, PopulationError,
    PopulationSummary, contract_id, household_id, object_id, resident_id,
};
pub use queues::{QueueMember, QueueState, Queues};
pub use rent::{
    Charge, Contract, ContractStats, ContractStatus, Contracts, DunningStage, EndCause,
    RentCounters, RentEvent, RentEventKind, RentEvents, RentRules,
};
pub use reservations::{RESERVATION_TOLERANCE, Reservation, ReservationKey, Reservations, SlotKey};
pub use save::{Correction, LoadReport, RestoreError, SimState, autosave_tick};
pub use scheduler::{LodLevel, SimLod};
pub use status::{
    ActiveStatus, SickLeave, StatusCatalog, StatusEffects, StatusEvent, StatusEventKind,
    StatusEvents, StatusSource, TriggerProgress,
};
pub use tasks::{
    ABORT_PENALTY, Binding, CompensationKind, RegisteredCompensation, StepTarget, TaskCatalog,
    TaskFrame, TaskPenalties, TaskSpec,
};
pub use world::{Clock, SimSet, SimWorld, WorldSeed};
