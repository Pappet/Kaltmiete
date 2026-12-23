//! Navigation in zwei Ebenen (Projektplan, Kapitel „Navigation“):
//!
//! - **Ebene A:** [`PlaceGraph`] – Räume als Knoten, Türen/Treppen/Tram als Kanten.
//! - **Ebene B:** lokales Navmesh hinter dem Trait [`NavBackend`]. Das Backend im
//!   MVP ist die Crate `city_nav_grid` (Raster je Ort, Notiz 0036); weitere Backends
//!   kommen als Adapter-Crate `city_nav_<backend>`.
//! - [`motion`]: Standpunkte je (Agent, Ort) und Kantenwege über den
//!   Portalpunkt, reine Geometrie für Darstellung und Simulation (M3).
//! - [`geometry`]: Nav-Geometrie eines Viertels in ganzen mm für Körperwege in
//!   LOD 0 (3.4), nur Daten.

mod backend;
pub mod geometry;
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
