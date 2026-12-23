//! Fenster und Tageslichtanteil im Mini-Viertel und in kleinen, im Code
//! gebauten Grundrissen (Issue #126).

mod common;

use city_content::{DistrictDef, DistrictLayout, GridRect, Registry};
use city_graybox::coords::floor_elevation_mm;
use city_graybox::windows::{ALLEY_MM, CORNER_MM, DOOR_GAP_MM, PANE_MM, panes, view_boxes};
use city_graybox::{
    BoxKind, ColliderShape, Edge, GrayBox, Graybox, PlanRect, Space, WallAxis, Window,
    room_daylight,
};
use common::{district, door, room, stairs};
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

/// Graubox und Räume eines im Code gebauten Viertels, ohne Befunde.
fn build_def(def: &DistrictDef) -> (Graybox, Vec<Space>) {
    let layout = DistrictLayout::compile(def).expect("Testviertel muss kompilieren");
    let (spaces, _) = city_graybox::spaces(def, &layout);
    let gb = city_graybox::build(def, &layout);
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    (gb, spaces)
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

/// Fenster eines Raums als „Himmelsrichtung Mitte (m)“.
fn placed(gb: &Graybox, space: &Space, spaces: &[Space]) -> Vec<String> {
    let own = gb.windows.iter().filter(|w| w.place == space.place);
    own.map(|w| {
        let side = match (w.edge.axis, inside(w, spaces)) {
            (WallAxis::AlongX, 1) => 'N',
            (WallAxis::AlongX, _) => 'S',
            (WallAxis::AlongZ, 1) => 'W',
            (WallAxis::AlongZ, _) => 'O',
        };
        let mid = f64::from(w.edge.from + w.edge.to) / 2_000.0;
        format!("{side} {mid:.1}")
    })
    .collect()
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
        let at = placed(&gb, space, &spaces);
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
/// Tiefe kein Haus. Es hält Abstand zu Ecken und Türen, keins liegt im Keller,
/// und im ganzen Raum steht keine Treppe davor.
fn check_placement(gb: &Graybox, spaces: &[Space]) {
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

        let sign = inside(w, spaces);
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
        let (from, to, depth) = match w.edge.axis {
            WallAxis::AlongX => (room.rect.x0, room.rect.x1, room.rect.depth()),
            WallAxis::AlongZ => (room.rect.y0, room.rect.y1, room.rect.width()),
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
        let view = beside(&w.edge, sign, 0, depth);
        for st in &gb.stairs {
            let here = [st.lower, st.upper].contains(&w.place);
            assert!(!(here && view.overlaps(&st.footprint)), "{w:?} vor {st:?}");
        }
        let twins = gb.windows.iter().filter(|v| v.hole().intersects(&hole));
        assert_eq!(twins.count(), 1, "{w:?}");
    }
}

#[test]
fn windows_sit_in_outer_walls() {
    let (gb, spaces) = build(&registry());
    assert_eq!(gb.windows.len(), 118);
    check_placement(&gb, &spaces);
}

/// Prüft die Lage und vergleicht die Fenster der genannten Räume.
fn expect(def: &DistrictDef, rooms: &[(&str, &[&str])]) {
    let (gb, spaces) = build_def(def);
    check_placement(&gb, &spaces);
    for (key, want) in rooms {
        let space = spaces.iter().find(|s| s.key == *key).unwrap();
        assert_eq!(placed(&gb, space, &spaces), *want, "{key}");
    }
}

/// Steht die Treppe an einer Außenwand, liegt kein Fenster davor, auch nicht
/// gegenüber: am Ostgiebel (Läufe von Norden nach Süden) und quer an der
/// Straße (von Westen nach Osten).
#[test]
fn stairs_at_outer_walls_get_no_windows() {
    let house = |rect: GridRect, entry: f32, (x, y): (f32, f32)| {
        let rooms = [0, 1, 2].map(|f| room(&format!("stairs_{f}"), f, rect));
        let portals = vec![
            door("stairs_0", "street", entry, 0.0),
            stairs("stairs_0", "stairs_1", x, y),
            stairs("stairs_1", "stairs_2", x, y),
        ];
        district(rooms.to_vec(), portals)
    };
    // Grundfläche x 1,5–3,9 m, y −6,7 bis −3,3 m.
    expect(
        &house(GridRect::new(0, -16, 8, 16), 1.0, (2.7, -5.0)),
        &[
            ("stairs_0", &["N 1.0", "W -1.9", "O -1.9"]),
            ("stairs_1", &["N 1.0", "S 1.0", "W -1.9", "O -1.9"]),
            ("stairs_2", &["N 1.0", "S 1.0", "W -1.9", "O -1.9"]),
        ],
    );
    // Grundfläche x 2,5–5,9 m, y −2,5 bis −0,1 m.
    expect(
        &house(GridRect::new(0, -8, 12, 8), 1.0, (4.2, -1.3)),
        &[
            ("stairs_0", &["N 1.5", "W -3.0", "O -3.0"]),
            ("stairs_1", &["N 1.5", "S 1.5", "W -3.0", "O -3.0"]),
            ("stairs_2", &["N 1.5", "S 1.5", "W -3.0", "O -3.0"]),
        ],
    );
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
