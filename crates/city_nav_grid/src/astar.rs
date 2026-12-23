//! A* über die begehbaren Zellen einer Kachel (Notiz 0036).
//!
//! - 8 Nachbarn in fester Reihenfolge ([`NEIGHBORS`]), Schrittregel
//!   [`GridView::step`] (stufenverbunden, keine Ecken schneiden).
//! - Kosten 10 / 14, oktile Heuristik (zulässig und konsistent): A* findet
//!   den kürzesten Weg im Zellgraphen.
//! - Offene Liste `BinaryHeap<Reverse<(f, h, idx)>>`: kleineres `f`, dann
//!   kleineres `h` (tiefer), dann kleinerer Zellindex. Verbesserung nur bei
//!   echt kleinerem `g`. Der Weg ist so eine reine Funktion von Raster und
//!   Endpunkten.

use crate::grid::{GridView, NEIGHBORS};
use crate::{COST_DIAGONAL, COST_STRAIGHT};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Oktile Heuristik zwischen zwei Zellen.
pub(crate) fn octile(v: &GridView, a: usize, b: usize) -> u32 {
    let ((ai, ak), (bi, bk)) = (v.ik(a), v.ik(b));
    let (di, dk) = ((ai - bi).unsigned_abs(), (ak - bk).unsigned_abs());
    let (lo, hi) = (di.min(dk) as u32, di.max(dk) as u32);
    COST_STRAIGHT * (hi - lo) + COST_DIAGONAL * lo
}

/// Kosten eines Schritts `(dx, dz)`.
pub(crate) const fn step_cost(dx: i64, dz: i64) -> u32 {
    if dx != 0 && dz != 0 {
        COST_DIAGONAL
    } else {
        COST_STRAIGHT
    }
}

/// Kürzester Zellweg von `start` nach `goal` (beide begehbar), Start und
/// Ziel eingeschlossen; `None` ohne Verbindung.
pub(crate) fn search(v: &GridView, start: usize, goal: usize) -> Option<Vec<usize>> {
    let n = v.len();
    let mut g = vec![u32::MAX; n];
    let mut parent = vec![u32::MAX; n];
    let mut closed = vec![false; n];
    let mut open = BinaryHeap::new();
    g[start] = 0;
    let h0 = octile(v, start, goal);
    open.push(Reverse((h0, h0, start as u32)));
    while let Some(Reverse((_, _, c))) = open.pop() {
        let c = c as usize;
        if closed[c] {
            continue;
        }
        if c == goal {
            let mut path = vec![goal];
            let mut at = goal;
            while at != start {
                at = parent[at] as usize;
                path.push(at);
            }
            path.reverse();
            return Some(path);
        }
        closed[c] = true;
        for (dx, dz) in NEIGHBORS {
            let Some(nb) = v.step(c, dx, dz) else {
                continue;
            };
            if closed[nb] {
                continue;
            }
            let ng = g[c] + step_cost(dx, dz);
            if ng < g[nb] {
                g[nb] = ng;
                parent[nb] = c as u32;
                let h = octile(v, nb, goal);
                open.push(Reverse((ng + h, h, nb as u32)));
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::grid::CellState;
    use crate::raster::tests::push_rect;
    use crate::smooth;
    use crate::tests::view_with;
    use city_nav::{NavBuildInput, NavSettings};
    use proptest::prelude::*;
    use std::collections::VecDeque;

    /// Unabhängige Nachbarregel für die Referenzsuchen (nicht über
    /// `GridView::step`): Nachbar begehbar, |Δh| ≤ Stufe, diagonal beide
    /// Zwischenzellen begehbar und mit beiden Enden stufenverbunden.
    pub(crate) fn ref_neighbors(v: &GridView, c: usize) -> Vec<(usize, u32)> {
        let [nx, nz] = v.size().map(i64::from);
        let step = i64::from(v.settings().max_step_mm);
        let walk = |i: i64, k: i64| {
            (0..nx).contains(&i)
                && (0..nz).contains(&k)
                && v.state((k * nx + i) as usize) == CellState::Walkable
        };
        let h = |i: i64, k: i64| i64::from(v.height_mm((k * nx + i) as usize).unwrap());
        let (i, k) = ((c as i64) % nx, (c as i64) / nx);
        let mut out = Vec::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                if (dx, dz) == (0, 0) || !walk(i + dx, k + dz) {
                    continue;
                }
                let (a, b) = (h(i, k), h(i + dx, k + dz));
                if (a - b).abs() > step {
                    continue;
                }
                if dx != 0 && dz != 0 {
                    let ok = [(i + dx, k), (i, k + dz)].iter().all(|&(mi, mk)| {
                        walk(mi, mk)
                            && (h(mi, mk) - a).abs() <= step
                            && (h(mi, mk) - b).abs() <= step
                    });
                    if !ok {
                        continue;
                    }
                }
                let cost = if dx != 0 && dz != 0 { 14 } else { 10 };
                out.push((((k + dz) * nx + i + dx) as usize, cost));
            }
        }
        out
    }

    fn bfs(v: &GridView, a: usize, b: usize) -> bool {
        let mut seen = vec![false; v.len()];
        let mut q = VecDeque::from([a]);
        seen[a] = true;
        while let Some(c) = q.pop_front() {
            if c == b {
                return true;
            }
            for (n, _) in ref_neighbors(v, c) {
                if !seen[n] {
                    seen[n] = true;
                    q.push_back(n);
                }
            }
        }
        false
    }

    fn dijkstra(v: &GridView, a: usize, b: usize) -> Option<u32> {
        let mut dist = vec![u32::MAX; v.len()];
        let mut heap = BinaryHeap::from([Reverse((0_u32, a))]);
        dist[a] = 0;
        while let Some(Reverse((d, c))) = heap.pop() {
            if c == b {
                return Some(d);
            }
            if d > dist[c] {
                continue;
            }
            for (n, w) in ref_neighbors(v, c) {
                if d + w < dist[n] {
                    dist[n] = d + w;
                    heap.push(Reverse((d + w, n)));
                }
            }
        }
        None
    }

    /// Fester Tie-Break in einem offenen Raum 5 × 3 Zellen (Radius 0): bei
    /// gleichem `f` zuerst das kleinere `h`, also erst diagonal.
    #[test]
    fn tie_break_is_fixed() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 500, 300], 0);
        let v = view_with(&input, 0.0);
        let at = |x, z| v.cell_at(x, z).unwrap();
        let path = search(&v, at(50, 50), at(450, 250)).unwrap();
        let cells: Vec<[i32; 2]> = path.iter().map(|&c| v.center_mm(c)).collect();
        assert_eq!(
            cells,
            vec![[50, 50], [150, 150], [250, 250], [350, 250], [450, 250]]
        );
    }

    /// Ecken-Regel: zwischen zwei diagonal stehenden Hindernissen kein
    /// Diagonalschritt.
    #[test]
    fn no_corner_cutting() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 200, 200], 0);
        push_rect(&mut input, [100, 0, 200, 100], 2_000);
        push_rect(&mut input, [0, 100, 100, 200], 2_000);
        let v = view_with(&input, 0.0);
        let at = |x, z| v.cell_at(x, z).unwrap();
        let (a, b) = (at(50, 50), at(150, 150));
        assert_eq!(v.state(a), CellState::Walkable);
        assert_eq!(v.state(b), CellState::Walkable);
        assert_eq!(
            v.state(at(150, 50)),
            CellState::Blocked,
            "höhere Seite der Stufe"
        );
        assert!(search(&v, a, b).is_none());
        assert!(!bfs(&v, a, b));
    }

    /// Zufälliger Raum: Boden 0, Höhenstufen 100 / 300 mm als Teilflächen,
    /// Hindernisse als hohe Blöcke (Stufenregel), Rechtecke in beliebigen mm.
    fn room() -> impl Strategy<Value = (NavBuildInput, f32)> {
        let rect = (0_i32..4_000, 0_i32..4_000, 50_i32..1_500, 50_i32..1_500);
        (
            500_i32..4_000,
            500_i32..4_000,
            prop::collection::vec((rect.clone(), prop::sample::select(vec![100, 300])), 0..4),
            prop::collection::vec(rect, 0..8),
            prop::sample::select(vec![0.0_f32, 0.1, 0.3]),
        )
            .prop_map(|(w, d, steps, obstacles, radius)| {
                let mut input = NavBuildInput::default();
                push_rect(&mut input, [0, 0, w, d], 0);
                for ((x, z, a, b), h) in steps {
                    push_rect(&mut input, [x, z, (x + a).min(w), (z + b).min(d)], h);
                }
                for (x, z, a, b) in obstacles {
                    push_rect(&mut input, [x, z, (x + a).min(w), (z + b).min(d)], 2_000);
                }
                (input, radius)
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(192))]
        /// Abnahme 4: `find_path` findet genau dann einen Weg, wenn die
        /// Breitensuche einen findet; Kosten = Dijkstra; Glättung behält die
        /// Endpunkte, nimmt nur Rohpunkte, und jedes Teilstück, das Rohpunkte
        /// überspringt, erfüllt die Sichtlinie.
        #[test]
        fn prop_astar_matches_bfs(
            (input, radius) in room(),
            picks in prop::collection::vec((any::<prop::sample::Index>(), 0_i32..100, 0_i32..100), 2),
        ) {
            let Some(v) = crate::tests::try_view_with(&input, radius) else {
                return Ok(());
            };
            let walk: Vec<usize> = (0..v.len()).filter(|&c| v.state(c) == CellState::Walkable).collect();
            if walk.is_empty() {
                return Ok(());
            }
            let point = |(ix, ox, oz): &(prop::sample::Index, i32, i32)| {
                let c = walk[ix.index(walk.len())];
                let [cx, cz] = v.center_mm(c);
                [cx - 50 + ox, v.height_mm(c).unwrap(), cz - 50 + oz]
            };
            let (from, to) = (point(&picks[0]), point(&picks[1]));
            let (a, b) = (v.cell_at(from[0], from[2]).unwrap(), v.cell_at(to[0], to[2]).unwrap());
            let raw = search(&v, a, b);
            prop_assert_eq!(raw.is_some(), bfs(&v, a, b));
            let m = crate::tests::mesh_with(&input, radius);
            let path = city_nav::NavBackend::find_path(
                &crate::GridBackend,
                &m,
                crate::mm::point_to_meters(from),
                crate::mm::point_to_meters(to),
                &city_nav::AgentShape { radius: 0.0, height: 1.8 },
            );
            // Ohne Weg liefert auch die öffentliche Schnittstelle `None`.
            let Some(raw) = raw else {
                prop_assert!(path.is_none());
                return Ok(());
            };
            // Rohweg: gültige Schritte, Kosten wie Dijkstra.
            let mut cost = 0;
            for w in raw.windows(2) {
                let n = ref_neighbors(&v, w[0]);
                let step = n.iter().find(|(c, _)| *c == w[1]);
                prop_assert!(step.is_some(), "Schritt {:?}", w);
                cost += step.unwrap().1;
            }
            prop_assert_eq!(Some(cost), dijkstra(&v, a, b));
            // Glättung.
            let pts = smooth::raw_points(&v, &raw, from, to);
            let out = smooth::smooth(&v, &pts);
            prop_assert_eq!(out.first(), pts.first());
            prop_assert_eq!(out.last(), pts.last());
            let mut j = 0;
            for w in out.windows(2) {
                let i = (j..pts.len()).find(|&n| pts[n] == w[0]).unwrap();
                let k = (i + 1..pts.len()).find(|&n| pts[n] == w[1]);
                prop_assert!(k.is_some(), "Punkte ⊆ Rohpunkte, in Reihenfolge");
                let k = k.unwrap();
                if k > i + 1 {
                    prop_assert!(smooth::los(&v, w[0], w[1]));
                }
                j = k;
            }
            // Die öffentliche Schnittstelle liefert dieselben Punkte.
            let expected: Vec<city_nav::Vec3> = out.iter().map(|&p| crate::mm::point_to_meters(p)).collect();
            prop_assert_eq!(path.map(|p| p.points), Some(expected));
        }
    }

    /// Prüft die Hilfe selbst: Standard-Einstellungen bauen.
    #[test]
    fn default_settings_build() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, [0, 0, 1_000, 1_000], 0);
        assert!(crate::tests::try_view_with(&input, NavSettings::default().agent_radius).is_some());
    }
}
