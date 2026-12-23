//! Dreiecke → Zellen: Abdeckung und Höhe je Zelle, ganzzahlig (Notiz 0036).
//!
//! - Eine Zelle ist bedeckt, wenn ihre Mitte im **geschlossenen** Dreieck
//!   liegt (alle drei Kantenfunktionen `≥ 0`, in `i64`).
//! - Höhe aus der Ebene des Dreiecks in ganzen mm, gerundet „halb von null
//!   weg“ (`i128`). Liegen mehrere Flächen über einer Zelle, gewinnt die
//!   höchste; die Reihenfolge der Dreiecke ist deshalb egal.
//! - Nur Dreiecke mit `n_y > 0` und höchstens 45° Neigung zählen: geprüft als
//!   `n_y² ≥ n_x² + n_z²` (tan ≤ 1) in `i128`, fest codiert, ohne
//!   Grad-Konstante. Wände (`n_y = 0`) und Unterseiten fallen damit weg.

use crate::mm::{GridSettings, cell_index, meters_to_mm};
use crate::{MAX_CELLS, MAX_COORD_MM};
use city_nav::{NavBuildInput, NavError};

/// Keine Fläche in dieser Zelle.
pub(crate) const NO_HEIGHT: i32 = i32::MIN;

/// Höhenfeld einer Kachel vor der Erosion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeightField {
    /// Globaler Zellindex `(i0, k0)` der lokalen Zelle 0.
    pub origin: [i32; 2],
    /// `(nx, nz)`.
    pub size: [u32; 2],
    /// Höhe je Zelle (mm), [`NO_HEIGHT`] ohne Fläche; Index `k · nx + i`.
    pub height: Vec<i32>,
}

/// Dreieck in mm mit seiner Normalen `n = (b − a) × (c − a)`.
#[derive(Clone, Copy, Debug)]
struct Tri {
    p: [[i64; 3]; 3],
    n: [i64; 3],
}

/// Normale `(b − a) × (c − a)` in `i64` (Beträge bis ≈ 2,2·10¹⁵ bei
/// `MAX_COORD_MM`).
fn normal(p: &[[i64; 3]; 3]) -> [i64; 3] {
    let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

/// Begehbare Neigung: `n_y > 0` und `n_y² ≥ n_x² + n_z²` (höchstens 45°).
pub(crate) fn walkable_slope(n: [i64; 3]) -> bool {
    let sq = |v: i64| i128::from(v) * i128::from(v);
    n[1] > 0 && sq(n[1]) >= sq(n[0]) + sq(n[2])
}

/// Kantenfunktion im Grundriss (x, z): y-Komponente von `(b − a) × (p − a)`.
/// Bei `n_y > 0` ist sie für Punkte im Dreieck `≥ 0`.
const fn edge(a: [i64; 3], b: [i64; 3], px: i64, pz: i64) -> i64 {
    (b[2] - a[2]) * (px - a[0]) - (b[0] - a[0]) * (pz - a[2])
}

/// Division `num / den` (`den > 0`), gerundet halb von null weg.
pub(crate) fn div_round(num: i128, den: i128) -> i128 {
    debug_assert!(den > 0);
    if num >= 0 {
        (2 * num + den) / (2 * den)
    } else {
        -((-2 * num + den) / (2 * den))
    }
}

impl Tri {
    fn contains(&self, px: i64, pz: i64) -> bool {
        let [a, b, c] = self.p;
        edge(a, b, px, pz) >= 0 && edge(b, c, px, pz) >= 0 && edge(c, a, px, pz) >= 0
    }

    /// Höhe der Ebene über `(px, pz)`: `a.y − (n.x·Δx + n.z·Δz) / n.y`.
    fn height(&self, px: i64, pz: i64) -> i32 {
        let a = self.p[0];
        let num = i128::from(self.n[0]) * i128::from(px - a[0])
            + i128::from(self.n[2]) * i128::from(pz - a[2]);
        let h = i128::from(a[1]) - div_round(num, i128::from(self.n[1]));
        // Im Dreieck ist die Höhe eine Mischung der Eckhöhen (± Rundung).
        h.clamp(i128::from(-MAX_COORD_MM), i128::from(MAX_COORD_MM)) as i32
    }
}

/// Erster und letzter Zellindex, deren Mitte `i·C + C/2` in `[lo, hi]` liegt.
fn center_range(lo: i64, hi: i64, cell: i64) -> (i64, i64) {
    let half = cell / 2;
    // i ≥ (lo − C/2) / C, aufgerundet; i ≤ (hi − C/2) / C, abgerundet.
    let first = -(-(lo - half)).div_euclid(cell);
    let last = (hi - half).div_euclid(cell);
    (first, last)
}

/// Rastert die begehbaren Dreiecke der Eingabe.
pub(crate) fn rasterize(input: &NavBuildInput, s: &GridSettings) -> Result<HeightField, NavError> {
    let mut verts = Vec::with_capacity(input.vertices.len());
    for (i, v) in input.vertices.iter().enumerate() {
        let mm = [v.x, v.y, v.z].map(meters_to_mm);
        let [Some(x), Some(y), Some(z)] = mm else {
            return Err(NavError::Build(format!(
                "Ecke {i} ({}, {}, {}) ist nicht endlich oder liegt über ±{MAX_COORD_MM} mm",
                v.x, v.y, v.z
            )));
        };
        verts.push([i64::from(x), i64::from(y), i64::from(z)]);
    }
    let mut tris = Vec::new();
    for (t, idx) in input.triangles.iter().enumerate() {
        let mut p = [[0_i64; 3]; 3];
        for (slot, &i) in p.iter_mut().zip(idx) {
            *slot = *verts.get(i as usize).ok_or_else(|| {
                NavError::Build(format!(
                    "Dreieck {t}: Eckindex {i} außerhalb (Ecken: {})",
                    verts.len()
                ))
            })?;
        }
        let n = normal(&p);
        if walkable_slope(n) {
            tris.push(Tri { p, n });
        }
    }
    if tris.is_empty() {
        return Err(NavError::Build("keine begehbare Fläche".into()));
    }

    let cell = i64::from(s.cell_mm);
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    for t in &tris {
        for q in &t.p {
            min_x = min_x.min(q[0]);
            max_x = max_x.max(q[0]);
            min_z = min_z.min(q[2]);
            max_z = max_z.max(q[2]);
        }
    }
    let (i0, i1) = center_range(min_x, max_x, cell);
    let (k0, k1) = center_range(min_z, max_z, cell);
    let nx = (i1 - i0 + 1).max(0) as u64;
    let nz = (k1 - k0 + 1).max(0) as u64;
    if nx.saturating_mul(nz) > MAX_CELLS as u64 {
        return Err(NavError::Build(format!(
            "Raster {nx} × {nz} Zellen größer als {MAX_CELLS}"
        )));
    }
    let (nxu, nzu) = (nx as usize, nz as usize);
    let mut height = vec![NO_HEIGHT; nxu * nzu];
    let half = cell / 2;
    for t in &tris {
        let (lo_x, hi_x) = (
            t.p.iter().map(|q| q[0]).min().unwrap_or(0),
            t.p.iter().map(|q| q[0]).max().unwrap_or(0),
        );
        let (lo_z, hi_z) = (
            t.p.iter().map(|q| q[2]).min().unwrap_or(0),
            t.p.iter().map(|q| q[2]).max().unwrap_or(0),
        );
        let (a0, a1) = center_range(lo_x, hi_x, cell);
        let (b0, b1) = center_range(lo_z, hi_z, cell);
        for k in b0.max(k0)..=b1.min(k1) {
            let pz = k * cell + half;
            let row = (k - k0) as usize * nxu;
            for i in a0.max(i0)..=a1.min(i1) {
                let px = i * cell + half;
                if t.contains(px, pz) {
                    let h = t.height(px, pz);
                    let slot = &mut height[row + (i - i0) as usize];
                    *slot = (*slot).max(h);
                }
            }
        }
    }
    // Ein Dreieck ohne Zellmitte (z. B. schmaler als eine Zelle) bedeckt
    // nichts; eine Kachel ganz ohne bedeckte Zelle ist ein Fehler wie eine
    // ohne begehbares Dreieck.
    if height.iter().all(|&h| h == NO_HEIGHT) {
        return Err(NavError::Build(
            "keine begehbare Fläche (keine Zellmitte bedeckt)".into(),
        ));
    }
    Ok(HeightField {
        origin: [i0 as i32, k0 as i32],
        size: [nx as u32, nz as u32],
        height,
    })
}

/// Globaler Zellindex eines Punkts (mm) im Raster `origin`/`size`, oder `None`.
pub(crate) fn local_index(
    origin: [i32; 2],
    size: [u32; 2],
    cell_mm: i32,
    x_mm: i32,
    z_mm: i32,
) -> Option<usize> {
    let i = i64::from(cell_index(x_mm, cell_mm)) - i64::from(origin[0]);
    let k = i64::from(cell_index(z_mm, cell_mm)) - i64::from(origin[1]);
    let (nx, nz) = (i64::from(size[0]), i64::from(size[1]));
    ((0..nx).contains(&i) && (0..nz).contains(&k)).then(|| (k * nx + i) as usize)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use city_nav::{NavSettings, Vec3};

    pub(crate) fn settings() -> GridSettings {
        GridSettings::from_nav(&NavSettings::default()).unwrap()
    }

    /// Rechteck auf Höhe `y` (mm) als zwei Dreiecke mit `n_y > 0`
    /// (dieselbe Anordnung wie `city_graybox::nav::push_rect`).
    pub(crate) fn push_rect(input: &mut NavBuildInput, r: [i32; 4], y: i32) {
        push_quad(input, r, [y; 4]);
    }

    /// Rechteck `[x0, z0, x1, z1]` mit Eckhöhen `(x0,z0) (x0,z1) (x1,z0) (x1,z1)`.
    pub(crate) fn push_quad(input: &mut NavBuildInput, r: [i32; 4], h: [i32; 4]) {
        let m = |v: i32| (f64::from(v) / 1000.0) as f32;
        let base = input.vertices.len() as u32;
        let [x0, z0, x1, z1] = r;
        for (x, z, y) in [
            (x0, z0, h[0]),
            (x0, z1, h[1]),
            (x1, z0, h[2]),
            (x1, z1, h[3]),
        ] {
            input.vertices.push(Vec3::new(m(x), m(y), m(z)));
        }
        input.triangles.push([base, base + 1, base + 2]);
        input.triangles.push([base + 2, base + 1, base + 3]);
    }

    fn h_at(f: &HeightField, x: i32, z: i32) -> i32 {
        f.height[local_index(f.origin, f.size, 100, x, z).unwrap()]
    }

    #[test]
    fn closed_coverage_and_exact_window() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 500], 0);
        let f = rasterize(&input, &settings()).unwrap();
        // Mitten 50 … 950 bzw. 50 … 450: genau 10 × 5 Zellen, alle bedeckt.
        assert_eq!(f.origin, [0, 0]);
        assert_eq!(f.size, [10, 5]);
        assert!(f.height.iter().all(|&h| h == 0));
        // Kante genau auf einer Zellmitte: geschlossen, die Mitte zählt.
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [50, -150, 250, -50], 0);
        let f = rasterize(&input, &settings()).unwrap();
        assert_eq!(f.origin, [0, -2]);
        assert_eq!(f.size, [3, 2]);
        assert!(f.height.iter().all(|&h| h == 0));
    }

    #[test]
    fn highest_surface_wins_in_any_order() {
        let mut a = NavBuildInput::default();
        push_rect(&mut a, [0, 0, 1_000, 1_000], 0);
        push_rect(&mut a, [300, 300, 600, 600], 400);
        let mut b = NavBuildInput::default();
        push_rect(&mut b, [300, 300, 600, 600], 400);
        push_rect(&mut b, [0, 0, 1_000, 1_000], 0);
        let fa = rasterize(&a, &settings()).unwrap();
        assert_eq!(fa, rasterize(&b, &settings()).unwrap());
        assert_eq!(h_at(&fa, 450, 450), 400);
        assert_eq!(h_at(&fa, 150, 150), 0);
    }

    #[test]
    fn ramp_heights_are_exact() {
        // Rampe längs z von 0 auf 1 500 mm über 2 475 mm (Lauf 1, 31,2°).
        let mut input = NavBuildInput::default();
        push_quad(&mut input, [0, 0, 1_200, 2_475], [0, 1_500, 0, 1_500]);
        let f = rasterize(&input, &settings()).unwrap();
        // Zellmitte z = 1 050: 1 500 · 1 050 / 2 475 = 636,36 → 636.
        assert_eq!(h_at(&f, 650, 1_050), 636);
        // z = 2 450: 1 484,8 → 1 485.
        assert_eq!(h_at(&f, 650, 2_450), 1_485);
        assert_eq!(h_at(&f, 50, 50), 30);
    }

    #[test]
    fn slope_limit_and_orientation() {
        // Unterseite (n_y < 0): falsche Reihenfolge der Ecken.
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 1_000], 0);
        input.triangles = input.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect();
        assert!(rasterize(&input, &settings()).is_err(), "Unterseite");
        // 45° zählt noch, 46° nicht.
        let mut steep = NavBuildInput::default();
        push_quad(&mut steep, [0, 0, 1_000, 1_000], [0, 1_000, 0, 1_000]);
        assert!(rasterize(&steep, &settings()).is_ok(), "45°");
        let mut steeper = NavBuildInput::default();
        push_quad(&mut steeper, [0, 0, 1_000, 1_000], [0, 1_036, 0, 1_036]);
        assert!(rasterize(&steeper, &settings()).is_err(), "46°");
        // Wand: senkrecht, n_y = 0.
        assert!(!walkable_slope([0, 0, 5]));
        assert!(walkable_slope([3, 5, 4]), "tan = 1");
        assert!(!walkable_slope([3, 4, 4]));
    }

    #[test]
    fn rejects_bad_input() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 1_000], 0);
        let mut bad = input.clone();
        bad.triangles.push([0, 1, 99]);
        assert!(rasterize(&bad, &settings()).is_err(), "Index außerhalb");
        let mut bad = input.clone();
        bad.vertices[0].x = f32::NAN;
        assert!(rasterize(&bad, &settings()).is_err(), "NaN");
        assert!(rasterize(&NavBuildInput::default(), &settings()).is_err());
        // Ein Streifen ohne Zellmitte (z 951 … 1049) bedeckt keine Zelle.
        let mut thin = NavBuildInput::default();
        push_rect(&mut thin, [0, 951, 1_000, 1_049], 0);
        let err = rasterize(&thin, &settings()).unwrap_err();
        assert!(err.to_string().contains("keine Zellmitte"), "{err}");
        // MAX_COORD_MM: 16 384 000 geht, 16 384 001 nicht.
        let mut edge_ok = NavBuildInput::default();
        push_rect(
            &mut edge_ok,
            [MAX_COORD_MM - 1_000, 0, MAX_COORD_MM, 1_000],
            0,
        );
        assert!(rasterize(&edge_ok, &settings()).is_ok());
        let mut over = edge_ok.clone();
        over.vertices[2].x = 16_384.002;
        assert!(rasterize(&over, &settings()).is_err());
    }

    #[test]
    fn rejects_too_many_cells() {
        // 200,1 × 200 m bei 0,1 m: 2 001 × 2 000 Zellen > MAX_CELLS.
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 200_100, 200_000], 0);
        let err = rasterize(&input, &settings()).unwrap_err();
        assert!(err.to_string().contains("größer als"), "{err}");
        let mut ok = NavBuildInput::default();
        push_rect(&mut ok, [0, 0, 200_000, 200_000], 0);
        let f = rasterize(&ok, &settings()).unwrap();
        assert_eq!(f.height.len(), MAX_CELLS);
    }

    #[test]
    fn div_round_half_away_from_zero() {
        assert_eq!(div_round(5, 2), 3);
        assert_eq!(div_round(-5, 2), -3);
        assert_eq!(div_round(4, 3), 1);
        assert_eq!(div_round(-4, 3), -1);
        assert_eq!(div_round(0, 7), 0);
    }
}
