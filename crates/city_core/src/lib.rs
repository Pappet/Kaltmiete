//! Gemeinsame Grundtypen der Viertel-Simulation.
//!
//! Diese Crate ist die Basis aller anderen Crates und hängt nur von `serde`
//! und `thiserror` ab. Sie kennt weder ECS noch Rendering.

pub mod calendar;
pub mod error;
pub mod geom;
pub mod hash;
pub mod ids;
pub mod intent;
pub mod money;
pub mod rules;
pub mod time;

pub use calendar::{Season, Weekday};
pub use error::CoreError;
pub use geom::Vec3;
pub use ids::{AgentId, ContractId, HouseholdId, ItemId, ObjectId, PlaceId};
pub use intent::{Intent, IntentValueError, ItemAction, LapseGoal, RepairBy, TimeScale};
pub use money::{FlowCategory, Money};
pub use time::SimTime;
