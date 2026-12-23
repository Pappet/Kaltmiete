//! Eigenschaftstest der Möbel-Platzierung (Aufgabe 3.1b, Notiz 0035).
//!
//! Zufällige Räume von 3 × 3 bis 10 × 8 m mit 1–3 Türen und 0–8 Objekten aus
//! `content/objects.ron`, bis zu zwei davon mit zufälliger Pose aus dem
//! Content. Geprüft wird mit **eigener** Rechteck- und Flutfüllungs-Logik,
//! nicht mit dem Validator: Die Automatik überlappt nie hart (Rückfall-Posen
//! ausgenommen) und hält Freiquadrate verschiedener Objekte auseinander
//! (Issue #140); jede Verletzung durch eine Content-Pose (Innenfläche,
//! Türvorzone, Überlappung, Freiquadrate), jeder unerreichbare Slot und jedes unbegehbare
//! Portal hat einen Befund; dieselbe Eingabe ergibt dasselbe Ergebnis.
//!
//! Zwei Content-Posen mit überlappenden Freiquadraten entstehen hier nur
//! zufällig: Ohne die Prüfregel würde der Test nur in einem Teil der Läufe rot.
//! Verlässlich sichern die Meldung die Fixtures in `furniture_findings.rs`.
//!
//! Die Zugangspunkte der Slots (`access_mm`) übernimmt das Orakel aus der
//! Platzierung; Treppen und Außenzonen prüfen die Fixtures in
//! `furniture_findings.rs`.

mod common;

use city_content::{DistrictLayout, GridRect, PoseDef, Registry};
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

/// Pose im Rechteck des Raums (x 0–w, y −d…0 in 0,1-m-Schritten).
type RawPose = (u32, u32, usize);

#[allow(clippy::type_complexity)]
fn case() -> impl Strategy<
    Value = (
        u32,
        u32,
        u32,
        Option<u32>,
        Option<u32>,
        Vec<usize>,
        Vec<RawPose>,
    ),
> {
    (6_u32..=20, 6_u32..=16).prop_flat_map(|(w, d)| {
        (
            Just(w),
            Just(d),
            2..=w - 2,
            proptest::option::of(2..=d - 2),
            proptest::option::of(2..=d - 2),
            proptest::collection::vec(0_usize..64, 0..=8),
            proptest::collection::vec((0..=w * 5, 0..=d * 5, 0_usize..4), 0..=2),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn placement_never_overlaps_and_reports_every_violation(
        (w, d, south, west, east, picks, poses) in case()
    ) {
        let reg = registry();
        let types: Vec<&String> = reg.objects.keys().collect();
        // Raum x 0–w, y −d…0 (halbe Meter); Nachbarräume im Westen und Osten.
        // Die ersten Objekte bekommen die zufälligen Posen.
        let mut main = room("main", 0, GridRect::new(0, -(d as i32), w, d));
        main.objects = picks
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let pose = poses.get(i).map(|&(x, y, r)| {
                    (f64::from(x) / 10.0, -f64::from(y) / 10.0, PoseDef::ROTATIONS[r])
                });
                object(&format!("obj_{i}"), types[k % types.len()], pose)
            })
            .collect();
        let posed = picks.len().min(poses.len());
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
        prop_assert_eq!(
            furn.placements.iter().filter(|p| p.source == PoseSource::Content).count(),
            posed
        );
        // Harte Überlappungen: keine durch die Automatik; jede durch eine
        // Content-Pose hat ihren Befund.
        for (i, p) in placed.iter().enumerate() {
            let Some(f) = p.footprint else {
                continue;
            };
            let content = p.source == PoseSource::Content;
            let has = |want: &dyn Fn(&PlacementFinding) -> bool| furn.findings.iter().any(want);
            if !inner.contains_rect(&f) {
                prop_assert!(content, "{} ragt aus der Innenfläche", p.object);
                prop_assert!(
                    has(&|x| matches!(x, PlacementFinding::OutsideInner { object, .. } if *object == p.object)),
                    "{} ragt ohne Befund aus der Innenfläche", p.object
                );
            }
            if aprons.iter().any(|a| a.overlaps(&f)) {
                prop_assert!(content, "{} in der Türvorzone", p.object);
                prop_assert!(
                    has(&|x| matches!(x, PlacementFinding::InDoorApron { object, .. } if *object == p.object)),
                    "{} ohne Befund in der Türvorzone", p.object
                );
            }
            for q in &placed[i + 1..] {
                if !q.footprint.is_some_and(|g| g.overlaps(&f)) {
                    continue;
                }
                prop_assert!(
                    content && q.source == PoseSource::Content,
                    "{} überlappt {}", p.object, q.object
                );
                prop_assert!(
                    has(&|x| matches!(x, PlacementFinding::Overlap { object, other }
                        if (*object == p.object && *other == q.object)
                            || (*object == q.object && *other == p.object))),
                    "{} überlappt {} ohne Befund", p.object, q.object
                );
            }
        }
        // Freiquadrate: ±0,3 m um den ersten Zugangspunkt, verglichen nur
        // zwischen verschiedenen Objekten.
        for (i, p) in placed.iter().enumerate() {
            for q in &placed[i + 1..] {
                for s in p.slots.iter().filter(|s| s.clearance.is_some()) {
                    for t in q.slots.iter().filter(|t| t.clearance.is_some()) {
                        let ([ax, ay], [bx, by]) = (s.access_mm[0], t.access_mm[0]);
                        let overlap = (ax - bx).abs() < 600 && (ay - by).abs() < 600;
                        let reported = furn.findings.iter().any(|x| matches!(x,
                            PlacementFinding::ClearanceOverlap { object, slot, other, other_slot }
                                if (object, slot, other, other_slot)
                                    == (&p.object, &s.slot, &q.object, &t.slot)
                                    || (object, slot, other, other_slot)
                                        == (&q.object, &t.slot, &p.object, &s.slot)));
                        prop_assert_eq!(
                            overlap, reported,
                            "{}.{} und {}.{}", p.object, s.slot, q.object, t.slot
                        );
                        prop_assert!(
                            !overlap
                                || (p.source == PoseSource::Content
                                    && q.source == PoseSource::Content),
                            "Automatik: {}.{} und {}.{}", p.object, s.slot, q.object, t.slot
                        );
                    }
                }
            }
        }
        let feet: Vec<PlanRect> = placed.iter().filter_map(|p| p.footprint).collect();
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
        let with_slots = furn.placements.iter().any(|p| !p.slots.is_empty());
        let mut floods: Vec<Vec<bool>> = Vec::new();
        for &p in &starts {
            match oracle.cell(p) {
                Some(c) => floods.push(oracle.reach(c)),
                None => prop_assert!(
                    !with_slots
                        || furn
                            .findings
                            .iter()
                            .any(|f| matches!(f, PlacementFinding::PortalNotWalkable { .. })),
                    "Portal-Zugangspunkt {p:?} nicht begehbar, ohne Befund"
                ),
            }
        }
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
        if posed == 0 {
            prop_assert!(furn
                .findings
                .iter()
                .all(|f| matches!(f, PlacementFinding::NoPlace { .. })), "{:?}", furn.findings);
        }
    }
}
