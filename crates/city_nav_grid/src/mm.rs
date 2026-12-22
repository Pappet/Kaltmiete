//! Meter → ganze Millimeter, Zellindizes und Einstellungen in mm.
//!
//! Alles, was in Raster, Wegesuche und `payload` eingeht, ist ganzzahlig.
//! Gleitkomma gibt es nur hier, beim Einlesen (`f32` Meter → `i32` mm über
//! `f64` und `round`) und bei der Ausgabe.

use crate::MAX_COORD_MM;
use city_nav::{NavError, NavSettings, Vec3};

/// Obergrenze der Einstellungen in mm (Zelle, Radius, Höhe, Stufe): 1 km.
/// Schützt die Rechnung in `i64` vor Fehleingaben.
pub(crate) const MAX_SETTING_MM: i32 = 1_000_000;

/// Obergrenze von Radius / Zelle. Die Erosion kostet je Halbbreite der
/// Scheibe eine Dilatation über alle Zellen (Zeit und Speicher ∝ R/C); ein
/// Tippfehler wie 30 m statt 0,3 m soll mit einem Fehler enden, nicht mit
/// Gigabytes. Standard: 300 / 100 = 3.
pub(crate) const MAX_RADIUS_CELLS: i32 = 100;

/// Meter in ganze mm, gerundet (wie `city_graybox::coords::meters_to_mm`).
/// `None`, wenn der Wert nicht endlich ist oder `|mm| > MAX_COORD_MM` gilt.
pub(crate) fn meters_to_mm(v: f32) -> Option<i32> {
    if !v.is_finite() {
        return None;
    }
    let mm = (f64::from(v) * 1000.0).round();
    (mm.abs() <= f64::from(MAX_COORD_MM)).then_some(mm as i32)
}

/// Punkt in Metern → `[x, y, z]` in mm (siehe [`meters_to_mm`]).
pub(crate) fn point_to_mm(p: Vec3) -> Option<[i32; 3]> {
    Some([meters_to_mm(p.x)?, meters_to_mm(p.y)?, meters_to_mm(p.z)?])
}

/// Ganze mm in Meter (Ausgabe), wie `city_graybox::coords::mm_to_meters`.
pub(crate) fn mm_to_meters(mm: i32) -> f32 {
    (f64::from(mm) / 1000.0) as f32
}

/// Punkt in mm → Meter.
pub(crate) fn point_to_meters(p: [i32; 3]) -> Vec3 {
    Vec3::new(mm_to_meters(p[0]), mm_to_meters(p[1]), mm_to_meters(p[2]))
}

/// Globaler Zellindex einer Koordinate: Zelle `i` deckt `[i·C, (i+1)·C)`.
/// Auch für negative Werte korrekt (`−1 mm` liegt in Zelle −1).
pub(crate) const fn cell_index(mm: i32, cell_mm: i32) -> i32 {
    mm.div_euclid(cell_mm)
}

/// Einstellungen des Rasters in ganzen mm, einmal aus [`NavSettings`]
/// gewandelt und im `payload` gespeichert (damit `rebuild_tile` ohne
/// `NavSettings` dasselbe Raster baut).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridSettings {
    pub cell_mm: i32,
    pub agent_radius_mm: i32,
    pub agent_height_mm: i32,
    pub max_step_mm: i32,
}

impl GridSettings {
    /// Wandelt [`NavSettings`] in mm (`round(x × 1000)`). Fehler, wenn ein
    /// Wert nicht endlich ist, die Zelle nicht positiv ist oder ein Wert
    /// negativ bzw. größer als 1 km ist.
    pub fn from_nav(s: &NavSettings) -> Result<Self, NavError> {
        let mm = |name: &str, v: f32| -> Result<i32, NavError> {
            if !v.is_finite() {
                return Err(NavError::Build(format!("{name} ist nicht endlich")));
            }
            let x = (f64::from(v) * 1000.0).round();
            if !(0.0..=f64::from(MAX_SETTING_MM)).contains(&x) {
                return Err(NavError::Build(format!(
                    "{name} = {v} m liegt nicht in 0 … {} m",
                    MAX_SETTING_MM / 1000
                )));
            }
            Ok(x as i32)
        };
        let out = Self {
            cell_mm: mm("cell_size", s.cell_size)?,
            agent_radius_mm: mm("agent_radius", s.agent_radius)?,
            agent_height_mm: mm("agent_height", s.agent_height)?,
            max_step_mm: mm("max_step_height", s.max_step_height)?,
        };
        out.check()?;
        Ok(out)
    }

    /// Wertebereiche (auch beim Dekodieren geprüft).
    pub(crate) fn check(&self) -> Result<(), NavError> {
        let ok = |v: i32| (0..=MAX_SETTING_MM).contains(&v);
        if self.cell_mm <= 0 || !ok(self.cell_mm) {
            return Err(NavError::Build(format!(
                "Zellgröße {} mm ist nicht positiv bzw. zu groß",
                self.cell_mm
            )));
        }
        if !ok(self.agent_radius_mm) || !ok(self.agent_height_mm) || !ok(self.max_step_mm) {
            return Err(NavError::Build(format!(
                "Einstellungen außerhalb des Bereichs: {self:?}"
            )));
        }
        if i64::from(self.agent_radius_mm) > i64::from(MAX_RADIUS_CELLS) * i64::from(self.cell_mm) {
            return Err(NavError::Build(format!(
                "Radius {} mm ist größer als {MAX_RADIUS_CELLS} Zellen zu {} mm",
                self.agent_radius_mm, self.cell_mm
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_round_to_mm() {
        assert_eq!(meters_to_mm(0.1), Some(100));
        assert_eq!(meters_to_mm(-8.5), Some(-8_500));
        assert_eq!(meters_to_mm(9.85), Some(9_850));
        assert_eq!(meters_to_mm(0.0005), Some(1), "halb von null weg");
        assert_eq!(meters_to_mm(-0.0005), Some(-1));
        assert_eq!(meters_to_mm(f32::NAN), None);
        assert_eq!(meters_to_mm(f32::INFINITY), None);
    }

    /// `f32` → mm ist bis `MAX_COORD_MM` exakt (Rundreise über die Ausgabe).
    #[test]
    fn roundtrip_is_exact_up_to_the_limit() {
        for mm in (-200_000..=200_000).step_by(7).chain([
            MAX_COORD_MM,
            -MAX_COORD_MM,
            MAX_COORD_MM - 1,
            12_345_678,
        ]) {
            assert_eq!(meters_to_mm(mm_to_meters(mm)), Some(mm), "{mm} mm");
        }
        // Erster Wert über der Grenze: abgelehnt.
        assert_eq!(meters_to_mm(16_384.002), None);
        assert_eq!(meters_to_mm(-16_384.002), None);
    }

    #[test]
    fn cell_index_uses_div_euclid() {
        assert_eq!(cell_index(0, 100), 0);
        assert_eq!(cell_index(99, 100), 0);
        assert_eq!(cell_index(100, 100), 1);
        assert_eq!(cell_index(-1, 100), -1);
        assert_eq!(cell_index(-100, 100), -1);
        assert_eq!(cell_index(-101, 100), -2);
    }

    #[test]
    fn default_settings_in_mm() {
        let s = GridSettings::from_nav(&NavSettings::default()).unwrap();
        assert_eq!(
            s,
            GridSettings {
                cell_mm: 100,
                agent_radius_mm: 300,
                agent_height_mm: 1_800,
                max_step_mm: 250,
            }
        );
        let bad = |f: fn(&mut NavSettings)| {
            let mut n = NavSettings::default();
            f(&mut n);
            GridSettings::from_nav(&n).is_err()
        };
        assert!(bad(|n| n.cell_size = 0.0));
        assert!(bad(|n| n.cell_size = -0.1));
        assert!(bad(|n| n.agent_radius = f32::NAN));
        assert!(bad(|n| n.max_step_height = -0.01));
        assert!(bad(|n| n.agent_height = 2_000.0));
        // Radius höchstens 100 Zellen: 10 m bei 0,1 m geht, 10,001 m nicht.
        assert!(!bad(|n| n.agent_radius = 10.0));
        assert!(bad(|n| n.agent_radius = 10.001));
        assert!(bad(|n| n.agent_radius = 30.0));
    }
}
