//! Achsparallele Boxen und Rechtecke im Grundriss (ganze Millimeter).

use crate::coords::{grid_to_mm, mm_to_world};
use city_content::GridRect;
use city_core::{PlaceId, Vec3};

/// Rechteck im Grundriss in Millimetern, `x` nach Osten, `y` nach Süden.
/// Halboffen gedacht: `[x0, x1) × [y0, y1)`; leer, wenn eine Seite ≤ 0 ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlanRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PlanRect {
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// Rechteck eines Raums oder einer Außenzone (Rasterzellen → mm).
    pub fn from_grid(r: &GridRect) -> Self {
        let x0 = grid_to_mm(r.x);
        let y0 = grid_to_mm(r.y);
        Self::new(
            x0,
            y0,
            x0 + grid_to_mm(r.w as i32),
            y0 + grid_to_mm(r.h as i32),
        )
    }

    pub const fn width(&self) -> i32 {
        self.x1 - self.x0
    }

    pub const fn depth(&self) -> i32 {
        self.y1 - self.y0
    }

    pub const fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// Fläche in mm² (0 bei leerem Rechteck).
    pub fn area(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            i64::from(self.width()) * i64::from(self.depth())
        }
    }

    /// Schnitt zweier Rechtecke; `None`, wenn die Fläche 0 ist.
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let r = Self::new(
            self.x0.max(other.x0),
            self.y0.max(other.y0),
            self.x1.min(other.x1),
            self.y1.min(other.y1),
        );
        (!r.is_empty()).then_some(r)
    }

    /// Echte Flächenüberlappung (gemeinsame Kanten zählen nicht).
    pub fn overlaps(&self, other: &Self) -> bool {
        self.intersect(other).is_some()
    }

    /// `other` liegt ganz in `self` (Ränder eingeschlossen).
    pub const fn contains_rect(&self, other: &Self) -> bool {
        self.x0 <= other.x0 && other.x1 <= self.x1 && self.y0 <= other.y0 && other.y1 <= self.y1
    }

    /// Punkt liegt im Rechteck oder auf seinem Rand.
    pub const fn contains_point(&self, x: i32, y: i32) -> bool {
        self.x0 <= x && x <= self.x1 && self.y0 <= y && y <= self.y1
    }

    /// Um `d` mm nach allen Seiten vergrößert (negativ: verkleinert).
    pub const fn grow(&self, d: i32) -> Self {
        Self::new(self.x0 - d, self.y0 - d, self.x1 + d, self.y1 + d)
    }

    /// Hüllrechteck beider Rechtecke.
    pub fn union_bounds(&self, other: &Self) -> Self {
        Self::new(
            self.x0.min(other.x0),
            self.y0.min(other.y0),
            self.x1.max(other.x1),
            self.y1.max(other.y1),
        )
    }

    /// `self` ohne die Flächen von `cuts`, als disjunkte Rechtecke.
    ///
    /// Deterministisch: Die Schnitte werden in der gegebenen Reihenfolge
    /// abgezogen; je Schnitt entstehen höchstens vier Streifen (Nord und Süd
    /// über die volle Breite, dann West und Ost dazwischen).
    pub fn subtract(&self, cuts: &[PlanRect]) -> Vec<PlanRect> {
        let mut pieces = if self.is_empty() {
            Vec::new()
        } else {
            vec![*self]
        };
        for cut in cuts {
            let mut next = Vec::with_capacity(pieces.len() + 3);
            for piece in pieces {
                let Some(hole) = piece.intersect(cut) else {
                    next.push(piece);
                    continue;
                };
                let parts = [
                    PlanRect::new(piece.x0, piece.y0, piece.x1, hole.y0),
                    PlanRect::new(piece.x0, hole.y1, piece.x1, piece.y1),
                    PlanRect::new(piece.x0, hole.y0, hole.x0, hole.y1),
                    PlanRect::new(hole.x1, hole.y0, piece.x1, hole.y1),
                ];
                next.extend(parts.into_iter().filter(|p| !p.is_empty()));
            }
            pieces = next;
        }
        pieces
    }
}

/// Art einer Box. Die Reihenfolge ist Teil der Sortierung der Box-Liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoxKind {
    /// Bodenplatte eines Raums oder einer Außenzone.
    Floor,
    /// Deckenplatte eines Raums (im Beobachtermodus ausgeblendet).
    Ceiling,
    /// Wandabschnitt oder Sturz über einer Türöffnung.
    Wall,
    /// Stufe einer Treppe.
    Stairs,
    /// Zwischenpodest einer Treppe.
    Landing,
    /// Wand um eine Treppe, in ihrer Grundfläche.
    StairWall,
    /// Geschlossener Block für eine Fläche ohne Raum in der Gebäudehülle.
    Filler,
    /// Flachdach über dem obersten Stockwerk.
    Roof,
}

impl BoxKind {
    /// Kurzname für Snapshots und Logs.
    pub const fn name(self) -> &'static str {
        match self {
            BoxKind::Floor => "floor",
            BoxKind::Ceiling => "ceiling",
            BoxKind::Wall => "wall",
            BoxKind::Stairs => "stairs",
            BoxKind::Landing => "landing",
            BoxKind::StairWall => "stair_wall",
            BoxKind::Filler => "filler",
            BoxKind::Roof => "roof",
        }
    }
}

/// Achsparallele Box in Weltkoordinaten (ganze Millimeter, `[X, Y, Z]`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GrayBox {
    pub kind: BoxKind,
    /// Gebäude; `None` für Außenzonen.
    pub building: Option<String>,
    /// Stockwerk; bei Treppen das untere.
    pub floor: i8,
    /// Ort, zu dem die Box gehört (Boden, Decke, Treppe und ihre Wände);
    /// `None` für Raumwände, Lückenfüller und Dächer.
    pub place: Option<PlaceId>,
    pub min_mm: [i32; 3],
    pub max_mm: [i32; 3],
}

impl GrayBox {
    /// Box über einem Grundriss-Rechteck zwischen den Höhen `y0` und `y1` (mm).
    pub fn over(
        kind: BoxKind,
        building: Option<&str>,
        floor: i8,
        place: Option<PlaceId>,
        rect: PlanRect,
        y0: i32,
        y1: i32,
    ) -> Self {
        Self {
            kind,
            building: building.map(str::to_owned),
            floor,
            place,
            min_mm: [rect.x0, y0, rect.y0],
            max_mm: [rect.x1, y1, rect.y1],
        }
    }

    /// Untere Ecke in Metern.
    pub fn min(&self) -> Vec3 {
        mm_to_world(self.min_mm)
    }

    /// Obere Ecke in Metern.
    pub fn max(&self) -> Vec3 {
        mm_to_world(self.max_mm)
    }

    /// Grundfläche der Box (Welt-X/Z → Grundriss-x/y).
    pub const fn plan(&self) -> PlanRect {
        PlanRect::new(
            self.min_mm[0],
            self.min_mm[2],
            self.max_mm[0],
            self.max_mm[2],
        )
    }

    /// Echte Überschneidung zweier Boxen (Berührung zählt nicht).
    pub fn intersects(&self, other: &GrayBox) -> bool {
        (0..3).all(|i| self.min_mm[i] < other.max_mm[i] && other.min_mm[i] < self.max_mm[i])
    }

    /// Punkt (mm, `[X, Y, Z]`) liegt in der Box oder auf ihrem Rand.
    pub fn contains_mm(&self, p: [i32; 3]) -> bool {
        (0..3).all(|i| self.min_mm[i] <= p[i] && p[i] <= self.max_mm[i])
    }

    /// Sortierschlüssel: Gebäude, Stockwerk, Art, Position.
    #[allow(clippy::type_complexity)]
    fn sort_key(
        &self,
    ) -> (
        &Option<String>,
        i8,
        BoxKind,
        [i32; 3],
        [i32; 3],
        Option<PlaceId>,
    ) {
        let [x0, y0, z0] = self.min_mm;
        let [x1, y1, z1] = self.max_mm;
        (
            &self.building,
            self.floor,
            self.kind,
            [x0, z0, y0],
            [x1, z1, y1],
            self.place,
        )
    }
}

/// Sortiert nach (Gebäude, Stockwerk, Art, Position); Außenzonen zuerst.
pub fn sort_boxes(boxes: &mut [GrayBox]) {
    boxes.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtract_keeps_area_and_stays_disjoint() {
        let r = PlanRect::new(8_000, -12_000, 12_000, 0);
        let cut = PlanRect::new(9_500, -7_700, 11_900, -4_300);
        let pieces = r.subtract(&[cut]);
        assert_eq!(pieces.len(), 4);
        let sum: i64 = pieces.iter().map(PlanRect::area).sum();
        assert_eq!(sum, r.area() - cut.area());
        for (i, a) in pieces.iter().enumerate() {
            assert!(r.contains_rect(a));
            assert!(!a.overlaps(&cut));
            for b in &pieces[i + 1..] {
                assert!(!a.overlaps(b), "{a:?} {b:?}");
            }
        }
        // Schnitt am Rand: nur drei Streifen; Schnitt außerhalb: unverändert.
        let edge = PlanRect::new(9_500, -12_000, 11_900, -10_000);
        assert_eq!(r.subtract(&[edge]).len(), 3);
        let outside = PlanRect::new(20_000, 0, 21_000, 1_000);
        assert_eq!(r.subtract(&[outside]), vec![r]);
    }

    #[test]
    fn grid_rect_converts_to_mm() {
        let r = PlanRect::from_grid(&GridRect::new(16, -24, 8, 24));
        assert_eq!(r, PlanRect::new(8_000, -12_000, 12_000, 0));
        assert_eq!(r.width(), 4_000);
        assert_eq!(r.depth(), 12_000);
    }
}
