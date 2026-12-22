//! `payload` der Version 1 (Notiz 0036): Einstellungen in mm, Ausschnitt,
//! Zustand und Höhe je Zelle.
//!
//! Kodiert mit `rmp_serde::to_vec` (Felder als Array, ohne Namen; `version`
//! hält das Format fest). Zustände und Höhen sind **msgpack-bin** über den
//! Newtype [`Bytes`] statt Zahlen-Arrays. Alles ganzzahlig, feste
//! Reihenfolge, keine Maps: Zweimal bauen ergibt dieselben Bytes.

use crate::grid::CellState;
use crate::mm::GridSettings;
use crate::raster::NO_HEIGHT;
use crate::{BACKEND, FORMAT_VERSION, MAX_CELLS, MAX_COORD_MM};
use city_nav::{NavError, NavMeshData};
use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// Bytefolge, die als msgpack-bin geschrieben wird (`serialize_bytes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bytes(pub Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Bytes;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("msgpack-bin")
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Bytes, E> {
                Ok(Bytes(v.to_vec()))
            }
            fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Bytes, E> {
                Ok(Bytes(v))
            }
        }
        d.deserialize_bytes(V)
    }
}

/// Inhalt des `payload` (Version 1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PayloadV1 {
    pub cell_mm: i32,
    pub agent_radius_mm: i32,
    pub agent_height_mm: i32,
    pub max_step_mm: i32,
    /// Globaler Zellindex `(i0, k0)` der lokalen Zelle 0.
    pub origin: [i32; 2],
    /// `(nx, nz)`.
    pub size: [u32; 2],
    /// `u8` je Zelle ([`CellState`]).
    pub state: Bytes,
    /// `i32` little-endian je Zelle, [`NO_HEIGHT`] ohne Fläche.
    pub height_mm: Bytes,
}

/// Dekodierte Kachel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decoded {
    pub settings: GridSettings,
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub state: Vec<CellState>,
    pub height: Vec<i32>,
}

pub(crate) fn encode(d: &Decoded) -> Result<NavMeshData, NavError> {
    let p = PayloadV1 {
        cell_mm: d.settings.cell_mm,
        agent_radius_mm: d.settings.agent_radius_mm,
        agent_height_mm: d.settings.agent_height_mm,
        max_step_mm: d.settings.max_step_mm,
        origin: d.origin,
        size: d.size,
        state: Bytes(d.state.iter().map(|s| *s as u8).collect()),
        height_mm: Bytes(d.height.iter().flat_map(|h| h.to_le_bytes()).collect()),
    };
    let payload = rmp_serde::to_vec(&p)
        .map_err(|e| NavError::Build(format!("payload nicht kodierbar: {e}")))?;
    Ok(NavMeshData {
        version: FORMAT_VERSION,
        backend: BACKEND.into(),
        payload,
    })
}

/// Dekodiert und prüft ein Raster-Mesh der Version 1.
pub(crate) fn decode(mesh: &NavMeshData) -> Result<Decoded, NavError> {
    let err = |m: String| NavError::Build(m);
    if mesh.backend != BACKEND {
        return Err(err(format!("Backend `{}` statt `{BACKEND}`", mesh.backend)));
    }
    if mesh.version != FORMAT_VERSION {
        return Err(err(format!(
            "Version {} statt {FORMAT_VERSION}",
            mesh.version
        )));
    }
    let p: PayloadV1 = rmp_serde::from_slice(&mesh.payload)
        .map_err(|e| err(format!("payload nicht lesbar: {e}")))?;
    let settings = GridSettings {
        cell_mm: p.cell_mm,
        agent_radius_mm: p.agent_radius_mm,
        agent_height_mm: p.agent_height_mm,
        max_step_mm: p.max_step_mm,
    };
    settings.check()?;
    let n = u64::from(p.size[0]) * u64::from(p.size[1]);
    if n > MAX_CELLS as u64 {
        return Err(err(format!("{n} Zellen > {MAX_CELLS}")));
    }
    // Der Ausschnitt muss im Wertebereich liegen (Zellgrenzen in `i32`).
    let limit = i64::from(MAX_COORD_MM) + i64::from(p.cell_mm);
    let c = i64::from(p.cell_mm);
    for (o, s) in p.origin.iter().zip(p.size) {
        let (lo, hi) = (i64::from(*o) * c, (i64::from(*o) + i64::from(s)) * c);
        if lo < -limit || hi > limit {
            return Err(err(format!(
                "Ausschnitt {:?} + {:?} außerhalb des Wertebereichs",
                p.origin, p.size
            )));
        }
    }
    let n = n as usize;
    if p.state.0.len() != n || p.height_mm.0.len() != 4 * n {
        return Err(err(format!(
            "Längen {} / {} passen nicht zu {n} Zellen",
            p.state.0.len(),
            p.height_mm.0.len()
        )));
    }
    let mut state = Vec::with_capacity(n);
    for &b in &p.state.0 {
        state.push(CellState::from_u8(b).ok_or_else(|| err(format!("Zustand {b} unbekannt")))?);
    }
    let height: Vec<i32> = p
        .height_mm
        .0
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| i32::from_le_bytes(*c))
        .collect();
    for (s, &h) in state.iter().zip(&height) {
        let empty = *s == CellState::Empty;
        if empty != (h == NO_HEIGHT) || (!empty && h.unsigned_abs() > MAX_COORD_MM as u32) {
            return Err(err(format!("Höhe {h} passt nicht zu Zustand {s:?}")));
        }
    }
    Ok(Decoded {
        settings,
        origin: p.origin,
        size: p.size,
        state,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Decoded {
        Decoded {
            settings: GridSettings {
                cell_mm: 100,
                agent_radius_mm: 300,
                agent_height_mm: 1_800,
                max_step_mm: 250,
            },
            origin: [-3, 7],
            size: [3, 2],
            state: vec![
                CellState::Empty,
                CellState::Blocked,
                CellState::Walkable,
                CellState::Walkable,
                CellState::Blocked,
                CellState::Empty,
            ],
            height: vec![NO_HEIGHT, 0, 10, -3_000, 2_636, NO_HEIGHT],
        }
    }

    #[test]
    fn roundtrip() {
        let d = sample();
        let mesh = encode(&d).unwrap();
        assert_eq!(mesh.version, 1);
        assert_eq!(mesh.backend, "grid");
        assert_eq!(decode(&mesh).unwrap(), d);
        assert_eq!(encode(&d).unwrap().payload, mesh.payload, "bitgleich");
    }

    /// R9: `Bytes` wird als msgpack-bin geschrieben (bin8 = 0xc4, bin16 =
    /// 0xc5, bin32 = 0xc6), nicht als Zahlen-Array.
    #[test]
    fn bytes_are_msgpack_bin() {
        assert_eq!(rmp_serde::to_vec(&Bytes(vec![1, 2, 3])).unwrap()[0], 0xc4);
        assert_eq!(rmp_serde::to_vec(&Bytes(vec![0; 300])).unwrap()[0], 0xc5);
        assert_eq!(rmp_serde::to_vec(&Bytes(vec![0; 70_000])).unwrap()[0], 0xc6);
        let back: Bytes =
            rmp_serde::from_slice(&rmp_serde::to_vec(&Bytes(vec![9; 300])).unwrap()).unwrap();
        assert_eq!(back, Bytes(vec![9; 300]));
        // Kopf: Array mit 8 Feldern (fixarray 0x98), ohne Feldnamen.
        let mesh = encode(&sample()).unwrap();
        assert_eq!(mesh.payload[0], 0x98);
    }

    #[test]
    fn decode_rejects_bad_meshes() {
        let good = encode(&sample()).unwrap();
        let mut m = good.clone();
        m.backend = "recast".into();
        assert!(decode(&m).is_err());
        let mut m = good.clone();
        m.version = 2;
        assert!(decode(&m).is_err());
        let mut m = good.clone();
        m.payload.truncate(10);
        assert!(decode(&m).is_err());
        let with = |f: fn(&mut PayloadV1)| {
            let mut p: PayloadV1 = rmp_serde::from_slice(&good.payload).unwrap();
            f(&mut p);
            let mut m = good.clone();
            m.payload = rmp_serde::to_vec(&p).unwrap();
            decode(&m)
        };
        assert!(with(|_| ()).is_ok());
        assert!(with(|p| p.cell_mm = 0).is_err(), "Zelle 0");
        assert!(with(|p| p.agent_radius_mm = -1).is_err());
        assert!(with(|p| p.size = [4, 2]).is_err(), "Länge state");
        assert!(
            with(|p| {
                p.height_mm.0.pop();
            })
            .is_err()
        );
        assert!(with(|p| p.state.0[0] = 3).is_err(), "Zustand 3");
        assert!(with(|p| p.state.0[0] = 2).is_err(), "begehbar ohne Höhe");
        assert!(with(|p| p.size = [2_001, 2_000]).is_err(), "MAX_CELLS");
        assert!(
            with(|p| p.origin = [i32::MAX - 1, 0]).is_err(),
            "Ausschnitt"
        );
    }
}
