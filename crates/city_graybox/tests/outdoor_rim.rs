//! Der Rand draußen (Issue #295): Aus den Höfen von `mini` kommt der Spieler nur durch die
//! Häuser, und von der Straße nirgends ins Leere.
//!
//! Gesucht wird im Grundriss gegen dieselben Kollider wie im Spiel, mit einem Kreis, der etwas
//! schmaler ist als die Kapsel des Spielers (0,29 m). Türen zählen als zu.

use city_content::Registry;
use city_graybox::{ColliderShape, PlanRect};
use std::path::Path;

/// Radius des Suchers.
const RADIUS_MM: i32 = 270;
const CELL_MM: i32 = 30;
/// So hoch steht der Spieler, und darüber steigt er nicht: Alles in diesem Band hält ihn auf.
const BODY_MM: [i32; 2] = [400, 1_700];
/// Ausschnitt des Grundrisses, größer als das Viertel.
const AREA: PlanRect = PlanRect::new(-3_000, -23_000, 69_000, 16_000);

/// Zellen, auf denen er stehen kann.
struct Plan {
    free: Vec<bool>,
    wide: usize,
}

impl Plan {
    fn mini() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let reg = Registry::load_dir(dir).unwrap();
        let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let mut solid = Vec::new();
        for c in city_graybox::colliders(&gb, &furn) {
            if let ColliderShape::Cuboid { min_mm, max_mm } = c.shape
                && min_mm[1] < BODY_MM[1]
                && max_mm[1] > BODY_MM[0]
            {
                solid.push(PlanRect::new(min_mm[0], min_mm[2], max_mm[0], max_mm[2]));
            }
        }
        let doors = gb.openings.iter().filter(|o| o.floor == 0);
        solid.extend(doors.map(|o| o.clearance().plan()));

        let wide = (AREA.width() / CELL_MM) as usize;
        let deep = (AREA.depth() / CELL_MM) as usize;
        let mut free = vec![true; wide * deep];
        let cell = |v: i32, max: usize| (v / CELL_MM).clamp(0, max as i32 - 1) as usize;
        for r in solid {
            let near = r.grow(RADIUS_MM);
            for row in cell(near.y0 - AREA.y0, deep)..=cell(near.y1 - AREA.y0, deep) {
                for col in cell(near.x0 - AREA.x0, wide)..=cell(near.x1 - AREA.x0, wide) {
                    let (x, y) = Self::center(row * wide + col, wide);
                    let dx = (r.x0 - x).max(x - r.x1).max(0);
                    let dy = (r.y0 - y).max(y - r.y1).max(0);
                    if dx * dx + dy * dy < RADIUS_MM * RADIUS_MM {
                        free[row * wide + col] = false;
                    }
                }
            }
        }
        Self { free, wide }
    }

    fn center(cell: usize, wide: usize) -> (i32, i32) {
        let at = |i: usize, from: i32| from + i as i32 * CELL_MM + CELL_MM / 2;
        (at(cell % wide, AREA.x0), at(cell / wide, AREA.y0))
    }

    /// Alle Punkte, die er von `start` aus erreicht. Endet am Rand des Ausschnitts.
    fn reach(&self, (x, y): (i32, i32)) -> Vec<(i32, i32)> {
        let start =
            ((y - AREA.y0) / CELL_MM) as usize * self.wide + ((x - AREA.x0) / CELL_MM) as usize;
        assert!(self.free[start], "Start ({x}, {y}) blockiert");
        let mut seen = vec![false; self.free.len()];
        seen[start] = true;
        let (mut stack, mut out) = (vec![start], Vec::new());
        while let Some(at) = stack.pop() {
            out.push(Self::center(at, self.wide));
            let col = at % self.wide;
            let next = [
                (col > 0).then(|| at - 1),
                (col + 1 < self.wide).then_some(at + 1),
                at.checked_sub(self.wide),
                Some(at + self.wide).filter(|&n| n < self.free.len()),
            ];
            for n in next.into_iter().flatten() {
                if self.free[n] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        out
    }
}

/// Aus keinem Hof führt ein Spalt hinaus, weder am Zaun noch an Ecken, Toren oder Hauswänden.
#[test]
fn hoefe_sind_dicht() {
    let plan = Plan::mini();
    let yards = PlanRect::new(0, -20_000, 44_000, -12_000);
    let inside = plan.reach((11_000, -15_000));
    let out = inside.iter().find(|&&(x, y)| !yards.contains_point(x, y));
    assert_eq!(out, None, "Spalt im Rand der Höfe");
    // Von Hof zu Hof ist der Weg offen.
    assert!(inside.iter().any(|&(x, _)| x > 30_000));
}

/// Von der Straße kommt er nur in die Gassen neben Haus B, nicht an den Enden vorbei, zwischen
/// den Läden hindurch oder hinter die Haltestelle.
#[test]
fn strasse_ist_dicht() {
    let plan = Plan::mini();
    let street = PlanRect::new(0, 0, 66_000, 13_000);
    let alleys = [20_000, 42_000].map(|x| PlanRect::new(x, -12_100, x + 2_000, 0));
    let inside = plan.reach((11_000, 6_500));
    let mut allowed = alleys.to_vec();
    allowed.push(street);
    let out = inside
        .iter()
        .find(|&&(x, y)| !allowed.iter().any(|r| r.contains_point(x, y)));
    assert_eq!(out, None, "Lücke im Rand der Straße");
    // Von Ende zu Ende ist der Weg frei, und in beide Gassen kommt er hinein.
    for (x, y) in [
        (1_500, 6_500),
        (64_500, 6_500),
        (21_000, -6_000),
        (43_000, -6_000),
    ] {
        let near = |&(a, b): &(i32, i32)| (a - x).abs() < 60 && (b - y).abs() < 60;
        assert!(inside.iter().any(near), "({x}, {y}) nicht erreicht");
    }
}
