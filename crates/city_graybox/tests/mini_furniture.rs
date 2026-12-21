//! Möbel-Platzierung im Mini-Viertel (Aufgabe 3.1b, Notiz 0035).

use city_content::{DistrictDef, DistrictLayout, PlacedObjectDef, PoseDef, Registry};
use city_graybox::placement::{SIDE_GAP_MM, STAIR_APPROACH_MM, rotate};
use city_graybox::walls::{WALL_THICKNESS_MM, WallAxis};
use city_graybox::{
    BoxKind, ColliderKind, ColliderShape, Furnishing, Graybox, PlanRect, PoseSource, Side,
    colliders,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen")
}

fn furnish(reg: &Registry) -> (Graybox, Furnishing) {
    city_graybox::furnish_registry(reg, "mini").expect("Viertel `mini` fehlt")
}

/// Ein Objekt der Definition zum Ändern.
fn object_mut<'a>(def: &'a mut DistrictDef, id: &str) -> &'a mut PlacedObjectDef {
    def.buildings
        .iter_mut()
        .flat_map(|b| b.units.iter_mut())
        .flat_map(|u| u.rooms.iter_mut())
        .flat_map(|r| r.objects.iter_mut())
        .find(|o| o.id == id)
        .unwrap_or_else(|| panic!("Objekt `{id}` fehlt"))
}

fn meters(mm: i32) -> String {
    format!("{:.2}", f64::from(mm) / 1000.0)
}

/// Jedes Objekt an einem Ort mit Rechteck hat genau eine Pose; die Objekte
/// der Außenwelt (12 Arbeitsplätze, 1 Werkbank) haben keine.
#[test]
fn every_object_with_rect_has_one_pose() {
    let reg = registry();
    let layout = reg.district_layout("mini").unwrap();
    let (_, furn) = furnish(&reg);
    let keys: BTreeSet<&str> = furn.placements.iter().map(|p| p.object.as_str()).collect();
    assert_eq!(keys.len(), furn.placements.len(), "keine doppelte Pose");
    let total = layout.placed_objects().len();
    let abstract_places: Vec<&str> = layout
        .placed_objects()
        .iter()
        .filter(|o| !keys.contains(o.key.as_str()))
        .map(|o| o.key.as_str())
        .collect();
    assert_eq!(total, 201);
    assert_eq!(furn.placements.len(), 188);
    assert_eq!(abstract_places.len(), 13, "{abstract_places:?}");
    for key in abstract_places {
        let obj = layout
            .placed_objects()
            .iter()
            .find(|o| o.key == key)
            .unwrap();
        let meta = layout.place_meta(obj.place).unwrap();
        assert!(meta.rect.is_none(), "{key} an {}", meta.key);
    }
    assert!(
        furn.placements
            .iter()
            .all(|p| p.source != PoseSource::Fallback),
        "kein Rückfall in `mini`"
    );
}

/// Zwei Läufe ergeben dasselbe; die Reihenfolge der Objekte, Orte und
/// Portale in der Definition spielt keine Rolle.
#[test]
fn placement_is_deterministic() {
    let reg = registry();
    let (_, a) = furnish(&reg);
    let (_, b) = furnish(&reg);
    assert_eq!(a, b);

    let mut def = reg.district("mini").unwrap().clone();
    def.buildings.reverse();
    for building in &mut def.buildings {
        building.units.reverse();
        for unit in &mut building.units {
            unit.rooms.reverse();
            for room in &mut unit.rooms {
                room.objects.reverse();
            }
        }
    }
    def.outdoor.reverse();
    for zone in &mut def.outdoor {
        zone.objects.reverse();
    }
    // Die Portal-Reihenfolge bestimmt die Reihenfolge der Zugangspunkte.
    def.portals.reverse();
    let layout = DistrictLayout::compile(&def).unwrap();
    let gb = city_graybox::build(&def, &layout);
    let c = city_graybox::furnish(&def, &layout, &reg.objects, &gb);
    assert_eq!(a.placements, c.placements);
    assert_eq!(a.findings, c.findings);
}

/// Grundflächen überlappen nicht (mit dem Seitenabstand der Automatik),
/// liegen in der Innenfläche und frei von Türvorzonen und Treppenzonen
/// (Treppe, 1,2 m Antritt bzw. Austritt davor, Durchgang daneben).
#[test]
fn no_overlaps_in_mini() {
    let reg = registry();
    let (def, layout) = (
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    );
    let (gb, furn) = furnish(&reg);
    assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let by_place: BTreeMap<_, _> = spaces.iter().map(|s| (s.place, s)).collect();
    let half_wall = WALL_THICKNESS_MM / 2;
    for (i, p) in furn.placements.iter().enumerate() {
        let Some(f) = p.footprint else {
            continue;
        };
        let space = by_place[&p.place];
        let inner = if space.is_outdoor() {
            space.rect
        } else {
            space.rect.grow(-half_wall)
        };
        assert!(
            inner.contains_rect(&f),
            "{} ragt aus {}",
            p.object,
            space.key
        );
        for o in gb
            .openings
            .iter()
            .filter(|o| o.a == p.place || o.b == p.place)
        {
            assert!(!o.apron().overlaps(&f), "{} in der Tür {o:?}", p.object);
        }
        for st in gb
            .stairs
            .iter()
            .filter(|st| st.lower == p.place || st.upper == p.place)
        {
            assert!(!st.footprint.overlaps(&f), "{} auf der Treppe", p.object);
            let (t, well) = (st.footprint, st.stairwell.grow(-half_wall));
            let zone = match st.axis {
                WallAxis::AlongX => PlanRect::new(t.x0 - STAIR_APPROACH_MM, well.y0, t.x1, well.y1),
                WallAxis::AlongZ => PlanRect::new(well.x0, t.y0 - STAIR_APPROACH_MM, well.x1, t.y1),
            };
            assert!(!zone.overlaps(&f), "{} in der Treppenzone", p.object);
        }
        for q in &furn.placements[i + 1..] {
            if q.place != p.place {
                continue;
            }
            if let Some(g) = q.footprint {
                assert!(
                    !g.grow(SIDE_GAP_MM).overlaps(&f),
                    "{} überlappt {}",
                    p.object,
                    q.object
                );
            }
        }
    }
}

/// Herd mit allen vier Drehungen: Der Slot `cook` liegt 0,7 m vor der Mitte
/// (0,4 m vor der Front) und blickt zum Herd.
#[test]
fn slot_yaw_follows_rotation() {
    let reg = registry();
    let mut def = reg.district("mini").unwrap().clone();
    // Wohnzimmer a_flat_1: x 0–8 m, y −12…−5 m; Mitte frei.
    for (rot, (dx, dy), yaw) in [
        (0, (0, 700), 0),
        (90, (700, 0), 9_000),
        (180, (0, -700), 18_000),
        (270, (-700, 0), 27_000),
    ] {
        object_mut(&mut def, "a_flat_1_stove").pose = Some(PoseDef::new(4_000, -8_500, rot));
        let layout = DistrictLayout::compile(&def).unwrap();
        let gb = city_graybox::build(&def, &layout);
        let furn = city_graybox::furnish(&def, &layout, &reg.objects, &gb);
        let p = furn
            .placements
            .iter()
            .find(|p| p.object == "a_flat_1_stove")
            .unwrap();
        assert_eq!(p.source, PoseSource::Content);
        let cook = &p.slots[0];
        assert_eq!(cook.slot, "cook");
        assert_eq!(
            (cook.point_mm[0], cook.point_mm[2]),
            (4_000 + dx, -8_500 + dy),
            "rot {rot}"
        );
        assert_eq!(cook.point_mm[1], 0, "Erdgeschoss");
        // Blick zum Herd: yaw 0 = Norden, 90 = Westen (gegen den Uhrzeigersinn).
        assert_eq!(cook.yaw_cdeg, yaw, "rot {rot}");
        assert_eq!(rotate(0, 700, rot), (dx, dy));
        assert_eq!(
            Side::front_of(rot),
            [Side::South, Side::East, Side::North, Side::West][usize::from(rot / 90)]
        );
    }
}

/// Eine Pose aus dem Content gewinnt; die übrigen Objekte weichen aus.
#[test]
fn content_pose_wins() {
    let reg = registry();
    let (_, before) = furnish(&reg);
    let auto = before
        .placements
        .iter()
        .find(|p| p.object == "a_flat_1_bed_1")
        .unwrap();
    assert_ne!(auto.source, PoseSource::Content);

    let mut def = reg.district("mini").unwrap().clone();
    // Schlafzimmer a_flat_1: x 0–5 m, y −5…0 m; das Bett quer in die Mitte.
    let pose = PoseDef::new(2_500, -2_500, 90);
    object_mut(&mut def, "a_flat_1_bed_1").pose = Some(pose);
    let layout = DistrictLayout::compile(&def).unwrap();
    let gb = city_graybox::build(&def, &layout);
    let furn = city_graybox::furnish(&def, &layout, &reg.objects, &gb);
    let get = |key: &str| furn.placements.iter().find(|p| p.object == key).unwrap();
    let bed = get("a_flat_1_bed_1");
    assert_eq!((bed.pose, bed.source), (pose, PoseSource::Content));
    let f = bed.footprint.unwrap();
    for other in ["a_flat_1_bed_2", "a_flat_1_bed_3"] {
        let g = get(other).footprint.unwrap();
        assert!(!g.overlaps(&f), "{other} weicht aus");
    }
}

/// Eine Zeile je Objekt: Schlüssel, Typ, Herkunft, x, y (m), rot. Kopfzeile
/// mit Zählern je Herkunft.
#[test]
fn mini_placements_snapshot() {
    let reg = registry();
    let (_, furn) = furnish(&reg);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &furn.placements {
        *counts.entry(p.source.name()).or_default() += 1;
    }
    let mut out = String::new();
    let summary: Vec<String> = counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
    writeln!(
        out,
        "{} Posen: {}; {} Befunde",
        furn.placements.len(),
        summary.join(", "),
        furn.findings.len()
    )
    .unwrap();
    for p in &furn.placements {
        writeln!(
            out,
            "{:<26} {:<18} {:<5} x {:>6} y {:>6} rot {:>3}",
            p.object,
            p.object_type,
            p.source.name(),
            meters(p.pose.x_mm),
            meters(p.pose.y_mm),
            p.pose.rot
        )
        .unwrap();
    }
    insta::assert_snapshot!("mini_placements", out);
}

/// Kollider: Gebäude ohne die Stufen-Boxen, je Lauf eine Rampe, je Möbel
/// mit Grundfläche ein Quader. Der Snapshot hält die Zähler je (Gebäude,
/// Stockwerk, Art) und die Rampen mit ihren Endpunkten fest.
#[test]
fn mini_colliders_snapshot() {
    let reg = registry();
    let (gb, furn) = furnish(&reg);
    let all = colliders(&gb, &furn);
    let steps = gb
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Stairs)
        .count();
    let points = furn
        .placements
        .iter()
        .filter(|p| p.footprint.is_none())
        .count();
    assert_eq!(points, 2, "die zwei Warteschlangen");
    assert_eq!(furn.boxes.len(), furn.placements.len() - points);
    assert_eq!(
        all.len(),
        gb.boxes.len() - steps + 2 * gb.stairs.len() + furn.boxes.len()
    );
    for f in &furn.boxes {
        assert!(f.max_mm[1] > f.min_mm[1], "{} hat Höhe", f.object);
    }
    let mut counts: BTreeMap<(Option<&str>, i8, &str), usize> = BTreeMap::new();
    let mut total: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &all {
        *counts
            .entry((c.building.as_deref(), c.floor, c.kind.name()))
            .or_default() += 1;
        *total.entry(c.kind.name()).or_default() += 1;
        assert_eq!(c.object.is_some(), c.kind == ColliderKind::Furniture);
    }
    let mut out = String::new();
    let summary: Vec<String> = total.iter().map(|(k, v)| format!("{k} {v}")).collect();
    writeln!(out, "{} Kollider: {}", all.len(), summary.join(", ")).unwrap();
    for ((building, floor, kind), n) in &counts {
        writeln!(
            out,
            "{:<16} {floor:>2} {kind:<9} {n:>3}",
            building.unwrap_or("außen")
        )
        .unwrap();
    }
    for c in &all {
        if let ColliderShape::Ramp {
            from_mm,
            to_mm,
            width_mm,
            thickness_mm,
        } = c.shape
        {
            let p = |v: [i32; 3]| format!("({}, {}, {})", meters(v[0]), meters(v[1]), meters(v[2]));
            writeln!(
                out,
                "rampe {:<12} {:>2} {} → {} breit {} dick {}",
                c.building.as_deref().unwrap_or("außen"),
                c.floor,
                p(from_mm),
                p(to_mm),
                meters(width_mm),
                meters(thickness_mm)
            )
            .unwrap();
        }
    }
    insta::assert_snapshot!("mini_colliders", out);
}
