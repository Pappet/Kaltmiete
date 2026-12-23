//! Wände mit Türöffnungen (Notiz 0033, Entwurf M3 §1.3).
//!
//! Wände stehen **mittig auf jeder Rechteckkante** eines Raums, 0,2 m dick,
//! von der Unterkante der Bodenplatte bis zur Oberkante der Decke. So
//! schließen die Wände übereinanderliegender Stockwerke lückenlos aneinander
//! (keine Fuge in der Fassade auf Höhe der Bodenplatte). Je Gebäude und
//! Stockwerk werden die Kanten aller Räume (und der Lücken, siehe `hull`)
//! auf derselben Linie vereinigt; eine gemeinsame Kante zweier Räume ergibt so
//! **eine** Wand. Außenzonen tragen keine Kanten bei: Zwischen zwei
//! Außenzonen gibt es keine Wand, zwischen Raum und Außenzone steht die
//! Außenwand des Raums.
//!
//! Je Portal der Art `Door` oder `Passage` entsteht eine Öffnung von
//! 1,0 × 2,1 m, mittig auf der Portalposition, auf der gemeinsamen Kante der
//! beiden Rechtecke. Über der Öffnung liegt ein Sturz bis zur Wandoberkante.
//! Die Öffnung beginnt an der Bodenoberkante; darunter schließen die
//! Bodenplatten der beiden Orte, die bis zur Kante reichen, die Wandlinie
//! (kein eigenes Schwellenstück, dessen Oberseite mit den Böden flimmern
//! würde).
//!
//! **Eckregel:** Wandabschnitte entlang Welt-X reichen an den Enden einer
//! vereinigten Linie um die halbe Wandstärke darüber hinaus, Abschnitte
//! entlang Welt-Z enden genau auf der Linie. So schließen die Ecken ohne
//! Kerbe.

use crate::boxes::{BoxKind, GrayBox, PlanRect};
use crate::coords::{floor_elevation_mm, meters_to_mm, mm_to_meters, mm_to_world};
use crate::{Finding, SLAB_MM, Space};
use city_content::{DistrictDef, PortalKind};
use city_core::{PlaceId, Vec3};
use std::collections::BTreeMap;

/// Wandstärke (0,2 m), mittig auf der Kante.
pub const WALL_THICKNESS_MM: i32 = 200;
/// Breite einer Türöffnung (Baukasten „Türöffnungen 1 m“).
pub const DOOR_WIDTH_MM: i32 = 1_000;
/// Höhe einer Türöffnung.
pub const DOOR_HEIGHT_MM: i32 = 2_100;
/// Tiefe der freizuhaltenden Vorzone vor einer Türöffnung, je Seite.
pub const DOOR_APRON_MM: i32 = 900;

/// Wandoberkante über der Bodenoberkante: bis zur Oberkante der Decke,
/// damit bei ausgeblendeten Decken kein Schlitz unter dem nächsten Boden
/// bleibt.
pub const WALL_HEIGHT_MM: i32 = crate::coords::FLOOR_HEIGHT_MM - SLAB_MM;

/// Wandunterkante relativ zur Bodenoberkante: die Unterkante der Bodenplatte.
/// Zusammen mit [`WALL_HEIGHT_MM`] ist eine Wand genau ein Stockwerk hoch.
pub const WALL_BOTTOM_MM: i32 = -SLAB_MM;

/// Richtung einer Wand (und ihrer Öffnungen) in der Welt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WallAxis {
    /// Wand entlang Welt-X; die Linie ist eine Grundriss-`y` (Welt-Z).
    AlongX,
    /// Wand entlang Welt-Z; die Linie ist eine Grundriss-`x` (Welt-X).
    AlongZ,
}

/// Abschnitt einer Rechteckkante: Linie und Intervall entlang der Linie (mm).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edge {
    pub axis: WallAxis,
    pub line: i32,
    pub from: i32,
    pub to: i32,
}

impl Edge {
    /// Grundfläche eines Bands der Breite `2 × half` um die Kante.
    pub const fn band(&self, half: i32) -> PlanRect {
        match self.axis {
            WallAxis::AlongX => {
                PlanRect::new(self.from, self.line - half, self.to, self.line + half)
            }
            WallAxis::AlongZ => {
                PlanRect::new(self.line - half, self.from, self.line + half, self.to)
            }
        }
    }
}

/// 1,0 m breite Kante eines Gehweg-Übergangs um die Portalposition
/// `(x, z)` in mm, auf der gemeinsamen Kante der Rechtecke `a` und `b`
/// geklemmt. Eine Stelle für Regel 5 (Gehweg-Vorzonen in `placement`) und
/// die Nav-Schwellen (`nav`). `None`, wenn die Position auf keiner
/// gemeinsamen Kante liegt.
pub(crate) fn sidewalk_edge(a: &PlanRect, b: &PlanRect, (px, py): (i32, i32)) -> Option<Edge> {
    let shared = shared_edges(a, b).into_iter().find(|e| {
        let (on, along) = match e.axis {
            WallAxis::AlongX => (py, px),
            WallAxis::AlongZ => (px, py),
        };
        on == e.line && e.from <= along && along <= e.to
    })?;
    let along = match shared.axis {
        WallAxis::AlongX => px,
        WallAxis::AlongZ => py,
    };
    Some(Edge {
        from: (along - DOOR_WIDTH_MM / 2).max(shared.from),
        to: (along + DOOR_WIDTH_MM / 2).min(shared.to),
        ..shared
    })
}

/// Gemeinsame Kanten zweier Rechtecke (Berührung auf positiver Länge).
pub fn shared_edges(a: &PlanRect, b: &PlanRect) -> Vec<Edge> {
    let mut out = Vec::new();
    for line in [a.x1, a.x0] {
        if line == b.x0 || line == b.x1 {
            let (from, to) = (a.y0.max(b.y0), a.y1.min(b.y1));
            if from < to && (line == a.x1) != (line == b.x1) {
                out.push(Edge {
                    axis: WallAxis::AlongZ,
                    line,
                    from,
                    to,
                });
            }
        }
    }
    for line in [a.y1, a.y0] {
        if line == b.y0 || line == b.y1 {
            let (from, to) = (a.x0.max(b.x0), a.x1.min(b.x1));
            if from < to && (line == a.y1) != (line == b.y1) {
                out.push(Edge {
                    axis: WallAxis::AlongX,
                    line,
                    from,
                    to,
                });
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Türöffnung in einer Wand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// Index des Portals in `DistrictDef::portals`.
    pub portal: usize,
    pub a: PlaceId,
    pub b: PlaceId,
    pub a_key: String,
    pub b_key: String,
    pub floor: i8,
    /// Lage in der Wand: Linie und Intervall entlang der Linie (mm).
    pub edge: Edge,
    /// Gemeinsame Kante der beiden Rechtecke, auf der die Öffnung liegt.
    pub shared: Edge,
    /// Lichte Höhe der Öffnung (mm).
    pub height_mm: i32,
    /// `a` liegt auf der Seite der Wandlinie mit der kleineren Koordinate
    /// (Norden oder Westen), `b` gegenüber.
    pub a_first: bool,
}

impl Opening {
    /// Mittelpunkt der Öffnung auf Bodenhöhe in Metern.
    pub fn center(&self) -> Vec3 {
        let mid = (self.edge.from + self.edge.to) / 2;
        let y = floor_elevation_mm(self.floor);
        mm_to_world(match self.edge.axis {
            WallAxis::AlongX => [mid, y, self.edge.line],
            WallAxis::AlongZ => [self.edge.line, y, mid],
        })
    }

    pub const fn width_mm(&self) -> i32 {
        self.edge.to - self.edge.from
    }

    /// Lichtraum der Öffnung als Box (Wandstärke quer, Türhöhe).
    pub fn clearance(&self) -> GrayBox {
        let y = floor_elevation_mm(self.floor);
        GrayBox::over(
            BoxKind::Wall,
            None,
            self.floor,
            None,
            self.edge.band(WALL_THICKNESS_MM / 2),
            y,
            y + self.height_mm,
        )
    }

    /// Der Ort, auf dessen Seite der Wandlinie `foot` liegt, und der andere. Zählt
    /// nur nah an der Öffnung; genau auf der Linie gilt die Seite mit der
    /// größeren Koordinate.
    pub fn from_to(&self, foot: Vec3) -> (PlaceId, PlaceId) {
        let across = match self.edge.axis {
            WallAxis::AlongX => foot.z,
            WallAxis::AlongZ => foot.x,
        };
        if (across < mm_to_meters(self.edge.line)) == self.a_first {
            (self.a, self.b)
        } else {
            (self.b, self.a)
        }
    }

    /// Vorzone: beidseits der Öffnung 0,9 m tief, so breit wie die Öffnung.
    pub const fn apron(&self) -> PlanRect {
        self.edge.band(DOOR_APRON_MM)
    }
}

/// Öffnungen aus den Portalen der Arten `Door` und `Passage`.
pub fn openings(def: &DistrictDef, spaces: &[Space]) -> (Vec<Opening>, Vec<Finding>) {
    let by_key: BTreeMap<&str, &Space> = spaces.iter().map(|s| (s.key.as_str(), s)).collect();
    let mut out = Vec::new();
    let mut findings = Vec::new();
    for (index, portal) in def.portals.iter().enumerate() {
        if !matches!(portal.kind, PortalKind::Door { .. } | PortalKind::Passage) {
            continue;
        }
        let pair = || (portal.a.clone(), portal.b.clone());
        let (Some(a), Some(b)) = (by_key.get(portal.a.as_str()), by_key.get(portal.b.as_str()))
        else {
            let (a, b) = pair();
            findings.push(Finding::PortalWithoutRect { a, b });
            continue;
        };
        let Some((px, py)) = portal.position else {
            let (a, b) = pair();
            findings.push(Finding::PortalWithoutPosition { a, b });
            continue;
        };
        let (px, py) = (meters_to_mm(f64::from(px)), meters_to_mm(f64::from(py)));
        let hit = shared_edges(&a.rect, &b.rect).into_iter().find(|e| {
            let (on, along) = match e.axis {
                WallAxis::AlongX => (py, px),
                WallAxis::AlongZ => (px, py),
            };
            on == e.line && e.from <= along && along <= e.to
        });
        let Some(shared) = hit else {
            let (a, b) = pair();
            findings.push(Finding::PortalNotOnSharedEdge {
                a,
                b,
                x_mm: px,
                y_mm: py,
            });
            continue;
        };
        let along = match shared.axis {
            WallAxis::AlongX => px,
            WallAxis::AlongZ => py,
        };
        let (from, to) = (along - DOOR_WIDTH_MM / 2, along + DOOR_WIDTH_MM / 2);
        if from < shared.from || to > shared.to {
            let (a, b) = pair();
            findings.push(Finding::OpeningExceedsEdge { a, b });
        }
        out.push(Opening {
            portal: index,
            a: a.place,
            b: b.place,
            a_key: a.key.clone(),
            b_key: b.key.clone(),
            floor: a.floor,
            edge: Edge {
                from: from.max(shared.from),
                to: to.min(shared.to),
                ..shared
            },
            shared,
            height_mm: DOOR_HEIGHT_MM,
            a_first: match shared.axis {
                WallAxis::AlongX => a.rect.y1 == shared.line,
                WallAxis::AlongZ => a.rect.x1 == shared.line,
            },
        });
    }
    (out, findings)
}

/// Rechteck, das Kanten zu den Wänden beiträgt: ein Raum oder eine Lücke.
#[derive(Clone, Debug)]
pub struct WallSource<'a> {
    pub building: &'a str,
    pub floor: i8,
    pub rect: PlanRect,
}

/// Vereinigt Intervalle auf einer Linie (berührende werden verbunden).
fn merge(mut intervals: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    intervals.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (from, to) in intervals {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Wand- und Sturz-Boxen je Gebäude und Stockwerk. Meldet Öffnungen, die in
/// keiner Wand liegen (z. B. eine Tür zwischen zwei Außenzonen), und
/// Öffnungen an einer Ecke: bündig am Ende einer Wandlinie (dort fehlte die
/// Eckverlängerung, es bliebe ein senkrechter Spalt) oder von einer Querwand
/// angeschnitten.
pub fn walls(sources: &[WallSource<'_>], openings: &[Opening]) -> (Vec<GrayBox>, Vec<Finding>) {
    type LineKey<'a> = (&'a str, i8, WallAxis, i32);
    let mut lines: BTreeMap<LineKey<'_>, Vec<(i32, i32)>> = BTreeMap::new();
    for s in sources {
        let r = s.rect;
        for (axis, line, from, to) in [
            (WallAxis::AlongX, r.y0, r.x0, r.x1),
            (WallAxis::AlongX, r.y1, r.x0, r.x1),
            (WallAxis::AlongZ, r.x0, r.y0, r.y1),
            (WallAxis::AlongZ, r.x1, r.y0, r.y1),
        ] {
            lines
                .entry((s.building, s.floor, axis, line))
                .or_default()
                .push((from, to));
        }
    }

    let half = WALL_THICKNESS_MM / 2;
    let mut boxes = Vec::new();
    let mut used = vec![false; openings.len()];
    let mut at_corner = vec![false; openings.len()];
    for ((building, floor, axis, line), intervals) in lines {
        let base = floor_elevation_mm(floor);
        let (bottom, top) = (base + WALL_BOTTOM_MM, base + WALL_HEIGHT_MM);
        let mut push = |from: i32, to: i32, y0: i32| {
            let edge = Edge {
                axis,
                line,
                from,
                to,
            };
            boxes.push(GrayBox::over(
                BoxKind::Wall,
                Some(building),
                floor,
                None,
                edge.band(half),
                y0,
                top,
            ));
        };
        for (start, end) in merge(intervals) {
            let mut cuts: Vec<(usize, i32, i32)> = openings
                .iter()
                .enumerate()
                .filter(|(_, o)| {
                    o.floor == floor
                        && o.edge.axis == axis
                        && o.edge.line == line
                        && start <= o.edge.from
                        && o.edge.to <= end
                })
                .map(|(i, o)| (i, o.edge.from, o.edge.to))
                .collect();
            cuts.sort_by_key(|&(i, from, to)| (from, to, i));
            let ext = |at: i32, limit: i32, d: i32| {
                if axis == WallAxis::AlongX && at == limit {
                    at + d
                } else {
                    at
                }
            };
            let mut cursor = start;
            for (i, from, to) in cuts {
                used[i] = true;
                at_corner[i] = from == start || to == end;
                if from > cursor {
                    push(ext(cursor, start, -half), from, bottom);
                }
                if to > cursor.max(from) {
                    // Auch der Sturz bekommt an den Linienenden die
                    // Eckverlängerung.
                    push(
                        ext(cursor.max(from), start, -half),
                        ext(to, end, half),
                        base + openings[i].height_mm,
                    );
                }
                cursor = cursor.max(to);
            }
            if cursor < end {
                push(ext(cursor, start, -half), ext(end, end, half), bottom);
            }
        }
    }
    let mut findings = Vec::new();
    for (i, o) in openings.iter().enumerate() {
        let (a, b) = (o.a_key.clone(), o.b_key.clone());
        if !used[i] {
            findings.push(Finding::OpeningWithoutWall { a, b });
            continue;
        }
        let clearance = o.clearance();
        if at_corner[i] || boxes.iter().any(|w| w.intersects(&clearance)) {
            findings.push(Finding::OpeningAtCorner { a, b });
        }
    }
    (boxes, findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_edges_of_neighbours() {
        let living = PlanRect::new(0, -12_000, 8_000, -5_000);
        let bed = PlanRect::new(0, -5_000, 5_000, 0);
        let stairs = PlanRect::new(8_000, -12_000, 12_000, 0);
        assert_eq!(
            shared_edges(&living, &bed),
            vec![Edge {
                axis: WallAxis::AlongX,
                line: -5_000,
                from: 0,
                to: 5_000
            }]
        );
        assert_eq!(
            shared_edges(&stairs, &living),
            vec![Edge {
                axis: WallAxis::AlongZ,
                line: 8_000,
                from: -12_000,
                to: -5_000
            }]
        );
        // Nur eine Ecke gemeinsam: keine Kante.
        assert!(shared_edges(&bed, &PlanRect::new(5_000, 0, 6_000, 1_000)).is_empty());
    }

    #[test]
    fn merge_joins_touching_intervals() {
        assert_eq!(
            merge(vec![(5, 8), (0, 5), (10, 12), (11, 13)]),
            vec![(0, 8), (10, 13)]
        );
    }
}
