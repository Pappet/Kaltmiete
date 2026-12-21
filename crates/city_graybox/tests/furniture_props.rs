//! Eigenschaftstest der Möbel-Platzierung (Aufgabe 3.1b, Notiz 0035).
//!
//! Zufällige Räume von 3 × 3 bis 10 × 8 m mit 1–3 Türen und 0–8 Objekten aus
//! `content/objects.ron`. Geprüft wird mit **eigener** Rechteck- und
//! Flutfüllungs-Logik, nicht mit dem Validator: Die Automatik überlappt nie
//! hart (Rückfall-Posen ausgenommen), jeder Slot ist erreichbar, sonst gibt
//! es einen Befund, und dieselbe Eingabe ergibt dasselbe Ergebnis.

mod common;

use city_content::{DistrictLayout, GridRect, Registry};
use city_graybox::{PlacementFinding, PlanRect, PoseSource, WallAxis};
use common::{district, door, object, room};
use proptest::prelude::*;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::OnceLock;

fn registry() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(|| {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .expect("Content muss laden")
    })
}

/// Eigene Begehbarkeit: Zellen von 0,1 m, Quadrat ±0,3 m in der Innenfläche
/// und frei von Grundflächen.
struct Oracle {
    x0: i32,
    y0: i32,
    nx: usize,
    ny: usize,
    walk: Vec<bool>,
}

impl Oracle {
    fn new(inner: PlanRect, feet: &[PlanRect]) -> Self {
        let nx = (inner.width() / 100).max(0) as usize;
        let ny = (inner.depth() / 100).max(0) as usize;
        let mut walk = vec![false; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let cx = inner.x0 + i as i32 * 100 + 50;
                let cy = inner.y0 + j as i32 * 100 + 50;
                let sq = PlanRect::new(cx - 300, cy - 300, cx + 300, cy + 300);
                walk[j * nx + i] =
                    inner.contains_rect(&sq) && feet.iter().all(|f| !f.overlaps(&sq));
            }
        }
        Self {
            x0: inner.x0,
            y0: inner.y0,
            nx,
            ny,
            walk,
        }
    }

    fn cell(&self, p: [i32; 2]) -> Option<usize> {
        if self.nx == 0 || self.ny == 0 {
            return None;
        }
        let i = ((p[0] - self.x0).div_euclid(100)).clamp(0, self.nx as i32 - 1) as usize;
        let j = ((p[1] - self.y0).div_euclid(100)).clamp(0, self.ny as i32 - 1) as usize;
        let c = j * self.nx + i;
        self.walk[c].then_some(c)
    }

    fn reach(&self, start: usize) -> Vec<bool> {
        let mut seen = vec![false; self.walk.len()];
        seen[start] = true;
        let mut q = VecDeque::from([start]);
        while let Some(c) = q.pop_front() {
            let (i, j) = (c % self.nx, c / self.nx);
            let mut next = Vec::new();
            if i > 0 {
                next.push(c - 1);
            }
            if i + 1 < self.nx {
                next.push(c + 1);
            }
            if j > 0 {
                next.push(c - self.nx);
            }
            if j + 1 < self.ny {
                next.push(c + self.nx);
            }
            for n in next {
                if self.walk[n] && !seen[n] {
                    seen[n] = true;
                    q.push_back(n);
                }
            }
        }
        seen
    }
}

fn case() -> impl Strategy<Value = (u32, u32, u32, Option<u32>, Option<u32>, Vec<usize>)> {
    (6_u32..=20, 6_u32..=16).prop_flat_map(|(w, d)| {
        (
            Just(w),
            Just(d),
            2..=w - 2,
            proptest::option::of(2..=d - 2),
            proptest::option::of(2..=d - 2),
            proptest::collection::vec(0_usize..64, 0..=8),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn placement_never_overlaps_and_reports_every_violation(
        (w, d, south, west, east, picks) in case()
    ) {
        let reg = registry();
        let types: Vec<&String> = reg.objects.keys().collect();
        // Raum x 0–w, y −d…0 (halbe Meter); Nachbarräume im Westen und Osten.
        let mut main = room("main", 0, GridRect::new(0, -(d as i32), w, d));
        main.objects = picks
            .iter()
            .enumerate()
            .map(|(i, &k)| object(&format!("obj_{i}"), types[k % types.len()], None))
            .collect();
        let half = |cells: u32| cells as f32 * 0.5;
        let mut rooms = vec![main];
        let mut portals = vec![door("main", "street", half(south), 0.0)];
        if let Some(y) = west {
            rooms.push(room("west", 0, GridRect::new(-6, -(d as i32), 6, d)));
            portals.push(door("west", "main", 0.0, -half(y)));
        }
        if let Some(y) = east {
            rooms.push(room("east", 0, GridRect::new(w as i32, -(d as i32), 6, d)));
            portals.push(door("main", "east", half(w), -half(y)));
        }
        let def = district(rooms, portals);
        let layout = DistrictLayout::compile(&def).unwrap();
        let gb = city_graybox::build(&def, &layout);
        prop_assume!(gb.findings.is_empty());
        let furn = city_graybox::furnish(&def, &layout, &reg.objects, &gb);
        // Dieselbe Eingabe, dasselbe Ergebnis.
        prop_assert_eq!(&furn, &city_graybox::furnish(&def, &layout, &reg.objects, &gb));

        let main_id = layout.place_id("main").unwrap();
        let rect = PlanRect::new(0, -(d as i32) * 500, w as i32 * 500, 0);
        let inner = rect.grow(-100);
        let aprons: Vec<PlanRect> = gb
            .openings
            .iter()
            .filter(|o| o.a == main_id || o.b == main_id)
            .filter_map(|o| o.apron().intersect(&rect))
            .collect();
        let placed: Vec<_> = furn
            .placements
            .iter()
            .filter(|p| p.source != PoseSource::Fallback)
            .collect();
        prop_assert_eq!(furn.placements.len(), picks.len());
        for p in &furn.placements {
            if p.source == PoseSource::Fallback {
                let expected = PlacementFinding::NoPlace {
                    object: p.object.clone(),
                    place: "main".into(),
                };
                prop_assert!(furn.findings.contains(&expected), "{} ohne Befund", p.object);
            }
        }
        // Harte Überlappungen: keine.
        let feet: Vec<PlanRect> = placed.iter().filter_map(|p| p.footprint).collect();
        for (i, f) in feet.iter().enumerate() {
            prop_assert!(inner.contains_rect(f));
            prop_assert!(aprons.iter().all(|a| !a.overlaps(f)));
            prop_assert!(feet[i + 1..].iter().all(|g| !g.overlaps(f)));
        }
        // Erreichbarkeit mit eigener Flutfüllung.
        let oracle = Oracle::new(inner, &feet);
        let mut starts = Vec::new();
        for o in gb.openings.iter().filter(|o| o.a == main_id || o.b == main_id) {
            let mid = (o.edge.from + o.edge.to) / 2;
            for d in [-450, 450] {
                let p = match o.edge.axis {
                    WallAxis::AlongX => [mid, o.edge.line + d],
                    WallAxis::AlongZ => [o.edge.line + d, mid],
                };
                if rect.x0 < p[0] && p[0] < rect.x1 && rect.y0 < p[1] && p[1] < rect.y1 {
                    starts.push(p);
                }
            }
        }
        let floods: Vec<Vec<bool>> = starts
            .iter()
            .filter_map(|&p| oracle.cell(p))
            .map(|c| oracle.reach(c))
            .collect();
        for p in &placed {
            for slot in &p.slots {
                let ok = slot.access_mm.iter().any(|&a| {
                    oracle.cell(a).is_some_and(|c| floods.iter().all(|f| f[c]))
                });
                if !ok {
                    prop_assert!(
                        furn.findings.iter().any(|f| f.is_reachability() && f.id() == p.object),
                        "{}.{} ohne Befund", p.object, slot.slot
                    );
                }
            }
        }
        // Die Automatik allein erzeugt nur Rückfall-Befunde.
        prop_assert!(furn
            .findings
            .iter()
            .all(|f| matches!(f, PlacementFinding::NoPlace { .. })), "{:?}", furn.findings);
    }
}
