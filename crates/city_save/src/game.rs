//! Ein Spielstand: Aufbau des Contents und Zustand der Simulation.

use crate::{SaveError, SaveHeader, read_save, write_save};
use city_core::SimTime;
use city_sim::{SimState, SimWorld, autosave_tick};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// Was den geladenen Content zu dem dieses Spiels macht.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// Das ganze Szenario als JSON-Wert, mit den Werten der Kommandozeile. Ohne
    /// Intents, wie im Protokoll: Die anstehenden stehen im Zustand.
    pub scenario: serde_json::Value,
    /// Lokale Navigation (`off`, `grid`).
    pub nav: String,
    /// Name des Spiels aus der Ansicht (Notiz 0074). Läufe ohne Ansicht haben keinen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Wo der Spieler in der Ansicht steht und wohin er sieht (Notiz 0074). Die Pose im Zustand
/// kann davon abweichen: Über 1× und im Autopilot sendet die Ansicht keine.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// Fuß (Meter, Welt).
    pub foot: [f32; 3],
    /// Wie in `Intent::PlayerPose` (Grad).
    pub yaw: f32,
    pub pitch: f32,
}

/// Inhalt eines Speicherstands neben dem Kopf.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedGame {
    pub setup: Setup,
    pub state: SimState,
    /// Nur aus der Ansicht.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
}

/// Erster Autosave nach `now`.
pub fn next_autosave(now: SimTime) -> SimTime {
    let today = autosave_tick(now.day());
    if now < today {
        today
    } else {
        autosave_tick(now.day() + 1)
    }
}

impl SavedGame {
    /// Hält `sim` zwischen zwei Ticks fest.
    pub fn capture(
        sim: &mut SimWorld,
        setup: Setup,
        content_checksum: u64,
    ) -> (SaveHeader, SavedGame) {
        let header = SaveHeader {
            game_version: env!("CARGO_PKG_VERSION").into(),
            seed: sim.seed(),
            sim_time: sim.now(),
            content_checksum,
            state_hash: sim.state_hash(),
        };
        let state = sim.snapshot();
        let look = None;
        (header, Self { setup, state, look })
    }

    pub fn write(&self, header: &SaveHeader, out: impl Write) -> Result<(), SaveError> {
        write_save(out, header, self)
    }

    pub fn read(input: impl Read) -> Result<(SaveHeader, Self), SaveError> {
        read_save(input)
    }
}
