//! Nächster begehbarer Punkt (Notiz 0036).
//!
//! - Liegt der Punkt auf einer begehbaren Zelle mit `|y − h| ≤ max_step`,
//!   ist das Ergebnis der Punkt selbst auf Zellhöhe.
//! - Sonst Ringsuche nach dem Chebyshev-Abstand um die **ungeklemmte** Zelle
//!   des Punkts (auch außerhalb des Ausschnitts). Kandidaten sind begehbare
//!   Zellen, gemessen wird `d² = dx² + dz² + dy²` (mm², `i64`) vom Punkt zur
//!   Zellmitte auf Zellhöhe. Abbruch erst, wenn die untere Grenze des
//!   nächsten Rings `(r·C − C/2)²` den besten Wert übersteigt; Tie-Break
//!   `(d², idx)`. Der 3D-Abstand hält Standpunkte im Treppenhaus im Gang
//!   statt auf dem Lauf darüber.

use crate::grid::GridView;
use crate::mm::cell_index;

/// Nächster begehbarer Punkt (mm) oder `None` ohne begehbare Zelle.
pub(crate) fn nearest_mm(v: &GridView, p: [i32; 3]) -> Option<[i32; 3]> {
    if let Some(c) = v.walkable_cell(p) {
        return Some([p[0], v.height_mm(c)?, p[2]]);
    }
    if v.is_empty() {
        return None;
    }
    let cell = v.settings().cell_mm;
    let c = i64::from(cell);
    let [o0, o1] = v.origin().map(i64::from);
    let [nx, nz] = v.size().map(i64::from);
    let (i0, i1, k0, k1) = (o0, o0 + nx - 1, o1, o1 + nz - 1);
    let ci = i64::from(cell_index(p[0], cell));
    let ck = i64::from(cell_index(p[2], cell));
    let d2 = |idx: usize| {
        let [x, z] = v.center_mm(idx);
        let (dx, dy, dz) = (
            i64::from(x) - i64::from(p[0]),
            v.h(idx) - i64::from(p[1]),
            i64::from(z) - i64::from(p[2]),
        );
        dx * dx + dy * dy + dz * dz
    };
    let mut best: Option<(i64, usize)> = None;
    let consider = |best: &mut Option<(i64, usize)>, gi: i64, gk: i64| {
        let Some(idx) = v.index(gi - o0, gk - o1) else {
            return;
        };
        if v.walkable(idx) {
            let key = (d2(idx), idx);
            if best.is_none_or(|b| key < b) {
                *best = Some(key);
            }
        }
    };
    // Erster Ring, der den Ausschnitt berührt.
    let gap = |a: i64, lo: i64, hi: i64| (lo - a).max(a - hi).max(0);
    let mut r = gap(ci, i0, i1).max(gap(ck, k0, k1));
    loop {
        if r > 0
            && let Some((b, _)) = best
        {
            let bound = r * c - c / 2;
            if bound * bound > b {
                break;
            }
        }
        // Ring r, auf den Ausschnitt geklemmt.
        let (rk0, rk1) = ((ck - r).max(k0), (ck + r).min(k1));
        for gk in rk0..=rk1 {
            if gk == ck - r || gk == ck + r {
                for gi in (ci - r).max(i0)..=(ci + r).min(i1) {
                    consider(&mut best, gi, gk);
                }
            } else {
                for gi in [ci - r, ci + r] {
                    if (i0..=i1).contains(&gi) {
                        consider(&mut best, gi, gk);
                    }
                }
            }
        }
        // Der Ring umschließt den ganzen Ausschnitt: fertig.
        if ci - r <= i0 && ci + r >= i1 && ck - r <= k0 && ck + r >= k1 {
            break;
        }
        r += 1;
    }
    let (_, idx) = best?;
    let [x, z] = v.center_mm(idx);
    Some([x, v.height_mm(idx)?, z])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellState;
    use crate::raster::tests::push_rect;
    use crate::tests::{stairwell, view_with};
    use city_nav::NavBuildInput;
    use proptest::prelude::*;

    /// Brute Force über alle begehbaren Zellen nach `(d², idx)`; ist der
    /// Punkt selbst begehbar, der Punkt.
    pub(crate) fn brute_force(v: &GridView, p: [i32; 3]) -> Option<[i32; 3]> {
        if v.is_walkable_point(p) {
            let c = v.cell_at(p[0], p[2])?;
            return Some([p[0], v.height_mm(c)?, p[2]]);
        }
        (0..v.len())
            .filter(|&c| v.state(c) == CellState::Walkable)
            .map(|c| {
                let [x, z] = v.center_mm(c);
                let h = v.height_mm(c).unwrap();
                let d = |a: i32, b: i32| (i64::from(a) - i64::from(b)).pow(2);
                ((d(x, p[0]) + d(h, p[1]) + d(z, p[2]), c), [x, h, z])
            })
            .min_by_key(|(k, _)| *k)
            .map(|(_, q)| q)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn prop_matches_brute_force(
            w in 300_i32..3_000,
            d in 300_i32..3_000,
            blocks in prop::collection::vec((0_i32..3_000, 0_i32..3_000, 50_i32..1_200, 50_i32..1_200, prop::sample::select(vec![200, 2_000])), 0..6),
            p in (-2_000_i32..5_000, -3_000_i32..3_000, -2_000_i32..5_000),
            radius in prop::sample::select(vec![0.0_f32, 0.1, 0.3]),
        ) {
            let mut input = NavBuildInput::default();
            push_rect(&mut input, [0, 0, w, d], 0);
            for (x, z, a, b, h) in blocks {
                push_rect(&mut input, [x, z, (x + a).min(w), (z + b).min(d)], h);
            }
            let Some(v) = crate::tests::try_view_with(&input, radius) else {
                return Ok(());
            };
            let p = [p.0, p.1, p.2];
            prop_assert_eq!(nearest_mm(&v, p), brute_force(&v, p));
        }
    }

    /// Mitte des Treppenhauses liegt auf dem Lauf: Der 3D-Abstand wählt den
    /// Gang auf Bodenhöhe, nicht den Lauf in 2 m Höhe.
    #[test]
    fn stairwell_center_snaps_to_the_floor() {
        let v = view_with(&stairwell(), 0.3);
        let q = nearest_mm(&v, [10_000, 0, -6_000]).unwrap();
        assert_eq!(q[1], 0, "{q:?}");
        assert!(q[0] <= 9_150, "{q:?}");
        assert_eq!(
            nearest_mm(&v, [10_000, 0, -6_000]),
            brute_force(&v, [10_000, 0, -6_000])
        );
    }

    #[test]
    fn far_points_and_limits() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 1_000], 0);
        let v = view_with(&input, 0.3);
        // Weit außerhalb: die nächste Ecke des begehbaren Bereichs.
        assert_eq!(
            nearest_mm(&v, [crate::MAX_COORD_MM, 0, 500]),
            Some([650, 0, 450])
        );
        assert_eq!(nearest_mm(&v, [-5_000, 0, -5_000]), Some([350, 0, 350]));
    }
}
