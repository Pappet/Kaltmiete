//! Speicherstände: Header plus MessagePack mit Feldnamen, komprimiert mit zstd.
//!
//! Jede strukturelle Formatänderung erhöht [`SAVE_VERSION`] und bringt eine
//! Migrationsfunktion von der Vorgängerversion mit. Neue optionale Felder mit
//! `#[serde(default)]` brauchen keine Migration.
//!
//! Das Intent-Protokoll für Replays hat ein eigenes Format, siehe [`replay`].

pub mod replay;

use city_core::SimTime;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Write};
use thiserror::Error;

/// Dateikennung am Anfang jedes Speicherstands.
pub const MAGIC: [u8; 4] = *b"KALT";
/// Aktuelle Version des Speicherformats.
pub const SAVE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveHeader {
    pub save_version: u32,
    pub game_version: String,
    pub seed: u64,
    pub sim_time: SimTime,
    /// Prüfsumme über alle geladenen Content-Dateien.
    pub content_checksum: u64,
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("keine Speicherstand-Datei (Magic fehlt)")]
    BadMagic,
    #[error("Speicherstand-Version {0} ist neuer als diese Spielversion")]
    TooNew(u32),
    #[error("E/A-Fehler: {0}")]
    Io(#[from] std::io::Error),
    #[error("Kodierfehler: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
    #[error("Dekodierfehler: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
}

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    header: SaveHeader,
    state: T,
}

/// Schreibt einen Speicherstand: `MAGIC` + zstd(MessagePack{header, state}).
pub fn write_save<T: Serialize>(
    mut out: impl Write,
    header: &SaveHeader,
    state: &T,
) -> Result<(), SaveError> {
    out.write_all(&MAGIC)?;
    let bytes = rmp_serde::to_vec_named(&Envelope {
        header: header.clone(),
        state,
    })?;
    let mut encoder = zstd::Encoder::new(out, 3)?;
    encoder.write_all(&bytes)?;
    encoder.finish()?;
    Ok(())
}

/// Liest einen Speicherstand. Ältere Versionen werden hier später migriert.
pub fn read_save<T: DeserializeOwned>(mut input: impl Read) -> Result<(SaveHeader, T), SaveError> {
    let mut magic = [0u8; 4];
    input.read_exact(&mut magic)?;
    if magic != MAGIC {
        return Err(SaveError::BadMagic);
    }
    let mut bytes = Vec::new();
    zstd::Decoder::new(input)?.read_to_end(&mut bytes)?;
    let envelope: Envelope<T> = rmp_serde::from_slice(&bytes)?;
    if envelope.header.save_version > SAVE_VERSION {
        return Err(SaveError::TooNew(envelope.header.save_version));
    }
    Ok((envelope.header, envelope.state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Dummy {
        agents: Vec<u32>,
        #[serde(default)]
        added_later: Option<String>,
    }

    #[test]
    fn roundtrip() {
        let header = SaveHeader {
            save_version: SAVE_VERSION,
            game_version: env!("CARGO_PKG_VERSION").into(),
            seed: 42,
            sim_time: SimTime::at(3, 8, 0),
            content_checksum: 0xABCD,
        };
        let state = Dummy {
            agents: vec![1, 2, 3],
            added_later: None,
        };
        let mut buf = Vec::new();
        write_save(&mut buf, &header, &state).unwrap();
        let (h, s): (SaveHeader, Dummy) = read_save(buf.as_slice()).unwrap();
        assert_eq!(h, header);
        assert_eq!(s, state);
    }

    /// Intents gehen später ins Replay-Log; sie müssen das Speicherformat
    /// (MessagePack mit Feldnamen) verlustfrei überstehen.
    #[test]
    fn intents_roundtrip() {
        use city_core::{Intent, ObjectId, TimeScale, Vec3};
        let log: Vec<(SimTime, Intent)> = vec![
            (
                SimTime(1),
                Intent::PlayerPose {
                    position: Vec3::new(1.5, 1.7, -3.25),
                    yaw: 12.5,
                    pitch: -3.0,
                },
            ),
            (
                SimTime(2),
                Intent::SetFocus {
                    position: Vec3::ZERO,
                },
            ),
            (
                SimTime(3),
                Intent::ChooseInteraction {
                    object: ObjectId(42),
                    interaction: "repair.radiator".into(),
                },
            ),
            (SimTime(4), Intent::SetTimeScale(TimeScale::X120)),
        ];
        let header = SaveHeader {
            save_version: SAVE_VERSION,
            game_version: "test".into(),
            seed: 1,
            sim_time: SimTime(5),
            content_checksum: 0,
        };
        let mut buf = Vec::new();
        write_save(&mut buf, &header, &log).unwrap();
        let (_, back): (SaveHeader, Vec<(SimTime, Intent)>) = read_save(buf.as_slice()).unwrap();
        assert_eq!(back, log);
    }

    #[test]
    fn rejects_foreign_files() {
        let err = read_save::<Dummy>(&b"PNG\x00rest"[..]).unwrap_err();
        assert!(matches!(err, SaveError::BadMagic));
    }
}
