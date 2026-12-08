//! Abstraktionsschicht für das lokale Navmesh. Simulation und Frontend kennen
//! nur diesen Trait; das Backend übersetzt intern in sein eigenes Format.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Eigener Vektortyp, damit `city_nav` nicht von Bevy/glam abhängt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TileId(pub u32);

/// Kollisionsgeometrie als Dreiecksliste (aus dem Blender-Import).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NavBuildInput {
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NavSettings {
    pub agent_radius: f32,
    pub agent_height: f32,
    pub max_step_height: f32,
    pub cell_size: f32,
}

impl Default for NavSettings {
    fn default() -> Self {
        Self {
            agent_radius: 0.3,
            agent_height: 1.8,
            max_step_height: 0.25,
            cell_size: 0.1,
        }
    }
}

/// Eigenes, serialisierbares Navmesh-Format. Der Inhalt von `payload` gehört
/// dem Backend; `version` erlaubt das Verwerfen veralteter Caches.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NavMeshData {
    pub version: u32,
    pub backend: String,
    pub payload: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct AgentShape {
    pub radius: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NavPath {
    pub points: Vec<Vec3>,
}

#[derive(Debug, Error)]
pub enum NavError {
    #[error("Navmesh-Erzeugung fehlgeschlagen: {0}")]
    Build(String),
    #[error("unbekannte Kachel {0:?}")]
    UnknownTile(TileId),
}

pub trait NavBackend: Send + Sync + 'static {
    /// Navmesh aus Kollisionsgeometrie erzeugen (Import-Schritt, offline).
    fn build(&self, input: &NavBuildInput, settings: &NavSettings)
    -> Result<NavMeshData, NavError>;
    /// Eine Raum-Kachel nach Möbeländerung neu aufbauen (Laufzeit, deterministisch).
    fn rebuild_tile(
        &self,
        mesh: &mut NavMeshData,
        tile: TileId,
        input: &NavBuildInput,
    ) -> Result<(), NavError>;
    /// Pfad innerhalb eines Navmeshs bis zu einem Zielpunkt (z. B. Portal).
    fn find_path(
        &self,
        mesh: &NavMeshData,
        from: Vec3,
        to: Vec3,
        agent: &AgentShape,
    ) -> Option<NavPath>;
    /// Nächsten begehbaren Punkt finden (für Slots, Spawnpunkte, Ladekorrekturen).
    fn nearest_walkable(&self, mesh: &NavMeshData, point: Vec3) -> Option<Vec3>;
}
