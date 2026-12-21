//! Möbel-Quader (Aufgabe 3.1b, Notiz 0035).
//!
//! Je Pose mit Grundfläche ein Quader von der Bodenoberkante bis zur Höhe der
//! Grundfläche. Die Möbel sind eine **eigene Liste** neben
//! [`crate::Graybox::boxes`]: keine neue `BoxKind`, damit die Box-Liste aus
//! 3.1a und ihre Darstellung unverändert bleiben.

use crate::coords::{floor_elevation_mm, mm_to_world};
use crate::placement::{Placement, Side};
use city_core::{PlaceId, Vec3};

/// Quader eines Möbels in Weltkoordinaten (ganze mm, `[X, Y, Z]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FurnitureBox {
    pub object: String,
    pub object_type: String,
    pub building: Option<String>,
    pub floor: i8,
    pub place: PlaceId,
    pub min_mm: [i32; 3],
    pub max_mm: [i32; 3],
    /// Vorderseite (+Z des Objekts) im Grundriss, für die Markierung in der
    /// Ansicht.
    pub front: Side,
}

impl FurnitureBox {
    /// Untere Ecke in Metern.
    pub fn min(&self) -> Vec3 {
        mm_to_world(self.min_mm)
    }

    /// Obere Ecke in Metern.
    pub fn max(&self) -> Vec3 {
        mm_to_world(self.max_mm)
    }
}

/// Quader aller Posen mit Grundfläche, sortiert nach (Gebäude, Stockwerk,
/// Objekt). Punktobjekte (Warteschlange) haben keinen.
pub fn furniture_boxes(placements: &[Placement]) -> Vec<FurnitureBox> {
    let mut out: Vec<FurnitureBox> = placements
        .iter()
        .filter_map(|p| {
            let f = p.footprint?;
            let y = floor_elevation_mm(p.floor);
            Some(FurnitureBox {
                object: p.object.clone(),
                object_type: p.object_type.clone(),
                building: p.building.clone(),
                floor: p.floor,
                place: p.place,
                min_mm: [f.x0, y, f.y0],
                max_mm: [f.x1, y + p.height_mm, f.y1],
                front: Side::front_of(p.pose.rot),
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.building, a.floor, &a.object).cmp(&(&b.building, b.floor, &b.object)));
    out
}
