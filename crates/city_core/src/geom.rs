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
