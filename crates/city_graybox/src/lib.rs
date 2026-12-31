//! Graubox-Geometrie des Viertels (Aufgabe 3.1a, Notiz 0033).
//!
//! Aus [`DistrictDef`] und [`DistrictLayout`] entsteht eine sortierte Liste
//! achsparalleler Boxen ([`GrayBox`]): Böden, Decken, Wände mit Türöffnungen,
//! Treppen mit ihren Wänden, Lückenfüller und Dächer. Aus derselben Liste baut
//! `city_view` die Meshes; daraus entstehen auch die Kollider (3.1b) und die Nav-Eingabe
//! ([`nav`], 3.2). [`nav_geometry`] fasst sie mit Portalwahl und Slots für die
//! Simulation zusammen (3.4).
//! Fenster stehen daneben in einer eigenen Liste ([`mod@windows`], Issue #126);
//! welcher Raum vor welcher Fläche liegt, sagt [`lit`].
//! Die Möbel platziert [`placement`] (3.1b, Notiz 0035).
//!
//! Reine Rust-Logik ohne Bevy (Abhängigkeitsregel, `scripts/check-sim-deps.sh`).
//! RON liest weiterhin nur `city_content`. Intern wird in ganzen Millimetern
//! gerechnet ([`coords`]); Ausgabe in Metern über [`GrayBox::min`]/[`GrayBox::max`].

pub mod boxes;
pub mod colliders;
pub mod coords;
pub mod furniture;
mod geometry;
pub mod hull;
pub mod lit;
pub mod nav;
pub mod placement;
pub mod stairs;
pub mod switches;
pub mod validate;
pub mod walls;
pub mod windows;

pub use boxes::{BoxKind, GrayBox, PlanRect};
pub use colliders::{ColliderDesc, ColliderKind, ColliderShape, colliders};
pub use furniture::FurnitureBox;
pub use geometry::{nav_geometry, registry_nav_geometry};
pub use hull::Hole;
pub use lit::{Facing, LitFace, drawn_faces, lit_faces};
pub use nav::{
    NAV_APRON_MM, NAV_STAIR_FLIGHT_MM, NavInput, NavPoint, NavPortal, NavTile, blocks_nav,
    nav_input, nav_point_world,
};
pub use placement::decor::{DecorFinding, DecorPlacement, DecorProblem};
pub use placement::{
    Furnishing, Placement, PlacementFinding, PoseSource, Side, SlotPlacement, furnish,
    furnish_registry,
};
pub use stairs::Stair;
pub use switches::{LightSwitch, light_switches};
pub use validate::validate;
pub use walls::{Edge, Opening, WallAxis};
pub use windows::{RoomDaylight, Window, room_daylight};

use city_content::{DistrictDef, DistrictLayout};
use city_core::PlaceId;
use coords::floor_elevation_mm;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Dicke von Boden- und Deckenplatte (je 0,1 m).
pub const SLAB_MM: i32 = 100;

/// Lichte Höhe eines Raums: Bodenoberkante bis Deckenunterkante.
pub const CLEAR_HEIGHT_MM: i32 = coords::FLOOR_HEIGHT_MM - 2 * SLAB_MM;

/// Dicke des Flachdachs; es liegt auf der Wandoberkante des obersten
/// Stockwerks und reicht über die Außenwände.
pub const ROOF_THICKNESS_MM: i32 = 200;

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
    /// Eine Öffnung liegt bündig am Ende einer Wandlinie oder wird von einer
    /// Querwand angeschnitten (Tür in der Ecke).
    OpeningAtCorner { a: String, b: String },
    /// Treppe zwischen nicht benachbarten Stockwerken (keine Geometrie).
    StairsSkipFloors { a: String, b: String },
    /// Die Rechtecke der beiden Räume einer Treppe überlappen nicht.
    StairsWithoutStairwell { a: String, b: String },
    /// Die Treppe (2,4 × 3,4 m) passt nicht ins Treppenhaus (keine Geometrie).
    StairsDoNotFit { a: String, b: String },
    /// Neben der Treppe bleibt kein Durchgang von 1,2 m.
    StairsPassageTooNarrow {
        a: String,
        b: String,
        passage_mm: i32,
    },
    /// Keine Lage entlang der Achse hält die Vorzonen der Türen frei.
    StairsBlockDoor { a: String, b: String },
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
            Finding::OpeningAtCorner { a, b } => {
                write!(f, "Öffnung {a} ↔ {b} stößt an eine Ecke oder Querwand")
            }
            Finding::StairsSkipFloors { a, b } => {
                write!(
                    f,
                    "Treppe {a} ↔ {b} verbindet keine benachbarten Stockwerke"
                )
            }
            Finding::StairsWithoutStairwell { a, b } => {
                write!(f, "Treppe {a} ↔ {b}: Rechtecke überlappen nicht")
            }
            Finding::StairsDoNotFit { a, b } => {
                write!(f, "Treppe {a} ↔ {b} passt nicht ins Treppenhaus")
            }
            Finding::StairsPassageTooNarrow { a, b, passage_mm } => write!(
                f,
                "Treppe {a} ↔ {b}: Durchgang {passage_mm} mm statt 1200 mm"
            ),
            Finding::StairsBlockDoor { a, b } => {
                write!(f, "Treppe {a} ↔ {b} liegt in der Vorzone einer Tür")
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
    /// Treppen in Portal-Reihenfolge.
    pub stairs: Vec<Stair>,
    /// Fenster der Außenwände. In `boxes` bleibt die Wand dort geschlossen
    /// ([`windows`]).
    pub windows: Vec<Window>,
    /// Lücken der Gebäudehüllen (als `Filler` gefüllt).
    pub holes: Vec<Hole>,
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

    let (openings, opening_findings) = walls::openings(def, &spaces);
    findings.extend(opening_findings);
    let (stairs, stair_findings) = stairs::stairs(def, &spaces, &openings);
    findings.extend(stair_findings);

    let mut boxes = Vec::new();
    let half_wall = walls::WALL_THICKNESS_MM / 2;
    // Böden und Decken je Ort, ausgespart über den Treppen: Decke des
    // unteren, Boden des oberen Stockwerks. Der Boden deckt das ganze
    // Rechteck (er schließt die Wandlinie unter den Türöffnungen), die Decke
    // nur die Fläche innerhalb der Wände, damit sich ihre Oberseite nicht mit
    // der Wandoberkante überdeckt. Bodenstücke, die ganz im Wandband liegen
    // (der Streifen zwischen Treppenloch und Wand), entfallen: Ihre
    // Seitenfläche läge deckungsgleich auf der Wandinnenseite.
    for s in &spaces {
        let top = floor_elevation_mm(s.floor);
        // Sortiert, damit die Zerlegung nicht von der Portal-Reihenfolge
        // abhängt.
        let cut = |floor: i8| -> Vec<PlanRect> {
            let mut cuts: Vec<PlanRect> = stairs
                .iter()
                .filter(|st| st.floor == floor)
                .filter_map(|st| st.footprint.intersect(&s.rect))
                .collect();
            cuts.sort_unstable();
            cuts.dedup();
            cuts
        };
        let inner = s.rect.grow(-half_wall);
        for rect in s.rect.subtract(&cut(s.floor - 1)) {
            if !s.is_outdoor() && !rect.overlaps(&inner) {
                continue;
            }
            boxes.push(GrayBox::over(
                BoxKind::Floor,
                s.building.as_deref(),
                s.floor,
                Some(s.place),
                rect,
                top - SLAB_MM,
                top,
            ));
        }
        if s.is_outdoor() {
            continue;
        }
        let ceiling = top + CLEAR_HEIGHT_MM;
        for rect in s.rect.grow(-half_wall).subtract(&cut(s.floor)) {
            boxes.push(GrayBox::over(
                BoxKind::Ceiling,
                s.building.as_deref(),
                s.floor,
                Some(s.place),
                rect,
                ceiling,
                ceiling + SLAB_MM,
            ));
        }
    }

    for stair in &stairs {
        boxes.extend(stair.boxes());
        boxes.extend(stair.walls());
    }

    // Lücken: geschlossene Blöcke innerhalb der Wände, ihre Kanten gehen in
    // die Wände ein. Höhe wie die Wände: ein Stockwerk.
    let hulls = hull::hulls(&spaces);
    let holes = hull::holes(&spaces, &hulls);
    for hole in &holes {
        let base = floor_elevation_mm(hole.floor);
        boxes.push(GrayBox::over(
            BoxKind::Filler,
            Some(&hole.building),
            hole.floor,
            None,
            hole.rect.grow(-half_wall),
            base + walls::WALL_BOTTOM_MM,
            base + walls::WALL_HEIGHT_MM,
        ));
    }

    // Flachdach über dem obersten Stockwerk, über die Außenwände hinweg.
    for (building, hull) in &hulls {
        let Some(&top) = floors.get(building).and_then(|f| f.last()) else {
            continue;
        };
        let y = floor_elevation_mm(top) + walls::WALL_HEIGHT_MM;
        boxes.push(GrayBox::over(
            BoxKind::Roof,
            Some(building),
            top,
            None,
            hull.grow(walls::WALL_THICKNESS_MM / 2),
            y,
            y + ROOF_THICKNESS_MM,
        ));
    }

    let sources: Vec<walls::WallSource<'_>> = spaces
        .iter()
        .filter_map(|s| {
            Some(walls::WallSource {
                building: s.building.as_deref()?,
                floor: s.floor,
                rect: s.rect,
            })
        })
        .chain(holes.iter().map(|h| walls::WallSource {
            building: &h.building,
            floor: h.floor,
            rect: h.rect,
        }))
        .collect();
    let (wall_boxes, wall_findings) = walls::walls(&sources, &openings);
    boxes.extend(wall_boxes);
    findings.extend(wall_findings);

    let windows = windows::windows(def, &spaces, &openings, &stairs);

    boxes::sort_boxes(&mut boxes);
    findings.sort();
    findings.dedup();
    Graybox {
        boxes,
        openings,
        stairs,
        windows,
        holes,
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
