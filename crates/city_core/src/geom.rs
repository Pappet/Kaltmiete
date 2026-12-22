//! Geometrie-Grundtypen ohne Abhängigkeit von Bevy oder glam.
//!
//! Koordinaten in Metern; `y` zeigt nach oben (wie in Bevy und glTF).

use serde::{Deserialize, Serialize};

/// Punkt oder Richtung im Raum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

/// Blickrichtung eines Slots als `yaw` des Betrachters.
///
/// `facing` (Grad) folgt der Asset-Konvention: 0° heißt Blick entlang **+Z**
/// im Objektsystem (`docs/sculta-assets.md`). `yaw` folgt
/// [`Intent::PlayerPose`](crate::Intent::PlayerPose): 0° heißt Blick entlang
/// **−Z**. Beide drehen positiv gegen den Uhrzeigersinn, von oben gesehen
/// (Notiz 0033). Für ein Objekt ohne eigene Drehung gilt deshalb
/// `yaw = facing + 180°`. Das Ergebnis liegt in `[0°, 360°)`.
///
/// Reine Arithmetik, ohne Winkelfunktionen (deterministisch auf allen
/// Plattformen).
pub fn slot_facing_to_yaw(facing_deg: f32) -> f32 {
    (facing_deg + 180.0).rem_euclid(360.0)
}

/// Größter Betrag einer Koordinate in ganzen Millimetern. Bis hierhin
/// (|x| < 8192 m) liegen benachbarte `f32`-Meter höchstens 0,49 mm
/// auseinander: [`mm_to_world`] und [`world_to_mm`] verlieren keinen
/// Millimeter.
pub const MAX_COORD_MM: i32 = 8_191_999;

/// Punkt in mm → Meter. Verlustfrei umkehrbar bis ±[`MAX_COORD_MM`].
pub fn mm_to_world(p: [i32; 3]) -> Vec3 {
    let [x, y, z] = p.map(|c| c as f32 / 1000.0);
    Vec3::new(x, y, z)
}

/// Punkt in Metern → mm, kaufmännisch gerundet. Prüft nichts: `NaN` wird 0,
/// zu große Werte werden abgeschnitten.
pub fn world_to_mm(p: Vec3) -> [i32; 3] {
    [p.x, p.y, p.z].map(|c| (f64::from(c) * 1000.0).round() as i32)
}

/// Hundertstelgrad → Grad. Für Winkel bis ±360° mit [`deg_to_cdeg`]
/// verlustfrei umkehrbar.
pub fn cdeg_to_deg(cdeg: i32) -> f32 {
    cdeg as f32 / 100.0
}

/// Grad → Hundertstelgrad, kaufmännisch gerundet. Prüft nichts, wie
/// [`world_to_mm`].
pub fn deg_to_cdeg(deg: f32) -> i32 {
    (f64::from(deg) * 100.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mm_and_meters_convert_without_loss() {
        let samples = (0..=MAX_COORD_MM).step_by(997);
        let edge = MAX_COORD_MM - 5_000..=MAX_COORD_MM;
        for v in samples.chain(edge) {
            assert_eq!(world_to_mm(mm_to_world([v, -v, 0])), [v, -v, 0]);
        }
    }

    #[test]
    fn cdeg_and_degrees_convert_without_loss() {
        for c in -36_000..=36_000 {
            assert_eq!(deg_to_cdeg(cdeg_to_deg(c)), c);
        }
    }

    #[test]
    fn slot_facing_to_yaw_turns_by_half_a_circle() {
        assert_eq!(slot_facing_to_yaw(0.0), 180.0);
        assert_eq!(slot_facing_to_yaw(180.0), 0.0);
        assert_eq!(slot_facing_to_yaw(90.0), 270.0);
        assert_eq!(slot_facing_to_yaw(270.0), 90.0);
        assert_eq!(slot_facing_to_yaw(-90.0), 90.0);
        assert_eq!(slot_facing_to_yaw(360.0), 180.0);
    }
}
