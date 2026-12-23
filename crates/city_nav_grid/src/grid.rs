//! Dekodierte Kachel zum Lesen: Zellen, Höhen, Nachbarn, Sichtlinie.
//!
//! [`GridView`] ist öffentlich für Tests und ab 3.9 für das Debug-Overlay.
//! A*, Glättung und `nearest_walkable` arbeiten auf derselben Sicht.

use crate::mm::{GridSettings, cell_index};
use crate::payload::{self, Decoded};
use crate::raster::{NO_HEIGHT, local_index};
use city_nav::{NavError, NavMeshData};

/// Zustand einer Zelle (im `payload` als `u8`). Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum CellState {
    /// Keine begehbare Fläche.
    Empty = 0,
    /// Fläche, aber Hindernis (Stufe) oder zu nah an einem (Erosion).
    Blocked = 1,
    /// Begehbar für den Bau-Radius.
    Walkable = 2,
}

impl CellState {
    pub(crate) const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Empty),
            1 => Some(Self::Blocked),
            2 => Some(Self::Walkable),
            _ => None,
        }
    }
}

/// Nachbarn in fester Reihenfolge nach aufsteigendem Index, als `(dx, dz)`.
pub(crate) const NEIGHBORS: [(i64, i64); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Dekodierte Kachel (nur lesen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridView {
    pub(crate) d: Decoded,
}

impl GridView {
    /// Dekodiert und prüft ein Raster-Mesh (Backend `grid`, Version 1).
    pub fn decode(mesh: &NavMeshData) -> Result<Self, NavError> {
        payload::decode(mesh).map(|d| Self { d })
    }

    /// Einstellungen in mm, mit denen die Kachel gebaut wurde.
    pub fn settings(&self) -> GridSettings {
        self.d.settings
    }

    /// Globaler Zellindex `(i, k)` der lokalen Zelle 0.
    pub fn origin(&self) -> [i32; 2] {
        self.d.origin
    }

    /// `(nx, nz)`.
    pub fn size(&self) -> [u32; 2] {
        self.d.size
    }

    /// Zahl der Zellen (`nx · nz`).
    pub fn len(&self) -> usize {
        self.d.state.len()
    }

    /// `true` ohne Zellen.
    pub fn is_empty(&self) -> bool {
        self.d.state.is_empty()
    }

    fn nx(&self) -> i64 {
        i64::from(self.d.size[0])
    }

    fn nz(&self) -> i64 {
        i64::from(self.d.size[1])
    }

    /// Lokaler Index der Zelle, die den Punkt (mm) enthält; `None` außerhalb.
    pub fn cell_at(&self, x_mm: i32, z_mm: i32) -> Option<usize> {
        local_index(
            self.d.origin,
            self.d.size,
            self.d.settings.cell_mm,
            x_mm,
            z_mm,
        )
    }

    pub fn state(&self, idx: usize) -> CellState {
        self.d.state[idx]
    }

    /// Höhe der Fläche (mm); `None` ohne Fläche.
    pub fn height_mm(&self, idx: usize) -> Option<i32> {
        let h = self.d.height[idx];
        (h != NO_HEIGHT).then_some(h)
    }

    /// Lokale Koordinaten `(i, k)` einer Zelle.
    pub(crate) fn ik(&self, idx: usize) -> (i64, i64) {
        let nx = self.nx() as usize;
        ((idx % nx) as i64, (idx / nx) as i64)
    }

    /// Lokaler Index aus lokalen Koordinaten, `None` außerhalb.
    pub(crate) fn index(&self, i: i64, k: i64) -> Option<usize> {
        ((0..self.nx()).contains(&i) && (0..self.nz()).contains(&k))
            .then(|| (k * self.nx() + i) as usize)
    }

    /// Zellmitte im Grundriss `[x, z]` (mm).
    pub fn center_mm(&self, idx: usize) -> [i32; 2] {
        let (i, k) = self.ik(idx);
        let c = i64::from(self.d.settings.cell_mm);
        let x = (i + i64::from(self.d.origin[0])) * c + c / 2;
        let z = (k + i64::from(self.d.origin[1])) * c + c / 2;
        [x as i32, z as i32]
    }

    pub(crate) fn walkable(&self, idx: usize) -> bool {
        self.d.state[idx] == CellState::Walkable
    }

    pub(crate) fn h(&self, idx: usize) -> i64 {
        i64::from(self.d.height[idx])
    }

    /// Zwei Zellen sind stufenverbunden: `|Δh| ≤ max_step`.
    pub(crate) fn step_ok(&self, a: usize, b: usize) -> bool {
        (self.h(a) - self.h(b)).abs() <= i64::from(self.d.settings.max_step_mm)
    }

    /// Begehbare Zelle des Punkts mit `|y − h| ≤ max_step`.
    pub(crate) fn walkable_cell(&self, p: [i32; 3]) -> Option<usize> {
        let idx = self.cell_at(p[0], p[2])?;
        (self.walkable(idx)
            && (i64::from(p[1]) - self.h(idx)).abs() <= i64::from(self.d.settings.max_step_mm))
        .then_some(idx)
    }

    /// Punkt liegt auf einer begehbaren Zelle, `|y − h| ≤ max_step`.
    pub fn is_walkable_point(&self, p_mm: [i32; 3]) -> bool {
        self.walkable_cell(p_mm).is_some()
    }

    /// A*-Schritt von `from` zum Nachbarn mit Versatz `(dx, dz)`: Der Nachbar
    /// ist begehbar und stufenverbunden; diagonal zusätzlich beide
    /// orthogonalen Zwischenzellen begehbar und mit Start und Ziel des
    /// Schritts stufenverbunden (keine Ecken schneiden).
    pub(crate) fn step(&self, from: usize, dx: i64, dz: i64) -> Option<usize> {
        let (i, k) = self.ik(from);
        let to = self.index(i + dx, k + dz)?;
        if !self.walkable(to) || !self.step_ok(from, to) {
            return None;
        }
        if dx != 0 && dz != 0 {
            for mid in [self.index(i + dx, k), self.index(i, k + dz)] {
                let mid = mid?;
                if !self.walkable(mid) || !self.step_ok(mid, from) || !self.step_ok(mid, to) {
                    return None;
                }
            }
        }
        Some(to)
    }

    /// Zellen der Strecke `a → b` (Grundriss, mm) als Supercover nach
    /// Amanatides–Woo mit exakten Vergleichen in `i64`: Reihenfolge von `a`
    /// nach `b`, Zellen halboffen wie [`Self::cell_at`]. Trifft die Strecke
    /// eine Zellecke genau, gehören **beide** Seitenzellen dazu (vor der
    /// diagonalen Zelle). `None`, wenn eine Zelle außerhalb des Rasters liegt.
    pub fn segment_cells(&self, a_mm: [i32; 2], b_mm: [i32; 2]) -> Option<Vec<usize>> {
        let o = self.d.origin;
        supercover(self.d.settings.cell_mm, a_mm, b_mm)
            .into_iter()
            .map(|(i, k)| self.index(i - i64::from(o[0]), k - i64::from(o[1])))
            .collect()
    }

    /// Die Strecke `a → b` liegt auf begehbaren Zellen: alle Zellen aus
    /// [`Self::segment_cells`] begehbar, benachbarte Zellen der Folge
    /// stufenverbunden. Benachbart heißt: in der Folge direkt oder mit einer
    /// Zelle dazwischen (an einer Ecke die beiden Seitenzellen) und im Raster
    /// über eine Kante.
    pub fn segment_walkable(&self, a_mm: [i32; 2], b_mm: [i32; 2]) -> bool {
        self.segment_cells(a_mm, b_mm)
            .is_some_and(|cells| self.cells_walkable(&cells))
    }

    pub(crate) fn cells_walkable(&self, cells: &[usize]) -> bool {
        if !cells.iter().all(|&c| self.walkable(c)) {
            return false;
        }
        let adjacent = |a: usize, b: usize| {
            let ((ai, ak), (bi, bk)) = (self.ik(a), self.ik(b));
            (ai - bi).abs() + (ak - bk).abs() == 1
        };
        cells.iter().enumerate().all(|(n, &c)| {
            cells[n + 1..]
                .iter()
                .take(2)
                .all(|&d| !adjacent(c, d) || self.step_ok(c, d))
        })
    }
}

/// Globale Zellen `(i, k)` der Strecke `a → b` (siehe
/// [`GridView::segment_cells`]).
pub(crate) fn supercover(cell: i32, a: [i32; 2], b: [i32; 2]) -> Vec<(i64, i64)> {
    let c = i64::from(cell);
    let (ax, az) = (i64::from(a[0]), i64::from(a[1]));
    let (dx, dz) = (i64::from(b[0]) - ax, i64::from(b[1]) - az);
    let (sx, sz) = (dx.signum(), dz.signum());
    let mut i = i64::from(cell_index(a[0], cell));
    let mut k = i64::from(cell_index(a[1], cell));
    let ib = i64::from(cell_index(b[0], cell));
    let kb = i64::from(cell_index(b[1], cell));
    let mut out = vec![(i, k)];
    while (i, k) != (ib, kb) {
        let (can_x, can_z) = (i != ib, k != kb);
        if can_x && can_z {
            // Abstand zur nächsten Zellgrenze in Laufrichtung; verglichen
            // wird dist_x / |dx| mit dist_z / |dz| über Kreuzprodukte.
            let bx = if sx > 0 { (i + 1) * c } else { i * c };
            let bz = if sz > 0 { (k + 1) * c } else { k * c };
            let tx = i128::from((bx - ax).abs()) * i128::from(dz.abs());
            let tz = i128::from((bz - az).abs()) * i128::from(dx.abs());
            match tx.cmp(&tz) {
                std::cmp::Ordering::Less => i += sx,
                std::cmp::Ordering::Greater => k += sz,
                std::cmp::Ordering::Equal => {
                    out.push((i + sx, k));
                    out.push((i, k + sz));
                    i += sx;
                    k += sz;
                }
            }
        } else if can_x {
            i += sx;
        } else {
            k += sz;
        }
        out.push((i, k));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supercover_straight_and_diagonal() {
        // Waagerecht in einer Zeile.
        assert_eq!(
            supercover(100, [50, 50], [350, 50]),
            vec![(0, 0), (1, 0), (2, 0), (3, 0)]
        );
        // Genau durch die Zellecken (45°): Seitenzellen vor der Diagonalen.
        assert_eq!(
            supercover(100, [50, 50], [250, 250]),
            vec![(0, 0), (1, 0), (0, 1), (1, 1), (2, 1), (1, 2), (2, 2)]
        );
        // Flach: keine Ecke getroffen.
        assert_eq!(
            supercover(100, [50, 50], [350, 120]),
            vec![(0, 0), (1, 0), (2, 0), (2, 1), (3, 1)]
        );
        // Rückwärts und negativ.
        assert_eq!(
            supercover(100, [-50, -50], [-250, -50]),
            vec![(-1, -1), (-2, -1), (-3, -1)]
        );
        // Start auf einer Zellecke, Richtung Nordwest: sofort Ecke.
        assert_eq!(
            supercover(100, [0, 0], [-50, -50]),
            vec![(0, 0), (-1, 0), (0, -1), (-1, -1)]
        );
        // Gleiche Zelle.
        assert_eq!(supercover(100, [10, 10], [90, 20]), vec![(0, 0)]);
    }
}
