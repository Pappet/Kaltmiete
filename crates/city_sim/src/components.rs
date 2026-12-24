//! Zentrale ECS-Komponenten (Auszug; siehe Projektplan, „Zentrale ECS-Komponenten“).

use bevy_ecs::prelude::*;
use city_core::{AgentId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Person mit stabiler ID.
#[derive(Component, Clone, Debug)]
pub struct Agent {
    pub id: AgentId,
}

/// Bedürfniswerte 0–100, nach Bedürfnis-ID sortiert, gültig zum Zeitpunkt
/// `updated_at`. Spätere Werte liefert `needs::needs_at` (analytische
/// Fortschreibung, siehe `needs`).
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Needs {
    pub values: BTreeMap<String, f32>,
    pub updated_at: SimTime,
}

/// Markiert den Spieler-Agenten. Bewegung und aktive Interaktionen kommen als Intents.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PlayerControlled;
