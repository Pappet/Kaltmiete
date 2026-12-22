//! Hindernisse und Erosion (Plan §5.1–§5.2).
//!
//! - **Hindernis:** Zelle ohne Fläche, oder bedeckt und mehr als `max_step`
//!   höher als eine bedeckte 8er-Nachbarzelle (Stufenregel: die höhere Seite
//!   einer Stufe wirkt für die untere wie eine Wand).
//! - **Erosion:** Eine bedeckte Zelle ohne Hindernis ist begehbar, wenn an
//!   keinem Versatz der Scheibe `D` ein Hindernis liegt; außerhalb des
//!   Rasters gilt alles als Hindernis. `D` enthält die Versätze, deren
//!   Hinderniszelle (als Quadrat) näher als `R` an der Zellmitte liegt:
//!   `max(2|dx|·C − C, 0)² + max(2|dz|·C − C, 0)² < (2R)²` in `i64`.
//! - Schneller Weg: Je Zeile `dz` der Scheibe ist die Menge der `dx` ein
//!   Intervall `[−w, w]`. Für jede vorkommende Halbbreite `w` eine
//!   waagerechte Dilatation über Zeilen-Präfixsummen, dann je `dz` die Zeile
//!   `k + dz` der passenden Dilatation per ODER. Die naive Fassung bleibt als
//!   Referenz für die Tests.

use crate::grid::CellState;
use crate::raster::{HeightField, NO_HEIGHT};

/// Versatz `(dx, dz)` liegt in der Scheibe für Zelle `cell` und Radius `radius`.
fn in_disk(dx: i64, dz: i64, cell: i64, radius: i64) -> bool {
    let a = (2 * dx.abs() * cell - cell).max(0);
    let b = (2 * dz.abs() * cell - cell).max(0);
    a * a + b * b < (2 * radius) * (2 * radius)
}

/// Zeilen der Scheibe als `(dz, w)`, aufsteigend nach `dz`: In Zeile `dz`
/// liegen die Versätze `dx ∈ [−w, w]`. Leer bei Radius 0.
pub(crate) fn disk_rows(cell: i32, radius: i32) -> Vec<(i64, i64)> {
    let (c, r) = (i64::from(cell), i64::from(radius));
    let mut rows = Vec::new();
    let mut dz = 0;
    while in_disk(0, dz, c, r) {
        let mut w = 0;
        while in_disk(w + 1, dz, c, r) {
            w += 1;
        }
        rows.push((dz, w));
        if dz != 0 {
            rows.push((-dz, w));
        }
        dz += 1;
    }
    rows.sort_unstable();
    rows
}

/// Alle Versätze der Scheibe (für Tests und die naive Referenz).
#[cfg(test)]
pub(crate) fn disk_offsets(cell: i32, radius: i32) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for (dz, w) in disk_rows(cell, radius) {
        for dx in -w..=w {
            out.push((dx, dz));
        }
    }
    out
}

/// Hindernismaske: keine Fläche, oder mehr als `max_step` über einer
/// bedeckten 8er-Nachbarzelle.
pub(crate) fn obstacles(f: &HeightField, max_step: i32) -> Vec<bool> {
    let (nx, nz) = (f.size[0] as usize, f.size[1] as usize);
    let mut obst = vec![false; nx * nz];
    for k in 0..nz {
        for i in 0..nx {
            let idx = k * nx + i;
            let h = f.height[idx];
            if h == NO_HEIGHT {
                obst[idx] = true;
                continue;
            }
            'n: for dz in -1_i64..=1 {
                for dx in -1_i64..=1 {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    let (ii, kk) = (i as i64 + dx, k as i64 + dz);
                    if ii < 0 || kk < 0 || ii >= nx as i64 || kk >= nz as i64 {
                        continue;
                    }
                    let hn = f.height[kk as usize * nx + ii as usize];
                    if hn != NO_HEIGHT && i64::from(h) - i64::from(hn) > i64::from(max_step) {
                        obst[idx] = true;
                        break 'n;
                    }
                }
            }
        }
    }
    obst
}

/// Zellen mit einem Hindernis in der Scheibe (zeilenweise, schneller Weg).
pub(crate) fn erode_fast(obst: &[bool], size: [u32; 2], cell: i32, radius: i32) -> Vec<bool> {
    let (nx, nz) = (size[0] as usize, size[1] as usize);
    let rows = disk_rows(cell, radius);
    let mut widths: Vec<i64> = rows.iter().map(|&(_, w)| w).collect();
    widths.sort_unstable();
    widths.dedup();
    // Präfixsummen je Zeile.
    let mut prefix = vec![0_u32; nz * (nx + 1)];
    for k in 0..nz {
        let (row, pre) = (&obst[k * nx..(k + 1) * nx], k * (nx + 1));
        for i in 0..nx {
            prefix[pre + i + 1] = prefix[pre + i] + u32::from(row[i]);
        }
    }
    // Waagerechte Dilatation je Halbbreite; außerhalb gilt als Hindernis.
    let dilations: Vec<Vec<bool>> = widths
        .iter()
        .map(|&w| {
            let mut d = vec![false; nx * nz];
            for k in 0..nz {
                let pre = k * (nx + 1);
                for i in 0..nx {
                    let (lo, hi) = (i as i64 - w, i as i64 + w);
                    d[k * nx + i] = lo < 0
                        || hi >= nx as i64
                        || prefix[pre + hi as usize + 1] > prefix[pre + lo as usize];
                }
            }
            d
        })
        .collect();
    let mut bad = vec![false; nx * nz];
    for &(dz, w) in &rows {
        let dil = &dilations[widths.binary_search(&w).unwrap_or(0)];
        for k in 0..nz {
            let kk = k as i64 + dz;
            let out = &mut bad[k * nx..(k + 1) * nx];
            if kk < 0 || kk >= nz as i64 {
                out.iter_mut().for_each(|b| *b = true);
                continue;
            }
            let src = &dil[kk as usize * nx..(kk as usize + 1) * nx];
            for (b, s) in out.iter_mut().zip(src) {
                *b |= *s;
            }
        }
    }
    bad
}

/// Naive Referenz: je Zelle alle Versätze der Scheibe.
#[cfg(test)]
pub(crate) fn erode_naive(obst: &[bool], size: [u32; 2], cell: i32, radius: i32) -> Vec<bool> {
    let (nx, nz) = (size[0] as i64, size[1] as i64);
    let offsets = disk_offsets(cell, radius);
    let mut bad = vec![false; obst.len()];
    for k in 0..nz {
        for i in 0..nx {
            bad[(k * nx + i) as usize] = offsets.iter().any(|&(dx, dz)| {
                let (ii, kk) = (i + dx, k + dz);
                ii < 0 || kk < 0 || ii >= nx || kk >= nz || obst[(kk * nx + ii) as usize]
            });
        }
    }
    bad
}

/// Zellzustände aus Höhenfeld, Stufe und Radius.
pub(crate) fn classify(f: &HeightField, cell: i32, radius: i32, max_step: i32) -> Vec<CellState> {
    let obst = obstacles(f, max_step);
    let bad = erode_fast(&obst, f.size, cell, radius);
    f.height
        .iter()
        .zip(obst.iter().zip(&bad))
        .map(|(&h, (&o, &b))| {
            if h == NO_HEIGHT {
                CellState::Empty
            } else if o || b {
                CellState::Blocked
            } else {
                CellState::Walkable
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// R = 0,3 m, C = 0,1 m: 45 Versätze, `|dx|, |dz| ≤ 3` ohne die vier
    /// Ecken; Halbbreite 3 für `dz ∈ −2 … 2`, 2 für `dz = ±3`
    /// (= 7 × 5 ∪ 5 × 7).
    #[test]
    fn disk_has_45_offsets() {
        let d = disk_offsets(100, 300);
        assert_eq!(d.len(), 45);
        assert!(d.iter().all(|&(dx, dz)| dx.abs() <= 3 && dz.abs() <= 3));
        assert!(!d.contains(&(3, 3)) && !d.contains(&(-3, 3)));
        let rows = disk_rows(100, 300);
        let w: Vec<i64> = rows.iter().map(|&(_, w)| w).collect();
        assert_eq!(w, vec![2, 3, 3, 3, 3, 3, 2]);
        for dx in -3..=3_i64 {
            for dz in -3..=3_i64 {
                let in_union = (dx.abs() <= 3 && dz.abs() <= 2) || (dx.abs() <= 2 && dz.abs() <= 3);
                assert_eq!(d.contains(&(dx, dz)), in_union, "({dx}, {dz})");
            }
        }
        // Radius 0: leere Scheibe.
        assert!(disk_offsets(100, 0).is_empty());
    }

    fn field(nx: u32, nz: u32, h: Vec<i32>) -> HeightField {
        HeightField {
            origin: [0, 0],
            size: [nx, nz],
            height: h,
        }
    }

    /// Stufenregel: Die höhere Zelle einer Stufe über `max_step` ist Hindernis,
    /// die untere nicht; genau `max_step` ist keine Stufe.
    #[test]
    fn step_rule_blocks_the_higher_cell() {
        let f = field(4, 1, vec![0, 0, 300, 300]);
        assert_eq!(obstacles(&f, 250), vec![false, false, true, false]);
        let f = field(3, 1, vec![0, 250, 500]);
        assert_eq!(obstacles(&f, 250), vec![false, false, false]);
        // Diagonal zählt auch; leere Nachbarn nicht.
        let f = field(2, 2, vec![0, NO_HEIGHT, NO_HEIGHT, 400]);
        assert_eq!(obstacles(&f, 250), vec![false, true, true, true]);
        let f = field(2, 1, vec![NO_HEIGHT, 900]);
        assert_eq!(obstacles(&f, 250), vec![true, false]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        /// Der zeilenweise Weg ist gleich der naiven Fassung.
        #[test]
        fn erode_fast_equals_naive(
            nx in 1_u32..24,
            nz in 1_u32..24,
            radius in prop::sample::select(vec![0, 50, 100, 150, 300, 450]),
            seed in prop::collection::vec(any::<bool>(), 24 * 24),
            density in 1_usize..8,
        ) {
            let n = (nx * nz) as usize;
            // Dünne Masken: nur jede `density`-te Zelle kann Hindernis sein.
            let obst: Vec<bool> = (0..n).map(|i| seed[i] && i % density == 0).collect();
            prop_assert_eq!(
                erode_fast(&obst, [nx, nz], 100, radius),
                erode_naive(&obst, [nx, nz], 100, radius)
            );
        }
    }
}
