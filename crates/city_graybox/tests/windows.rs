//! Fenster und Tageslichtanteil im Mini-Viertel und in kleinen, im Code
//! gebauten Grundrissen (Issue #126).
//!
//! Maße und Abstände stehen hier als Zahlen und nicht über die Konstanten aus
//! `windows`: Wer dort einen Wert ändert, soll hier rot sehen. Die Höhen, etwa
//! ein Fenster je 3 m und keins zur Gasse hat Peter festgelegt.

mod common;

use city_content::{
    DistrictDef, DistrictLayout, GridRect, OpeningHours, PortalDef, PortalKind, Registry,
};
use city_graybox::coords::floor_elevation_mm;
use city_graybox::hull::hulls;
use city_graybox::windows::{panes, view_boxes};
use city_graybox::{
    BoxKind, ColliderShape, Edge, Finding, GrayBox, Graybox, PlanRect, Space, WallAxis, Window,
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

/// Verbindung ohne Ort und damit ohne Öffnung oder Treppe im Bau: Jeder Raum
/// muss erreichbar sein, auch wenn der Test keine Tür braucht.
fn link(a: &str, b: &str, kind: PortalKind) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind,
        position: None,
    }
}

/// Graubox und Räume eines im Code gebauten Viertels, ohne Befunde außer den
/// fehlenden Orten aus [`link`].
fn build_def(def: &DistrictDef) -> (Graybox, Vec<Space>) {
    let layout = DistrictLayout::compile(def).expect("Testviertel muss kompilieren");
    let (spaces, _) = city_graybox::spaces(def, &layout);
    let gb = city_graybox::build(def, &layout);
    let linked = |f: &Finding| matches!(f, Finding::PortalWithoutPosition { .. });
    assert!(gb.findings.iter().all(linked), "{:?}", gb.findings);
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

/// Jedes Fenster hat die festgelegten Maße und liegt ganz in **einer** Wand-Box.
/// Auf der einen Seite ist sein Raum, auf der anderen nichts vom Viertel: kein
/// Raum, kein Füller und auf 3 m Tiefe kein Haus mit Räumen auf demselben
/// Stockwerk. Es hält Abstand zu Ecken und Türen, keins liegt im Keller, und im
/// ganzen Raum steht keine Treppe davor.
fn check_placement(def: &DistrictDef, gb: &Graybox, spaces: &[Space]) {
    let rooms = def.buildings.iter().flat_map(|b| &b.units);
    let shops: Vec<&str> = rooms
        .flat_map(|u| &u.rooms)
        .filter(|r| r.opening_hours.is_some())
        .map(|r| r.id.as_str())
        .collect();
    let hulls = hulls(spaces);
    for w in &gb.windows {
        let room = spaces.iter().find(|s| s.place == w.place).unwrap();
        let size = if shops.contains(&room.key.as_str()) {
            (1_500, 500, 2_100)
        } else {
            (1_000, 900, 2_100)
        };
        assert_eq!(
            (w.edge.to - w.edge.from, w.sill_mm, w.top_mm),
            size,
            "{w:?}"
        );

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
            // Bis an die Außenwand eines Nachbarn in genau 3 m Abstand.
            beside(&w.edge, -sign, 101, 2_900),
            base + w.sill_mm,
            base + w.top_mm,
        );
        for b in &gb.boxes {
            assert!(!b.intersects(&front), "{b:?} vor {w:?}");
        }
        let near = beside(&w.edge, -sign, 0, 3_000);
        for s in spaces.iter().filter(|s| s.floor == w.floor) {
            let other = s.building.as_ref().filter(|b| **b != w.building);
            assert!(!other.is_some_and(|b| hulls[b].overlaps(&near)), "{w:?}");
        }

        let (from, to, depth) = match w.edge.axis {
            WallAxis::AlongX => (room.rect.x0, room.rect.x1, room.rect.depth()),
            WallAxis::AlongZ => (room.rect.y0, room.rect.y1, room.rect.width()),
        };
        assert!(w.edge.from - from >= 500, "Ecke {w:?}");
        assert!(to - w.edge.to >= 500, "Ecke {w:?}");
        for o in gb
            .openings
            .iter()
            .filter(|o| (o.floor, o.edge.axis, o.edge.line) == (w.floor, w.edge.axis, w.edge.line))
        {
            let gap = (o.edge.from - w.edge.to).max(w.edge.from - o.edge.to);
            assert!(gap >= 300, "{w:?} neben {o:?}");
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
    let reg = registry();
    let (gb, spaces) = build(&reg);
    assert_eq!(gb.windows.len(), 118);
    check_placement(mini(&reg).0, &gb, &spaces);
}

/// Prüft Lage und Wandstücke und vergleicht die Fenster der genannten Räume.
fn expect(def: &DistrictDef, rooms: &[(&str, &[&str])]) {
    let (gb, spaces) = build_def(def);
    check_placement(def, &gb, &spaces);
    check_view(&gb);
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

/// Ein Haus mit Keller, Laden und zurückgesetztem Obergeschoss: Wo die Hülle
/// weiter reicht als der Raum, steht ein Füller und kein Fenster.
#[test]
fn set_back_walls_get_no_windows() {
    let mut shop = room("shop", 0, GridRect::new(0, -16, 12, 16));
    shop.opening_hours = Some(OpeningHours {
        days: Vec::new(),
        open_minute: 420,
        close_minute: 1_140,
    });
    let rooms = vec![
        room("cellar", -1, GridRect::new(0, -16, 28, 16)),
        shop,
        room("flat", 0, GridRect::new(12, -16, 12, 16)),
        room("upper", 1, GridRect::new(0, -16, 16, 16)),
    ];
    let links = vec![
        link("shop", "street", PortalKind::Passage),
        link("flat", "street", PortalKind::Passage),
        link("cellar", "shop", PortalKind::Stairs),
        link("shop", "upper", PortalKind::Stairs),
    ];
    let upper = ["N 2.2", "N 5.8", "S 2.2", "S 5.8", "W -5.8", "W -2.2"];
    expect(
        &district(rooms, links),
        &[
            ("cellar", &[]),
            ("shop", &["N 3.0", "S 3.0", "W -5.8", "W -2.2"]),
            ("flat", &["N 9.0", "S 9.0"]),
            ("upper", &upper),
        ],
    );
}

/// Zwei Häuser, das zweite nur mit Erdgeschoss: Bei 2,5 m Abstand ist es eine
/// Gasse, bei 3,0 m nicht mehr, in jeder Himmelsrichtung. Das erste
/// Obergeschoss sieht über den Nachbarn hinweg.
#[test]
fn alley_ends_at_three_metres() {
    // Lage des zweiten Hauses, seine Seite am ersten und umgekehrt.
    let sides = [
        (0, -1, 'N', 'S'),
        (0, 1, 'S', 'N'),
        (-1, 0, 'W', 'O'),
        (1, 0, 'O', 'W'),
    ];
    for (dx, dy, toward, back) in sides {
        for (gap, open) in [(5, false), (6, true)] {
            // Beide 6 × 6 m, in Rasterzellen von 0,5 m.
            let (x, y, step) = (28, -34, 12 + gap);
            let low = GridRect::new(x, y, 12, 12);
            let next = GridRect::new(x + dx * step, y + dy * step, 12, 12);
            let links = vec![
                link("low", "street", PortalKind::Passage),
                link("next", "street", PortalKind::Passage),
                link("low", "high", PortalKind::Stairs),
            ];
            let mut def = district(vec![room("low", 0, low), room("high", 1, low)], links);
            let mut other = def.buildings[0].clone();
            other.id = "other".into();
            other.units = vec![common::unit("other_unit", vec![room("next", 0, next)])];
            def.buildings.push(other);
            let (gb, spaces) = build_def(&def);
            check_placement(&def, &gb, &spaces);
            // Jede Wand ist 6 m lang und hat genau ein Fenster in der Mitte.
            let on = |key: &str| -> String {
                let space = spaces.iter().find(|s| s.key == key).unwrap();
                let at = placed(&gb, space, &spaces);
                at.iter().filter_map(|a| a.chars().next()).collect()
            };
            let want = |shut: char| "NSWO".replace(|c| c == shut && !open, "");
            assert_eq!(on("low"), want(toward), "{gap}");
            assert_eq!(on("next"), want(back), "{gap}");
            assert_eq!(on("high"), "NSWO", "{gap}");
        }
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
fn check_view(gb: &Graybox) {
    let view = view_boxes(gb);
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

    let panes = panes(gb);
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
        assert_eq!(pane, (20, x, y), "{hole:?}");
    }
}

#[test]
fn view_walls_and_holes_add_up() {
    check_view(&build(&registry()).0);
}
