//! Fenster in Außenwänden und Tageslichtanteil je Raum (Issue #126).
//!
//! Fenster stehen in [`crate::Graybox::windows`], **nicht** in [`crate::Graybox::boxes`]: Dort
//! bleibt die Wand geschlossen. Kollider, Navigation und Möbelposen kennen
//! deshalb keine Fenster, und durch ein Fenster geht niemand. Die Löcher
//! gehören der Ansicht.
//!
//! **Regel**, in fester Reihenfolge und ganzen Millimetern:
//!
//! 1. nur Raumkanten auf dem Hüllrechteck des Gebäudes, ab Stockwerk 0;
//! 2. keins an einer Kante, vor der näher als [`ALLEY_MM`] ein anderes Haus
//!    steht, das auf demselben Stockwerk Räume hat (Gasse);
//! 3. Abstand [`CORNER_MM`] zu den Raumecken, [`DOOR_GAP_MM`] neben jeder
//!    Türöffnung;
//! 4. auf jedem Reststück eins je volle [`PITCH_MM`], mindestens eins, wenn es
//!    passt; gleichmäßig verteilt, Mitten auf [`GRID_MM`] gerundet;
//! 5. Maße [`HOME`], in Räumen mit Öffnungszeiten [`SHOP`].
//!
//! Möbel zählen nicht: Ein Fenster kann hinter einem Backofen liegen.

use crate::boxes::{BoxKind, GrayBox, PlanRect};
use crate::coords::floor_elevation_mm;
use crate::walls::{DOOR_HEIGHT_MM, Edge, Opening, WALL_THICKNESS_MM, WallAxis};
use crate::{Space, hull};
use city_content::DistrictDef;
use city_core::PlaceId;
use std::collections::BTreeSet;

/// Näher steht ein anderes Haus nur an einer Gasse.
pub const ALLEY_MM: i32 = 3_000;
/// Abstand eines Fensters zur Raumecke.
pub const CORNER_MM: i32 = 500;
/// Abstand eines Fensters zu einer Türöffnung.
pub const DOOR_GAP_MM: i32 = 300;
/// Wandlänge je Fenster.
pub const PITCH_MM: i32 = 3_000;
/// Raster der Fenstermitten.
pub const GRID_MM: i32 = 100;
/// Glasfläche mal diesem Wert gleich Bodenfläche heißt voll hell.
pub const FULL_DAYLIGHT_RATIO: i64 = 8;

/// Fenstermaße: Breite, dann Unter- und Oberkante über dem Boden (mm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    pub width_mm: i32,
    pub sill_mm: i32,
    pub top_mm: i32,
}

/// Wohnungen und alle Räume ohne Öffnungszeiten.
pub const HOME: WindowSize = WindowSize {
    width_mm: 1_000,
    sill_mm: 900,
    top_mm: DOOR_HEIGHT_MM,
};
/// Räume mit Öffnungszeiten.
pub const SHOP: WindowSize = WindowSize {
    width_mm: 1_500,
    sill_mm: 500,
    top_mm: DOOR_HEIGHT_MM,
};

/// Ein Fenster in einer Außenwand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// Raum hinter dem Fenster.
    pub place: PlaceId,
    pub building: String,
    pub floor: i8,
    /// Glasbreite auf der Wandlinie.
    pub edge: Edge,
    /// Unterkante über dem Boden des Stockwerks (mm).
    pub sill_mm: i32,
    /// Oberkante über dem Boden des Stockwerks (mm).
    pub top_mm: i32,
}

impl Window {
    /// Glasfläche in mm².
    pub fn glass_mm2(&self) -> i64 {
        i64::from(self.edge.to - self.edge.from) * i64::from(self.top_mm - self.sill_mm)
    }

    /// Loch in der Wand, über die ganze Wandstärke.
    pub fn hole(&self) -> GrayBox {
        let base = floor_elevation_mm(self.floor);
        GrayBox::over(
            BoxKind::Wall,
            Some(&self.building),
            self.floor,
            Some(self.place),
            self.edge.band(WALL_THICKNESS_MM / 2),
            base + self.sill_mm,
            base + self.top_mm,
        )
    }
}

/// Kanten eines Rechtecks, die auf dem Rand der Hülle liegen, je mit dem
/// Streifen von [`ALLEY_MM`] Tiefe davor.
fn outer_edges(r: &PlanRect, hull: &PlanRect) -> Vec<(Edge, PlanRect)> {
    let d = ALLEY_MM;
    let along_x = |line, y0, y1| {
        let (axis, from, to) = (WallAxis::AlongX, r.x0, r.x1);
        let edge = Edge {
            axis,
            line,
            from,
            to,
        };
        (edge, PlanRect::new(from, y0, to, y1))
    };
    let along_z = |line, x0, x1| {
        let (axis, from, to) = (WallAxis::AlongZ, r.y0, r.y1);
        let edge = Edge {
            axis,
            line,
            from,
            to,
        };
        (edge, PlanRect::new(x0, from, x1, to))
    };
    [
        (r.y0 == hull.y0, along_x(r.y0, r.y0 - d, r.y0)),
        (r.y1 == hull.y1, along_x(r.y1, r.y1, r.y1 + d)),
        (r.x0 == hull.x0, along_z(r.x0, r.x0 - d, r.x0)),
        (r.x1 == hull.x1, along_z(r.x1, r.x1, r.x1 + d)),
    ]
    .into_iter()
    .filter_map(|(outer, e)| outer.then_some(e))
    .collect()
}

/// Fenstermitten auf einem freien Wandstück: gleichmäßig verteilt, auf
/// [`GRID_MM`] gerundet. Genau zwischen zwei Rasterpunkten geht es zum näheren
/// Ende, damit die Verteilung symmetrisch bleibt. Nie ragt ein Fenster über
/// das Stück hinaus.
fn centers(from: i32, to: i32, width: i32) -> Vec<i32> {
    let len = to - from;
    if len < width {
        return Vec::new();
    }
    let n = (len / PITCH_MM).max(1);
    let unit = 2 * n * GRID_MM;
    (0..n)
        .map(|i| {
            let scaled = 2 * n * from + len * (2 * i + 1);
            let (low, rest) = (scaled.div_euclid(unit), scaled.rem_euclid(unit));
            let up = 2 * rest > unit || (2 * rest == unit && 2 * i + 1 >= n);
            ((low + i32::from(up)) * GRID_MM).clamp(from + width / 2, to - width / 2)
        })
        .collect()
}

/// Fenster aller Räume, sortiert nach (Gebäude, Stockwerk, Kante).
pub fn windows(def: &DistrictDef, spaces: &[Space], openings: &[Opening]) -> Vec<Window> {
    let shops: BTreeSet<&str> = def
        .buildings
        .iter()
        .flat_map(|b| &b.units)
        .flat_map(|u| &u.rooms)
        .filter(|r| r.opening_hours.is_some())
        .map(|r| r.id.as_str())
        .collect();
    let hulls = hull::hulls(spaces);
    let storeys: BTreeSet<(&str, i8)> = spaces
        .iter()
        .filter_map(|s| Some((s.building.as_deref()?, s.floor)))
        .collect();
    let mut out = Vec::new();
    for s in spaces.iter().filter(|s| s.floor >= 0) {
        let Some(building) = &s.building else {
            continue;
        };
        let size = if shops.contains(s.key.as_str()) {
            SHOP
        } else {
            HOME
        };
        for (edge, front) in outer_edges(&s.rect, &hulls[building]) {
            let alley = hulls.iter().any(|(other, hull)| {
                other != building
                    && storeys.contains(&(other.as_str(), s.floor))
                    && hull.overlaps(&front)
            });
            if alley {
                continue;
            }
            let mut doors: Vec<(i32, i32)> = openings
                .iter()
                .filter(|o| {
                    o.floor == s.floor && o.edge.axis == edge.axis && o.edge.line == edge.line
                })
                .map(|o| (o.edge.from - DOOR_GAP_MM, o.edge.to + DOOR_GAP_MM))
                .collect();
            doors.sort_unstable();
            let (mut cursor, end) = (edge.from + CORNER_MM, edge.to - CORNER_MM);
            let mut place = |from: i32, to: i32| {
                for mid in centers(from, to, size.width_mm) {
                    out.push(Window {
                        place: s.place,
                        building: building.clone(),
                        floor: s.floor,
                        edge: Edge {
                            from: mid - size.width_mm / 2,
                            to: mid + size.width_mm / 2,
                            ..edge
                        },
                        sill_mm: size.sill_mm,
                        top_mm: size.top_mm,
                    });
                }
            };
            for (from, to) in doors {
                place(cursor, from.min(end));
                cursor = cursor.max(to);
            }
            place(cursor, end);
        }
    }
    out.sort_by(|a, b| {
        (&a.building, a.floor, a.edge, a.place).cmp(&(&b.building, b.floor, b.edge, b.place))
    });
    out
}

/// Tageslicht eines Raums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomDaylight {
    pub place: PlaceId,
    pub windows: u16,
    pub glass_mm2: i64,
    /// Bodenfläche zwischen den Wänden.
    pub floor_mm2: i64,
    /// Tageslichtanteil in ‰, 0 bis 1000: [`FULL_DAYLIGHT_RATIO`] × Glas je
    /// Boden.
    pub permille: u16,
}

/// Tageslicht aller Räume, auch der fensterlosen, nach `PlaceId`.
pub fn room_daylight(spaces: &[Space], windows: &[Window]) -> Vec<RoomDaylight> {
    let mut out: Vec<RoomDaylight> = spaces
        .iter()
        .filter(|s| !s.is_outdoor())
        .map(|s| {
            let own = || windows.iter().filter(|w| w.place == s.place);
            let glass_mm2: i64 = own().map(Window::glass_mm2).sum();
            let floor_mm2 = s.rect.grow(-WALL_THICKNESS_MM / 2).area();
            let share = 1_000 * FULL_DAYLIGHT_RATIO * glass_mm2 / floor_mm2.max(1);
            RoomDaylight {
                place: s.place,
                windows: own().count() as u16,
                glass_mm2,
                floor_mm2,
                permille: share.min(1_000) as u16,
            }
        })
        .collect();
    out.sort_by_key(|r| r.place);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_are_even_and_symmetric() {
        // Zu kurz, genau passend, ein Fenster bis unter 6 m.
        assert!(centers(0, 999, 1_000).is_empty());
        assert_eq!(centers(0, 1_000, 1_000), [500]);
        assert_eq!(centers(500, 6_499, 1_000), [3_500]);
        // 7 m: Mitten bei 1,75 und 5,25 m, gerundet zu den Enden hin.
        assert_eq!(centers(500, 7_500, 1_000), [2_200, 5_800]);
        assert_eq!(centers(-7_500, -500, 1_000), [-5_800, -2_200]);
        assert_eq!(centers(-4_500, 4_500, 1_000), [-3_000, 0, 3_000]);
    }

    /// Runden schiebt kein Fenster über sein Wandstück hinaus.
    #[test]
    fn centers_stay_inside() {
        for from in -60..60 {
            for len in 1_000..1_130 {
                for mid in centers(from, from + len, 1_000) {
                    assert!(from <= mid - 500 && mid + 500 <= from + len, "{from} {len}");
                }
            }
        }
    }
}
