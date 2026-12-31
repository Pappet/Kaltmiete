//! Speicherstände: Kopf und Zustand als MessagePack mit Feldnamen, komprimiert
//! mit zstd (Notiz 0051).
//!
//! Datei: [`MAGIC`], [`SAVE_VERSION`] (u32, Little Endian), dann ein zstd-Block
//! mit Prüfsumme. Die Version steht außerhalb, damit eine neuere Datei einen
//! klaren Fehler gibt, auch wenn sich der Kopf geändert hat.
//!
//! Jede strukturelle Formatänderung erhöht [`SAVE_VERSION`] und bringt eine
//! Migrationsfunktion von der Vorgängerversion mit. Neue optionale Felder mit
//! `#[serde(default)]` brauchen keine Migration.
//!
//! [`game`] legt fest, was ein Spielstand enthält, [`file`] schreibt ihn sicher
//! auf den Datenträger. Das Intent-Protokoll für Replays hat ein eigenes Format,
//! siehe [`replay`]; [`session`] schreibt zu jedem Autosave eines mit.

pub mod file;
pub mod game;
pub mod replay;
pub mod session;

use city_core::SimTime;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Write};
use thiserror::Error;

/// Dateikennung am Anfang jedes Speicherstands.
pub const MAGIC: [u8; 4] = *b"KALT";
/// Aktuelle Version des Speicherformats. Bis zum ersten Spieltest darf sich
/// Version 1 noch ändern (Notiz 0051).
pub const SAVE_VERSION: u32 = 1;

/// So groß darf ein Stand entpackt sein. Zehn Kopien des Mini-Viertels brauchen
/// unter 2 MiB. Dekodiert belegt er ein Vielfaches davon; eine kaputte oder fremde
/// Datei soll nicht den Speicher füllen.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveHeader {
    pub game_version: String,
    pub seed: u64,
    pub sim_time: SimTime,
    /// Prüfsumme über alle geladenen Content-Dateien.
    pub content_checksum: u64,
    /// Zustands-Hash beim Speichern; nach dem Laden bei gleichem Content gleich.
    pub state_hash: u64,
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("keine Speicherstand-Datei (Magic fehlt)")]
    BadMagic,
    #[error("Speicherstand-Version {0} ist neuer als diese Spielversion")]
    TooNew(u32),
    #[error("Speicherstand-Version {0} gibt es nicht")]
    UnknownVersion(u32),
    #[error("Speicherstand ist entpackt größer als {MAX_BYTES} Byte")]
    TooLarge,
    #[error("E/A-Fehler: {0}")]
    Io(#[from] std::io::Error),
    #[error("Kodierfehler: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
    #[error("Dekodierfehler: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
}

#[derive(Serialize)]
struct EnvelopeRef<'a, T> {
    header: &'a SaveHeader,
    state: &'a T,
}

#[derive(Deserialize)]
struct Envelope<T> {
    header: SaveHeader,
    state: T,
}

/// Schreibt einen Speicherstand. Einen, den [`read_save`] ablehnte, meldet es vorher und
/// schreibt nichts.
pub fn write_save<T: Serialize>(
    mut out: impl Write,
    header: &SaveHeader,
    state: &T,
) -> Result<(), SaveError> {
    let bytes = rmp_serde::to_vec_named(&EnvelopeRef { header, state })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SaveError::TooLarge);
    }
    out.write_all(&MAGIC)?;
    out.write_all(&SAVE_VERSION.to_le_bytes())?;
    let mut encoder = zstd::Encoder::new(out, 3)?;
    encoder.include_checksum(true)?;
    encoder.write_all(&bytes)?;
    encoder.finish()?.flush()?;
    Ok(())
}

/// Prüft Kennung und Version und entpackt den Rest. Ältere Versionen werden
/// hier später auf den heutigen Stand gebracht.
fn read_document(mut input: impl Read) -> Result<Vec<u8>, SaveError> {
    let mut magic = [0; 4];
    match input.read_exact(&mut magic) {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(SaveError::BadMagic),
        other => other?,
    }
    if magic != MAGIC {
        return Err(SaveError::BadMagic);
    }
    let mut version = [0; 4];
    input.read_exact(&mut version)?;
    match u32::from_le_bytes(version) {
        SAVE_VERSION => {}
        newer if newer > SAVE_VERSION => return Err(SaveError::TooNew(newer)),
        unknown => return Err(SaveError::UnknownVersion(unknown)),
    }
    let mut bytes = Vec::new();
    let mut decoder = zstd::Decoder::new(input)?.take(MAX_BYTES + 1);
    decoder.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SaveError::TooLarge);
    }
    Ok(bytes)
}

/// Liest einen Speicherstand.
pub fn read_save<T: DeserializeOwned>(input: impl Read) -> Result<(SaveHeader, T), SaveError> {
    let Envelope { header, state } = rmp_serde::from_slice(&read_document(input)?)?;
    Ok((header, state))
}

/// Liest nur den Kopf, etwa für eine Liste der Spielstände.
pub fn read_header(input: impl Read) -> Result<SaveHeader, SaveError> {
    Ok(read_save::<serde::de::IgnoredAny>(input)?.0)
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
            game_version: env!("CARGO_PKG_VERSION").into(),
            seed: 42,
            sim_time: SimTime::at(3, 8, 0),
            content_checksum: 0xABCD,
            state_hash: 0xFEDC_BA98_7654_3210,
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
        assert_eq!(read_header(buf.as_slice()).unwrap(), header);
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
            game_version: "test".into(),
            seed: 1,
            sim_time: SimTime(5),
            content_checksum: 0,
            state_hash: 0,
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

    fn saved() -> Vec<u8> {
        let header = SaveHeader {
            game_version: "test".into(),
            seed: 1,
            sim_time: SimTime(5),
            content_checksum: 0,
            state_hash: 0,
        };
        let mut buf = Vec::new();
        write_save(&mut buf, &header, &vec![7_u32; 100]).unwrap();
        buf
    }

    /// Die Version entscheidet vor dem Inhalt: Der darf beliebig anders sein.
    #[test]
    fn other_versions_are_named() {
        let with = |version: u32| {
            let mut file = saved();
            file[4..8].copy_from_slice(&version.to_le_bytes());
            file.truncate(12);
            read_save::<Vec<u32>>(file.as_slice()).unwrap_err()
        };
        assert!(matches!(with(SAVE_VERSION + 1), SaveError::TooNew(2)));
        assert!(matches!(with(0), SaveError::UnknownVersion(0)));
    }

    /// Eine kleine Datei, die sich auf mehr als erlaubt entpackt.
    #[test]
    fn huge_content_is_refused() {
        let mut file = [&MAGIC[..], &SAVE_VERSION.to_le_bytes()].concat();
        let zeros = std::io::repeat(0).take(MAX_BYTES + 1);
        zstd::stream::copy_encode(zeros, &mut file, 1).unwrap();
        assert!(file.len() < 100_000);
        let error = read_header(file.as_slice()).unwrap_err();
        assert!(matches!(error, SaveError::TooLarge), "{error}");
    }

    /// Was sich nicht laden ließe, wird nicht geschrieben (Issue #264).
    #[test]
    fn huge_state_is_not_written() {
        let (header, _) = read_save::<Vec<u32>>(saved().as_slice()).unwrap();
        let mut file = Vec::new();
        let state = vec![0_u8; MAX_BYTES as usize];
        let error = write_save(&mut file, &header, &state).unwrap_err();
        assert!(matches!(error, SaveError::TooLarge), "{error}");
        assert!(file.is_empty());
    }

    /// Kein gekipptes Bit und keine Kürzung führt unbemerkt zu anderem Inhalt.
    /// Einzelne Bits haben in zstd keine Bedeutung; dann liest sich die Datei
    /// unverändert.
    #[test]
    fn damage_never_goes_unnoticed() {
        let file = saved();
        let intact = read_save::<Vec<u32>>(file.as_slice()).unwrap();
        let mut errors = 0;
        for i in 0..file.len() {
            for bit in 0..8 {
                let mut damaged = file.clone();
                damaged[i] ^= 1 << bit;
                match read_save::<Vec<u32>>(damaged.as_slice()) {
                    Ok(read) => assert_eq!(read, intact, "Byte {i}, Bit {bit}"),
                    Err(_) => errors += 1,
                }
            }
            assert!(read_save::<Vec<u32>>(&file[..i]).is_err(), "Länge {i}");
        }
        assert!(errors * 10 > file.len() * 8 * 9, "nur {errors} Fehler");
    }
}
