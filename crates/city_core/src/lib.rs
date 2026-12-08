//! Gemeinsame Grundtypen der Viertel-Simulation.
//!
//! Diese Crate ist die Basis aller anderen Crates und hängt nur von `serde`
//! und `thiserror` ab. Sie kennt weder ECS noch Rendering.

pub mod calendar;
pub mod error;
pub mod ids;
pub mod rules;
pub mod time;

pub use calendar::{Season, Weekday};
pub use error::CoreError;
pub use ids::{AgentId, ContractId, HouseholdId, ObjectId, PlaceId};
pub use time::SimTime;
