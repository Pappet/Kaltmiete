//! Fenster und Tageslichtanteil im Mini-Viertel (Issue #126).

use city_content::{DistrictDef, DistrictLayout, Registry};
use city_graybox::coords::floor_elevation_mm;
use city_graybox::windows::{ALLEY_MM, CORNER_MM, DOOR_GAP_MM, PANE_MM, panes, view_boxes};
use city_graybox::{
    BoxKind, ColliderShape, Edge, GrayBox, Graybox, PlanRect, Space, WallAxis, Window,
    room_daylight,
};
use std::path::Path;

fn registry() -> Registry {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load_dir(dir).expect("Content muss laden")
}

fn mini(reg: &Registry) -> (&DistrictDef, &DistrictLayout) {
    (
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    )
}

fn build(reg: &Registry) -> (Graybox, Vec<Space>) {
    let (def, layout) = mini(reg);
    let (spaces, _) = city_graybox::spaces(def, layout);
    (city_graybox::build(def, layout), spaces)
}

/// Streifen neben der Kante von `near` bis `far` mm Abstand zur Wandlinie, auf
/// der Seite `sign` (−1: Norden bzw. Westen, 1: Süden bzw. Osten).
fn beside(edge: &Edge, sign: i32, near: i32, far: i32) -> PlanRect {
    let (a, b) = (edge.line + sign * near, edge.line + sign * far);
    let (lo, hi) = (a.min(b), a.max(b));
    match edge.axis {
        WallAxis::AlongX => PlanRect::new(edge.from, lo, edge.to, hi),
        WallAxis::AlongZ => PlanRect::new(lo, edge.from, hi, edge.to),
    }
}

/// Seite, auf der der Raum des Fensters liegt.
fn inside(w: &Window, spaces: &[Space]) -> i32 {
    let room = spaces.iter().find(|s| s.place == w.place).unwrap();
    let sides = [-1, 1].map(|sign| room.rect.contains_rect(&beside(&w.edge, sign, 0, 100)));
    match sides {
        [true, false] => -1,
        [false, true] => 1,
        _ => panic!("Raum nicht auf genau einer Seite: {w:?}"),
    }
}

/// Je Raum: Fenster mit Himmelsrichtung und Mitte, Glas, Boden, Anteil.
#[test]
fn mini_daylight() {
    let reg = registry();
    let (_, layout) = mini(&reg);
    let (gb, spaces) = build(&reg);
    let rooms = room_daylight(&spaces, &gb.windows);
    let dark = rooms.iter().filter(|r| r.permille == 0).count();
    let mut out = format!(
        "{} Fenster in {} von {} Räumen\n",
        gb.windows.len(),
        rooms.len() - dark,
        rooms.len()
    );
    for r in &rooms {
        let key = layout.place_key(r.place).unwrap();
        let space = spaces.iter().find(|s| s.place == r.place).unwrap();
        let own = gb.windows.iter().filter(|w| w.place == r.place);
        let at: Vec<String> = own
            .map(|w| {
                let side = match (w.edge.axis, inside(w, &spaces)) {
                    (WallAxis::AlongX, 1) => 'N',
                    (WallAxis::AlongX, _) => 'S',
                    (WallAxis::AlongZ, 1) => 'W',
                    (WallAxis::AlongZ, _) => 'O',
                };
                let mid = f64::from(w.edge.from + w.edge.to) / 2_000.0;
                format!("{side} {mid:.1}")
            })
            .collect();
        assert_eq!(at.len(), usize::from(r.windows), "{key}");
        let m2 = |mm2: i64| mm2 as f64 / 1e6;
        let line = format!(
            "{key:<20} {:+} {:>2} {:>5.2} m² {:>6.2} m² {:>5} ‰  {}",
            space.floor,
            r.windows,
            m2(r.glass_mm2),
            m2(r.floor_mm2),
            r.permille,
            at.join(", ")
        );
        out.push_str(line.trim_end());
        out.push('\n');
    }
    insta::assert_snapshot!("mini_daylight", out);
}

/// Jedes Fenster liegt ganz in **einer** Wand-Box. Auf der einen Seite ist sein
/// Raum, auf der anderen nichts vom Viertel: kein Raum, kein Füller und auf 3 m
/// Tiefe kein Haus. Es hält Abstand zu Ecken und Türen, und keins liegt im
/// Keller.
#[test]
fn windows_sit_in_outer_walls() {
    let (gb, spaces) = build(&registry());
    assert!(gb.windows.len() > 100);
    for w in &gb.windows {
        let hole = w.hole();
        assert!(w.floor >= 0, "{w:?}");
        let within = |b: &&GrayBox| {
            b.kind == BoxKind::Wall
                && b.building.as_ref() == Some(&w.building)
                && b.contains_mm(hole.min_mm)
                && b.contains_mm(hole.max_mm)
        };
        assert_eq!(gb.boxes.iter().filter(within).count(), 1, "{w:?}");

        let sign = inside(w, &spaces);
        let base = floor_elevation_mm(w.floor);
        let front = GrayBox::over(
            BoxKind::Wall,
            None,
            w.floor,
            None,
            beside(&w.edge, -sign, 101, ALLEY_MM),
            base + w.sill_mm,
            base + w.top_mm,
        );
        for b in &gb.boxes {
            assert!(!b.intersects(&front), "{b:?} vor {w:?}");
        }

        let room = spaces.iter().find(|s| s.place == w.place).unwrap();
        let (from, to) = match w.edge.axis {
            WallAxis::AlongX => (room.rect.x0, room.rect.x1),
            WallAxis::AlongZ => (room.rect.y0, room.rect.y1),
        };
        assert!(w.edge.from - from >= CORNER_MM, "Ecke {w:?}");
        assert!(to - w.edge.to >= CORNER_MM, "Ecke {w:?}");
        for o in gb
            .openings
            .iter()
            .filter(|o| (o.floor, o.edge.axis, o.edge.line) == (w.floor, w.edge.axis, w.edge.line))
        {
            let gap = (o.edge.from - w.edge.to).max(w.edge.from - o.edge.to);
            assert!(gap >= DOOR_GAP_MM, "{w:?} neben {o:?}");
        }
        let twins = gb.windows.iter().filter(|v| v.hole().intersects(&hole));
        assert_eq!(twins.count(), 1, "{w:?}");
    }
}

/// Der Kollider der Wand bleibt am Fenster zu: Durch ein Fenster geht niemand.
#[test]
fn windows_do_not_open_the_colliders() {
    let reg = registry();
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let solids: Vec<([i32; 3], [i32; 3])> = city_graybox::colliders(&gb, &furn)
        .iter()
        .filter_map(|c| match c.shape {
            ColliderShape::Cuboid { min_mm, max_mm } => Some((min_mm, max_mm)),
            ColliderShape::Ramp { .. } => None,
        })
        .collect();
    for w in &gb.windows {
        let hole = w.hole();
        let closed = solids
            .iter()
            .any(|(lo, hi)| (0..3).all(|i| lo[i] <= hole.min_mm[i] && hole.max_mm[i] <= hi[i]));
        assert!(closed, "{w:?}");
    }
}

/// Hinter keinem Fenster steht dicht eine Treppe. Im Treppenhaus liegen beide
/// Fenster der Treppe gegenüber: das im Süden der Rückwand am Podest, das im
/// Norden dem Antritt, beide mit 4,2 m freiem Boden dazwischen.
#[test]
fn stairs_keep_clear_of_windows() {
    let (gb, spaces) = build(&registry());
    let mut seen = 0;
    for w in &gb.windows {
        let sign = inside(w, &spaces);
        let room = spaces.iter().find(|s| s.place == w.place).unwrap();
        for st in &gb.stairs {
            if ![st.lower, st.upper].contains(&w.place) {
                continue;
            }
            seen += 1;
            let free = beside(&w.edge, sign, 100, 4_300);
            assert!(room.rect.contains_rect(&free), "{w:?}");
            assert!(!free.overlaps(&st.footprint), "{w:?} vor {st:?}");
        }
    }
    // Je Fenster und Treppe ein Paar; ein mittleres Stockwerk hat zwei Treppen.
    assert_eq!(seen, 19);
}

/// Rauminhalt einer Box in mm³.
fn volume(b: &GrayBox) -> i64 {
    (0..3)
        .map(|i| i64::from(b.max_mm[i] - b.min_mm[i]))
        .product()
}

/// Gemeinsamer Rauminhalt aller Paare von Wänden: Ecken und T-Stöße.
fn shared(walls: &[GrayBox]) -> i64 {
    let mut sum = 0;
    for (i, a) in walls.iter().enumerate() {
        for b in walls[i + 1..].iter().filter(|b| b.intersects(a)) {
            sum += (0..3)
                .map(|k| i64::from(a.max_mm[k].min(b.max_mm[k]) - a.min_mm[k].max(b.min_mm[k])))
                .product::<i64>();
        }
    }
    sum
}

/// Die Wandstücke der Ansicht und die Löcher ergeben zusammen genau die alte
/// Wand, ohne neue Überlappung. Alle anderen Boxen sind dieselben, und jede
/// Scheibe steht mittig in ihrem Loch.
#[test]
fn view_walls_and_holes_add_up() {
    let (gb, _) = build(&registry());
    let view = view_boxes(&gb);
    let split = |boxes: &[GrayBox]| -> (Vec<GrayBox>, Vec<GrayBox>) {
        boxes.iter().cloned().partition(|b| b.kind == BoxKind::Wall)
    };
    let ((old, old_rest), (new, new_rest)) = (split(&gb.boxes), split(&view));
    assert_eq!(old_rest, new_rest);
    // Je Fenster drei Stücke mehr: ein Pfeiler, Brüstung und Sturz.
    assert_eq!(new.len(), old.len() + 3 * gb.windows.len());

    let holes: Vec<GrayBox> = gb.windows.iter().map(Window::hole).collect();
    let sum = |boxes: &[GrayBox]| boxes.iter().map(volume).sum::<i64>();
    assert_eq!(sum(&new) + sum(&holes), sum(&old));
    assert_eq!(shared(&new), shared(&old));

    let panes = panes(&gb);
    assert_eq!(panes.len(), holes.len());
    for (hole, pane) in holes.iter().zip(&panes) {
        assert!(view.iter().all(|b| !b.intersects(hole)), "{hole:?}");
        assert!(hole.contains_mm(pane.min_mm) && hole.contains_mm(pane.max_mm));
        let front = |b: &GrayBox| {
            let plan = b.plan();
            (
                plan.width().min(plan.depth()),
                plan.x0 + plan.x1,
                plan.y0 + plan.y1,
            )
        };
        let ((_, x, y), pane) = (front(hole), front(pane));
        assert_eq!(pane, (PANE_MM, x, y), "{hole:?}");
    }
}
