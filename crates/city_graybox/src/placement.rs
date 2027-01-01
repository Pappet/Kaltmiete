//! Möbel-Platzierung (Aufgabe 3.1b, Notiz 0035).
//!
//! Jedes Objekt eines Orts mit Rechteck (Raum oder Außenzone) bekommt eine
//! Pose im Grundriss: Objektursprung in ganzen mm und eine Drehung in
//! 90°-Schritten. Die Grundfläche liegt um den Versatz ihres Typs
//! (`Footprint::offset`, Issue #141) neben dem Ursprung; Slots hängen am
//! Ursprung. Alle Rechtecke kommen aus `Shape::rotated`. Ablauf je Ort,
//! Objekte nach Schlüssel:
//!
//! 1. **Posen aus dem Content** zuerst und ungeprüft; sie zählen danach als
//!    belegt. Kollidiert eine, meldet das die Prüfung (Regel 10).
//! 2. **Wände:** Rücken bündig an die Innenfläche, die Wand mit der kleinsten
//!    belegten Länge zuerst (bei Gleichstand N, O, S, W), entlang der Wand im
//!    Uhrzeigersinn in 0,1-m-Schritten. Außenzonen haben keine Wände; als Wand
//!    gelten dort nur Kanten ohne Nachbarort (freie Kanten).
//! 3. **Frei:** alle Drehungen, zeilenweise ab Nordwest im 0,5-m-Raster.
//!    Punktobjekte ohne Grundfläche (Warteschlange) kennen nur diesen
//!    Durchgang.
//! 4. Ein Kandidat gilt, wenn die Grundfläche in der Innenfläche liegt, keine
//!    Sperrfläche (Türvorzone, Treppenzone), keine andere Grundfläche (mit
//!    0,1 m Seitenabstand) und kein fremdes Freiquadrat schneidet, die eigenen
//!    Freiquadrate frei bleiben und kein fremdes schneiden (Mindestabstand
//!    0,6 m, Issue #140) und er **kein neues Erreichbarkeitsproblem**
//!    schafft (dieselbe Breitensuche wie Regel 5): Seine eigenen Slots sind
//!    über einen Zugangspunkt von jedem begehbaren Portal aus erreichbar (ist
//!    keines begehbar, genügt ein begehbarer Zugangspunkt), und was vorher
//!    erreichbar war, bleibt es. Probleme, die schon vorher bestehen (eine Content-Pose in der Tür),
//!    meldet die Prüfung beim Verursacher; die übrigen Objekte bekommen
//!    trotzdem einen Platz (Peter, 2026-12-21).
//! 5. **Rückfall:** Ohne gültigen Kandidaten steht die Grundfläche in der Mitte
//!    der Innenfläche (rot 0) und bekommt einen Befund. Jedes Objekt mit Rechteck
//!    hat damit eine Pose.
//!
//! Nur ganze mm, `BTreeMap` und feste Kandidatenreihenfolgen; Gleitkomma nur
//! beim Einlesen der Maße, einmal je Typ gerundet.

pub mod decor;

use crate::boxes::PlanRect;
use crate::coords::{floor_elevation_mm, meters_to_mm};
use crate::furniture::{FurnitureBox, furniture_boxes};
use crate::stairs::{FLIGHT_WIDTH_MM, STAIR_LENGTH_MM, STAIR_WIDTH_MM};
use crate::walls::{DOOR_APRON_MM, Edge, WALL_THICKNESS_MM, WallAxis, shared_edges, sidewalk_edge};
use crate::{Graybox, Space, spaces};
use city_content::{
    DistrictDef, DistrictLayout, ObjectType, PlacedObject, PortalKind, PoseDef, Registry,
    SlotBinding, SlotPose,
};
use city_core::PlaceId;
use city_nav::NavSettings;
use decor::{DecorFinding, DecorPlacement, decorate};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Seitlicher Mindestabstand zwischen zwei Grundflächen der Automatik.
pub const SIDE_GAP_MM: i32 = 100;
/// Kantenlänge des Freiquadrats vor einem Slot („vor jedem Slot bleibt
/// 0,6 m frei“, Entwurf 3.1). Freiquadrate verschiedener Objekte im selben Ort
/// überlappen nicht (Peter, 2026-12-22, Issue #140), Berührung ist erlaubt.
pub const SLOT_CLEARANCE_MM: i32 = 600;
/// Abstand eines Zugangspunkts von der eigenen Grundfläche.
pub const ACCESS_OFFSET_MM: i32 = 350;
/// Abstand des Zugangspunkts eines Portals hinter der Wandlinie bzw. vor dem
/// Antritt einer Treppe.
pub const PORTAL_ACCESS_MM: i32 = 450;
/// Tiefe vor dem Treppenende mit Antritt und Austritt, die für Möbel
/// gesperrt ist.
pub const STAIR_APPROACH_MM: i32 = 1_200;
/// Schritt entlang einer Wand.
pub const WALL_STEP_MM: i32 = 100;
/// Rasterweite des freien Durchgangs.
pub const FREE_STEP_MM: i32 = 500;

/// Himmelsrichtung einer Wand bzw. der Vorderseite eines Objekts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    North,
    East,
    South,
    West,
}

impl Side {
    /// Reihenfolge bei Gleichstand.
    pub const ALL: [Side; 4] = [Side::North, Side::East, Side::South, Side::West];

    /// Kurzname für Snapshots (N, O, S, W).
    pub const fn name(self) -> &'static str {
        match self {
            Side::North => "N",
            Side::East => "O",
            Side::South => "S",
            Side::West => "W",
        }
    }

    /// Richtung, in die die Vorderseite (+Z) eines Objekts mit Drehung `rot`
    /// zeigt.
    pub const fn front_of(rot: u16) -> Side {
        match rot {
            90 => Side::East,
            180 => Side::North,
            270 => Side::West,
            _ => Side::South,
        }
    }

    /// Drehung eines Objekts mit dem Rücken an dieser Wand (Vorderseite in
    /// den Raum).
    pub const fn back_to_wall_rot(self) -> u16 {
        match self {
            Side::North => 0,
            Side::East => 270,
            Side::South => 180,
            Side::West => 90,
        }
    }
}

/// Herkunft einer Pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PoseSource {
    /// Aus `PlacedObjectDef::pose` (Vorrang).
    Content,
    /// Automatik, Rücken an dieser Wand.
    Wall(Side),
    /// Automatik, freier Durchgang.
    Free,
    /// Kein gültiger Platz: Mitte der Innenfläche, mit Befund (Regel 10).
    Fallback,
}

impl PoseSource {
    /// Kurzname für Snapshots.
    pub const fn name(self) -> &'static str {
        match self {
            PoseSource::Content => "pose",
            PoseSource::Wall(side) => side.name(),
            PoseSource::Free => "frei",
            PoseSource::Fallback => "rückfall",
        }
    }
}

/// Dreht einen Objekt-Offset `(ox, oz)` (Objekt-x, Objekt-z) um `rot` Grad
/// gegen den Uhrzeigersinn von oben (wie `Quat::from_rotation_y`) und gibt
/// den Versatz im Grundriss `(dx, dy)` zurück (`dy` = Welt-Z). Tabelle statt
/// Winkelfunktionen: ganzzahlig und exakt.
pub const fn rotate(ox: i32, oz: i32, rot: u16) -> (i32, i32) {
    match rot {
        90 => (oz, -ox),
        180 => (-ox, -oz),
        270 => (-oz, ox),
        _ => (ox, oz),
    }
}

/// Blickrichtung eines Slots als `yaw` in Hundertstel Grad: dieselbe Regel
/// wie `city_core::geom::slot_facing_to_yaw`, um die Objektdrehung ergänzt
/// (`yaw = rot + facing + 180°`), ganzzahlig.
pub fn slot_yaw_cdeg(facing_deg: f32, rot: u16) -> i32 {
    let facing = (f64::from(facing_deg) * 100.0).round() as i32;
    (i32::from(rot) * 100 + facing + 18_000).rem_euclid(36_000)
}

/// Platz eines Slots in der Welt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotPlacement {
    pub slot: String,
    /// Slot-Punkt in der Welt `[X, Y, Z]` (mm), Y auf der Bodenoberkante plus
    /// Offset.
    pub point_mm: [i32; 3],
    /// Blickrichtung als `yaw` in Hundertstel Grad (0 = Norden, positiv gegen
    /// den Uhrzeigersinn von oben), wie später `NavGeometry` (E11).
    pub yaw_cdeg: i32,
    /// Zugangspunkte im Grundriss `[x, y]` (mm), der erste zuerst; einer muss
    /// erreichbar sein (Regel 5).
    pub access_mm: Vec<[i32; 2]>,
    /// Körperhaltung (nur Ansicht).
    pub pose: SlotPose,
    pub binding: SlotBinding,
    /// Freiquadrat (0,6 × 0,6 m um den ersten Zugangspunkt), das andere
    /// Möbel nicht schneiden dürfen; `None` bei Slots auf dem Objekt (Bett,
    /// Dusche, Sofa, Haltestelle).
    pub clearance: Option<PlanRect>,
}

/// Pose eines Objekts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Schlüssel des Objekts (`PlacedObject::key`).
    pub object: String,
    pub object_type: String,
    pub place: PlaceId,
    /// Schlüssel des Orts.
    pub place_key: String,
    pub building: Option<String>,
    pub floor: i8,
    pub pose: PoseDef,
    pub source: PoseSource,
    /// Grundfläche im Grundriss; `None` bei Punktobjekten.
    pub footprint: Option<PlanRect>,
    /// Höhe der Grundfläche (mm), 0 bei Punktobjekten.
    pub height_mm: i32,
    pub slots: Vec<SlotPlacement>,
}

/// Befund der Platzierung (Geometrie). `city_graybox::validate` macht daraus
/// `city_content::Finding` zu Regel 5 bzw. 10.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlacementFinding {
    /// Die Automatik fand keinen gültigen Platz (Rückfall-Pose).
    NoPlace { object: String, place: String },
    /// Die Grundfläche ragt aus der Innenfläche (in eine Wand oder aus dem Ort).
    OutsideInner { object: String, place: String },
    /// Zwei Grundflächen überlappen.
    Overlap { object: String, other: String },
    /// Die Grundfläche liegt in der Vorzone einer Tür.
    InDoorApron {
        object: String,
        a: String,
        b: String,
    },
    /// Die Grundfläche liegt in der Zone einer Treppe (Treppe, Antritt oder
    /// Austritt, Durchgang).
    InStairZone {
        object: String,
        a: String,
        b: String,
    },
    /// Das Freiquadrat eines Slots liegt in der Vorzone einer Tür.
    ClearanceInDoorApron {
        object: String,
        slot: String,
        a: String,
        b: String,
    },
    /// Das Freiquadrat eines Slots schneidet eine fremde Grundfläche.
    ClearanceBlocked {
        object: String,
        slot: String,
        other: String,
    },
    /// Der Zugangspunkt eines Portals ist im Ort nicht begehbar.
    PortalNotWalkable { place: String, a: String, b: String },
    /// Kein Zugangspunkt eines Slots ist begehbar.
    SlotNotWalkable { object: String, slot: String },
    /// Ein Slot ist von einem Portal des Orts aus nicht erreichbar.
    SlotUnreachable {
        object: String,
        slot: String,
        a: String,
        b: String,
    },
    /// Das Freiquadrat eines Slots liegt in der Zone einer Treppe (Issue
    /// #137: so streng wie die Automatik). Ein Freiquadrat außerhalb der
    /// Innenfläche braucht keinen eigenen Befund: Sein Zugangspunkt ist dann
    /// nicht begehbar, das meldet Regel 5 ([`Self::SlotNotWalkable`]).
    ClearanceInStairZone {
        object: String,
        slot: String,
        a: String,
        b: String,
    },
    /// Freiquadrate zweier Objekte überlappen (Issue #140); je Slot-Paar ein
    /// Befund. Slots desselben Objekts (Warteschlange) zählen nicht, Slots auf
    /// dem Objekt (Bett, Dusche, Sofa, Haltestelle) haben kein Freiquadrat.
    ClearanceOverlap {
        object: String,
        slot: String,
        other: String,
        other_slot: String,
    },
}

impl PlacementFinding {
    /// `true` für Regel 5 (begehbar, erreichbar), `false` für Regel 10.
    pub const fn is_reachability(&self) -> bool {
        matches!(
            self,
            PlacementFinding::PortalNotWalkable { .. }
                | PlacementFinding::SlotNotWalkable { .. }
                | PlacementFinding::SlotUnreachable { .. }
        )
    }

    /// Betroffenes Element: Objekt bzw. Ort.
    pub fn id(&self) -> &str {
        match self {
            PlacementFinding::NoPlace { object, .. }
            | PlacementFinding::OutsideInner { object, .. }
            | PlacementFinding::Overlap { object, .. }
            | PlacementFinding::InDoorApron { object, .. }
            | PlacementFinding::InStairZone { object, .. }
            | PlacementFinding::ClearanceInDoorApron { object, .. }
            | PlacementFinding::ClearanceBlocked { object, .. }
            | PlacementFinding::SlotNotWalkable { object, .. }
            | PlacementFinding::SlotUnreachable { object, .. }
            | PlacementFinding::ClearanceInStairZone { object, .. }
            | PlacementFinding::ClearanceOverlap { object, .. } => object,
            PlacementFinding::PortalNotWalkable { place, .. } => place,
        }
    }
}

impl fmt::Display for PlacementFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlacementFinding::NoPlace { object, place } => write!(
                f,
                "kein gültiger Platz für `{object}` in `{place}` (Rückfall-Pose in der Raummitte)"
            ),
            PlacementFinding::OutsideInner { object, place } => write!(
                f,
                "Grundfläche von `{object}` ragt aus der Innenfläche von `{place}`"
            ),
            PlacementFinding::Overlap { object, other } => {
                write!(f, "Grundfläche von `{object}` überlappt `{other}`")
            }
            PlacementFinding::InDoorApron { object, a, b } => write!(
                f,
                "Grundfläche von `{object}` liegt in der Vorzone der Tür `{a} ↔ {b}`"
            ),
            PlacementFinding::InStairZone { object, a, b } => write!(
                f,
                "Grundfläche von `{object}` liegt in der Zone der Treppe `{a} ↔ {b}`"
            ),
            PlacementFinding::ClearanceInDoorApron { object, slot, a, b } => write!(
                f,
                "Freiquadrat vor Slot `{object}.{slot}` liegt in der Vorzone der Tür `{a} ↔ {b}`"
            ),
            PlacementFinding::ClearanceBlocked {
                object,
                slot,
                other,
            } => write!(
                f,
                "Freiquadrat vor Slot `{object}.{slot}` schneidet die Grundfläche von `{other}`"
            ),
            PlacementFinding::PortalNotWalkable { a, b, .. } => {
                write!(f, "Portal `{a} ↔ {b}`: Zugangspunkt im Ort nicht begehbar")
            }
            PlacementFinding::SlotNotWalkable { object, slot } => {
                write!(f, "Slot `{object}.{slot}`: kein Zugangspunkt begehbar")
            }
            PlacementFinding::SlotUnreachable { object, slot, a, b } => write!(
                f,
                "Slot `{object}.{slot}` von Portal `{a} ↔ {b}` nicht erreichbar"
            ),
            PlacementFinding::ClearanceInStairZone { object, slot, a, b } => write!(
                f,
                "Freiquadrat vor Slot `{object}.{slot}` liegt in der Zone der Treppe `{a} ↔ {b}`"
            ),
            PlacementFinding::ClearanceOverlap {
                object,
                slot,
                other,
                other_slot,
            } => write!(
                f,
                "Freiquadrat vor Slot `{object}.{slot}` überlappt das vor `{other}.{other_slot}`"
            ),
        }
    }
}

/// Ergebnis der Platzierung eines Viertels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Furnishing {
    /// Je Objekt mit Rechteck eine Pose, sortiert nach Objekt-Schlüssel.
    /// Objekte an abstrakten Orten (Außenwelt), mit unbekanntem Typ und mit
    /// ungültiger Grundfläche oder Pose (Ladeprüfung) fehlen.
    pub placements: Vec<Placement>,
    /// Möbel-Quader (Welt, mm), sortiert nach (Gebäude, Stockwerk, Objekt).
    pub boxes: Vec<FurnitureBox>,
    /// Befunde der Prüfung (Regeln 5 und 10), sortiert.
    pub findings: Vec<PlacementFinding>,
    /// Kulisse, in der Reihenfolge des Contents (Notiz 0075). [`furnish`] lässt sie leer,
    /// [`furnish_registry`] stellt sie nach den Möbeln auf.
    pub decor: Vec<DecorPlacement>,
    pub decor_findings: Vec<DecorFinding>,
}

/// So weit darf ein Treffpunkt neben seinem Quader liegen (mm): Rundung und
/// `f32` des Strahls.
const HIT_TOLERANCE_MM: i64 = 5;

impl Furnishing {
    /// Möbel am Treffpunkt eines Strahls (Welt, mm): der nächste Quader,
    /// höchstens 5 mm entfernt, bei Gleichstand der erste der Liste.
    ///
    /// Nur für Punkte auf einem Möbel-Kollider: Auch die Wand 3 mm neben einem
    /// Schrank läge nah genug.
    pub fn box_at(&self, p_mm: [i32; 3]) -> Option<&FurnitureBox> {
        let off_squared = |b: &FurnitureBox| -> i64 {
            (0..3)
                .map(|i| i64::from(p_mm[i] - p_mm[i].clamp(b.min_mm[i], b.max_mm[i])).pow(2))
                .sum()
        };
        let (off, b) = self
            .boxes
            .iter()
            .map(|b| (off_squared(b), b))
            .min_by_key(|(off, _)| *off)?;
        (off <= HIT_TOLERANCE_MM.pow(2)).then_some(b)
    }
}

// ---------------------------------------------------------------------------
// Objektform je Typ (einmal aus `f32` gerundet)
// ---------------------------------------------------------------------------

/// Slot eines Typs in Objektkoordinaten (mm).
#[derive(Clone, Debug)]
struct SlotShape {
    id: String,
    offset: [i32; 3],
    facing: f32,
    pose: SlotPose,
    binding: SlotBinding,
    /// Zugangspunkte `(ox, oz)` in Objektkoordinaten.
    access: Vec<(i32, i32)>,
    /// Slot auf dem Objekt: kein Freiquadrat, Zugang von vorn oder der Seite.
    on_object: bool,
}

/// Form eines Objekttyps.
#[derive(Clone, Debug)]
struct Shape {
    /// Grundfläche in Objektkoordinaten (mm, `x` = Objekt-x, `y` = Objekt-z)
    /// um den Ursprung, mit dem Versatz des Typs.
    foot: Option<PlanRect>,
    height_mm: i32,
    slots: Vec<SlotShape>,
}

impl Shape {
    fn of(object: &ObjectType) -> Self {
        let mm = |m: f32| meters_to_mm(f64::from(m));
        let foot = object.footprint.map(|f| {
            let (w, d) = (mm(f.width), mm(f.depth));
            let x0 = mm(f.offset.0) - w.div_euclid(2);
            let z0 = mm(f.offset.1) - d.div_euclid(2);
            PlanRect::new(x0, z0, x0 + w, z0 + d)
        });
        let slots = object
            .slots
            .iter()
            .map(|s| {
                let (ox, oy, oz) = (mm(s.offset.0), mm(s.offset.1), mm(s.offset.2));
                let (access, on_object) = match foot {
                    None => (vec![(ox, oz)], false),
                    Some(f) => {
                        let on = strictly_inside(&f, [ox, oz]);
                        // Zugang auf der Seite des Slots, von der Kante der
                        // Grundfläche aus (nicht vom Ursprung).
                        let (z, too_close) = if oz < 0 {
                            let z = f.y0 - ACCESS_OFFSET_MM;
                            (z, oz > z)
                        } else {
                            let z = f.y1 + ACCESS_OFFSET_MM;
                            (z, oz < z)
                        };
                        let front = (ox.clamp(f.x0, f.x1), z);
                        if on {
                            // Projektplan Regel 5: „freier Zugang von
                            // mindestens einer Seite“ (vorn, links, rechts).
                            let (left, right) = (f.x0 - ACCESS_OFFSET_MM, f.x1 + ACCESS_OFFSET_MM);
                            (vec![front, (left, oz), (right, oz)], true)
                        } else if too_close {
                            (vec![front], false)
                        } else {
                            (vec![(ox, oz)], false)
                        }
                    }
                };
                SlotShape {
                    id: s.id.clone(),
                    offset: [ox, oy, oz],
                    facing: s.facing,
                    pose: s.pose,
                    binding: s.binding,
                    access,
                    on_object,
                }
            })
            .collect();
        Self {
            foot,
            height_mm: object.footprint.map_or(0, |f| mm(f.height)),
            slots,
        }
    }

    /// Grundfläche nach der Drehung, relativ zum Objektursprung im Grundriss.
    /// Die einzige Stelle, die Maße, Versatz und Drehung verrechnet.
    fn rotated(&self, rot: u16) -> Option<PlanRect> {
        let f = self.foot?;
        let (ax, ay) = rotate(f.x0, f.y0, rot);
        let (bx, by) = rotate(f.x1, f.y1, rot);
        Some(PlanRect::new(
            ax.min(bx),
            ay.min(by),
            ax.max(bx),
            ay.max(by),
        ))
    }

    /// Grundfläche im Grundriss.
    fn footprint(&self, pose: PoseDef) -> Option<PlanRect> {
        let r = self.rotated(pose.rot)?;
        Some(PlanRect::new(
            pose.x_mm + r.x0,
            pose.y_mm + r.y0,
            pose.x_mm + r.x1,
            pose.y_mm + r.y1,
        ))
    }

    fn slots(&self, pose: PoseDef, floor: i8) -> Vec<SlotPlacement> {
        let at = |(ox, oz): (i32, i32)| {
            let (dx, dy) = rotate(ox, oz, pose.rot);
            [pose.x_mm + dx, pose.y_mm + dy]
        };
        let half = SLOT_CLEARANCE_MM / 2;
        self.slots
            .iter()
            .map(|s| {
                let access_mm: Vec<[i32; 2]> = s.access.iter().copied().map(at).collect();
                let p = at((s.offset[0], s.offset[2]));
                let clearance = (!s.on_object).then(|| {
                    let [x, y] = access_mm[0];
                    PlanRect::new(x - half, y - half, x + half, y + half)
                });
                SlotPlacement {
                    slot: s.id.clone(),
                    point_mm: [p[0], floor_elevation_mm(floor) + s.offset[1], p[1]],
                    yaw_cdeg: slot_yaw_cdeg(s.facing, pose.rot),
                    access_mm,
                    pose: s.pose,
                    binding: s.binding,
                    clearance,
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Flächen je Ort
// ---------------------------------------------------------------------------

/// Sperr- oder Zugangsfläche mit dem Portal, aus dem sie stammt.
#[derive(Clone, Copy, Debug)]
struct PortalRect {
    rect: PlanRect,
    portal: usize,
}

/// Zugangspunkt eines Portals im Ort.
#[derive(Clone, Copy, Debug)]
struct PortalPoint {
    point: [i32; 2],
    portal: usize,
}

/// Flächen eines Orts für Platzierung und Prüfung.
#[derive(Clone, Debug)]
pub(crate) struct Room {
    key: String,
    inner: PlanRect,
    /// Türvorzonen (Türen, Durchgänge, Gehweg-Übergänge), im Rechteck.
    aprons: Vec<PortalRect>,
    /// Treppenzonen (Treppe, Antritt bzw. Austritt, Durchgang), im Rechteck.
    stair_zones: Vec<PortalRect>,
    /// Für Personen gesperrt: Treppengrundflächen (unten die Läufe, oben das
    /// Loch).
    stair_blocks: Vec<PlanRect>,
    starts: Vec<PortalPoint>,
    /// Wände für den ersten Durchgang (N, O, S, W).
    walls: [bool; 4],
}

impl Room {
    fn new(space: &Space, all: &[Space], def: &DistrictDef, gb: &Graybox) -> Self {
        let rect = space.rect;
        let half_wall = WALL_THICKNESS_MM / 2;
        let mut inner = if space.is_outdoor() {
            rect
        } else {
            rect.grow(-half_wall)
        };
        let mut walls = [true; 4];
        if space.is_outdoor() {
            // Außenzonen: Wände nur an freien Kanten. An Kanten zu einem Raum
            // reicht dessen Außenwand 0,1 m in die Zone; dort endet die
            // Innenfläche an der Wandfläche.
            for (i, side) in Side::ALL.iter().enumerate() {
                for other in all {
                    if other.key == space.key || other.floor != space.floor {
                        continue;
                    }
                    let touches = shared_edges(&rect, &other.rect)
                        .iter()
                        .any(|e| edge_side(&rect, e) == Some(*side));
                    if !touches {
                        continue;
                    }
                    walls[i] = false;
                    if !other.is_outdoor() {
                        match side {
                            Side::North => inner.y0 = rect.y0 + half_wall,
                            Side::South => inner.y1 = rect.y1 - half_wall,
                            Side::West => inner.x0 = rect.x0 + half_wall,
                            Side::East => inner.x1 = rect.x1 - half_wall,
                        }
                    }
                }
            }
        }

        let mut aprons = Vec::new();
        let mut starts = Vec::new();
        let mut push_portal = |edge: &Edge, portal: usize| {
            if let Some(r) = edge.band(DOOR_APRON_MM).intersect(&rect) {
                aprons.push(PortalRect { rect: r, portal });
            }
            let mid = (edge.from + edge.to).div_euclid(2);
            for d in [-PORTAL_ACCESS_MM, PORTAL_ACCESS_MM] {
                let point = match edge.axis {
                    WallAxis::AlongX => [mid, edge.line + d],
                    WallAxis::AlongZ => [edge.line + d, mid],
                };
                if strictly_inside(&rect, point) {
                    starts.push(PortalPoint { point, portal });
                }
            }
        };
        for o in &gb.openings {
            if o.a == space.place || o.b == space.place {
                push_portal(&o.edge, o.portal);
            }
        }
        // Gehweg-Übergänge zwischen Außenzonen: dasselbe Band wie eine Tür.
        let by_key: BTreeMap<&str, &Space> = all.iter().map(|s| (s.key.as_str(), s)).collect();
        for (index, portal) in def.portals.iter().enumerate() {
            if portal.kind != PortalKind::Sidewalk
                || (portal.a != space.key && portal.b != space.key)
            {
                continue;
            }
            let (Some(a), Some(b), Some((px, py))) = (
                by_key.get(portal.a.as_str()),
                by_key.get(portal.b.as_str()),
                portal.position,
            ) else {
                continue;
            };
            let pos = (meters_to_mm(f64::from(px)), meters_to_mm(f64::from(py)));
            let Some(edge) = sidewalk_edge(&a.rect, &b.rect, pos) else {
                continue;
            };
            push_portal(&edge, index);
        }

        let mut stair_zones = Vec::new();
        let mut stair_blocks = Vec::new();
        for st in &gb.stairs {
            let lower = st.lower == space.place;
            let upper = st.upper == space.place;
            if !lower && !upper {
                continue;
            }
            let f = st.footprint;
            let well = st.stairwell.grow(-half_wall);
            let (u_start, v_wall, across) = match st.axis {
                WallAxis::AlongX => (f.x0, f.y1, (well.y0, well.y1)),
                WallAxis::AlongZ => (f.y0, f.x1, (well.x0, well.x1)),
            };
            let zone = st.rect(
                u_start - STAIR_APPROACH_MM,
                u_start + STAIR_LENGTH_MM,
                across.0,
                across.1,
            );
            if let Some(r) = zone.intersect(&rect) {
                stair_zones.push(PortalRect {
                    rect: r,
                    portal: st.portal,
                });
            }
            if let Some(r) = f.intersect(&rect) {
                stair_blocks.push(r);
            }
            // Antritt unten am Wandlauf, Austritt oben am Innenlauf. Der
            // Punkt zählt immer, auch hinter der Stirnwand (Treppe bündig an
            // der Wand): Das Raster klemmt ihn auf eine unbegehbare Randzelle,
            // und Regel 5 meldet das Portal, statt es ungeprüft zu lassen.
            let lanes = [
                (lower, v_wall - FLIGHT_WIDTH_MM / 2),
                (upper, v_wall - STAIR_WIDTH_MM + FLIGHT_WIDTH_MM / 2),
            ];
            for (here, v) in lanes {
                let u = u_start - PORTAL_ACCESS_MM;
                let point = match st.axis {
                    WallAxis::AlongX => [u, v],
                    WallAxis::AlongZ => [v, u],
                };
                if here {
                    starts.push(PortalPoint {
                        point,
                        portal: st.portal,
                    });
                }
            }
        }
        stair_blocks.sort_unstable();
        stair_blocks.dedup();

        Self {
            key: space.key.clone(),
            inner,
            aprons,
            stair_zones,
            stair_blocks,
            starts,
            walls,
        }
    }

    fn hard(&self) -> impl Iterator<Item = &PlanRect> {
        self.aprons.iter().chain(&self.stair_zones).map(|p| &p.rect)
    }
}

/// Seite des Rechtecks `rect`, auf der die Kante `e` liegt.
fn edge_side(rect: &PlanRect, e: &Edge) -> Option<Side> {
    match e.axis {
        WallAxis::AlongX if e.line == rect.y0 => Some(Side::North),
        WallAxis::AlongX if e.line == rect.y1 => Some(Side::South),
        WallAxis::AlongZ if e.line == rect.x0 => Some(Side::West),
        WallAxis::AlongZ if e.line == rect.x1 => Some(Side::East),
        _ => None,
    }
}

const fn strictly_inside(rect: &PlanRect, p: [i32; 2]) -> bool {
    rect.x0 < p[0] && p[0] < rect.x1 && rect.y0 < p[1] && p[1] < rect.y1
}

// ---------------------------------------------------------------------------
// Begehbarkeit (Regel 5)
// ---------------------------------------------------------------------------

/// Raster für Regel 5: Zellen von [`NavSettings::cell_size`] ab der
/// Nordwestecke der Innenfläche. Eine Zelle ist begehbar, wenn das Quadrat
/// ± [`NavSettings::agent_radius`] um ihre Mitte in der Innenfläche liegt und
/// keine gesperrte Fläche schneidet (etwas strenger als ein Kreis).
///
/// Es hält nur die begehbaren Zeilenstücke: Beim Platzieren wird es je Kandidat
/// kopiert, gesperrt und durchsucht, und jeder Weltaufbau platziert (Notiz 0092).
#[derive(Clone, Debug)]
pub(crate) struct WalkGrid {
    x0: i32,
    y0: i32,
    nx: i32,
    ny: i32,
    cell: i32,
    radius: i32,
    /// Nach Zeile und Anfang sortiert; zwei Stücke einer Zeile berühren sich nicht.
    runs: Vec<Run>,
}

/// Begehbare Zellen `from..to` der Zeile `row`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    row: i32,
    from: i32,
    to: i32,
}

impl WalkGrid {
    pub(crate) fn new(inner: &PlanRect) -> Self {
        let nav = NavSettings::default();
        let cell = meters_to_mm(f64::from(nav.cell_size)).max(1);
        let radius = meters_to_mm(f64::from(nav.agent_radius));
        let (nx, ny) = ((inner.width() / cell).max(0), (inner.depth() / cell).max(0));
        let mut grid = Self {
            x0: inner.x0,
            y0: inner.y0,
            nx,
            ny,
            cell,
            radius,
            runs: Vec::new(),
        };
        let fits = |c: i32, from: i32, to: i32| from <= c - radius && c + radius <= to;
        let wide = |&i: &i32| fits(grid.center(i, 0).0, inner.x0, inner.x1);
        let deep = |&j: &i32| fits(grid.center(0, j).1, inner.y0, inner.y1);
        let from = (0..nx).find(wide);
        let to = (0..nx).rfind(wide);
        if let Some((from, last)) = from.zip(to) {
            let to = last + 1;
            let rows = (0..ny).filter(deep);
            grid.runs = rows.map(|row| Run { row, from, to }).collect();
        }
        grid
    }

    const fn center(&self, i: i32, j: i32) -> (i32, i32) {
        (
            self.x0 + i * self.cell + self.cell / 2,
            self.y0 + j * self.cell + self.cell / 2,
        )
    }

    /// Sperrt alle Zellen, deren Quadrat `rect` echt schneidet.
    pub(crate) fn block(&mut self, rect: &PlanRect) {
        let r = self.radius;
        // Zellmitte cx mit cx − r < x1 und x0 < cx + r.
        let lo = |a: i32, origin: i32| (a - r - origin - self.cell / 2).div_euclid(self.cell) + 1;
        let hi = |b: i32, origin: i32| (b + r - origin - self.cell / 2 - 1).div_euclid(self.cell);
        let (i0, i1) = (
            lo(rect.x0, self.x0).max(0),
            hi(rect.x1, self.x0).min(self.nx - 1),
        );
        let (j0, j1) = (
            lo(rect.y0, self.y0).max(0),
            hi(rect.y1, self.y0).min(self.ny - 1),
        );
        if i0 > i1 || j0 > j1 {
            return;
        }
        let runs = self.runs.iter().flat_map(|&run| {
            let hit = (j0..=j1).contains(&run.row) && run.from <= i1 && i0 < run.to;
            let west = Run {
                to: if hit { i0 } else { run.to },
                ..run
            };
            let east = Run {
                from: if hit { i1 + 1 } else { run.to },
                ..run
            };
            [west, east].into_iter().filter(|r| r.from < r.to)
        });
        self.runs = runs.collect();
    }

    /// Zelle eines Punkts als Spalte und Zeile (abgerundet, auf das Raster geklemmt);
    /// `None`, wenn das Raster leer ist.
    fn cell_of(&self, p: [i32; 2]) -> Option<(i32, i32)> {
        if self.nx == 0 || self.ny == 0 {
            return None;
        }
        let i = (p[0] - self.x0).div_euclid(self.cell).clamp(0, self.nx - 1);
        let j = (p[1] - self.y0).div_euclid(self.cell).clamp(0, self.ny - 1);
        Some((i, j))
    }

    /// Index des Zeilenstücks, in dem die Zelle liegt; `None`, wenn sie nicht begehbar ist.
    fn run_at(&self, (i, j): (i32, i32)) -> Option<usize> {
        let k = self.runs.partition_point(|r| (r.row, r.to) <= (j, i));
        let run = self.runs.get(k)?;
        (run.row == j && run.from <= i).then_some(k)
    }

    /// Zeilenstück unter einem Punkt.
    fn walkable(&self, p: [i32; 2]) -> Option<usize> {
        self.run_at(self.cell_of(p)?)
    }

    /// Je Zeilenstück die Nummer seiner zusammenhängenden Fläche (4er-Nachbarschaft).
    fn areas(&self) -> Vec<usize> {
        let mut parent: Vec<usize> = (0..self.runs.len()).collect();
        let root = |parent: &[usize], mut k: usize| {
            while parent[k] != k {
                k = parent[k];
            }
            k
        };
        // Erstes Stück der Zeile darüber, das noch an `k` oder spätere grenzen kann.
        let mut above = 0;
        for (k, run) in self.runs.iter().enumerate() {
            let past = |r: &Run| (r.row, r.to) <= (run.row - 1, run.from);
            while past(&self.runs[above]) {
                above += 1;
            }
            let touching = self.runs[above..k].iter();
            let touching = touching.take_while(|r| r.row < run.row && r.from < run.to);
            for l in (above..k).take(touching.count()) {
                let [a, b] = [k, l].map(|k| root(&parent, k));
                parent[a.max(b)] = a.min(b);
            }
        }
        // Die Wurzel hat immer den kleineren Index, ist also schon aufgelöst.
        for k in 0..parent.len() {
            parent[k] = parent[parent[k]];
        }
        parent
    }
}

/// Belegung eines Orts während Platzierung und Prüfung.
#[derive(Clone, Debug)]
struct Item {
    key: String,
    footprint: Option<PlanRect>,
    slots: Vec<SlotPlacement>,
}

impl Item {
    /// Slot-IDs mit ihren Freiquadraten.
    fn clearances(&self) -> impl Iterator<Item = (&str, &PlanRect)> {
        self.slots
            .iter()
            .filter_map(|s| Some((s.slot.as_str(), s.clearance.as_ref()?)))
    }
}

/// Problem der Erreichbarkeit (Indizes in `starts`, Belegung, Slots).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    PortalNotWalkable(usize),
    SlotNotWalkable(usize, usize),
    SlotUnreachable(usize, usize, usize),
}

/// Je Portal-Zugangspunkt, welche Zeilenstücke des Rasters von ihm aus erreichbar sind;
/// `None` für Punkte, die nicht begehbar sind.
fn floods(room: &Room, grid: &WalkGrid) -> Vec<Option<Vec<bool>>> {
    let areas = grid.areas();
    let flood = |k: usize| areas.iter().map(|&area| area == areas[k]).collect();
    room.starts
        .iter()
        .map(|start| grid.walkable(start.point).map(flood))
        .collect()
}

/// Regel 5 für einen Ort: Jeder Slot ist über mindestens einen Zugangspunkt
/// von jedem (begehbaren) Portal-Zugangspunkt erreichbar.
fn reach(room: &Room, grid: &WalkGrid, items: &[&Item]) -> Vec<Reach> {
    let floods = floods(room, grid);
    let mut out: Vec<Reach> = floods
        .iter()
        .enumerate()
        .filter(|(_, f)| f.is_none())
        .map(|(k, _)| Reach::PortalNotWalkable(k))
        .collect();
    for (i, item) in items.iter().enumerate() {
        for (s, slot) in item.slots.iter().enumerate() {
            let mut problem = None;
            for &p in &slot.access_mm {
                let Some(c) = grid.walkable(p) else {
                    problem.get_or_insert(Reach::SlotNotWalkable(i, s));
                    continue;
                };
                let missing = floods
                    .iter()
                    .position(|f| f.as_ref().is_some_and(|f| !f[c]));
                match missing {
                    Some(k) => problem = Some(Reach::SlotUnreachable(i, s, k)),
                    None => {
                        problem = None;
                        break;
                    }
                }
            }
            out.extend(problem);
        }
    }
    out
}

/// Kleinste Einheit eines Erreichbarkeitsproblems, für den Vergleich vor und
/// nach einem Kandidaten (Indizes in `starts`, Belegung, Slots).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ReachFact {
    /// Portal-Zugangspunkt nicht begehbar.
    Portal(usize),
    /// Kein Zugangspunkt des Slots begehbar.
    SlotNotWalkable(usize, usize),
    /// Kein Zugangspunkt des Slots ist von diesem Portal aus erreichbar.
    SlotFrom(usize, usize, usize),
    /// Jedes Portal erreicht einen Zugangspunkt, aber keiner ist von allen
    /// aus erreichbar.
    SlotSplit(usize, usize),
}

/// Alle Erreichbarkeitsprobleme eines Orts als Menge kleinster Einheiten.
/// Leer genau dann, wenn [`reach`] nichts meldet. Mehr Sperrfläche kann
/// Einheiten nur hinzufügen (oder eine Teilung in `SlotFrom` verwandeln), so
/// zeigt der Vergleich mit dem Stand vor einem Kandidaten, ob er ein neues
/// Problem schafft.
fn reach_facts(room: &Room, grid: &WalkGrid, items: &[&Item]) -> BTreeSet<ReachFact> {
    let floods = floods(room, grid);
    let mut out: BTreeSet<ReachFact> = floods
        .iter()
        .enumerate()
        .filter(|(_, f)| f.is_none())
        .map(|(k, _)| ReachFact::Portal(k))
        .collect();
    for (i, item) in items.iter().enumerate() {
        for (s, slot) in item.slots.iter().enumerate() {
            let cells: Vec<usize> = slot
                .access_mm
                .iter()
                .filter_map(|&p| grid.walkable(p))
                .collect();
            if cells.is_empty() {
                out.insert(ReachFact::SlotNotWalkable(i, s));
                continue;
            }
            let from_all = |c: usize| floods.iter().flatten().all(|f| f[c]);
            if cells.iter().any(|&c| from_all(c)) {
                continue;
            }
            let before = out.len();
            for (k, f) in floods.iter().enumerate() {
                if let Some(f) = f
                    && !cells.iter().any(|&c| f[c])
                {
                    out.insert(ReachFact::SlotFrom(i, s, k));
                }
            }
            if out.len() == before {
                out.insert(ReachFact::SlotSplit(i, s));
            }
        }
    }
    out
}

fn walk_grid(room: &Room, items: &[&Item]) -> WalkGrid {
    let mut grid = WalkGrid::new(&room.inner);
    for r in &room.stair_blocks {
        grid.block(r);
    }
    for f in items.iter().filter_map(|i| i.footprint.as_ref()) {
        grid.block(f);
    }
    grid
}

// ---------------------------------------------------------------------------
// Platzierung
// ---------------------------------------------------------------------------

/// Kandidat: Pose und Herkunft.
type Candidate = (PoseDef, PoseSource);

/// Pose, bei der die Nordwestecke der gedrehten Grundfläche `rotated`
/// (relativ zum Ursprung) auf `(x, y)` liegt.
const fn pose_at_corner(rotated: &PlanRect, x: i32, y: i32, rot: u16) -> PoseDef {
    PoseDef::new(x - rotated.x0, y - rotated.y0, rot)
}

/// Kandidaten an einer Wand, im Uhrzeigersinn ab ihrer Ecke; keine für
/// Punktobjekte.
fn wall_candidates(inner: &PlanRect, shape: &Shape, side: Side) -> Vec<Candidate> {
    let rot = side.back_to_wall_rot();
    let Some(foot) = shape.rotated(rot) else {
        return Vec::new();
    };
    // Breite und Tiefe im Grundriss; `push` nimmt die Nordwestecke.
    let (w, d, step) = (foot.width(), foot.depth(), WALL_STEP_MM);
    let mut out = Vec::new();
    let mut push = |x: i32, y: i32| {
        out.push((pose_at_corner(&foot, x, y, rot), PoseSource::Wall(side)));
    };
    match side {
        Side::North => {
            let mut x = inner.x0;
            while x + w <= inner.x1 {
                push(x, inner.y0);
                x += step;
            }
        }
        Side::East => {
            let mut y = inner.y0;
            while y + d <= inner.y1 {
                push(inner.x1 - w, y);
                y += step;
            }
        }
        Side::South => {
            let mut x = inner.x1;
            while x - w >= inner.x0 {
                push(x - w, inner.y1 - d);
                x -= step;
            }
        }
        Side::West => {
            let mut y = inner.y1;
            while y - d >= inner.y0 {
                push(inner.x0, y - d);
                y -= step;
            }
        }
    }
    out
}

/// Kandidaten des freien Durchgangs: je Drehung zeilenweise ab Nordwest,
/// gemessen an der Nordwestecke der Grundfläche.
fn free_candidates(inner: &PlanRect, shape: &Shape) -> Vec<Candidate> {
    let mut out = Vec::new();
    for rot in PoseDef::ROTATIONS {
        let foot = shape.rotated(rot).unwrap_or(PlanRect::new(0, 0, 0, 0));
        let mut y = inner.y0;
        while y + foot.depth() <= inner.y1 {
            let mut x = inner.x0;
            while x + foot.width() <= inner.x1 {
                out.push((pose_at_corner(&foot, x, y, rot), PoseSource::Free));
                x += FREE_STEP_MM;
            }
            y += FREE_STEP_MM;
        }
    }
    out
}

/// Geometrische Bedingungen (a)–(c) eines Kandidaten.
fn fits(room: &Room, cand: &Item, placed: &[&Item]) -> bool {
    if let Some(f) = &cand.footprint {
        if !room.inner.contains_rect(f) || room.hard().any(|h| h.overlaps(f)) {
            return false;
        }
        let grown = f.grow(SIDE_GAP_MM);
        for p in placed {
            if p.footprint.is_some_and(|g| g.overlaps(&grown)) {
                return false;
            }
            if p.clearances().any(|(_, k)| k.overlaps(f)) {
                return false;
            }
        }
    }
    cand.clearances().all(|(_, k)| {
        room.inner.contains_rect(k)
            && !room.hard().any(|h| h.overlaps(k))
            && !placed.iter().any(|p| {
                p.footprint.is_some_and(|g| g.overlaps(k))
                    || p.clearances().any(|(_, c)| c.overlaps(k))
            })
    })
}

/// Belegte Wandlänge je Seite (Grundflächen der Wand-Posen).
fn used_lengths(placements: &[(Placement, Item)]) -> [i32; 4] {
    let mut used = [0; 4];
    for (p, _) in placements {
        if let (PoseSource::Wall(side), Some(f)) = (p.source, p.footprint) {
            let i = Side::ALL.iter().position(|s| *s == side).unwrap_or(0);
            used[i] += match side {
                Side::North | Side::South => f.width(),
                Side::East | Side::West => f.depth(),
            };
        }
    }
    used
}

fn place_room(
    room: &Room,
    space: &Space,
    objects: &[(&PlacedObject, Shape)],
) -> Vec<(Placement, Item)> {
    let make = |obj: &PlacedObject, shape: &Shape, pose: PoseDef, source| {
        let placement = Placement {
            object: obj.key.clone(),
            object_type: obj.object_type.clone(),
            place: space.place,
            place_key: space.key.clone(),
            building: space.building.clone(),
            floor: space.floor,
            pose,
            source,
            footprint: shape.footprint(pose),
            height_mm: shape.height_mm,
            slots: shape.slots(pose, space.floor),
        };
        let item = Item {
            key: obj.key.clone(),
            footprint: placement.footprint,
            slots: placement.slots.clone(),
        };
        (placement, item)
    };
    let mut done: Vec<(Placement, Item)> = Vec::new();
    // 1. Posen aus dem Content, ungeprüft.
    for (obj, shape) in objects {
        if let Some(pose) = obj.pose {
            done.push(make(obj, shape, pose, PoseSource::Content));
        }
    }
    // 2./3. Automatik.
    let mut fallbacks = Vec::new();
    for (obj, shape) in objects.iter().filter(|(o, _)| o.pose.is_none()) {
        let obstacles: Vec<&Item> = done.iter().map(|(_, i)| i).collect();
        let base = walk_grid(room, &obstacles);
        // Probleme, die schon vor diesem Objekt bestehen (etwa eine
        // Content-Pose in der Tür): Ein Kandidat gilt, wenn er kein neues
        // schafft (Peter, 2026-12-21). Die vorhandenen meldet die Prüfung
        // beim Verursacher.
        let before = reach_facts(room, &base, &obstacles);
        let mut candidates = Vec::new();
        let used = used_lengths(&done);
        let mut sides: Vec<usize> = (0..4).filter(|&i| room.walls[i]).collect();
        sides.sort_by_key(|&i| (used[i], i));
        for i in sides {
            candidates.extend(wall_candidates(&room.inner, shape, Side::ALL[i]));
        }
        candidates.extend(free_candidates(&room.inner, shape));
        let mut chosen = None;
        for (pose, source) in candidates {
            let cand = make(obj, shape, pose, source);
            if !fits(room, &cand.1, &obstacles) {
                continue;
            }
            let mut grid = base.clone();
            if let Some(f) = &cand.1.footprint {
                grid.block(f);
            }
            let mut trial = obstacles.clone();
            trial.push(&cand.1);
            if reach_facts(room, &grid, &trial).is_subset(&before) {
                chosen = Some(cand);
                break;
            }
        }
        match chosen {
            Some(c) => done.push(c),
            None => {
                let inner = room.inner;
                let foot = shape.rotated(0).unwrap_or(PlanRect::new(0, 0, 0, 0));
                let center = pose_at_corner(
                    &foot,
                    (inner.x0 + inner.x1 - foot.width()).div_euclid(2),
                    (inner.y0 + inner.y1 - foot.depth()).div_euclid(2),
                    0,
                );
                fallbacks.push(make(obj, shape, center, PoseSource::Fallback));
            }
        }
    }
    done.extend(fallbacks);
    done
}

// ---------------------------------------------------------------------------
// Prüfung (Regeln 5 und 10)
// ---------------------------------------------------------------------------

/// Prüft die Posen eines Orts. Rückfall-Posen melden nur „kein Platz“ und
/// zählen sonst nicht mit (keine Folgebefunde); die Portale prüft die
/// Breitensuche auch dann, wenn nur Rückfall-Objekte Slots haben.
fn check_room(
    room: &Room,
    placed: &[(Placement, Item)],
    def: &DistrictDef,
    out: &mut Vec<PlacementFinding>,
) {
    let pair = |portal: usize| {
        let p = &def.portals[portal];
        (p.a.clone(), p.b.clone())
    };
    let mut items: Vec<&Item> = Vec::new();
    for (p, item) in placed {
        if p.source == PoseSource::Fallback {
            out.push(PlacementFinding::NoPlace {
                object: p.object.clone(),
                place: room.key.clone(),
            });
        } else {
            items.push(item);
        }
    }
    for (i, item) in items.iter().enumerate() {
        if let Some(f) = &item.footprint {
            if !room.inner.contains_rect(f) {
                out.push(PlacementFinding::OutsideInner {
                    object: item.key.clone(),
                    place: room.key.clone(),
                });
            }
            for other in &items[i + 1..] {
                if other.footprint.is_some_and(|g| g.overlaps(f)) {
                    out.push(PlacementFinding::Overlap {
                        object: item.key.clone(),
                        other: other.key.clone(),
                    });
                }
            }
            for a in room.aprons.iter().filter(|a| a.rect.overlaps(f)) {
                let (pa, pb) = pair(a.portal);
                out.push(PlacementFinding::InDoorApron {
                    object: item.key.clone(),
                    a: pa,
                    b: pb,
                });
            }
            for z in room.stair_zones.iter().filter(|z| z.rect.overlaps(f)) {
                let (pa, pb) = pair(z.portal);
                out.push(PlacementFinding::InStairZone {
                    object: item.key.clone(),
                    a: pa,
                    b: pb,
                });
            }
        }
        for slot in &item.slots {
            let Some(k) = &slot.clearance else {
                continue;
            };
            for z in room.stair_zones.iter().filter(|z| z.rect.overlaps(k)) {
                let (pa, pb) = pair(z.portal);
                out.push(PlacementFinding::ClearanceInStairZone {
                    object: item.key.clone(),
                    slot: slot.slot.clone(),
                    a: pa,
                    b: pb,
                });
            }
            for a in room.aprons.iter().filter(|a| a.rect.overlaps(k)) {
                let (pa, pb) = pair(a.portal);
                out.push(PlacementFinding::ClearanceInDoorApron {
                    object: item.key.clone(),
                    slot: slot.slot.clone(),
                    a: pa,
                    b: pb,
                });
            }
            for (j, other) in items.iter().enumerate() {
                if j != i && other.footprint.is_some_and(|g| g.overlaps(k)) {
                    out.push(PlacementFinding::ClearanceBlocked {
                        object: item.key.clone(),
                        slot: slot.slot.clone(),
                        other: other.key.clone(),
                    });
                }
            }
            for other in &items[i + 1..] {
                for (other_slot, _) in other.clearances().filter(|(_, c)| c.overlaps(k)) {
                    out.push(PlacementFinding::ClearanceOverlap {
                        object: item.key.clone(),
                        slot: slot.slot.clone(),
                        other: other.key.clone(),
                        other_slot: other_slot.to_owned(),
                    });
                }
            }
        }
    }
    // Nur Orte mit Slots; Rückfall-Objekte zählen dafür mit. Fielen alle in
    // den Rückfall (etwa weil ein Portal-Zugangspunkt gesperrt ist), meldet
    // die Breitensuche so wenigstens die Portale.
    if placed.iter().all(|(p, _)| p.slots.is_empty()) {
        return;
    }
    let grid = walk_grid(room, &items);
    for problem in reach(room, &grid, &items) {
        out.push(match problem {
            Reach::PortalNotWalkable(k) => {
                let (a, b) = pair(room.starts[k].portal);
                PlacementFinding::PortalNotWalkable {
                    place: room.key.clone(),
                    a,
                    b,
                }
            }
            Reach::SlotNotWalkable(i, s) => PlacementFinding::SlotNotWalkable {
                object: items[i].key.clone(),
                slot: items[i].slots[s].slot.clone(),
            },
            Reach::SlotUnreachable(i, s, k) => {
                let (a, b) = pair(room.starts[k].portal);
                PlacementFinding::SlotUnreachable {
                    object: items[i].key.clone(),
                    slot: items[i].slots[s].slot.clone(),
                    a,
                    b,
                }
            }
        });
    }
}

/// Pose, die die Ladeprüfung zulässt: Drehung in 90°-Schritten, Ursprung
/// im Rechteck des Orts (Rand eingeschlossen).
fn pose_is_valid(pose: PoseDef, rect: Option<&PlanRect>) -> bool {
    PoseDef::ROTATIONS.contains(&pose.rot)
        && rect.is_some_and(|r| {
            (r.x0..=r.x1).contains(&pose.x_mm) && (r.y0..=r.y1).contains(&pose.y_mm)
        })
}

/// Platziert alle Objekte eines Viertels an Orten mit Rechteck und prüft die
/// Posen (Regeln 5 und 10). `objects` ist der Objektkatalog
/// (`Registry::objects`), `gb` die Graubox aus [`crate::build`]. Die Pose liest
/// sie nur aus dem kompilierten Layout (`PlacedObject::pose`). Wie Objekte mit
/// unbekanntem Typ fehlen auch Objekte, deren Typ eine ungültige Grundfläche
/// oder die selbst eine ungültige Pose haben (Befund der Ladeprüfung).
pub fn furnish(
    def: &DistrictDef,
    layout: &DistrictLayout,
    objects: &BTreeMap<String, ObjectType>,
    gb: &Graybox,
) -> Furnishing {
    let (all, _) = spaces(def, layout);
    let rects: BTreeMap<PlaceId, PlanRect> = all.iter().map(|s| (s.place, s.rect)).collect();
    let mut shapes: BTreeMap<&str, Shape> = BTreeMap::new();
    let mut by_place: BTreeMap<PlaceId, Vec<(&PlacedObject, Shape)>> = BTreeMap::new();
    for obj in layout.placed_objects() {
        let Some(ty) = objects.get(&obj.object_type) else {
            continue;
        };
        // Ungültige Grundflächen und Posen meldet schon die Ladeprüfung
        // (Schema). Platziert ergäben sie nur Folgebefunde, und Maße außerhalb
        // der Grenzen ließen die Rechnung in mm überlaufen.
        if ty.footprint.is_some_and(|f| f.check().is_err())
            || obj
                .pose
                .is_some_and(|p| !pose_is_valid(p, rects.get(&obj.place)))
        {
            continue;
        }
        let shape = shapes
            .entry(obj.object_type.as_str())
            .or_insert_with(|| Shape::of(ty))
            .clone();
        by_place.entry(obj.place).or_default().push((obj, shape));
    }
    let mut placements = Vec::new();
    let mut findings = Vec::new();
    for space in &all {
        let Some(objs) = by_place.get(&space.place) else {
            continue;
        };
        let room = Room::new(space, &all, def, gb);
        let placed = place_room(&room, space, objs);
        check_room(&room, &placed, def, &mut findings);
        placements.extend(placed.into_iter().map(|(p, _)| p));
    }
    placements.sort_by(|a, b| a.object.cmp(&b.object));
    findings.sort();
    findings.dedup();
    let boxes = furniture_boxes(&placements);
    Furnishing {
        placements,
        boxes,
        findings,
        ..Furnishing::default()
    }
}

/// Graubox, Möblierung und Kulisse eines Viertels aus der Registry; `None`, wenn das
/// Viertel fehlt.
pub fn furnish_registry(registry: &Registry, district: &str) -> Option<(Graybox, Furnishing)> {
    let def = registry.district(district)?;
    let layout = registry.district_layout(district)?;
    let gb = crate::build(def, layout);
    let mut furnishing = furnish(def, layout, &registry.objects, &gb);
    if let Some(decor) = registry.decor.district(district) {
        let decor = (&registry.decor, decor);
        (furnishing.decor, furnishing.decor_findings) =
            decorate(def, layout, decor, &gb, &furnishing);
    }
    Some((gb, furnishing))
}

#[cfg(test)]
mod nav_superset;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::GRID_CELL_MM;

    /// Vorderseite (+Z) nach Süden, Osten, Norden, Westen.
    #[test]
    fn rotation_table() {
        assert_eq!(rotate(0, 1_000, 0), (0, 1_000));
        assert_eq!(rotate(0, 1_000, 90), (1_000, 0));
        assert_eq!(rotate(0, 1_000, 180), (0, -1_000));
        assert_eq!(rotate(0, 1_000, 270), (-1_000, 0));
        // Objekt-x dreht mit: bei 90° nach Norden.
        assert_eq!(rotate(1_000, 0, 90), (0, -1_000));
        assert_eq!(rotate(1_000, 0, 270), (0, 1_000));
        for rot in PoseDef::ROTATIONS {
            let (dx, dy) = rotate(0, 1, rot);
            let front = match (dx, dy) {
                (0, 1) => Side::South,
                (1, 0) => Side::East,
                (0, -1) => Side::North,
                _ => Side::West,
            };
            assert_eq!(Side::front_of(rot), front);
        }
        for side in Side::ALL {
            // Rücken an der Wand: Vorderseite zeigt von ihr weg.
            let front = Side::front_of(side.back_to_wall_rot());
            let opposite = Side::ALL[(Side::ALL.iter().position(|s| *s == side).unwrap() + 2) % 4];
            assert_eq!(front, opposite);
        }
    }

    /// Wand- und freie Kandidaten mit Versatz (Issue #141): Der Rücken der
    /// Grundfläche liegt an jeder Wand bündig, der erste Kandidat in der Ecke,
    /// die Schritte sind 0,1 m, und alle bleiben in der Innenfläche.
    #[test]
    fn candidates_are_flush_with_an_offset() {
        let shape = Shape {
            // 1,0 × 0,6 m, Versatz (0,15 | 0,1).
            foot: Some(PlanRect::new(-350, -200, 650, 400)),
            height_mm: 900,
            slots: Vec::new(),
        };
        let inner = PlanRect::new(100, -5_900, 7_900, -100);
        for side in Side::ALL {
            let all = wall_candidates(&inner, &shape, side);
            let feet: Vec<PlanRect> = all
                .iter()
                .map(|(pose, source)| {
                    assert_eq!(*source, PoseSource::Wall(side));
                    // Vorderseite zeigt in den Raum.
                    assert_eq!(pose.rot, side.back_to_wall_rot());
                    shape.footprint(*pose).unwrap()
                })
                .collect();
            let (first, len) = match side {
                Side::North => (PlanRect::new(100, -5_900, 1_100, -5_300), 7_800),
                Side::East => (PlanRect::new(7_300, -5_900, 7_900, -4_900), 5_800),
                Side::South => (PlanRect::new(6_900, -700, 7_900, -100), 7_800),
                Side::West => (PlanRect::new(100, -1_100, 700, -100), 5_800),
            };
            assert_eq!(feet[0], first, "{side:?}");
            assert_eq!(feet.len(), (len - 1_000) as usize / 100 + 1, "{side:?}");
            for f in &feet {
                assert!(inner.contains_rect(f), "{side:?} {f:?}");
                let flush = match side {
                    Side::North => f.y0 == inner.y0,
                    Side::East => f.x1 == inner.x1,
                    Side::South => f.y1 == inner.y1,
                    Side::West => f.x0 == inner.x0,
                };
                assert!(flush, "{side:?} {f:?}");
            }
        }
        let free = free_candidates(&inner, &shape);
        for rot in PoseDef::ROTATIONS {
            let (pose, _) = free.iter().find(|(p, _)| p.rot == rot).unwrap();
            let f = shape.footprint(*pose).unwrap();
            assert_eq!((f.x0, f.y0), (inner.x0, inner.y0), "rot {rot}");
        }
        for (pose, _) in &free {
            assert!(inner.contains_rect(&shape.footprint(*pose).unwrap()));
        }
    }

    /// Mindestbreite (Issue #140): Eine Grundfläche knapp über der Grenze der
    /// Ladeprüfung enthält in jeder Lage und Drehung echt eine Zellmitte des
    /// Nav-Rasters, verschwindet dort also nie. Bei genau einer Zelle Breite
    /// gibt es eine Lage ohne Zellmitte (Notiz 0036).
    #[test]
    fn narrowest_footprint_never_misses_a_cell() {
        use city_content::MIN_FOOTPRINT_SIDE_MM;
        let cell = meters_to_mm(f64::from(NavSettings::default().cell_size));
        assert_eq!(MIN_FOOTPRINT_SIDE_MM, cell);
        let center_inside = |a: i32, b: i32| (a + 1..b).any(|v| v.rem_euclid(cell) == cell / 2);
        assert!((0..cell).any(|a| !center_inside(a, a + cell)));

        let reg = Registry::load_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        )
        .expect("Content muss laden");
        let mut ty = reg.objects["radiator"].clone();
        let foot = ty.footprint.as_mut().unwrap();
        (foot.width, foot.depth, foot.offset) = (0.101, 0.101, (0.0, 0.0));
        assert!(foot.check().is_ok());
        let shape = Shape::of(&ty);
        for rot in PoseDef::ROTATIONS {
            for d in 0..cell {
                let f = shape.footprint(PoseDef::new(d, d, rot)).unwrap();
                assert!(
                    center_inside(f.x0, f.x1) && center_inside(f.y0, f.y1),
                    "rot {rot}, Lage {d}: {f:?}"
                );
            }
        }
    }

    #[test]
    fn yaw_matches_slot_facing_to_yaw() {
        for facing in [0.0_f32, 90.0, 180.0, 270.0] {
            let expected = city_core::geom::slot_facing_to_yaw(facing);
            assert_eq!(
                f64::from(slot_yaw_cdeg(facing, 0)) / 100.0,
                f64::from(expected)
            );
        }
        // Herd mit rot 90: Slot `cook` (facing 180) blickt nach Westen (yaw 90).
        assert_eq!(slot_yaw_cdeg(180.0, 90), 9_000);
    }

    /// Zeilenstücke gegen die Regel Zelle für Zelle, in Räumen mit vielen Sperren: dieselben
    /// Zellen begehbar, dieselben Flächen zusammenhängend.
    #[test]
    fn runs_match_cell_by_cell() {
        let mut state = 1_u32;
        let mut draw = |n: i32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) % n as u32) as i32
        };
        let mut split = 0;
        for round in 0..300 {
            let (x, y) = (draw(3_000) - 1_500, draw(3_000) - 1_500);
            let inner = PlanRect::new(x, y, x + draw(5_000), y + draw(4_000));
            let mut grid = WalkGrid::new(&inner);
            let mut blocked = Vec::new();
            for _ in 0..draw(24) {
                let (x, y) = (x + draw(6_000) - 500, y + draw(5_000) - 500);
                let rect = PlanRect::new(x, y, x + draw(900), y + draw(900));
                grid.block(&rect);
                blocked.push(rect);
            }
            let free = |i: i32, j: i32| {
                let (cx, cy) = grid.center(i, j);
                let r = grid.radius;
                let inside = (0..grid.nx).contains(&i)
                    && (0..grid.ny).contains(&j)
                    && inner.contains_rect(&PlanRect::new(cx - r, cy - r, cx + r, cy + r));
                inside
                    && !blocked
                        .iter()
                        .any(|b| cx - r < b.x1 && b.x0 < cx + r && cy - r < b.y1 && b.y0 < cy + r)
            };
            let all = (0..grid.ny).flat_map(|j| (0..grid.nx).map(move |i| (i, j)));
            let mut area: BTreeMap<(i32, i32), usize> = BTreeMap::new();
            for (count, cell) in all.clone().enumerate() {
                assert_eq!(grid.run_at(cell).is_some(), free(cell.0, cell.1), "{round}");
                let mut open = vec![cell];
                while let Some((i, j)) = open.pop() {
                    if free(i, j) && !area.contains_key(&(i, j)) {
                        area.insert((i, j), count);
                        open.extend([(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]);
                    }
                }
            }
            let areas = grid.areas();
            let mut pairs = BTreeSet::new();
            for cell in all.filter(|&(i, j)| free(i, j)) {
                pairs.insert((area[&cell], areas[grid.run_at(cell).unwrap()]));
            }
            let one =
                |f: fn(&(usize, usize)) -> usize| pairs.iter().map(f).collect::<BTreeSet<_>>();
            assert_eq!(one(|p| p.0).len(), pairs.len(), "{round}: {pairs:?}");
            assert_eq!(one(|p| p.1).len(), pairs.len(), "{round}: {pairs:?}");
            split += usize::from(pairs.len() > 1);
        }
        assert!(split > 20, "nur {split} Räume mit mehreren Flächen");
    }

    #[test]
    fn walk_grid_blocks_by_radius() {
        let inner = PlanRect::new(0, 0, 2_000, 1_000);
        let mut grid = WalkGrid::new(&inner);
        // Quadrat ±0,3 m: begehbar nur Zellmitten 300 … 1 700 bzw. 300 … 700.
        assert!(grid.walkable([350, 350]).is_some());
        assert!(grid.walkable([250, 350]).is_none());
        let wall = PlanRect::new(1_000, 0, 1_100, 1_000);
        grid.block(&wall);
        // Zellmitte 650: Quadrat bis 950 < 1 000 → frei; 750: bis 1 050 → gesperrt.
        assert!(grid.walkable([650, 500]).is_some());
        assert!(grid.walkable([750, 500]).is_none());
        assert!(grid.walkable([1_350, 500]).is_none());
        assert!(grid.walkable([1_450, 500]).is_some());
        let left = grid.walkable([350, 350]).unwrap();
        let right = grid.walkable([1_650, 350]).unwrap();
        let areas = grid.areas();
        assert_ne!(areas[left], areas[right], "die Wand trennt beide Hälften");
    }

    /// Notiz 0035: Ein Freiquadrat außerhalb der Innenfläche hat keinen
    /// eigenen Befund zu Regel 10, weil sein Zugangspunkt dann nie begehbar
    /// ist und Regel 5 den Slot meldet. Das hängt an zwei Annahmen: Das
    /// Freiquadrat ist so groß wie das Quadrat der Begehbarkeit, und jede
    /// Innenfläche misst ein Vielfaches der Rasterzelle (`cell_of` rundet ab;
    /// sonst wäre am Ost- oder Südrand ein Zugangspunkt begehbar, dessen
    /// Freiquadrat bis zu einer halben Zelle hinausragt).
    #[test]
    fn walkable_access_point_keeps_clearance_inside() {
        let nav = NavSettings::default();
        let cell = meters_to_mm(f64::from(nav.cell_size));
        assert_eq!(
            2 * meters_to_mm(f64::from(nav.agent_radius)),
            SLOT_CLEARANCE_MM
        );
        // Rechtecke im 0,5-m-Raster, Räume um eine halbe Wandstärke
        // eingerückt (Außenzonen nur an Kanten zu einem Raum).
        assert_eq!(GRID_CELL_MM % cell, 0);
        assert_eq!((WALL_THICKNESS_MM / 2) % cell, 0);
        // Gegenprobe am Raster, je Achse millimetergenau über den Rand hinaus.
        let half = SLOT_CLEARANCE_MM / 2;
        let inner = PlanRect::new(-1_100, 300, 1_900, 2_400);
        let grid = WalkGrid::new(&inner);
        let (mx, my) = (400, 1_300);
        for x in inner.x0 - 200..inner.x1 + 200 {
            if grid.walkable([x, my]).is_some() {
                assert!(x - half >= inner.x0 && x + half <= inner.x1, "x {x}");
            }
        }
        for y in inner.y0 - 200..inner.y1 + 200 {
            if grid.walkable([mx, y]).is_some() {
                assert!(y - half >= inner.y0 && y + half <= inner.y1, "y {y}");
            }
        }
    }
}
