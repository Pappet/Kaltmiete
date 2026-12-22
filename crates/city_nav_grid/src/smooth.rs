//! Glättung des Zellwegs von vorne nach hinten (Notiz 0036).
//!
//! - Rohpunkte: `P0 = (from.x, h0, from.z)` exakt in mm, dann die Zellmitten
//!   der Zwischenzellen, dann `Pn = (to.x, hn, to.z)`; `y` ist jeweils die
//!   Zellhöhe.
//! - Gierig vorwärts: Von `P_i` aus wird `P_j` so weit verschoben, wie die
//!   Sichtlinie [`los`] zu `P_{j+1}` hält. Aufeinanderfolgende Rohpunkte
//!   werden **nie** mit `los` geprüft: Der A*-Schritt dorthin ist schon
//!   gültig, und die Höhentoleranz liegt unter `max_step` (sonst könnte ein
//!   erlaubter Diagonalschritt über eine Stufe an der Höhenprüfung scheitern).
//! - `los(a, b)`: Supercover der Strecke, alle Zellen begehbar und
//!   stufenverbunden, und jede Zelle höchstens [`SMOOTH_HEIGHT_TOL_MM`] von
//!   der linearen Höhe zwischen `a` und `b` an der Projektion ihrer Mitte
//!   (rational in `i128`, auf `[0, 1]` begrenzt).

use crate::SMOOTH_HEIGHT_TOL_MM;
use crate::grid::GridView;

/// Rohpunkte eines Zellwegs (siehe Moduldoku).
pub(crate) fn raw_points(
    v: &GridView,
    cells: &[usize],
    from: [i32; 3],
    to: [i32; 3],
) -> Vec<[i32; 3]> {
    let height = |c: usize| v.height_mm(c).unwrap_or(0);
    let n = cells.len();
    if n <= 1 {
        let h = cells.first().map_or(from[1], |&c| height(c));
        return vec![[from[0], h, from[2]], [to[0], h, to[2]]];
    }
    let mut out = Vec::with_capacity(n);
    out.push([from[0], height(cells[0]), from[2]]);
    for &c in &cells[1..n - 1] {
        let [x, z] = v.center_mm(c);
        out.push([x, height(c), z]);
    }
    out.push([to[0], height(cells[n - 1]), to[2]]);
    out
}

/// Sichtlinie zwischen zwei Punkten (mm) auf der Fläche.
pub(crate) fn los(v: &GridView, a: [i32; 3], b: [i32; 3]) -> bool {
    let Some(cells) = v.segment_cells([a[0], a[2]], [b[0], b[2]]) else {
        return false;
    };
    if !v.cells_walkable(&cells) {
        return false;
    }
    let (dx, dz) = (
        i128::from(b[0]) - i128::from(a[0]),
        i128::from(b[2]) - i128::from(a[2]),
    );
    let den = (dx * dx + dz * dz).max(1);
    let dy = i128::from(b[1]) - i128::from(a[1]);
    let tol = i128::from(SMOOTH_HEIGHT_TOL_MM);
    cells.iter().all(|&c| {
        let [cx, cz] = v.center_mm(c);
        let t = ((i128::from(cx) - i128::from(a[0])) * dx
            + (i128::from(cz) - i128::from(a[2])) * dz)
            .clamp(0, den);
        // h_lin · den = a.y · den + t · Δy
        let lin = i128::from(a[1]) * den + t * dy;
        (i128::from(v.h(c)) * den - lin).abs() <= tol * den
    })
}

/// Glättet die Rohpunkte (siehe Moduldoku).
pub(crate) fn smooth(v: &GridView, pts: &[[i32; 3]]) -> Vec<[i32; 3]> {
    let Some(&first) = pts.first() else {
        return Vec::new();
    };
    let n = pts.len() - 1;
    let mut out = vec![first];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && los(v, pts[i], pts[j + 1]) {
            j += 1;
        }
        out.push(pts[j]);
        i = j;
    }
    out
}

/// Weg zwischen zwei Punkten (mm) einer Kachel: Endpunkte begehbar, sonst
/// `None`; gleiche Zelle → zwei Punkte.
pub(crate) fn find_path_mm(v: &GridView, from: [i32; 3], to: [i32; 3]) -> Option<Vec<[i32; 3]>> {
    let a = v.walkable_cell(from)?;
    let b = v.walkable_cell(to)?;
    let cells = crate::astar::search(v, a, b)?;
    Some(smooth(v, &raw_points(v, &cells, from, to)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::tests::{push_quad, push_rect};
    use crate::tests::view_with;
    use city_nav::NavBuildInput;

    /// Ein erlaubter Diagonalschritt über eine Stufe von 200 mm bleibt nach
    /// der Glättung erhalten (Toleranz 50 mm < Stufe).
    #[test]
    fn diagonal_step_over_a_stage_survives() {
        // Zeile 0 und 1: x 0 … 100 auf 0, x 100 … 300 auf 200 mm.
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 300, 200], 0);
        push_rect(&mut input, [100, 0, 300, 200], 200);
        let v = view_with(&input, 0.0);
        // A* geht erst diagonal über die Stufe (Tie-Break nach h). Die
        // Strecke P0 → P1 selbst bestünde die Höhenprüfung nicht (100 mm
        // neben der Zelle (1, 0)), sie wird aber nie geprüft.
        let path = find_path_mm(&v, [50, 0, 50], [250, 200, 150]).unwrap();
        assert_eq!(path, vec![[50, 0, 50], [150, 200, 150], [250, 200, 150]]);
        assert!(!los(&v, path[0], path[1]));
        // Drei Zellen in einer Linie: Die Gerade über die Stufe fällt durch
        // die Höhenprüfung, der Weg behält den Knick an der Stufe.
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 300, 100], 0);
        push_rect(&mut input, [200, 0, 300, 100], 200);
        let v = view_with(&input, 0.0);
        let path = find_path_mm(&v, [10, 0, 50], [290, 200, 50]).unwrap();
        assert_eq!(path, vec![[10, 0, 50], [150, 0, 50], [290, 200, 50]]);
    }

    /// Boden → Rampe (Steigung 1500/2475): Die Glättung springt nicht über
    /// den Knick; jedes Teilstück liegt höchstens 50 mm neben den Zellhöhen.
    #[test]
    fn smoothing_keeps_the_kink_floor_to_ramp() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, -3_000, 2_000, 0], 0);
        push_quad(&mut input, [0, 0, 2_000, 2_475], [0, 1_500, 0, 1_500]);
        let v = view_with(&input, 0.0);
        let from = [1_000, 0, -2_950];
        let end = v.cell_at(1_050, 2_350).unwrap();
        let to = [1_050, v.height_mm(end).unwrap(), 2_350];
        let path = find_path_mm(&v, from, to).unwrap();
        assert!(path.len() >= 3, "{path:?}");
        assert!(
            path.iter().any(|p| (-300..=300).contains(&p[2])),
            "ein Punkt nahe am Knick: {path:?}"
        );
        for w in path.windows(2) {
            assert!(los(&v, w[0], w[1]), "{w:?}");
        }
        // Auf der Rampe allein wird geglättet: ein Teilstück.
        let a = v.cell_at(1_050, 250).unwrap();
        let start = [1_050, v.height_mm(a).unwrap(), 250];
        let path = find_path_mm(&v, start, to).unwrap();
        assert_eq!(path, vec![start, to]);
    }

    #[test]
    fn endpoints_must_be_walkable() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 1_000], 0);
        let v = view_with(&input, 0.3);
        assert!(find_path_mm(&v, [500, 0, 500], [600, 0, 600]).is_some());
        // Neben der Wand (erodiert), außerhalb, falsche Höhe.
        assert!(find_path_mm(&v, [100, 0, 500], [600, 0, 600]).is_none());
        assert!(find_path_mm(&v, [-500, 0, 500], [600, 0, 600]).is_none());
        assert!(find_path_mm(&v, [500, 251, 500], [600, 0, 600]).is_none());
        assert!(find_path_mm(&v, [500, 250, 500], [600, -250, 600]).is_some());
        // Gleiche Zelle: zwei Punkte auf Zellhöhe.
        assert_eq!(
            find_path_mm(&v, [510, 30, 520], [540, -20, 590]).unwrap(),
            vec![[510, 0, 520], [540, 0, 590]]
        );
    }
}
