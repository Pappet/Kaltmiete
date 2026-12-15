//! Die Simulation. Kennt weder Fenster noch Meshes noch Kamera
//! (Leitprinzip 1) und läuft headless schneller als Echtzeit.

pub mod ai;
pub mod components;
pub mod day_plan;
pub mod determinism;
pub mod economy;
pub mod execution;
pub mod intents;
pub mod needs;
pub mod objects;
pub mod population;
pub mod reservations;
pub mod scheduler;
pub mod world;

#[cfg(test)]
mod test_support;

pub use ai::{
    CandidateScore, CandidateTier, Decision, DecisionLog, DecisionLogging, DecisionOutcome,
    DecisionTrigger, KnownPlaces, Location, NeedTerm, Personality, PlaceIndex,
};
pub use day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_HOUR, DAY_PLAN_SPREAD_TICKS, DayPlan, DayPlanTracker,
    DayPlans, PlanBlock, Role, RoleCatalog, RoleError,
};
pub use economy::{
    Account, AccountId, Booking, BookingError, BookingPurpose, Bookings, Ledger, Party,
    StandingOrder, StandingOrders,
};
pub use execution::{
    AbortReason, CurrentTask, PlaceLocks, TaskEvent, TaskEventKind, TaskEvents, TaskPhase,
};
pub use intents::{IntentError, SimInputs};
pub use objects::{
    ActiveInteraction, InteractionContext, InteractionError, InteractionSchedule, ObjectCatalog,
    ObjectIndex, ObjectState, SmartObject,
};
pub use population::{
    GENERATED_ID_BIT, Household, HouseholdMember, Households, Identity, PopulationError,
    PopulationSummary, household_id, object_id, resident_id,
};
pub use reservations::{RESERVATION_TOLERANCE, Reservation, Reservations, SlotKey};
pub use scheduler::{LodLevel, SimLod};
pub use world::{Clock, SimSet, SimWorld, WorldSeed};
