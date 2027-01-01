//! Kollider-Beschreibung ohne Physik-Engine (Aufgabe 3.1b, Notiz 0035).
//!
//! `city_physics` macht daraus Avian-Kollider; diese Crate kennt Avian nicht
//! (Abhängigkeitsregel). Quellen:
//!
//! - Böden, Wände (auch die um Treppen), Lückenfüller und Podeste: je Box ein
//!   Quader (`Structure`), Decken und Dächer ebenso, aber als eigene Art (`Cover`),
//!   damit die Ansicht ihre Drahtgitter mit den Decken ausblenden kann
//!   (Issue #137). Böden sind über den Treppen schon ausgespart, Wände an
//!   den Öffnungen unterbrochen; Türen bleiben offen (F8).
//! - Treppen: statt der Stufen-Boxen je Lauf eine **Rampe** (`Stairs`), deren
//!   Oberkante durch die Vorderkanten der Stufen läuft (31,2°). Lauf 1
//!   beginnt eine Auftrittstiefe vor der Treppe auf dem Boden und endet auf
//!   dem Podest, Lauf 2 beginnt auf dem Podest und endet bündig an der
//!   Lochkante des oberen Bodens. Quer reicht sie wie die Stufen von Wand zu
//!   Wand ([`Stair::lanes`]).
//! - Möbel: je [`FurnitureBox`] ein Quader (`Furniture`) mit Objekt-Schlüssel.
//! - Kulisse, die im Weg ist: je Stück ein Quader (`Decor`).

use crate::Graybox;
use crate::boxes::BoxKind;
use crate::coords::floor_elevation_mm;
use crate::furniture::FurnitureBox;
use crate::placement::Furnishing;
use crate::stairs::{
    FLIGHT_WIDTH_MM, LANDING_THICKNESS_MM, RISERS_PER_FLIGHT, STAIR_WIDTH_MM, Stair, TREAD_MM,
    TREADS_PER_FLIGHT, riser_height_mm,
};
use crate::walls::WallAxis;

/// Dicke einer Rampen-Platte.
pub const RAMP_THICKNESS_MM: i32 = LANDING_THICKNESS_MM;

/// Herkunft eines Kolliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ColliderKind {
    /// Gebäude: Böden, Wände, Füller, Podeste.
    Structure,
    /// Möbel.
    Furniture,
    /// Rampe unter einem Treppenlauf.
    Stairs,
    /// Decken und Dächer (Issue #137; angehängt).
    Cover,
    /// Kulisse, die im Weg ist (Notiz 0075; angehängt).
    Decor,
}

impl ColliderKind {
    /// Kurzname für Snapshots.
    pub const fn name(self) -> &'static str {
        match self {
            ColliderKind::Structure => "structure",
            ColliderKind::Furniture => "furniture",
            ColliderKind::Stairs => "stairs",
            ColliderKind::Cover => "cover",
            ColliderKind::Decor => "decor",
        }
    }
}

/// Form eines Kolliders in Weltkoordinaten (ganze mm, `[X, Y, Z]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColliderShape {
    /// Achsparalleler Quader.
    Cuboid { min_mm: [i32; 3], max_mm: [i32; 3] },
    /// Schräge Platte unter einem Treppenlauf: Oberkante von `from` nach `to`
    /// (Mitte der Laufbreite), quer `width_mm` breit, nach unten
    /// `thickness_mm` dick.
    Ramp {
        from_mm: [i32; 3],
        to_mm: [i32; 3],
        width_mm: i32,
        thickness_mm: i32,
    },
}

/// Ein statischer Kollider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColliderDesc {
    pub kind: ColliderKind,
    pub shape: ColliderShape,
    pub building: Option<String>,
    /// Stockwerk; bei Treppen das untere.
    pub floor: i8,
    /// Objekt-Schlüssel bei Möbeln (Raycast-Hinweis in 3.8).
    pub object: Option<String>,
}

/// Die beiden Rampen einer Treppe (Lauf 1 an der Wand, Lauf 2 innen) als
/// `(von, nach)` der Oberkante in Weltkoordinaten (mm), entlang der Mittellinie
/// des vollen Laufs. Auf ihr gehen die Bewohner; die lichte Breite steht in
/// [`Stair::lanes`].
pub fn stair_ramps(stair: &Stair) -> [([i32; 3], [i32; 3]); 2] {
    let f = stair.footprint;
    let (u_start, v_wall) = match stair.axis {
        WallAxis::AlongX => (f.x0, f.y1),
        WallAxis::AlongZ => (f.y0, f.x1),
    };
    let base = floor_elevation_mm(stair.floor);
    let run = TREADS_PER_FLIGHT * TREAD_MM;
    let landing = riser_height_mm(RISERS_PER_FLIGHT);
    let top = riser_height_mm(2 * RISERS_PER_FLIGHT);
    let wall_lane = v_wall - FLIGHT_WIDTH_MM / 2;
    let inner_lane = v_wall - STAIR_WIDTH_MM + FLIGHT_WIDTH_MM / 2;
    let at = |u: i32, v: i32, h: i32| match stair.axis {
        WallAxis::AlongX => [u, base + h, v],
        WallAxis::AlongZ => [v, base + h, u],
    };
    [
        (
            at(u_start - TREAD_MM, wall_lane, 0),
            at(u_start + run, wall_lane, landing),
        ),
        (
            at(u_start + run + TREAD_MM, inner_lane, landing),
            at(u_start, inner_lane, top),
        ),
    ]
}

/// Alle statischen Kollider eines Viertels: Gebäude, Rampen, Möbel, Kulisse. Sortiert
/// nach (Gebäude, Stockwerk, Art), innerhalb in der Reihenfolge der Quellen.
pub fn colliders(gb: &Graybox, furn: &Furnishing) -> Vec<ColliderDesc> {
    let mut out = Vec::new();
    for b in &gb.boxes {
        // Ohne Wildcard: Eine neue `BoxKind`-Variante muss hier zugeordnet
        // werden, statt still im Gebäude zu landen.
        let kind = match b.kind {
            // Statt der Stufen gelten die Rampen weiter unten.
            BoxKind::Stairs => continue,
            BoxKind::Ceiling | BoxKind::Roof => ColliderKind::Cover,
            BoxKind::Floor
            | BoxKind::Wall
            | BoxKind::StairWall
            | BoxKind::Landing
            | BoxKind::Filler => ColliderKind::Structure,
        };
        out.push(ColliderDesc {
            kind,
            shape: ColliderShape::Cuboid {
                min_mm: b.min_mm,
                max_mm: b.max_mm,
            },
            building: b.building.clone(),
            floor: b.floor,
            object: None,
        });
    }
    for st in &gb.stairs {
        let across = match st.axis {
            WallAxis::AlongX => 2,
            WallAxis::AlongZ => 0,
        };
        for ((mut from_mm, mut to_mm), (v0, v1)) in stair_ramps(st).into_iter().zip(st.lanes()) {
            from_mm[across] = (v0 + v1) / 2;
            to_mm[across] = (v0 + v1) / 2;
            out.push(ColliderDesc {
                kind: ColliderKind::Stairs,
                shape: ColliderShape::Ramp {
                    from_mm,
                    to_mm,
                    width_mm: v1 - v0,
                    thickness_mm: RAMP_THICKNESS_MM,
                },
                building: st.building.clone(),
                floor: st.floor,
                object: None,
            });
        }
    }
    for f in &furn.boxes {
        out.push(furniture_collider(f));
    }
    for d in furn.decor.iter().filter(|d| d.blocks) {
        out.push(ColliderDesc {
            kind: ColliderKind::Decor,
            shape: ColliderShape::Cuboid {
                min_mm: [d.way.x0, d.min_mm[1], d.way.y0],
                max_mm: [d.way.x1, d.max_mm[1], d.way.y1],
            },
            building: d.building.clone(),
            floor: d.floor,
            object: None,
        });
    }
    out.sort_by(|a, b| (&a.building, a.floor, a.kind).cmp(&(&b.building, b.floor, b.kind)));
    out
}

fn furniture_collider(f: &FurnitureBox) -> ColliderDesc {
    ColliderDesc {
        kind: ColliderKind::Furniture,
        shape: ColliderShape::Cuboid {
            min_mm: f.min_mm,
            max_mm: f.max_mm,
        },
        building: f.building.clone(),
        floor: f.floor,
        object: Some(f.object.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::PlanRect;
    use crate::stairs::OpenSides;
    use city_core::PlaceId;

    const OPEN: OpenSides = OpenSides {
        first: false,
        second: true,
        landing: true,
    };

    fn stair(axis: WallAxis, footprint: PlanRect) -> Stair {
        Stair {
            portal: 0,
            lower: PlaceId(0),
            upper: PlaceId(1),
            lower_key: "unten".into(),
            upper_key: "oben".into(),
            building: Some("haus".into()),
            floor: 1,
            stairwell: footprint.grow(2_000),
            footprint,
            axis,
            passage_mm: 1_400,
            shift_mm: 0,
            open_lower: OPEN,
            open_upper: OPEN,
            stair_below: false,
            stair_above: false,
        }
    }

    /// Höhe der Rampen-Oberkante an der Achsposition `u` (mm, gerundet).
    fn ramp_height(from: [i32; 3], to: [i32; 3], u: i32, axis: WallAxis) -> f64 {
        let i = match axis {
            WallAxis::AlongX => 0,
            WallAxis::AlongZ => 2,
        };
        let t = f64::from(u - from[i]) / f64::from(to[i] - from[i]);
        f64::from(from[1]) + t * f64::from(to[1] - from[1])
    }

    /// Enden auf Boden, Podest und oberem Boden; jede Stufen-Vorderkante liegt
    /// höchstens 1 mm über der Rampe, keine darunter mehr als 1 mm.
    #[test]
    fn ramps_follow_the_nosings() {
        for axis in [WallAxis::AlongX, WallAxis::AlongZ] {
            let footprint = match axis {
                WallAxis::AlongX => PlanRect::new(10_000, -5_000, 13_400, -2_600),
                WallAxis::AlongZ => PlanRect::new(10_000, -5_000, 12_400, -1_600),
            };
            let st = stair(axis, footprint);
            let base = floor_elevation_mm(st.floor);
            let [(f1, t1), (f2, t2)] = stair_ramps(&st);
            assert_eq!(f1[1], base);
            assert_eq!(t1[1], base + 1_500);
            assert_eq!(f2[1], base + 1_500);
            assert_eq!(t2[1], base + 3_000, "bündig mit dem oberen Boden");
            let u_start = match axis {
                WallAxis::AlongX => footprint.x0,
                WallAxis::AlongZ => footprint.y0,
            };
            let i = if axis == WallAxis::AlongX { 0 } else { 2 };
            assert_eq!(t2[i], u_start, "Lauf 2 endet an der Lochkante");
            let boxes = st.boxes();
            let steps: Vec<_> = boxes.iter().filter(|b| b.kind == BoxKind::Stairs).collect();
            assert_eq!(steps.len(), 16);
            for k in 1..=TREADS_PER_FLIGHT {
                // Lauf 1: Vorderkante an der kleineren Achsposition.
                let u = u_start + (k - 1) * TREAD_MM;
                let top = base + riser_height_mm(k);
                let h = ramp_height(f1, t1, u, axis);
                assert!(
                    (f64::from(top) - h).abs() <= 1.0,
                    "Lauf 1, Stufe {k}: {top} / {h}"
                );
                // Lauf 2: Vorderkante an der größeren Achsposition.
                let u = u_start + TREADS_PER_FLIGHT * TREAD_MM - (k - 1) * TREAD_MM;
                let top = base + riser_height_mm(RISERS_PER_FLIGHT + k);
                let h = ramp_height(f2, t2, u, axis);
                assert!(
                    (f64::from(top) - h).abs() <= 1.0,
                    "Lauf 2, Stufe {k}: {top} / {h}"
                );
            }
            // Neigung etwa 31,2°.
            let (du, dh) = (f64::from(t1[i] - f1[i]), f64::from(t1[1] - f1[1]));
            let deg = dh.atan2(du).to_degrees();
            assert!((deg - 31.2).abs() < 0.1, "{deg}");
        }
    }
}
