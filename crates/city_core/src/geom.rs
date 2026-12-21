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

#[cfg(test)]
mod tests {
    use super::*;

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
