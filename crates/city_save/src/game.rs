//! Ein Spielstand: Aufbau des Contents und Zustand der Simulation.

use crate::{SaveError, SaveHeader, read_save, write_save};
use city_sim::{SimState, SimWorld};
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
}

/// Inhalt eines Speicherstands neben dem Kopf.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedGame {
    pub setup: Setup,
    pub state: SimState,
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
        (header, Self { setup, state })
    }

    pub fn write(&self, header: &SaveHeader, out: impl Write) -> Result<(), SaveError> {
        write_save(out, header, self)
    }

    pub fn read(input: impl Read) -> Result<(SaveHeader, Self), SaveError> {
        read_save(input)
    }
}
