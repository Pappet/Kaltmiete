//! Die Simulation. Kennt weder Fenster noch Meshes noch Kamera
//! (Leitprinzip 1) und läuft headless schneller als Echtzeit.

pub mod components;
pub mod day_plan;
pub mod determinism;
pub mod needs;
pub mod world;

pub use day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_HOUR, DAY_PLAN_SPREAD_TICKS, DayPlan, PlanBlock, Role,
    RoleCatalog,
};
pub use world::{Clock, SimWorld, WorldSeed};
