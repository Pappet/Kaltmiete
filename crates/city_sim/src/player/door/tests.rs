use super::*;
use crate::ai::Location;
use crate::execution::{CurrentTask, TaskPhase};
use crate::player::tests::{START, registry, stand_in, with_player};
use crate::scheduler::AgentIndex;
use city_core::{Intent, SimTime};

const HOME: &str = "a_flat_2_room";
const STAIRS: &str = "a_stairs_0";

fn grab(sim: &mut SimWorld, from: &str, to: &str, open: bool) {
    let intent = Intent::SetDoor {
        from: from.into(),
        to: to.into(),
        open,
    };
    sim.push_intent(sim.now(), intent).unwrap();
    sim.step();
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

fn open(sim: &SimWorld, a: &str, b: &str) -> bool {
    let [a, b] = [a, b].map(|key| place(sim, key));
    let from = sim.door_opened_from(a, b);
    assert_eq!(
        from,
        sim.door_opened_from(b, a),
        "in beiden Richtungen gleich"
    );
    from.is_some()
}

/// Er öffnet und schließt von beiden Seiten. Die Tür bleibt, wie er sie lässt.
#[test]
fn der_spieler_oeffnet_und_schliesst() {
    let (mut sim, _) = with_player(&registry(), &START);
    stand_in(&mut sim, HOME);
    grab(&mut sim, HOME, STAIRS, true);
    assert!(open(&sim, HOME, STAIRS));
    let home = place(&sim, HOME);
    assert_eq!(sim.door_opened_from(home, place(&sim, STAIRS)), Some(home));
    stand_in(&mut sim, STAIRS);
    sim.run_until(SimTime::at(0, 0, 20), true);
    assert!(open(&sim, HOME, STAIRS), "die eigene Wohnung bleibt offen");
    grab(&mut sim, STAIRS, HOME, false);
    assert!(!open(&sim, HOME, STAIRS));
    // Von der anderen Seite noch einmal auf: Es bleibt ein Eintrag.
    grab(&mut sim, STAIRS, HOME, true);
    grab(&mut sim, STAIRS, HOME, true);
    assert_eq!(sim.world().resource::<OpenDoors>().0.len(), 1);
}

/// Verschlossen, zu weit weg, keine Tür, Ladentür oder unbekannt: Nichts geht auf.
#[test]
fn was_nicht_aufgeht() {
    let (mut sim, _) = with_player(&registry(), &START);
    for (stands, from, to) in [
        (STAIRS, STAIRS, "a_flat_1_living"),
        (HOME, STAIRS, "sidewalk_a"),
        (STAIRS, STAIRS, "a_stairs_1"),
        ("sidewalk_d", "sidewalk_d", "bakehouse"),
        ("sidewalk_d", "sidewalk_d", "bakery_shop"),
        (HOME, HOME, "?"),
    ] {
        stand_in(&mut sim, stands);
        grab(&mut sim, from, to, true);
        let doors = &sim.world().resource::<OpenDoors>().0;
        assert!(doors.is_empty(), "{from} nach {to}: {doors:?}");
    }
}

/// Aus einer fremden Wohnung kommt er hinaus, aber hinter ihm fällt die Tür zu.
#[test]
fn faellt_zu_wo_er_nicht_zurueckdarf() {
    let (mut sim, _) = with_player(&registry(), &START);
    let foreign = "a_flat_1_living";
    stand_in(&mut sim, foreign);
    grab(&mut sim, foreign, STAIRS, true);
    stand_in(&mut sim, foreign);
    sim.step();
    assert!(open(&sim, foreign, STAIRS), "solange er drinnen ist");
    stand_in(&mut sim, STAIRS);
    sim.step();
    assert!(!open(&sim, foreign, STAIRS));
}

/// Bewohner schließen jede Tür hinter sich, durch die sie gehen, und nur die. Ihr Tag ist
/// derselbe wie mit geschlossenen Türen.
#[test]
fn bewohner_schliessen_hinter_sich() {
    let registry = registry();
    let (mut sim, _) = with_player(&registry, &START);
    let (mut plain, _) = with_player(&registry, &START);
    let layout = registry.district_layout("mini").unwrap();
    let door = |a: PlaceId, b: PlaceId| {
        let mut ways = layout.graph().neighbors(a).iter();
        ways.any(|e| e.to == b && e.kind == EdgeKind::Door)
    };
    let mut all = BTreeSet::new();
    for &a in layout.place_ids().values() {
        let ways = layout.graph().neighbors(a).iter();
        all.extend(
            ways.filter(|e| a < e.to && door(a, e.to))
                .map(|e| (a, e.to)),
        );
    }
    assert_eq!(all.len(), 61);
    let start = SimTime::at(0, 5, 0);
    for sim in [&mut sim, &mut plain] {
        sim.run_until(start, true);
    }
    sim.world_mut().resource_mut::<OpenDoors>().0 = all.clone();
    let spots = |sim: &SimWorld| -> Vec<_> {
        let agents = &sim.world().resource::<AgentIndex>().0;
        let at = |&entity: &Entity| sim.world().get::<Location>(entity).map(|l| l.place);
        agents.values().map(at).collect()
    };
    let mut before = spots(&sim);
    while sim.now() < start + 2 * SimTime::TICKS_PER_HOUR {
        for sim in [&mut sim, &mut plain] {
            sim.step();
        }
        let now = spots(&sim);
        assert_eq!(now, spots(&plain));
        for way in before.iter().zip(&now) {
            if let (Some(a), Some(b)) = way
                && a != b
            {
                all.remove(&(*a.min(b), *a.max(b)));
            }
        }
        assert_eq!(
            sim.world().resource::<OpenDoors>().0,
            all,
            "{:?}",
            sim.now()
        );
        before = now;
    }
    assert!((10..50).contains(&all.len()), "{} noch offen", all.len());
    let tasks = |sim: &SimWorld| -> Vec<Option<TaskPhase>> {
        let agents = &sim.world().resource::<AgentIndex>().0;
        let task = |&e: &Entity| sim.world().get::<CurrentTask>(e).map(|t| t.phase.clone());
        agents.values().map(task).collect()
    };
    assert_eq!(tasks(&sim), tasks(&plain));
}

/// Offene Türen, Durchgänge der Bewohner und Türen, die zufallen: mit und ohne
/// Ereignissprung und nach dem Laden mittendrin derselbe Hash.
#[test]
fn gleich_mit_sprung_und_nach_dem_laden() {
    let registry = registry();
    let ways = [
        ("a_flat_1_living", STAIRS),
        (HOME, STAIRS),
        ("bakery_shop", "bakehouse"),
        (STAIRS, "sidewalk_a"),
        ("a_flat_1_bedroom", "a_flat_1_living"),
        ("community_hall", "sidewalk_e"),
    ];
    let run = |fast: bool, reload: bool| {
        let (mut sim, _) = with_player(&registry, &START);
        let (mut hashes, mut held) = (Vec::new(), 0);
        for i in 0..42_usize {
            let (from, to) = ways[i % ways.len()];
            stand_in(&mut sim, from);
            let intent = Intent::SetDoor {
                from: from.into(),
                to: to.into(),
                open: i % 5 != 0,
            };
            sim.push_intent(sim.now(), intent).unwrap();
            let next = sim.now() + 4_117;
            sim.run_until(next, fast);
            held += sim.world().resource::<OpenDoors>().0.len();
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
