//! Zentrale ECS-Komponenten (Auszug; siehe Projektplan, „Zentrale ECS-Komponenten“).

use bevy_ecs::prelude::*;
use city_core::AgentId;
use std::collections::BTreeMap;

/// Person mit stabiler ID.
#[derive(Component, Clone, Debug)]
pub struct Agent {
    pub id: AgentId,
}

/// Bedürfniswerte 0–100, nach Bedürfnis-ID sortiert.
#[derive(Component, Clone, Debug, Default)]
pub struct Needs {
    pub values: BTreeMap<String, f32>,
}

/// Markiert den Spieler-Agenten. Bewegung und aktive Interaktionen kommen als Intents.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PlayerControlled;
