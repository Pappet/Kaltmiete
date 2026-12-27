use super::super::tests::{START, registry, stand_in, with_player};
use super::*;
use crate::access::{door_blocked, player_home, visitor_access};
use crate::population::object_id;
use city_core::Intent;

/// Ohne Spieler gibt es nichts zu lesen, auch nachdem er fort ist.
#[test]
fn ohne_spieler_nichts() {
    let reg = registry();
    let mut none = SimWorld::new(1, &reg);
    none.populate_district(&reg, "mini").unwrap();
    let (mut gone, _) = with_player(&reg, &START);
    let id = gone.player().unwrap();
    assert!(gone.despawn_agent(id));
    for sim in [none, gone] {
        assert_eq!(sim.player_access(), None);
        assert_eq!(sim.player_task(), None);
        assert_eq!(sim.player_funds(), None);
        assert!(sim.player_needs().is_none());
        assert_eq!(sim.player_carried(), []);
    }
}

/// Der Zugang ist der eines Besuchs, dazu seine Wohnung und sein Ort. Fällt sein Bett
/// aus, steht ihm die Notunterkunft offen wie jedem Bewohner.
#[test]
fn zugang_kasse_und_beduerfnisse() {
    let reg = registry();
    let (mut sim, entity) = with_player(&reg, &START);
    sim.run_until(SimTime::at(0, 9, 30), true);
    let before = sim.state_hash();
    let layout = reg.district_layout("mini").unwrap();
    let home = player_home(reg.district("mini").unwrap(), layout).unwrap();
    let access = sim.player_access().unwrap();
    assert_eq!(
        access,
        AccessContext {
            household_units: ["a_flat_2".to_owned()].into(),
            inside: Some(home),
            ..visitor_access(sim.world())
        }
    );
    assert_eq!(access.time, Some(sim.now()));
    assert_eq!(sim.player_funds(), Some(reg.balance.player.balance));
    let needs = sim.player_needs().unwrap();
    assert_eq!(needs.values, sim.needs_now(entity).unwrap().values);
    assert!(needs.values["thirst"] < reg.needs["thirst"].start, "jetzt");
    assert_eq!(sim.player_task(), None);
    assert_eq!(sim.player_carried(), []);
    assert_eq!(sim.state_hash(), before);

    let place = |key| layout.place_id(key).unwrap();
    let (hall, dorm) = (place("community_hall"), place("shelter_dorm"));
    assert!(door_blocked(layout, hall, dorm, &access));
    let bed = object_id("mini", "a_flat_2_bed");
    assert!(sim.set_object_flag(bed, "broken", true));
    let homeless = sim.player_access().unwrap();
    assert!(homeless.home_lacking.contains("sleep_place"));
    assert!(!door_blocked(layout, hall, dorm, &homeless));

    stand_in(&mut sim, "a_stairs_0");
    sim.step();
    assert_eq!(
        sim.player_access().unwrap().inside,
        layout.place_id("a_stairs_0")
    );
}

/// Eine laufende Interaktion mit Beginn und Ende, danach die eigene Zutat.
#[test]
fn laufende_interaktion() {
    let (mut sim, _) = with_player(&registry(), &START);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let fridge = object_id("mini", "a_flat_2_fridge");
    let started_at = sim.now();
    let choice = Intent::ChooseInteraction {
        object: fridge,
        interaction: "pantry.take".into(),
    };
    sim.push_intent(started_at, choice).unwrap();
    sim.step();
    let task = sim.player_task().unwrap();
    assert_eq!(
        (task.object, task.interaction.as_str()),
        (fridge, "pantry.take")
    );
    let PlayerPhase::Running {
        started_at: since,
        ends_at,
    } = task.phase
    else {
        panic!("{task:?}");
    };
    assert_eq!(since, started_at);
    sim.run_until(ends_at, true);
    assert_eq!(sim.player_task(), Some(task));
    sim.step();
    assert_eq!(sim.player_task(), None);
    let own = Carried {
        good: "groceries".into(),
        qty: 1,
        unpaid: false,
    };
    assert_eq!(sim.player_carried(), [own]);
}
