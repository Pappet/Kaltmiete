//! Navigation in zwei Ebenen (Projektplan, Kapitel „Navigation“):
//!
//! - **Ebene A:** [`PlaceGraph`] – Räume als Knoten, Türen/Treppen/Tram als Kanten.
//! - **Ebene B:** lokales Navmesh hinter dem Trait [`NavBackend`]. Das konkrete
//!   Backend kommt als Adapter-Crate `city_nav_<backend>` nach dem Spike in Phase 0.
//! - [`motion`]: Standpunkte je (Agent, Ort) und Kantenwege über den
//!   Portalpunkt, reine Geometrie für Darstellung und Simulation (M3).

mod backend;
mod graph;
pub mod motion;

pub use backend::{
    AgentShape, NavBackend, NavBuildInput, NavError, NavMeshData, NavPath, NavSettings, TileId,
    Vec3,
};
pub use graph::{
    CostSearch, EdgeKind, FLOOR_HEIGHT_METERS, PlaceEdge, PlaceGraph, Route,
    STAIR_PATH_METERS_PER_FLOOR, STAIRS_SPEED_FACTOR, WALK_TICKS_PER_METER, stairs_cost_ticks,
    stairs_path_meters, tram_cost_ticks, walk_cost_ticks,
};
