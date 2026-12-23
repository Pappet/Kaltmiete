//! Gebäudehülle: Lücken, Decken-Aussparungen und Dach (Notiz 0033).
//!
//! Die **Hülle** eines Gebäudes ist das Hüllrechteck aller seiner
//! Raumrechtecke über alle Stockwerke. Flächen der Hülle ohne Raum werden je
//! Stockwerk als geschlossener Block (`Filler`) gefüllt, von der Unterkante
//! der Bodenplatte bis zur Oberkante der Decke und innerhalb der Wände (um
//! die halbe Wandstärke eingerückt); ihre Kanten gehen wie Raumkanten in die
//! Wände ein. Kein Raum, kein Portal, nicht begehbar.

use crate::Space;
use crate::boxes::PlanRect;
use crate::coords::GRID_CELL_MM;
use std::collections::{BTreeMap, BTreeSet};

/// Hüllrechteck je Gebäude.
pub fn hulls(spaces: &[Space]) -> BTreeMap<String, PlanRect> {
    let mut out: BTreeMap<String, PlanRect> = BTreeMap::new();
    for s in spaces {
        if let Some(b) = &s.building {
            out.entry(b.clone())
                .and_modify(|h| *h = h.union_bounds(&s.rect))
                .or_insert(s.rect);
        }
    }
    out
}

/// Lücke: Fläche der Hülle ohne Raum auf einem Stockwerk.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hole {
    pub building: String,
    pub floor: i8,
    pub rect: PlanRect,
}

/// Lücken je Gebäude und Stockwerk, zerlegt in Rechtecke: zeilenweise von
/// Nordwesten, jeweils so breit und dann so tief wie möglich.
pub fn holes(spaces: &[Space], hulls: &BTreeMap<String, PlanRect>) -> Vec<Hole> {
    let mut by_floor: BTreeMap<(&str, i8), Vec<PlanRect>> = BTreeMap::new();
    for s in spaces {
        if let Some(b) = &s.building {
            by_floor.entry((b, s.floor)).or_default().push(s.rect);
        }
    }
    let cell = GRID_CELL_MM;
    let mut out = Vec::new();
    for ((building, floor), rooms) in by_floor {
        let hull = hulls[building];
        let (cols, rows) = (hull.width() / cell, hull.depth() / cell);
        let covered = |c: i32, r: i32| {
            let (x, y) = (hull.x0 + c * cell + cell / 2, hull.y0 + r * cell + cell / 2);
            rooms
                .iter()
                .any(|q| q.x0 < x && x < q.x1 && q.y0 < y && y < q.y1)
        };
        let mut taken: BTreeSet<(i32, i32)> = BTreeSet::new();
        let free = |c: i32, r: i32, taken: &BTreeSet<(i32, i32)>| {
            !covered(c, r) && !taken.contains(&(c, r))
        };
        for r in 0..rows {
            for c in 0..cols {
                if !free(c, r, &taken) {
                    continue;
                }
                let mut w = 1;
                while c + w < cols && free(c + w, r, &taken) {
                    w += 1;
                }
                let mut h = 1;
                while r + h < rows && (c..c + w).all(|cc| free(cc, r + h, &taken)) {
                    h += 1;
                }
                for rr in r..r + h {
                    for cc in c..c + w {
                        taken.insert((cc, rr));
                    }
                }
                out.push(Hole {
                    building: building.to_owned(),
                    floor,
                    rect: PlanRect::new(
                        hull.x0 + c * cell,
                        hull.y0 + r * cell,
                        hull.x0 + (c + w) * cell,
                        hull.y0 + (r + h) * cell,
                    ),
                });
            }
        }
    }
    out
}
