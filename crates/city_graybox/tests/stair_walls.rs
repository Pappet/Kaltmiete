//! Wände um die Treppen (Notiz 0033): Lage, Höhe und keine offene Kante mehr.

mod common;

use city_content::{GridRect, Registry};
use city_graybox::coords::floor_elevation_mm;
use city_graybox::stairs::{RISERS_PER_FLIGHT, STAIR_WALL_MM, riser_height_mm};
use city_graybox::{BoxKind, GrayBox, Graybox, PlanRect, Stair, WallAxis};
use common::{build, district, door, room, stairs};
use std::path::Path;

/// Höchste erlaubte Stufe an einer Kante: eine Steigung, auf mm gerundet.
const STEP_MM: i32 = 167;
/// So viel Höhe braucht ein Stehender. Niedrigere Hohlräume unter der Treppe
/// zählen nicht als begehbar.
const BODY_MM: i32 = 1_750;
/// Abstand der Prüfpunkte im Grundriss; sie liegen neben allen Kanten.
const PROBE_MM: i32 = 50;

fn mini() -> Graybox {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(dir).expect("Content muss laden");
    let layout = reg.district_layout("mini").unwrap();
    city_graybox::build(reg.district("mini").unwrap(), layout)
}

/// Kanten rund um eine Treppe, über die man tiefer als eine Stufe fiele, und
/// die Zahl aller geprüften Kanten.
///
/// Von jeder begehbaren Fläche im Treppenhaus (Boden, Stufe, Podest) geht es 50 mm in vier
/// Richtungen. Dort liegt entweder eine Fläche höchstens eine Stufe höher oder
/// tiefer, oder es steht etwas im Weg, das von Knie- bis Schulterhöhe reicht.
/// Höher ist es nur an einer Stelle nicht: Die Kellerwand an Lauf 1 endet unter
/// dem Boden des Erdgeschosses, darüber bleibt bis zur Raumwand ein Sims.
fn open_edges(gb: &Graybox, st: &Stair) -> (Vec<String>, usize) {
    let around = st.footprint.grow(600);
    let area = around.intersect(&st.stairwell).unwrap();
    let near: Vec<&GrayBox> = gb
        .boxes
        .iter()
        .filter(|b| b.plan().overlaps(&area.grow(PROBE_MM)))
        .collect();
    let column = |x: i32, z: i32| -> Vec<&GrayBox> {
        let at = |b: &&GrayBox| b.plan().contains_point(x, z);
        near.iter().copied().filter(at).collect()
    };
    let solid = |col: &[&GrayBox], y: i32| col.iter().any(|b| b.min_mm[1] <= y && y < b.max_mm[1]);
    let surfaces = |col: &[&GrayBox]| -> Vec<i32> {
        col.iter()
            .filter(|b| matches!(b.kind, BoxKind::Floor | BoxKind::Stairs | BoxKind::Landing))
            .map(|b| b.max_mm[1])
            .filter(|&y| !solid(col, y))
            .collect()
    };
    let levels = floor_elevation_mm(st.floor)..=floor_elevation_mm(st.floor + 1);
    let (mut open, mut checked) = (Vec::new(), 0);
    let half = PROBE_MM / 2;
    for x in (area.x0 + half..area.x1).step_by(PROBE_MM as usize) {
        for z in (area.y0 + half..area.y1).step_by(PROBE_MM as usize) {
            let here = column(x, z);
            for y in surfaces(&here) {
                let fits = (0..BODY_MM).step_by(50).all(|h| !solid(&here, y + h));
                if !levels.contains(&y) || !fits {
                    continue;
                }
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (x + dx * PROBE_MM, z + dz * PROBE_MM);
                    let next = column(nx, nz);
                    checked += 1;
                    let blocked = [200, 900, 1_300].iter().all(|h| solid(&next, y + h));
                    let carried = surfaces(&next).iter().any(|s| (s - y).abs() <= STEP_MM);
                    if !blocked && !carried {
                        open.push(format!("({x}, {y}, {z}) → ({nx}, {nz})"));
                    }
                }
            }
        }
    }
    (open, checked)
}

/// Keine offene Kante an Treppenloch, Podest und Läufen: auf keinem Stockwerk
/// der sieben Treppen fällt man tiefer als eine Stufe.
#[test]
fn no_open_edge_around_any_stair() {
    let gb = mini();
    assert_eq!(gb.stairs.len(), 7);
    for st in &gb.stairs {
        let (open, checked) = open_edges(&gb, st);
        println!("{} → {}: {checked} Kanten", st.lower_key, st.upper_key);
        assert!(checked > 20_000, "{checked}");
        assert!(
            open.is_empty(),
            "{} → {}: {} offene Kanten, zuerst {:?}",
            st.lower_key,
            st.upper_key,
            open.len(),
            &open[..open.len().min(5)]
        );
    }
}

/// Wände je Treppe auf (unterem, oberem) Stockwerk. Im Keller liegt an Lauf 1
/// keine Raumwand, dort sind es vier; oben kommt über Lauf 1 die vordere dazu.
#[test]
fn walls_per_stair() {
    let gb = mini();
    let count: Vec<_> = gb
        .stairs
        .iter()
        .map(|st| {
            let walls = st.walls();
            let lower = walls.iter().filter(|b| b.floor == st.floor).count();
            (st.lower_key.as_str(), lower, walls.len() - lower)
        })
        .collect();
    assert_eq!(
        count,
        [
            ("a_stairs_0", 3, 0),
            ("a_stairs_1", 3, 4),
            ("a_cellar", 4, 0),
            ("b_stairs_0", 3, 0),
            ("b_stairs_1", 3, 0),
            ("b_stairs_2", 3, 4),
            ("c_stairs_0", 3, 4),
        ]
    );
}

/// Alle Treppenwände liegen in der Grundfläche ihrer Treppe, gehören zum Raum
/// ihres Stockwerks, sind 100 mm dick, liegen auf dem 0,1-m-Raster und
/// durchdringen keine andere Box. Beide Läufe
/// bleiben mindestens 1,0 m breit wie eine Tür, die Mitte von Lauf 2 bleibt.
#[test]
fn walls_stay_in_the_footprint() {
    let gb = mini();
    let walls: Vec<&GrayBox> = gb
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::StairWall)
        .collect();
    assert_eq!(walls.len(), 34);
    for w in &walls {
        let plan = w.plan();
        assert_eq!(plan.width().min(plan.depth()), STAIR_WALL_MM, "{w:?}");
        let edges = [plan.x0, plan.y0, plan.x1, plan.y1];
        assert!(edges.iter().all(|e| e % 100 == 0), "{w:?}");
        let home = gb.stairs.iter().any(|st| {
            let rooms = [(st.floor, Some(st.lower)), (st.floor + 1, Some(st.upper))];
            st.building == w.building
                && rooms.contains(&(w.floor, w.place))
                && st.footprint.contains_rect(&plan)
        });
        assert!(home, "{w:?}");
        for b in &gb.boxes {
            assert!(std::ptr::eq(*w, b) || !w.intersects(b), "{w:?} in {b:?}");
        }
    }
    for st in &gb.stairs {
        let [first, second] = st.lanes();
        assert!(first.1 - first.0 >= 1_100, "{first:?}");
        assert_eq!(second.1 - second.0, 1_000, "{second:?}");
        assert_eq!((second.0 + second.1) / 2, st.footprint.x0 + 600);
    }
}

/// Übereinander schließen die Wände ohne Fuge, vom untersten Boden bis zur
/// obersten Decke. Vorn ist auf jedem Stockwerk frei, was man begeht: Lauf 2
/// überall, Lauf 1 überall außer ganz oben, wo die Wand vor dem Loch steht.
#[test]
fn walls_close_every_storey_and_leave_the_front_open() {
    let gb = mini();
    let hit = |x: i32, y: i32, z: i32| {
        gb.boxes
            .iter()
            .any(|b| b.kind == BoxKind::StairWall && b.contains_mm([x, y, z]))
    };
    for st in &gb.stairs {
        let f = st.footprint;
        assert_eq!(st.axis, WallAxis::AlongZ);
        let bottom = floor_elevation_mm(st.floor);
        let storeys = if st.stair_above { 1 } else { 2 };
        let split = f.x1 - 1_200;
        for y in (bottom + 10..bottom + storeys * 3_000 - 200).step_by(50) {
            for z in (f.y0 + 50..f.y1).step_by(100) {
                assert!(hit(f.x0 + 50, y, z), "außen offen: {y} {z} {st:?}");
                if z < f.y1 - 1_200 {
                    assert!(hit(split - 50, y, z), "Mitte offen: {y} {z} {st:?}");
                }
            }
            for x in (f.x0 + 50..f.x1).step_by(100) {
                assert!(hit(x, y, f.y1 - 50), "hinten offen: {y} {x} {st:?}");
            }
            let top = y >= bottom + 2_900;
            for x in (split + 50..st.lanes()[0].1).step_by(100) {
                assert_eq!(hit(x, y, f.y0 + 50), top, "Antritt: {y} {x} {st:?}");
            }
            for x in (f.x0 + 150..split - 100).step_by(100) {
                assert!(!hit(x, y, f.y0 + 50), "Austritt zu: {y} {x} {st:?}");
            }
        }
    }
}

/// Eine gedrehte Treppe (Längsachse entlang X), die am Podest an der Raumwand
/// liegt: keine doppelte Wand, das Podest reicht bis zur Raumwand, und auch hier
/// ist keine Kante offen.
#[test]
fn no_double_wall_at_a_room_wall() {
    // Treppenhaus 6 × 4 m, Podestende bei x = 5,9 m.
    let rooms = [0, 1].map(|f| room(&format!("stairs_{f}"), f, GridRect::new(0, -8, 12, 8)));
    let portals = vec![
        door("stairs_0", "street", 1.0, 0.0),
        stairs("stairs_0", "stairs_1", 4.2, -2.0),
    ];
    let gb = build(&district(rooms.to_vec(), portals));
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    let st = &gb.stairs[0];
    assert_eq!(st.axis, WallAxis::AlongX);
    assert_eq!(st.footprint, PlanRect::new(2_500, -2_500, 5_900, -100));
    // Unten außen und Mitte, oben dazu die vordere.
    let plans: Vec<_> = st.walls().iter().map(|b| (b.floor, b.plan())).collect();
    let outer = PlanRect::new(2_500, -2_500, 5_900, -2_400);
    let middle = PlanRect::new(2_500, -1_400, 4_700, -1_300);
    let front = PlanRect::new(2_500, -1_300, 2_600, -100);
    assert_eq!(
        plans,
        [(0, outer), (0, middle), (1, outer), (1, middle), (1, front)]
    );
    let landing = gb.boxes.iter().find(|b| b.kind == BoxKind::Landing);
    let landing = landing.unwrap();
    assert_eq!(landing.plan(), PlanRect::new(4_700, -2_400, 5_900, -100));
    assert_eq!(landing.max_mm[1], riser_height_mm(RISERS_PER_FLIGHT));
    let (open, checked) = open_edges(&gb, st);
    assert!(checked > 10_000 && open.is_empty(), "{checked} {open:?}");
}
