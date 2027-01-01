use super::*;
use crate::goods::{CreateReason, ItemChange, ItemStatus};
use crate::test_support::registry;
use crate::world::SimWorld;
use city_core::SimTime;

const ROOM: PlaceId = PlaceId(1);

/// Raum 4 × 3 m mit einer Sperre von 1 bis 2 m in x und 1 bis 1,5 m in y.
fn one_table() -> Ground {
    Ground::one_room_for_test(ROOM, [0, 0, 4_000, 3_000], &[[1_000, 1_000, 2_000, 1_500]])
}

fn at(x_cm: i32, y_cm: i32) -> LoosePose {
    LoosePose {
        x_cm,
        y_cm,
        yaw_deg: 30,
    }
}

#[test]
fn free_spot_stays_and_blocked_moves_to_the_nearest_edge() {
    let ground = one_table();
    let nearest = |x, y| ground.nearest_free(ROOM, at(x, y), 20, None);
    assert_eq!(nearest(50, 50), Some(at(50, 50)));
    // Auf der Kante liegt es schon frei.
    assert_eq!(nearest(100, 120), Some(at(100, 120)));
    assert_eq!(nearest(110, 125), Some(at(100, 125)));
    assert_eq!(nearest(150, 140), Some(at(150, 150)));
    // Gleich weit nach oben und unten: das kleinere y.
    assert_eq!(nearest(150, 125), Some(at(150, 100)));
    // Außerhalb des Raums: an den Rand mit Abstand.
    assert_eq!(nearest(-500, 900), Some(at(20, 280)));
    assert_eq!(ground.nearest_free(PlaceId(2), at(0, 0), 20, None), None);
}

/// In Reichweite, auch wenn ein näherer Punkt hinter dem Tisch läge.
#[test]
fn free_spot_stays_within_reach() {
    let ground = one_table();
    let from = |foot| ground.nearest_free(ROOM, at(150, 126), 20, Some((foot, 600)));
    assert_eq!(from([1_500, 1_800]), Some(at(150, 150)));
    assert_eq!(from([1_500, 700]), Some(at(150, 100)));
    assert_eq!(from([3_900, 2_900]), None);
}

/// Jeder Ort von `mini`: Von einem 25-cm-Raster aus gibt es immer einen freien Punkt, er liegt im
/// Raum, in keinem Möbel und in keiner Tür, und kein freier Punkt des Rasters läge näher.
#[test]
fn every_room_of_mini_has_a_nearest_free_spot() {
    let ground = Ground::of(&registry(), "mini");
    assert!(ground.rooms.len() > 40, "{}", ground.rooms.len());
    let mut moved = 0;
    for (&place, room) in &ground.rooms {
        let grid = |a: i32, b: i32| (a..=b).step_by(250);
        let r = room.rect;
        let points: Vec<LoosePose> = grid(r.x0, r.x1)
            .flat_map(|x| grid(r.y0, r.y1).map(move |y| at(x / MM_PER_CM, y / MM_PER_CM)))
            .collect();
        let free: Vec<LoosePose> = (points.iter().copied())
            .filter(|&p| ground.nearest_free(place, p, 20, None) == Some(p))
            .collect();
        for wanted in points {
            let Some(found) = ground.nearest_free(place, wanted, 20, None) else {
                panic!("{place}: nichts frei bei {wanted:?}");
            };
            let [x, y] = point(found);
            assert!(r.contains_point(x, y) && ground.is_free(place, found));
            for (object, area) in &ground.furniture {
                let inside = area.x0 < x && x < area.x1 && area.y0 < y && y < area.y1;
                let here = room.blocked.contains(&area.grow(ITEM_RADIUS_MM));
                assert!(!inside || !here, "{found:?} steckt in {object}");
            }
            let off = squared(point(wanted), point(found));
            let closer = free
                .iter()
                .find(|&&p| squared(point(wanted), point(p)) < off);
            assert_eq!(closer, None, "{place}, {wanted:?} kam nach {found:?}");
            moved += usize::from(found != wanted);
        }
    }
    assert!(moved > 100, "{moved}");
}

/// Legt ein Stück lose nach `pose`.
fn lay(sim: &mut SimWorld, pose: LoosePose) {
    let change = ItemChange::Create {
        good: "lemonade_empty".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at: ItemLocation::Loose {
            room: ROOM,
            pose,
            since: SimTime(0),
        },
        reason: CreateReason::Initial,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&[change]).unwrap();
}

/// Vor den Füßen, mit der gezogenen Drehung; am Tisch vorbei und mit Abstand zu dem, was dort
/// schon liegt. Ist der Raum voll, gilt der gezogene Punkt.
#[test]
fn before_feet_avoids_furniture_and_other_items() {
    let mut sim = SimWorld::new(7, &registry());
    sim.world_mut().insert_resource(one_table());
    let drawn = at(300, 50);
    let drop = |sim: &SimWorld, feet| before_feet(sim.world(), ROOM, feet, drawn);
    assert_eq!(drop(&sim, [500, 2_504]), at(50, 250));
    assert_eq!(drop(&sim, [1_100, 1_250]), at(100, 125));
    for n in 0..30 {
        let pose = drop(&sim, [1_100, 1_250]);
        let found = sim.world().resource::<Ground>().is_free(ROOM, pose);
        assert!(found, "{n}: {pose:?} liegt nicht frei");
        for (_, item) in sim.world().resource::<Items>().loose_in(ROOM) {
            let ItemLocation::Loose { pose: other, .. } = item.location else {
                unreachable!()
            };
            let [a, b] = [point(pose), point(other)];
            let apart = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
            assert!(apart >= ITEM_GAP_MM, "{n}: {pose:?} auf {other:?}");
        }
        lay(&mut sim, pose);
    }
    // Ein unbekannter Raum behält die gezogene Pose.
    assert_eq!(before_feet(sim.world(), PlaceId(2), [0, 0], drawn), drawn);
}
