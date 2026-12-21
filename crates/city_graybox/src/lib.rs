//! Graubox-Geometrie des Viertels (Aufgabe 3.1a, Notiz 0033).
//!
//! Aus [`DistrictDef`] und [`DistrictLayout`] entsteht eine sortierte Liste
//! achsparalleler Boxen ([`GrayBox`]): Böden, Decken, Wände mit Türöffnungen,
//! Treppen, Lückenfüller und Dächer. Aus derselben Liste baut `city_view` die
//! Meshes, später entstehen daraus Kollider (3.1b) und die Nav-Eingabe (3.2).
//!
//! Reine Rust-Logik ohne Bevy (Abhängigkeitsregel, `scripts/check-sim-deps.sh`).
//! RON liest weiterhin nur `city_content`. Intern wird in ganzen Millimetern
//! gerechnet ([`coords`]); Ausgabe in Metern über [`GrayBox::min`]/[`GrayBox::max`].

pub mod boxes;
pub mod coords;
pub mod walls;

pub use boxes::{BoxKind, GrayBox, PlanRect};
pub use walls::{Edge, Opening, WallAxis};

use city_content::{DistrictDef, DistrictLayout};
use city_core::PlaceId;
use coords::floor_elevation_mm;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Dicke von Boden- und Deckenplatte (je 0,1 m).
pub const SLAB_MM: i32 = 100;

/// Lichte Höhe eines Raums: Bodenoberkante bis Deckenunterkante.
pub const CLEAR_HEIGHT_MM: i32 = coords::FLOOR_HEIGHT_MM - 2 * SLAB_MM;

/// Ein begehbarer Ort mit Rechteck: Raum oder Außenzone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    /// Schlüssel aus dem Content (`a_flat_5_bath`).
    pub key: String,
    pub place: PlaceId,
    /// Gebäude; `None` bei Außenzonen.
    pub building: Option<String>,
    pub floor: i8,
    pub rect: PlanRect,
}

impl Space {
    pub const fn is_outdoor(&self) -> bool {
        self.building.is_none()
    }
}

/// Geometrie-Befund: Der Grundriss trägt eine Regel aus Notiz 0033 nicht.
/// Der Generator erzeugt trotzdem, was er kann; ab 3.1b meldet der
/// Validator die Befunde.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// Ein Ort aus der Definition fehlt im kompilierten Layout.
    UnknownPlace { key: String },
    /// Tür oder Durchgang verbindet einen Ort ohne Rechteck (abstrakter Ort).
    PortalWithoutRect { a: String, b: String },
    /// Tür, Durchgang oder Treppe ohne Position.
    PortalWithoutPosition { a: String, b: String },
    /// Die Position einer Tür liegt auf keiner gemeinsamen Kante der beiden
    /// Rechtecke (Position in mm im Grundriss).
    PortalNotOnSharedEdge {
        a: String,
        b: String,
        x_mm: i32,
        y_mm: i32,
    },
    /// Die 1,0 m breite Öffnung ragt über die gemeinsame Kante hinaus; sie
    /// wird auf die Kante gekürzt.
    OpeningExceedsEdge { a: String, b: String },
    /// Eine Öffnung liegt in keiner Wand (z. B. Tür zwischen Außenzonen).
    OpeningWithoutWall { a: String, b: String },
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Finding::UnknownPlace { key } => write!(f, "Ort `{key}` fehlt im Layout"),
            Finding::PortalWithoutRect { a, b } => {
                write!(f, "Portal {a} ↔ {b}: ein Ort hat kein Rechteck")
            }
            Finding::PortalWithoutPosition { a, b } => {
                write!(f, "Portal {a} ↔ {b} hat keine Position")
            }
            Finding::PortalNotOnSharedEdge { a, b, x_mm, y_mm } => write!(
                f,
                "Portal {a} ↔ {b} bei ({x_mm} mm | {y_mm} mm) liegt auf keiner gemeinsamen Kante"
            ),
            Finding::OpeningExceedsEdge { a, b } => {
                write!(f, "Öffnung {a} ↔ {b} ragt über die gemeinsame Kante hinaus")
            }
            Finding::OpeningWithoutWall { a, b } => {
                write!(f, "Öffnung {a} ↔ {b} liegt in keiner Wand")
            }
        }
    }
}

/// Ergebnis des Generators.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graybox {
    /// Alle Boxen, sortiert nach (Gebäude, Stockwerk, Art, Position).
    pub boxes: Vec<GrayBox>,
    /// Türöffnungen in Portal-Reihenfolge.
    pub openings: Vec<Opening>,
    /// Stockwerke mit Räumen je Gebäude, aufsteigend.
    pub floors_by_building: BTreeMap<String, Vec<i8>>,
    /// Befunde, sortiert.
    pub findings: Vec<Finding>,
}

/// Räume und Außenzonen mit Rechteck, in Definitionsreihenfolge.
pub fn spaces(def: &DistrictDef, layout: &DistrictLayout) -> (Vec<Space>, Vec<Finding>) {
    let mut out = Vec::new();
    let mut findings = Vec::new();
    let mut push = |key: &str, building: Option<&str>, floor: i8, rect| match layout.place_id(key) {
        Some(place) => out.push(Space {
            key: key.to_owned(),
            place,
            building: building.map(str::to_owned),
            floor,
            rect: PlanRect::from_grid(rect),
        }),
        None => findings.push(Finding::UnknownPlace {
            key: key.to_owned(),
        }),
    };
    for building in &def.buildings {
        for unit in &building.units {
            for room in &unit.rooms {
                push(&room.id, Some(&building.id), room.floor, &room.rect);
            }
        }
    }
    for zone in &def.outdoor {
        push(&zone.id, None, 0, &zone.rect);
    }
    (out, findings)
}

/// Erzeugt die Graubox eines Viertels.
pub fn build(def: &DistrictDef, layout: &DistrictLayout) -> Graybox {
    let (spaces, mut findings) = spaces(def, layout);

    let mut floors: BTreeMap<String, BTreeSet<i8>> = BTreeMap::new();
    for s in &spaces {
        if let Some(b) = &s.building {
            floors.entry(b.clone()).or_default().insert(s.floor);
        }
    }

    let mut boxes = Vec::new();
    for s in &spaces {
        let top = floor_elevation_mm(s.floor);
        boxes.push(GrayBox::over(
            BoxKind::Floor,
            s.building.as_deref(),
            s.floor,
            Some(s.place),
            s.rect,
            top - SLAB_MM,
            top,
        ));
    }

    let (openings, opening_findings) = walls::openings(def, &spaces);
    findings.extend(opening_findings);
    let sources: Vec<walls::WallSource<'_>> = spaces
        .iter()
        .filter_map(|s| {
            Some(walls::WallSource {
                building: s.building.as_deref()?,
                floor: s.floor,
                rect: s.rect,
            })
        })
        .collect();
    let (wall_boxes, wall_findings) = walls::walls(&sources, &openings);
    boxes.extend(wall_boxes);
    findings.extend(wall_findings);

    boxes::sort_boxes(&mut boxes);
    findings.sort();
    findings.dedup();
    Graybox {
        boxes,
        openings,
        floors_by_building: floors
            .into_iter()
            .map(|(b, f)| (b, f.into_iter().collect()))
            .collect(),
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_add_up_to_one_storey() {
        assert_eq!(CLEAR_HEIGHT_MM, 2_800);
        assert_eq!(CLEAR_HEIGHT_MM + 2 * SLAB_MM, coords::FLOOR_HEIGHT_MM);
    }
}
