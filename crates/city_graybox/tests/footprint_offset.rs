//! Versatz der Grundfläche gegen den Objektursprung (Issue #141, Notiz 0035).
//!
//! Der Versatz muss in allen vier Drehungen überall gleich wirken: Quader,
//! Kollider, Wandbündigkeit, Zugangspunkte, Prüfung und Nav-Eingabe. Geprüft
//! wird mit von Hand gerechneten Rechtecken und mit einem **Zwilling** von
//! `mini`: Ein Typ mit Versatz ist gleichwertig zu einem mittigen Typ, dessen
//! Slots und Posen um den Versatz verschoben sind.

mod common;

use city_content::{DistrictDef, DistrictLayout, Footprint, ObjectType, PoseDef, Registry};
use city_graybox::placement::rotate;
use city_graybox::{
    ColliderKind, ColliderShape, Furnishing, Graybox, NavInput, PlacementFinding, PlanRect,
    colliders,
};
use common::{district, door, object, room};
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden")
}

fn furnish(reg: &Registry, def: &DistrictDef) -> (Graybox, Furnishing, NavInput) {
    let layout = DistrictLayout::compile(def).unwrap();
    let gb = city_graybox::build(def, &layout);
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    let furn = city_graybox::furnish(def, &layout, &reg.objects, &gb);
    let nav = city_graybox::nav_input(def, &layout, &gb, &furn);
    (gb, furn, nav)
}

/// Herd-Slot 0,7 m vor dem Ursprung, Grundfläche 1,0 × 0,6 m mit Versatz
/// (0,15 | 0,1): in Objektkoordinaten x −0,35…0,65 m, z −0,2…0,4 m.
fn skewed(reg: &mut Registry) {
    let mut ty: ObjectType = reg.objects["stove"].clone();
    ty.id = "skewed".into();
    ty.footprint = Some(Footprint {
        width: 1.0,
        depth: 0.6,
        height: 0.9,
        offset: (0.15, 0.1),
    });
    reg.objects.insert(ty.id.clone(), ty);
}

/// Raum x 0–8 m, y −6…0 m (Innenfläche 0,1 m eingerückt), Tür bei x 7 m.
fn living(objects: Vec<city_content::PlacedObjectDef>) -> DistrictDef {
    let mut r = room("living", 0, city_content::GridRect::new(0, -12, 16, 12));
    r.objects = objects;
    district(vec![r], vec![door("living", "street", 7.0, 0.0)])
}

/// Drehung und Grundfläche relativ zum Ursprung `[x0, y0, x1, y1]` (mm, von
/// Hand), dazu die Richtung der Vorderseite.
const RECTS: [(u16, [i32; 4], [i32; 2]); 4] = [
    (0, [-350, -200, 650, 400], [0, 1]),
    (90, [-200, -650, 400, 350], [1, 0]),
    (180, [-650, -400, 350, 200], [0, -1]),
    (270, [-400, -350, 200, 650], [-1, 0]),
];

fn at([x0, y0, x1, y1]: [i32; 4], x: i32, y: i32) -> PlanRect {
    PlanRect::new(x + x0, y + y0, x + x1, y + y1)
}

/// Doppelte Fläche der Boden-Dreiecke einer Kachel (Höhe 0) und ob eines
/// davon das Rechteck berührt (Schwerpunkt im Rechteck).
fn floor_area(nav: &NavInput, r: &PlanRect) -> (f64, bool) {
    let tile = nav.tiles.iter().find(|t| t.key == "living").unwrap();
    let mut sum = 0.0;
    let mut hit = false;
    for t in tile.input.triangles.iter() {
        let p = t.map(|i| {
            let v = tile.input.vertices[i as usize];
            (f64::from(v.x) * 1000.0, f64::from(v.z) * 1000.0)
        });
        sum +=
            ((p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1)).abs();
        let c = p
            .iter()
            .fold((0.0, 0.0), |a, q| (a.0 + q.0 / 3.0, a.1 + q.1 / 3.0));
        hit |= f64::from(r.x0) < c.0
            && c.0 < f64::from(r.x1)
            && f64::from(r.y0) < c.1
            && c.1 < f64::from(r.y1);
    }
    (sum, hit)
}

/// Quader, Kollider, Slot, Zugangspunkt und Nav-Eingabe in allen vier
/// Drehungen gegen die Tabelle.
#[test]
fn offset_acts_in_every_rotation() {
    let mut reg = registry();
    skewed(&mut reg);
    let (x, y) = (3_000, -3_000);
    let (_, _, empty) = furnish(&reg, &living(Vec::new()));
    for (rot, rel, [fx, fy]) in RECTS {
        let def = living(vec![object("obj", "skewed", Some((3.0, -3.0, rot)))]);
        let (gb, furn, nav) = furnish(&reg, &def);
        assert!(furn.findings.is_empty(), "rot {rot}: {:?}", furn.findings);
        let want = at(rel, x, y);
        let p = &furn.placements[0];
        assert_eq!(p.pose, PoseDef::new(x, y, rot), "Pose bleibt der Ursprung");
        assert_eq!(p.footprint, Some(want), "rot {rot}");
        let (min, max) = ([want.x0, 0, want.y0], [want.x1, 900, want.y1]);
        assert_eq!((furn.boxes[0].min_mm, furn.boxes[0].max_mm), (min, max));
        let shapes: Vec<_> = colliders(&gb, &furn)
            .into_iter()
            .filter(|c| c.kind == ColliderKind::Furniture)
            .map(|c| c.shape)
            .collect();
        assert_eq!(
            shapes,
            [ColliderShape::Cuboid {
                min_mm: min,
                max_mm: max
            }],
            "rot {rot}"
        );
        // Slot 0,7 m vor dem Ursprung; Zugang 0,35 m vor der Grundfläche, also
        // 0,75 m vor dem Ursprung; Freiquadrat um den Zugangspunkt.
        let slot = &p.slots[0];
        assert_eq!(slot.point_mm, [x + 700 * fx, 0, y + 700 * fy], "rot {rot}");
        let (ax, ay) = (x + 750 * fx, y + 750 * fy);
        assert_eq!(slot.access_mm, [[ax, ay]], "rot {rot}");
        assert_eq!(slot.clearance, Some(at([-300, -300, 300, 300], ax, ay)));
        // Nav-Eingabe: genau dieses Rechteck fehlt im Boden.
        let (before, _) = floor_area(&empty, &want);
        let (after, hit) = floor_area(&nav, &want);
        assert!(!hit, "rot {rot}: Boden unter dem Möbel");
        let cut = 2.0 * want.area() as f64;
        assert!(
            (before - after - cut).abs() < cut * 1e-3,
            "rot {rot}: {} statt {cut}",
            before - after
        );
    }
}

/// Negativer Versatz (−0,15 | −0,1), Grundfläche in Objektkoordinaten
/// x −0,65…0,35 m, z −0,4…0,2 m. Je Slot-Lage die Zugangspunkte in mm von Hand:
/// `(Slot, Lage, Zugangspunkte, auf dem Objekt)`.
#[allow(clippy::type_complexity)]
const SLOT_CASES: [(&str, [i32; 2], &[[i32; 2]], bool); 6] = [
    // Neben der Breite und zu nah: auf die Kante geklemmt, 0,35 m davor.
    ("rechts", [800, 300], &[[350, 550]], false),
    ("links", [-800, 300], &[[-650, 550]], false),
    // Dahinter: zu nah bzw. weit genug weg.
    ("hinten", [0, -500], &[[0, -750]], false),
    ("weit", [-900, -900], &[[-900, -900]], false),
    // Auf dem Objekt: vorn bzw. hinten, dann links und rechts.
    (
        "auf_vorn",
        [100, 0],
        &[[100, 550], [-1000, 0], [700, 0]],
        true,
    ),
    (
        "auf_hinten",
        [100, -100],
        &[[100, -750], [-1000, -100], [700, -100]],
        true,
    ),
];

/// Zugangspunkte hängen an der Kante der versetzten Grundfläche: vorn, hinten,
/// neben der Breite und zu beiden Seiten, in allen vier Drehungen.
#[test]
fn access_follows_the_shifted_edges() {
    let mut reg = registry();
    let mut ty: ObjectType = reg.objects["stove"].clone();
    ty.id = "skewed_back".into();
    ty.footprint = Some(Footprint {
        width: 1.0,
        depth: 0.6,
        height: 0.9,
        offset: (-0.15, -0.1),
    });
    let template = ty.slots[0].clone();
    ty.slots = SLOT_CASES
        .iter()
        .map(|&(id, [x, z], _, _)| {
            let mut slot = template.clone();
            slot.id = id.into();
            slot.offset = (x as f32 / 1000.0, 0.0, z as f32 / 1000.0);
            slot
        })
        .collect();
    reg.objects.insert(ty.id.clone(), ty);
    let (x, y) = (3_000, -3_000);
    for rot in PoseDef::ROTATIONS {
        // Drehung von Hand: 90° gegen den Uhrzeigersinn bringt vorn nach Osten.
        let turn = |[ox, oz]: [i32; 2]| match rot {
            0 => [x + ox, y + oz],
            90 => [x + oz, y - ox],
            180 => [x - ox, y - oz],
            _ => [x - oz, y + ox],
        };
        let def = living(vec![object("obj", "skewed_back", Some((3.0, -3.0, rot)))]);
        let (_, furn, _) = furnish(&reg, &def);
        assert!(furn.findings.is_empty(), "rot {rot}: {:?}", furn.findings);
        let slots = &furn.placements[0].slots;
        assert_eq!(slots.len(), SLOT_CASES.len());
        for (id, at_mm, access, on_object) in SLOT_CASES {
            let slot = slots.iter().find(|s| s.slot == id).unwrap();
            let [px, py] = turn(at_mm);
            assert_eq!(slot.point_mm, [px, 0, py], "{id}, rot {rot}");
            let want: Vec<_> = access.iter().map(|&a| turn(a)).collect();
            assert_eq!(slot.access_mm, want, "{id}, rot {rot}");
            let [ax, ay] = want[0];
            let clearance = (!on_object).then(|| at([-300, -300, 300, 300], ax, ay));
            assert_eq!(slot.clearance, clearance, "{id}, rot {rot}");
        }
    }
}

/// Regel 10 misst an der versetzten Grundfläche: bündig an der Innenfläche
/// kein Befund, 1 mm weiter einer; je Wand und Drehung.
#[test]
fn validator_measures_the_shifted_rect() {
    let mut reg = registry();
    skewed(&mut reg);
    let inner = PlanRect::new(100, -5_900, 7_900, -100);
    for (rot, [x0, y0, x1, y1], _) in RECTS {
        for (px, py, dx, dy) in [
            (inner.x0 - x0, -3_000, -1, 0),
            (inner.x1 - x1, -3_000, 1, 0),
            (3_000, inner.y0 - y0, 0, -1),
            (3_000, inner.y1 - y1, 0, 1),
        ] {
            for (k, want) in [(0, 0), (1, 1)] {
                let mut obj = object("obj", "skewed", None);
                obj.pose = Some(PoseDef::new(px + k * dx, py + k * dy, rot));
                let (_, furn, _) = furnish(&reg, &living(vec![obj]));
                let outside = furn
                    .findings
                    .iter()
                    .filter(|f| matches!(f, PlacementFinding::OutsideInner { .. }))
                    .count();
                assert_eq!(outside, want, "rot {rot}, ({px} | {py}) + {k}");
            }
        }
    }
}

/// `mini` mit allen Versätzen gegen einen Zwilling ohne: Typen mittig, Slots
/// um −Versatz und Content-Posen um den gedrehten Versatz verschoben. Beide
/// ergeben dieselben Grundflächen, Slots, Quader, Kollider, Befunde und
/// dieselbe Nav-Eingabe; die Posen unterscheiden sich genau um den Versatz.
#[test]
fn mini_equals_its_centered_twin() {
    let reg = registry();
    let def = reg.district("mini").unwrap().clone();
    let mut twin_reg = registry();
    let mut twin_def = def.clone();
    let offset = |ty: &str| -> (i32, i32) {
        let mm = |m: f32| (f64::from(m) * 1000.0).round() as i32;
        reg.objects[ty]
            .footprint
            .map_or((0, 0), |f| (mm(f.offset.0), mm(f.offset.1)))
    };
    let mut shifted = 0;
    for ty in twin_reg.objects.values_mut() {
        let Some(f) = &mut ty.footprint else {
            continue;
        };
        let (ox, oz) = std::mem::take(&mut f.offset);
        shifted += usize::from((ox, oz) != (0.0, 0.0));
        for s in &mut ty.slots {
            s.offset.0 -= ox;
            s.offset.2 -= oz;
        }
    }
    assert_eq!(shifted, 12, "Typen mit Versatz");
    let moved = |ty: &str, p: PoseDef| {
        let (ox, oz) = offset(ty);
        let (dx, dy) = rotate(ox, oz, p.rot);
        PoseDef::new(p.x_mm + dx, p.y_mm + dy, p.rot)
    };
    let indoor = twin_def
        .buildings
        .iter_mut()
        .flat_map(|b| b.units.iter_mut())
        .flat_map(|u| u.rooms.iter_mut())
        .flat_map(|r| r.objects.iter_mut());
    // Auch draußen stehen Objekte mit Versatz (Mülleimer).
    let outdoor = twin_def.outdoor.iter_mut();
    for obj in indoor.chain(outdoor.flat_map(|z| z.objects.iter_mut())) {
        obj.pose = obj.pose.map(|p| moved(&obj.object_type, p));
    }
    let (gb, furn, nav) = furnish(&reg, &def);
    let (twin_gb, twin, twin_nav) = furnish(&twin_reg, &twin_def);
    assert_eq!(furn.placements.len(), twin.placements.len());
    for (p, t) in furn.placements.iter().zip(&twin.placements) {
        let mut want = p.clone();
        want.pose = moved(&p.object_type, p.pose);
        assert_eq!(&want, t);
    }
    assert_eq!(furn.boxes, twin.boxes);
    assert_eq!(furn.findings, twin.findings);
    assert_eq!(colliders(&gb, &furn), colliders(&twin_gb, &twin));
    assert_eq!(format!("{nav:?}"), format!("{twin_nav:?}"));
}
