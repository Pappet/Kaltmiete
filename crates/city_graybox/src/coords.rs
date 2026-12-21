//! Koordinaten: Grundriss → Welt (Notiz 0033, Entwurf M3 §1.2).
//!
//! | Größe  | Grundriss (`city_content`)   | Welt (`city_core::Vec3`, Bevy) |
//! | ------ | ---------------------------- | ------------------------------ |
//! | Ost    | `x` (Meter, Raster 0,5 m)    | `+X`                           |
//! | Süd    | `y` (Meter)                  | `+Z`                           |
//! | Höhe   | `floor: i8`                  | `Y = floor × 3,0 m`            |
//! | Norden | `−y`                         | `−Z`                           |
//!
//! Intern rechnet die Crate in ganzen Millimetern (`i32`), damit Sortierung,
//! Vergleiche und Snapshots exakt sind. Erst die Ausgabe ist `f32` in Metern.

use city_content::GRID_CELL_METERS;
use city_core::Vec3;
use city_nav::FLOOR_HEIGHT_METERS;

/// Millimeter je Meter.
pub const MM_PER_METER: i32 = 1000;

/// Kantenlänge einer Rasterzelle in Millimetern (aus [`GRID_CELL_METERS`]).
pub const GRID_CELL_MM: i32 = (GRID_CELL_METERS * 1000.0) as i32;

/// Stockwerkshöhe in Millimetern. Einzige Quelle bleibt
/// [`FLOOR_HEIGHT_METERS`] in `city_nav` (Höhe der Stockwerke; die
/// Treppen-Wegkosten rechnen mit `STAIR_PATH_METERS_PER_FLOOR`).
pub const FLOOR_HEIGHT_MM: i32 = (FLOOR_HEIGHT_METERS * 1000.0) as i32;

/// Norden in Weltkoordinaten (`PlayerPose.yaw = 0`).
pub const NORTH: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// Osten in Weltkoordinaten.
pub const EAST: Vec3 = Vec3::new(1.0, 0.0, 0.0);
/// Oben in Weltkoordinaten.
pub const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// Rasterzellen des Grundrisses in Millimeter.
pub const fn grid_to_mm(cells: i32) -> i32 {
    cells * GRID_CELL_MM
}

/// Meter (Portalpositionen im Grundriss) in ganze Millimeter, gerundet.
pub fn meters_to_mm(meters: f64) -> i32 {
    (meters * f64::from(MM_PER_METER)).round() as i32
}

/// Ganze Millimeter in Meter (Ausgabe).
pub fn mm_to_meters(mm: i32) -> f32 {
    (f64::from(mm) / f64::from(MM_PER_METER)) as f32
}

/// Höhe der Bodenoberkante eines Stockwerks in Millimetern.
pub const fn floor_elevation_mm(floor: i8) -> i32 {
    floor as i32 * FLOOR_HEIGHT_MM
}

/// Grundriss-Punkt (Meter) auf der Bodenoberkante von `floor` als Weltpunkt.
pub fn plan_to_world(x: f32, y: f32, floor: i8) -> Vec3 {
    Vec3::new(x, mm_to_meters(floor_elevation_mm(floor)), y)
}

/// Millimeter-Punkt (`[X, Y, Z]` der Welt) als [`Vec3`] in Metern.
pub fn mm_to_world(p: [i32; 3]) -> Vec3 {
    Vec3::new(mm_to_meters(p[0]), mm_to_meters(p[1]), mm_to_meters(p[2]))
}

/// Weltpunkt zurück in den Grundriss: `(x, y, floor)`. Das Stockwerk ist das
/// Höhenband `[floor × 3,0 m, (floor + 1) × 3,0 m)`, in dem der Punkt liegt
/// (1 mm Toleranz nach unten, damit ein Punkt auf der Bodenoberkante nicht
/// durch Rundung ins Stockwerk darunter fällt).
pub fn world_to_plan(p: Vec3) -> (f32, f32, i8) {
    let height = f64::from(FLOOR_HEIGHT_MM) / f64::from(MM_PER_METER);
    let floor = ((f64::from(p.y) + 0.001) / height).floor() as i8;
    (p.x, p.z, floor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coords_roundtrip() {
        for floor in -1..=3_i8 {
            for &(x, y) in &[(0.0_f32, 0.0_f32), (10.0, -6.0), (33.5, 11.5), (-2.5, 25.0)] {
                let w = plan_to_world(x, y, floor);
                assert_eq!(w.x, x);
                assert_eq!(w.z, y);
                assert_eq!(w.y, f32::from(floor) * 3.0);
                assert_eq!(world_to_plan(w), (x, y, floor));
                // Augenhöhe bleibt im selben Stockwerk.
                let eye = Vec3::new(w.x, w.y + 1.7, w.z);
                assert_eq!(world_to_plan(eye).2, floor);
            }
        }
    }

    #[test]
    fn north_is_negative_z() {
        // Häuser liegen nördlich der Straße bei y < 0 (content/districts/README.md).
        let house = plan_to_world(10.0, -6.0, 0);
        let street = plan_to_world(10.0, 6.0, 0);
        assert!(house.z < street.z);
        assert_eq!(NORTH.z, -1.0);
        assert_eq!(EAST.x, 1.0);
        assert_eq!(UP.y, 1.0);
    }

    #[test]
    fn constants_match_their_sources() {
        assert_eq!(f64::from(FLOOR_HEIGHT_MM), FLOOR_HEIGHT_METERS * 1000.0);
        assert_eq!(f64::from(GRID_CELL_MM), GRID_CELL_METERS * 1000.0);
        assert_eq!(grid_to_mm(-24), -12_000);
        assert_eq!(meters_to_mm(-8.5), -8_500);
        assert_eq!(floor_elevation_mm(-1), -3_000);
    }
}
