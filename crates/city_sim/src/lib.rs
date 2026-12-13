//! Die Simulation. Kennt weder Fenster noch Meshes noch Kamera
//! (Leitprinzip 1) und läuft headless schneller als Echtzeit.

pub mod components;
pub mod determinism;
pub mod needs;
pub mod objects;
pub mod world;

pub use objects::{ActiveInteraction, InteractionError, ObjectCatalog, ObjectState, SmartObject};
pub use world::{Clock, SimWorld, WorldSeed};
