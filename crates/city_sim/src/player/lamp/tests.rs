use super::*;
use crate::player::PlayerActivity;
use crate::player::tests::{START, registry, stand_in, with_player};
use city_core::Intent;

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

fn press(sim: &mut SimWorld, key: &str, on: bool) {
    let intent = Intent::SwitchLamp {
        place: key.into(),
        on,
    };
    sim.push_intent(sim.now(), intent).unwrap();
    sim.step();
}

fn by_hand(sim: &SimWorld, key: &str) -> Option<bool> {
    sim.lamp_by_hand(place(sim, key))
}

fn awake(sim: &SimWorld, key: &str) -> Vec<AgentId> {
    let at = place(sim, key);
    let found = users(sim.world(), |p| p == at).remove(&at);
    found.unwrap_or_default()
}

/// Zu Hause brennt nachts beim Einzug Licht. Es gehorcht nur dem Schalter, auch wenn der
/// Spieler geht.
#[test]
fn der_spieler_schaltet_seine_lampen() {
    let (mut sim, _) = with_player(&registry(), &START);
    assert_eq!(by_hand(&sim, "a_flat_2_room"), Some(true));
    stand_in(&mut sim, "a_flat_2_room");
    press(&mut sim, "a_flat_2_room", false);
    assert_eq!(by_hand(&sim, "a_flat_2_room"), Some(false));
    // Das Bad ist die Tür weiter.
    press(&mut sim, "a_flat_2_room", true);
    press(&mut sim, "a_flat_2_bath", true);
    stand_in(&mut sim, "a_stairs_0");
    sim.run_until(SimTime::at(1, 12, 0), true);
    for key in ["a_flat_2_room", "a_flat_2_bath"] {
        assert_eq!(by_hand(&sim, key), Some(true), "{key}");
    }
}

/// Weit weg, ohne Schalter oder unbekannt: Der Griff verfällt, und nichts ändert sich.
#[test]
fn nur_wo_er_steht_und_wo_ein_schalter_ist() {
    let (mut sim, _) = with_player(&registry(), &START);
    stand_in(&mut sim, "a_stairs_0");
    sim.step();
    let before = sim.world().resource::<HandLamps>().clone();
    for key in [
        "a_stairs_0",
        "a_cellar",
        "sidewalk_a",
        "b_flat_1_living",
        "?",
    ] {
        press(&mut sim, key, true);
        assert_eq!(*sim.world().resource::<HandLamps>(), before, "{key}");
    }
    stand_in(&mut sim, "bakery_shop");
    press(&mut sim, "bakery_shop", true);
    assert_eq!(*sim.world().resource::<HandLamps>(), before, "Laden");
    // Wo der Spieler steht, sagt die Pose: Ein Griff zählt nicht als Bewegung.
    let player = sim.world().resource::<Player>().entity;
    let last = sim.world().get::<PlayerActivity>(player).unwrap().last;
    press(&mut sim, "bakery_shop", false);
    assert_eq!(
        sim.world().get::<PlayerActivity>(player).unwrap().last,
        last
    );
}

/// Schaltet der Spieler, wo ein Bewohner wach ist, gilt das, bis dort jemand kommt, geht,
/// einschläft oder aufwacht. Geht der letzte und der Spieler bleibt, bleibt es hell.
#[test]
fn bewohner_uebernehmen_wieder() {
    let (mut sim, _) = with_player(&registry(), &START);
    let room = "a_flat_1_living";
    let (mut taken, mut stayed) = (0, 0);
    for on in [false, true] {
        for _ in 0..12 {
            // Schlaf und Arbeit überspringen.
            while awake(&sim, room).is_empty() {
                let next = sim.now() + 60;
                sim.run_until(next, true);
            }
            stand_in(&mut sim, room);
            press(&mut sim, room, on);
            let users = awake(&sim, room);
            if users.is_empty() {
                continue;
            }
            assert_eq!(by_hand(&sim, room), Some(on));
            while awake(&sim, room) == users {
                assert_eq!(by_hand(&sim, room), Some(on));
                sim.step();
            }
            if on && awake(&sim, room).is_empty() {
                assert_eq!(by_hand(&sim, room), Some(true), "er steht noch da");
                stayed += 1;
            } else {
                assert_eq!(by_hand(&sim, room), None);
                taken += 1;
            }
        }
    }
    assert!(taken > 5 && stayed > 2, "{taken} {stayed}");
}

/// Mit dem Autopilot schaltet er wie ein Bewohner.
#[test]
fn der_autopilot_zaehlt_als_bewohner() {
    let (mut sim, _) = with_player(&registry(), &START);
    assert_eq!(by_hand(&sim, "a_flat_2_room"), Some(true));
    sim.push_intent(sim.now(), Intent::SetAutopilot(true))
        .unwrap();
    sim.run_until(SimTime::at(1, 0, 0), true);
    assert_eq!(by_hand(&sim, "a_flat_2_room"), None);
}

/// Ein Tag mit vielen Griffen in Räumen von Bewohnern: mit und ohne Ereignissprung und
/// nach dem Laden mittendrin derselbe Hash.
#[test]
fn gleich_mit_sprung_und_nach_dem_laden() {
    let registry = registry();
    let rooms = [
        "a_flat_1_living",
        "bakehouse",
        "community_hall",
        "a_flat_1_bedroom",
    ];
    let run = |fast: bool, reload: bool| {
        let (mut sim, _) = with_player(&registry, &START);
        let mut hashes = Vec::new();
        let mut held = 0;
        for i in 0..42_u64 {
            let key = rooms[(i / 3) as usize % rooms.len()];
            stand_in(&mut sim, key);
            let on = i % 5 != 0;
            let place = key.to_owned();
            sim.push_intent(sim.now(), Intent::SwitchLamp { place, on })
                .unwrap();
            let next = sim.now() + 4_117;
            sim.run_until(next, fast);
            held += sim.world().resource::<HandLamps>().0.len();
            hashes.push(sim.state_hash());
            if reload && i % 7 == 0 {
                sim = SimWorld::restore(sim.snapshot(), &registry, None)
                    .unwrap()
                    .0;
            }
        }
        assert!(held > 20, "{held}");
        hashes
    };
    let plain = run(false, false);
    assert_eq!(run(true, false), plain);
    assert_eq!(run(true, true), plain);
}
