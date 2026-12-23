//! Zuordnung der Flächen zu Räumen im Mini-Viertel (Issue #126), an den Boxen
//! der Ansicht: Wandstücke um die Fenster, Treppenwände und Scheiben
//! eingeschlossen.

mod common;

use city_content::{DistrictDef, DistrictLayout, GridRect, Registry};
use city_core::PlaceId;
use city_graybox::windows::{panes, view_boxes};
use city_graybox::{
    BoxKind, Edge, Facing, GrayBox, Graybox, LitFace, Space, WallAxis, lit_faces, spaces,
};
use city_nav::motion::{PlaceBox, place_at};
use common::{district, door, room};
use std::collections::BTreeMap;
use std::path::Path;

struct Town {
    gb: Graybox,
    spaces: Vec<Space>,
    /// Boxen und Scheiben der Ansicht mit ihren Flächen.
    faces: Vec<(GrayBox, Vec<LitFace>)>,
}

fn mini() -> Town {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(dir).expect("Content muss laden");
    town(
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    )
}

fn town(def: &DistrictDef, layout: &DistrictLayout) -> Town {
    let gb = city_graybox::build(def, layout);
    let (spaces, _) = spaces(def, layout);
    let boxes = view_boxes(&gb).into_iter().chain(panes(&gb));
    let faces = boxes.map(|b| (b.clone(), lit_faces(&b, &spaces))).collect();
    Town { gb, spaces, faces }
}

impl Town {
    /// Raum an einem Punkt nach der Regel der Simulation; Außenzonen und alles
    /// ohne Ort sind draußen.
    fn room_at(&self, p: [i32; 3]) -> Option<PlaceId> {
        let boxes = self.spaces.iter().map(|s| PlaceBox {
            place: s.place,
            floor_mm: 3_000 * i32::from(s.floor),
            rect_mm: [s.rect.x0, s.rect.y0, s.rect.x1, s.rect.y1],
        });
        self.indoor(place_at(p, boxes)?)
    }

    /// `None` für Außenzonen.
    fn indoor(&self, place: PlaceId) -> Option<PlaceId> {
        let space = self.spaces.iter().find(|s| s.place == place).unwrap();
        (!space.is_outdoor()).then_some(place)
    }

    /// Flächen, die auf dem Rand des Lochs `hole` in der Wand liegen und
    /// hineinblicken.
    fn reveals(&self, hole: &GrayBox) -> Vec<&LitFace> {
        let walls = self.faces.iter().filter(|(b, _)| b.kind == BoxKind::Wall);
        walls
            .flat_map(|(_, faces)| faces)
            .filter(|f| {
                let (lo, hi) = extent(f);
                let i = axis(f.facing);
                let on_rim = if f.facing.normal()[i] > 0 {
                    lo[i] == hole.min_mm[i]
                } else {
                    lo[i] == hole.max_mm[i]
                };
                on_rim
                    && (0..3)
                        .filter(|&k| k != i)
                        .all(|k| lo[k] < hole.max_mm[k] && hole.min_mm[k] < hi[k])
            })
            .collect()
    }
}

/// Achse der Normalen.
fn axis(facing: Facing) -> usize {
    facing.normal().iter().position(|n| *n != 0).unwrap()
}

/// Kleinste und größte Ecke einer Fläche.
fn extent(f: &LitFace) -> ([i32; 3], [i32; 3]) {
    let corner = |pick: fn(i32, i32) -> i32| {
        std::array::from_fn(|k| f.quad.iter().map(|c| c[k]).reduce(pick).unwrap())
    };
    (corner(i32::min), corner(i32::max))
}

/// Fläche in mm² über die beiden Achsen quer zur Normalen.
fn area(lo: [i32; 3], hi: [i32; 3], normal: usize) -> i64 {
    let side = |k: usize| i64::from(hi[k] - lo[k]);
    (0..3).filter(|&k| k != normal).map(side).product()
}

/// Oberseiten, die als draußen gelten: ab der Unterkante der Decke, außer auf
/// Treppen.
fn is_plan_top(b: &GrayBox, f: &LitFace) -> bool {
    let top = 3_000 * i32::from(b.floor) + 2_800;
    let stairs = matches!(b.kind, BoxKind::Stairs | BoxKind::Landing);
    f.facing == Facing::Up && b.max_mm[1] >= top && !stairs
}

/// Der 1 mm dicke Streifen vor dem Stück liegt ganz in dem Raum, den es nennt,
/// und berührt keinen anderen, auch nicht in der Mitte.
fn assert_in_front(town: &Town, b: &GrayBox, f: &LitFace) {
    let (mut lo, mut hi) = extent(f);
    let i = axis(f.facing);
    if f.facing.normal()[i] > 0 {
        hi[i] += 1;
    } else {
        lo[i] -= 1;
    }
    let volume = |lo: [i32; 3], hi: [i32; 3]| -> i64 {
        (0..3).map(|k| i64::from((hi[k] - lo[k]).max(0))).product()
    };
    for s in town.spaces.iter().filter(|s| !s.is_outdoor()) {
        let y = 3_000 * i32::from(s.floor) - 100;
        let (from, to) = ([s.rect.x0, y, s.rect.y0], [s.rect.x1, y + 3_000, s.rect.y1]);
        let shared = volume(
            std::array::from_fn(|k| lo[k].max(from[k])),
            std::array::from_fn(|k| hi[k].min(to[k])),
        );
        let want = if f.place == Some(s.place) {
            volume(lo, hi)
        } else {
            0
        };
        assert_eq!(shared, want, "{} vor {b:?} {f:?}", s.key);
    }
}

/// Die Stücke decken jede Seite genau einmal, blicken nach außen und liegen vor
/// dem Raum, den sie nennen. Je Seite kommen die Räume nach `PlaceId`, dann der
/// Rest. Gibt die Zahl der geteilten Seiten zurück.
fn assert_faces(town: &Town) -> usize {
    let mut split = 0;
    for (b, faces) in &town.faces {
        for facing in Facing::ALL {
            let i = axis(facing);
            let own: Vec<&LitFace> = faces.iter().filter(|f| f.facing == facing).collect();
            split += usize::from(own.len() > 1);
            assert!(
                own.is_sorted_by_key(|f| (f.place.is_none(), f.place)),
                "{b:?} {facing:?}"
            );
            let sum: i64 = own
                .iter()
                .map(|f| {
                    let (lo, hi) = extent(f);
                    let side = if facing.normal()[i] > 0 {
                        b.max_mm
                    } else {
                        b.min_mm
                    };
                    assert_eq!((lo[i], hi[i]), (side[i], side[i]), "{b:?} {f:?}");
                    assert!(b.contains_mm(lo) && b.contains_mm(hi), "{b:?} {f:?}");
                    area(lo, hi, i)
                })
                .sum();
            assert_eq!(sum, area(b.min_mm, b.max_mm, i), "{b:?} {facing:?}");
            for (n, f) in own.iter().enumerate() {
                for g in &own[n + 1..] {
                    let ((lo, hi), (lo2, hi2)) = (extent(f), extent(g));
                    let overlap = |k: usize| lo[k] < hi2[k] && lo2[k] < hi[k];
                    let both = (0..3).filter(|&k| k != i).all(overlap);
                    assert!(!both, "{b:?}: {f:?} und {g:?}");
                }
            }
        }
        for f in faces {
            // Gegen den Uhrzeigersinn: Kreuzprodukt zweier Kanten = Normale.
            let [p, q, _, r] = f.quad;
            let u: [i64; 3] = std::array::from_fn(|k| i64::from(q[k] - p[k]));
            let v: [i64; 3] = std::array::from_fn(|k| i64::from(r[k] - p[k]));
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            assert_eq!(cross.map(i64::signum), f.facing.normal().map(i64::from));

            // Alle vier Ecken, 1 mm ins Innere gerückt und 1 mm davor.
            let i = axis(f.facing);
            let (lo, hi) = extent(f);
            for c in f.quad {
                let probe = std::array::from_fn(|k| match k {
                    k if k == i => c[k] + f.facing.normal()[k],
                    k if c[k] == lo[k] => c[k] + 1,
                    k => {
                        assert_eq!(c[k], hi[k]);
                        c[k] - 1
                    }
                });
                let want = if is_plan_top(b, f) {
                    None
                } else {
                    town.room_at(probe)
                };
                assert_eq!(f.place, want, "{b:?} {f:?}");
            }
            if is_plan_top(b, f) {
                assert_eq!(f.place, None, "{b:?} {f:?}");
            } else {
                assert_in_front(town, b, f);
            }
        }
    }
    split
}

#[test]
fn flaechen_kennen_ihren_raum() {
    let mini = mini();
    let split = assert_faces(&mini);
    let count: usize = mini.faces.iter().map(|(_, f)| f.len()).sum();
    println!(
        "{} Boxen, {count} Flächen, {split} geteilte Seiten",
        mini.faces.len()
    );
    assert!(split > 200, "{split}");
}

/// Zwei Häuser Wand an Wand: Das Dach des niedrigen ragt in die Wand des hohen
/// und bekommt dort das Licht des Raums auf seiner Höhe, nicht das des Raums
/// darunter. Sind beide gleich hoch, ist die Kante draußen.
#[test]
fn dachkante_am_nachbarhaus() {
    for upper in [false, true] {
        let mut def = district(
            vec![room("low", 0, GridRect::new(0, -12, 12, 12))],
            vec![
                door("low", "street", 3.0, 0.0),
                door("high", "street", 9.0, 0.0),
            ],
        );
        let mut rooms = vec![room("high", 0, GridRect::new(12, -12, 12, 12))];
        if upper {
            rooms.push(room("high_up", 1, GridRect::new(12, -12, 12, 12)));
            def.portals
                .push(common::stairs("high", "high_up", 9.0, -3.0));
        }
        let mut house = district(rooms, Vec::new()).buildings.remove(0);
        house.id = "house_2".into();
        house.units[0].id = "common_2".into();
        def.buildings.push(house);
        let layout = DistrictLayout::compile(&def).expect("Testviertel muss kompilieren");
        let town = town(&def, &layout);
        assert_faces(&town);

        let is_low_roof =
            |b: &GrayBox| b.kind == BoxKind::Roof && b.building.as_deref() == Some("house");
        let (roof, faces) = town.faces.iter().find(|(b, _)| is_low_roof(b)).unwrap();
        assert_eq!(roof.max_mm[0], 6_100, "10 cm im Nachbarhaus");
        let edge = faces.iter().filter(|f| f.facing == Facing::East);
        let got: Vec<_> = edge.filter_map(|f| f.place).collect();
        let want: Vec<_> = layout.place_id("high_up").into_iter().collect();
        assert_eq!(got, want);
        assert_eq!(want.len(), usize::from(upper));
    }
}

/// Ort nördlich bzw. westlich der Wandlinie, dann der andere.
type Sides = [Option<PlaceId>; 2];

/// Die Laibungen eines Lochs enden auf der Wandlinie, jede Hälfte gehört zu
/// ihrer Seite. `rims` ist die Zahl der Laibungen.
fn assert_reveals(mini: &Town, hole: &GrayBox, edge: &Edge, sides: Sides, rims: usize) {
    let across = match edge.axis {
        WallAxis::AlongX => 2,
        WallAxis::AlongZ => 0,
    };
    let mut seen: BTreeMap<Facing, [i32; 2]> = BTreeMap::new();
    for f in mini.reveals(hole) {
        assert_ne!(axis(f.facing), across, "{f:?}");
        let (lo, hi) = extent(f);
        let half = if hi[across] == edge.line {
            0
        } else {
            assert_eq!(lo[across], edge.line, "über die Wandlinie: {f:?}");
            1
        };
        assert_eq!(hi[across] - lo[across], 100, "{f:?}");
        assert_eq!(f.place, sides[half], "{hole:?}: {f:?}");
        seen.entry(f.facing).or_default()[half] += 1;
    }
    assert_eq!(seen.len(), rims, "{hole:?}: {seen:?}");
    assert!(seen.values().all(|n| *n == [1, 1]), "{hole:?}: {seen:?}");
}

/// Türen haben zwei Pfosten und den Sturz, Fenster dazu die Brüstung. Bei
/// Fenstern und Haustüren ist die äußere Hälfte draußen.
#[test]
fn laibungen_teilen_sich_auf_der_wandlinie() {
    let mini = mini();
    let mut front_doors = 0;
    for o in &mini.gb.openings {
        let (first, second) = if o.a_first { (o.a, o.b) } else { (o.b, o.a) };
        let sides = [first, second].map(|p| mini.indoor(p));
        front_doors += usize::from(sides.contains(&None));
        assert_reveals(&mini, &o.clearance(), &o.edge, sides, 3);
    }
    assert!((6..60).contains(&front_doors), "{front_doors}");

    for w in &mini.gb.windows {
        let room = mini.spaces.iter().find(|s| s.place == w.place).unwrap();
        let start = match w.edge.axis {
            WallAxis::AlongX => room.rect.y0,
            WallAxis::AlongZ => room.rect.x0,
        };
        let sides = if start == w.edge.line {
            [None, Some(w.place)]
        } else {
            [Some(w.place), None]
        };
        assert_reveals(&mini, &w.hole(), &w.edge, sides, 4);

        // Die Scheibe: innen der Raum, außen draußen.
        let pane = mini.faces.iter().find(|(b, _)| *b == w.pane()).unwrap();
        let normals: [Facing; 2] = match w.edge.axis {
            WallAxis::AlongX => [Facing::North, Facing::South],
            WallAxis::AlongZ => [Facing::West, Facing::East],
        };
        for (facing, want) in normals.into_iter().zip(sides) {
            let faces: Vec<_> = pane.1.iter().filter(|f| f.facing == facing).collect();
            assert_eq!(faces.len(), 1);
            assert_eq!(faces[0].place, want, "{w:?} {facing:?}");
        }
    }
    assert_eq!(mini.gb.windows.len(), 118);
}

/// Oberseiten im Schnitt sind draußen, auch die der Treppenwände. Stufen,
/// Podeste, Böden und Brüstungen gehören zum Raum, die Unterseite einer
/// Bodenplatte zum Raum darunter.
#[test]
fn ober_und_unterseiten() {
    let mini = mini();
    let key = |p: PlaceId| &mini.spaces.iter().find(|s| s.place == p).unwrap().key;
    let mut hanging = 0;
    for (b, faces) in &mini.faces {
        let side = |facing| faces.iter().filter(move |f| f.facing == facing);
        let own = b.place.and_then(|p| mini.indoor(p));
        let base = 3_000 * i32::from(b.floor);
        match b.kind {
            BoxKind::Ceiling | BoxKind::Filler | BoxKind::Roof => {
                assert!(side(Facing::Up).all(|f| f.place.is_none()), "{b:?}");
            }
            BoxKind::Wall if b.max_mm[1] == base + 2_900 => {
                assert!(side(Facing::Up).all(|f| f.place.is_none()), "{b:?}");
            }
            // Brüstung (Sturz und Pfeiler reichen bis 2,9 m) und Scheibe.
            BoxKind::Wall => {
                assert!(b.max_mm[1] <= base + 2_100, "{b:?}");
                assert!(side(Facing::Up).any(|f| f.place.is_some()), "{b:?}");
            }
            BoxKind::StairWall => {
                assert!(side(Facing::Up).all(|f| f.place.is_none()), "{b:?}");
                // Ringsum steht sie in ihrem Treppenhaus.
                for facing in [Facing::East, Facing::West, Facing::South, Facing::North] {
                    assert!(side(facing).all(|f| f.place == own), "{b:?} {facing:?}");
                }
                // Im obersten Stockwerk hängt die vordere Wand über Lauf 1.
                if b.min_mm[1] == base - 100 {
                    for f in side(Facing::Down) {
                        let below = mini.spaces.iter().find(|s| Some(s.place) == f.place);
                        assert_eq!(below.unwrap().floor, b.floor - 1, "{b:?}");
                        hanging += 1;
                    }
                }
            }
            BoxKind::Stairs | BoxKind::Landing => {
                for f in faces {
                    assert_eq!(f.place, own, "{}: {f:?}", key(b.place.unwrap()));
                }
            }
            BoxKind::Floor => {
                assert!(side(Facing::Up).all(|f| f.place == own), "{b:?}");
                assert_eq!(side(Facing::Up).count(), 1, "{b:?}");
                for f in side(Facing::Down) {
                    let below = mini.spaces.iter().find(|s| Some(s.place) == f.place);
                    assert!(below.is_none_or(|s| s.floor == b.floor - 1), "{b:?}");
                }
            }
        }
    }
    assert!(hanging > 0);
}
