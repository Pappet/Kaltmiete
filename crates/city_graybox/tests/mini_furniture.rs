//! Möbel-Platzierung im Mini-Viertel (Aufgabe 3.1b, Notiz 0035).

use city_content::{DistrictDef, DistrictLayout, PlacedObjectDef, PoseDef, Registry, SlotBinding};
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
/// der Außenwelt (12 Arbeitsplätze; Werkbank, Hahn und Toilette der Werkstatt)
/// haben keine.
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
    assert_eq!(total, 250);
    assert_eq!(furn.placements.len(), 234);
    assert_eq!(abstract_places.len(), 16, "{abstract_places:?}");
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

/// Mindestabstand (Issue #140): Zugangspunkte verschiedener Objekte im selben
/// Ort liegen auf mindestens einer Achse 0,6 m auseinander, soweit beide Slots
/// ein Freiquadrat haben. Auch ganz ohne Content-Posen ist `mini` lösbar.
#[test]
fn clearances_in_mini_keep_their_distance() {
    let reg = registry();
    let mut bare = reg.district("mini").unwrap().clone();
    for obj in bare
        .buildings
        .iter_mut()
        .flat_map(|b| b.units.iter_mut())
        .flat_map(|u| u.rooms.iter_mut())
        .flat_map(|r| r.objects.iter_mut())
    {
        obj.pose = None;
    }
    let layout = DistrictLayout::compile(&bare).unwrap();
    let gb = city_graybox::build(&bare, &layout);
    let without_poses = city_graybox::furnish(&bare, &layout, &reg.objects, &gb);
    for furn in [furnish(&reg).1, without_poses] {
        assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
        assert!(
            furn.placements
                .iter()
                .all(|p| p.source != PoseSource::Fallback)
        );
        let mut pairs = 0;
        for (i, p) in furn.placements.iter().enumerate() {
            for q in furn.placements[i + 1..]
                .iter()
                .filter(|q| q.place == p.place)
            {
                for s in p.slots.iter().filter(|s| s.clearance.is_some()) {
                    for t in q.slots.iter().filter(|t| t.clearance.is_some()) {
                        let ([ax, ay], [bx, by]) = (s.access_mm[0], t.access_mm[0]);
                        assert!(
                            (ax - bx).abs() >= 600 || (ay - by).abs() >= 600,
                            "{}.{} und {}.{}",
                            p.object,
                            s.slot,
                            q.object,
                            t.slot
                        );
                        pairs += 1;
                    }
                }
            }
        }
        assert!(pairs > 100, "nur {pairs} Paare verglichen");
    }
}

/// Kiosk (Issue #140): Kein Stehtisch und kein Gast hinter den Theken. Die
/// Theken stehen mit der Kundenseite nach Norden; alles für Kunden liegt
/// nördlich ihrer Vorderkante, die Personalplätze südlich davon. Dass das
/// Personal seinen Platz erreicht, prüft Regel 5 (keine Befunde).
#[test]
fn kiosk_customers_stay_in_front_of_the_counters() {
    let (_, furn) = furnish(&registry());
    assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
    let shop: Vec<_> = furn
        .placements
        .iter()
        .filter(|p| p.place_key == "kiosk_shop")
        .collect();
    let counters: Vec<_> = shop
        .iter()
        .filter(|p| p.object_type == "kiosk_counter")
        .collect();
    assert_eq!(counters.len(), 2);
    assert!(counters.iter().all(|c| c.pose.rot == 180));
    let front = counters
        .iter()
        .map(|c| c.footprint.unwrap().y0)
        .min()
        .unwrap();
    let tables: Vec<_> = shop
        .iter()
        .filter(|p| p.object_type == "standing_table")
        .collect();
    assert_eq!(tables.len(), 2);
    for t in tables {
        assert!(
            t.footprint.unwrap().y1 <= front,
            "{} {:?}",
            t.object,
            t.pose
        );
    }
    for p in &shop {
        for s in &p.slots {
            let y = s.access_mm[0][1];
            match s.binding {
                SlotBinding::Customer => assert!(y < front, "{}.{}", p.object, s.slot),
                SlotBinding::Staff => assert!(y > front, "{}.{}", p.object, s.slot),
                SlotBinding::Any => {}
            }
        }
    }
}

/// Herd mit allen vier Drehungen: Der Slot `cook` liegt 0,7 m vor dem
/// Ursprung (0,342 m vor der Front) und blickt zum Herd.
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
    assert_eq!(
        points, 15,
        "drei Warteschlangen, elf Außenbereiche, zweiter Platz am Ausschank"
    );
    assert_eq!(furn.boxes.len(), furn.placements.len() - points);
    // Kulisse zählt nur hier und steht nicht im Snapshot: Sonst änderte ihn jeder Raum, der
    // eingerichtet wird (Notiz 0075).
    let in_the_way = furn.decor.iter().filter(|d| d.blocks).count();
    let (decor, all): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|c| c.kind == ColliderKind::Decor);
    assert_eq!(decor.len(), in_the_way);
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

/// Der Treffpunkt eines Strahls nennt sein Möbel: jede freie Seite und die
/// Oberkante aller Quader, auf den mm gerundet und bis 5 mm daneben. Weiter
/// weg, etwa in Brusthöhe über dem Bett, ist nichts.
#[test]
fn hit_points_name_their_furniture() {
    let (_, furn) = furnish(&registry());
    let mut faces = 0;
    for b in &furn.boxes {
        let mid: [i32; 3] = std::array::from_fn(|i| (b.min_mm[i] + b.max_mm[i]) / 2);
        for (axis, up) in [(0, false), (0, true), (1, true), (2, false), (2, true)] {
            let at = |off: i32| {
                let mut p = mid;
                p[axis] = if up {
                    b.max_mm[axis] + off
                } else {
                    b.min_mm[axis] - off
                };
                p
            };
            let near_other = furn.boxes.iter().any(|o| {
                let p = at(5);
                o != b && (0..3).all(|i| (o.min_mm[i] - 10..=o.max_mm[i] + 10).contains(&p[i]))
            });
            if near_other {
                continue;
            }
            faces += 1;
            for off in [-1, 0, 1, 5] {
                let hit = furn.box_at(at(off)).map(|h| h.object.as_str());
                assert_eq!(hit, Some(b.object.as_str()), "Achse {axis}, {off} mm");
            }
            assert_eq!(furn.box_at(at(6)), None, "{}, Achse {axis}", b.object);
        }
    }
    assert!(faces > 4 * furn.boxes.len(), "nur {faces} freie Seiten");
}
