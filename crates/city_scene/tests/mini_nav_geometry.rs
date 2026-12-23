//! `city_graybox::nav_geometry` auf `mini` (Aufgabe 3.4) gegen `SceneLayout`,
//! die Kantenzeiten der Ausführung und das gebaute Raster. Hier und nicht in
//! `city_graybox`, weil `city_scene` von `city_graybox` abhängt.
//!
//! Keine festen Zahlen, die an Möbelposen hängen.

use city_content::{AccessContext, Registry, SlotPose};
use city_core::PlaceId;
use city_graybox::colliders::stair_ramps;
use city_graybox::{Furnishing, nav_geometry};
use city_nav::geometry::{NavGeometry, NavPlace, NavSlotPose, standpoint_mm};
use city_nav::motion::{PlaceRect, floor_y, place_at, portal_cost_ticks};
use city_nav::{EdgeKind, NavBackend, TileId};
use city_nav_grid::{GridBackend, GridView};
use city_scene::SceneLayout;
use city_sim::scheduler::AgentIndex;
use city_sim::{PlaceIndex, SimWorld};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const DISTRICT: &str = "mini";

struct Mini {
    registry: Registry,
    furn: Furnishing,
    geo: NavGeometry,
    scene: SceneLayout,
}

fn setup() -> Mini {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
    let geo = nav_geometry(
        registry.district(DISTRICT).unwrap(),
        registry.district_layout(DISTRICT).unwrap(),
        &gb,
        &furn,
    );
    let scene = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    Mini {
        registry,
        furn,
        geo,
        scene,
    }
}

fn world(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, DISTRICT).unwrap();
    sim
}

fn views(geo: &NavGeometry) -> BTreeMap<TileId, GridView> {
    geo.tiles
        .iter()
        .map(|t| {
            let mesh = GridBackend.build(&t.input, &geo.settings).unwrap();
            (t.tile, GridView::decode(&mesh).unwrap())
        })
        .collect()
}

fn meters(mm: i32) -> f32 {
    (f64::from(mm) / 1000.0) as f32
}

fn rect_m(r: [i32; 4], floor: i8) -> PlaceRect {
    let [x0, z0, x1, z1] = r.map(meters);
    PlaceRect::new(x0, z0, x1, z1, floor)
}

/// Kacheln und Rechtecke: dieselben Orte wie die Szene, sortiert, mit
/// denselben Rechtecken und gesperrten Treppen.
#[test]
fn places_match_the_scene() {
    let Mini { geo, scene, .. } = setup();
    // 75 Orte mit Rechteck (Issue #115).
    assert_eq!(geo.tiles.len(), 75);
    assert!(geo.places.is_sorted_by(|a, b| a.place < b.place));
    let tiles: Vec<_> = geo.tiles.iter().map(|t| (t.place, t.tile)).collect();
    let places: Vec<_> = geo.places.iter().map(|p| (p.place, p.tile)).collect();
    assert_eq!(tiles, places);
    let mut blocked = 0;
    assert_eq!(scene.places().count(), geo.places.len());
    for (p, s) in geo.places.iter().zip(scene.places()) {
        assert_eq!((p.place, p.floor), (s.place, s.floor));
        assert_eq!(rect_m(p.rect_mm, p.floor), s.rect, "{}", s.key);
        assert_eq!(meters(p.floor_mm), floor_y(p.floor));
        let rects: Vec<PlaceRect> = p.blocked_mm.iter().map(|&b| rect_m(b, p.floor)).collect();
        assert_eq!(rects, s.blocked, "{}", s.key);
        blocked += rects.len();
        assert_eq!(geo.place(p.place), Some(p));
    }
    assert!(blocked > 0);
}

/// Die Portalwahl je Ortspaar ist die der Szene, und die Kosten des Portals
/// sind die Kantenzeit der Ausführung – für jede Kante ohne Tram.
#[test]
fn pair_portal_matches_scene_and_execution() {
    let m = setup();
    let geo = &m.geo;
    let pairs: Vec<_> = geo.pair_portal.clone();
    let scene: Vec<_> = m.scene.portals().map(|(&k, p)| (k, p.index)).collect();
    assert_eq!(pairs, scene);
    assert!(pairs.is_sorted());

    let sim = world(&m.registry);
    let index = sim.world().resource::<PlaceIndex>();
    let def = m.registry.district(DISTRICT).unwrap();
    let content = m.registry.district_layout(DISTRICT).unwrap();
    let ctx = AccessContext {
        unlocked_places: content.place_ids().values().copied().collect(),
        ..AccessContext::default()
    };
    let rect = |p: &NavPlace| rect_m(p.rect_mm, p.floor);
    let graph = content.graph();
    let (mut walked, mut tram) = (BTreeSet::new(), 0);
    for from in graph.nodes() {
        for e in graph.neighbors(from) {
            let pair = (from, e.to);
            if e.kind == EdgeKind::Tram {
                assert!(geo.portal_between(from, e.to).is_none());
                tram += 1;
                continue;
            }
            let portal = geo.portal_between(from, e.to).expect("Portal je Kante");
            assert_eq!(portal.kind, e.kind);
            let ends = [(portal.a, portal.b), (portal.b, portal.a)];
            assert!(ends.contains(&pair));
            let (a, b) = (geo.place(from).unwrap(), geo.place(e.to).unwrap());
            let position = def.portals[portal.portal].position;
            let cost = portal_cost_ticks(portal.kind, &rect(a), &rect(b), position);
            assert_eq!(cost, index.leg_ticks(from, e.to, &ctx), "{from} → {}", e.to);
            assert!(cost.is_some());
            walked.insert(pair);
        }
    }
    assert!(tram > 0);
    assert_eq!(walked.len(), pairs.len(), "Portalpaare ohne Kante");
}

/// Jedes gewählte Portal hat Übergabepunkte in beiden Kacheln, und jeder
/// Punkt mit Kachel ist dort begehbar.
#[test]
fn portal_points_are_walkable_on_both_sides() {
    let Mini { geo, .. } = setup();
    let views = views(&geo);
    for &((from, to), index) in &geo.pair_portal {
        let portal = geo.portal_between(from, to).unwrap();
        assert_eq!(portal.portal, index);
        let tiles: BTreeSet<TileId> = portal.points.iter().filter_map(|p| p.tile).collect();
        let ends = BTreeSet::from([from, to].map(|p| geo.place(p).unwrap().tile));
        assert_eq!(tiles, ends, "Portal {index}");
        for p in &portal.points {
            if let Some(tile) = p.tile {
                assert!(views[&tile].is_walkable_point(p.point_mm), "{index}: {p:?}");
            }
        }
    }
}

/// Slots: genau die der Möblierung, sortiert und eindeutig, mit der Haltung
/// aus dem Content; jeder hat einen begehbaren Zugangspunkt. Die Warteplätze
/// der Schlange sind dabei.
#[test]
fn every_slot_has_a_walkable_access_point() {
    let Mini {
        registry,
        furn,
        geo,
        ..
    } = setup();
    let views = views(&geo);
    let key = |i: usize| {
        let s = &geo.slots[i];
        (&s.district, &s.object_key, &s.slot)
    };
    assert!((1..geo.slots.len()).all(|i| key(i - 1) < key(i)));
    let expected: usize = furn.placements.iter().map(|p| p.slots.len()).sum();
    assert_eq!(geo.slots.len(), expected);
    let mut lying = 0;
    for s in &geo.slots {
        let name = format!("{}.{}", s.object_key, s.slot);
        assert_eq!(s.district, DISTRICT);
        let object = furn
            .placements
            .iter()
            .find(|p| p.object == s.object_key)
            .unwrap();
        assert_eq!(object.place, s.place, "{name}");
        let placed = object.slots.iter().find(|p| p.slot == s.slot).unwrap();
        assert_eq!(
            (s.point_mm, s.yaw_cdeg, &s.access_mm),
            (placed.point_mm, placed.yaw_cdeg, &placed.access_mm),
            "{name}"
        );
        let content = registry.objects[&object.object_type]
            .slots
            .iter()
            .find(|c| c.id == s.slot)
            .unwrap();
        let pose = match content.pose {
            SlotPose::Lie => NavSlotPose::Lie,
            SlotPose::Sit => NavSlotPose::Sit,
            SlotPose::Stand => NavSlotPose::Stand,
            SlotPose::Kneel => NavSlotPose::Kneel,
        };
        assert_eq!(s.pose, pose, "{name}");
        lying += usize::from(pose == NavSlotPose::Lie);
        let place = geo.place(s.place).expect("Ort mit Kachel");
        assert!(
            s.access_mm
                .iter()
                .any(|&[x, z]| views[&place.tile].is_walkable_point([x, place.floor_mm, z])),
            "{name}: kein Zugangspunkt begehbar"
        );
    }
    assert!(lying > 0);

    // Schlange: Objekt ohne Grundfläche, Zugangspunkt = Slot-Punkt.
    for slot in ["w1", "w2", "w3", "w4", "w5", "w6"] {
        let s = geo
            .slots
            .iter()
            .find(|s| s.object_key == "bakery_queue_1" && s.slot == slot)
            .unwrap_or_else(|| panic!("bakery_queue_1.{slot} fehlt"));
        assert_eq!(s.access_mm, [[s.point_mm[0], s.point_mm[2]]], "{slot}");
    }
}

/// Ganzzahliger Standpunkt gegen den der Szene, alle Bewohner × alle Orte.
#[test]
fn standpoints_match_the_scene() {
    let Mini {
        registry,
        geo,
        scene,
        ..
    } = setup();
    let sim = world(&registry);
    let agents = &sim.world().resource::<AgentIndex>().0;
    assert!(!agents.is_empty());
    for &agent in agents.keys() {
        for place in &geo.places {
            let got = standpoint_mm(agent, place);
            let id: PlaceId = place.place;
            let p = scene.standpoint(agent, id).unwrap();
            let want = [p.x, p.y, p.z].map(|v| (f64::from(v) * 1000.0).round() as i32);
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1),
                "{agent:?}, {id:?}: {got:?} statt {want:?}"
            );
        }
    }
}

/// Ein Fokus in Augenhöhe nennt auf dem ganzen Weg über jede Treppe dasselbe
/// Gebäude und nie „draußen“ (Issue #120). Am Fuß stimmt auch der Raum, und
/// zwischen den Häusern ist draußen.
#[test]
fn fokus_ort() {
    const EYE_MM: i32 = 1_650;
    let m = setup();
    let at = |p| place_at(p, m.geo.places.iter().map(NavPlace::place_box));
    let building = |p| m.scene.place(at(p)?)?.building.as_deref();
    let (gb, _) = city_graybox::furnish_registry(&m.registry, DISTRICT).unwrap();
    assert_eq!(gb.stairs.len(), 7);
    for stair in &gb.stairs {
        let home = m.scene.place(stair.lower).unwrap().building.as_deref();
        assert!(home.is_some());
        let portal = m.geo.portal_between(stair.lower, stair.upper).unwrap();
        let [foot, .., exit] = portal.points[..] else {
            panic!("Treppe ohne Punkte");
        };
        let [first, second] = stair_ramps(stair);
        let route = [
            foot.point_mm,
            first.0,
            first.1,
            second.0,
            second.1,
            exit.point_mm,
        ];
        let mut storeys = BTreeSet::new();
        for pair in route.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let steps = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap() as i32 / 10;
            for i in 0..=steps {
                let eye: [i32; 3] = std::array::from_fn(|k| {
                    a[k] + (b[k] - a[k]) * i / steps.max(1) + if k == 1 { EYE_MM } else { 0 }
                });
                assert_eq!(building(eye), home, "Auge bei {eye:?}");
                storeys.insert(at(eye).unwrap());
            }
        }
        assert_eq!(storeys, BTreeSet::from([stair.lower, stair.upper]));
    }
    // Das Netz liegt an Kanten bis 85 mm unter dem Boden.
    for p in &m.geo.places {
        let [x0, z0, x1, z1] = p.rect_mm;
        let foot = [x0.midpoint(x1), p.floor_mm - 85, z0.midpoint(z1)];
        assert_eq!(at(foot), Some(p.place));
    }
    // Zwischen Haus A und B.
    assert_eq!(at([21_000, EYE_MM, -6_000]), None);
}
