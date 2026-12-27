use super::super::tests::{START, registry, stand_in, with_player};
use super::*;
use crate::access::{door_blocked, player_home, visitor_access};
use crate::population::object_id;
use crate::rent::contract_terms;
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
        assert_eq!((sim.player_messages().len(), sim.player_unread()), (0, 0));
        assert_eq!(sim.player_defects(), []);
        assert_eq!(sim.player_rent(), None);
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

/// Offene Mängel der eigenen Wohnung mit Meldung und Frist; der Nachbar zählt nicht,
/// und Behobenes fällt heraus.
#[test]
fn maengel_der_wohnung() {
    let (mut sim, _) = with_player(&registry(), &START);
    sim.run_until(SimTime::at(0, 1, 0), true);
    let since = sim.now();
    let [radiator, faucet, other] =
        ["a_flat_2_radiator", "a_flat_2_faucet", "a_flat_1_faucet"].map(|k| object_id("mini", k));
    for object in [radiator, faucet, other] {
        assert!(sim.fail_object_for_test(object));
    }
    let defects = sim.player_defects();
    assert_eq!(
        defects.iter().map(|d| d.object).collect::<Vec<_>>(),
        [radiator, faucet]
    );
    let unreported = PlayerDefect {
        object: radiator,
        type_id: defects[0].type_id.clone(),
        since,
        reported_at: None,
        deadline: None,
    };
    assert_eq!(defects[0], unreported);

    let id = sim.defects().open_at(radiator).unwrap().id;
    let report = crate::maintenance::DefectReport {
        reported_at: since + 10,
        reporter: sim.player().unwrap(),
        household: sim.player_household(),
        deadline: Some(SimTime::at(0, 3, 0)),
    };
    let mut open = sim.world_mut().resource_mut::<Defects>();
    open.open.get_mut(&id).unwrap().report = Some(report);
    let reported = PlayerDefect {
        reported_at: Some(since + 10),
        deadline: Some(SimTime::at(0, 3, 0)),
        ..unreported
    };
    assert_eq!(sim.player_defects()[0], reported);
    assert!(sim.set_object_flag(radiator, "broken", false));
    assert_eq!(sim.player_defects().len(), 1);
}

/// Die nächste Fälligkeit ist der erste Zahltag, bis sein Tick gerechnet ist, danach
/// der nächste. Ein gemeldeter Mangel mindert die Vorschau, und die Belastung kommt
/// genauso. Kommt die Räumung zugleich, ist nichts mehr fällig.
#[test]
fn naechste_miete() {
    let reg = registry();
    let (mut sim, _) = with_player(&reg, &START);
    let terms = contract_terms(&reg, "mini", "a_flat_2").unwrap();
    let gross = terms.cold_rent + terms.utilities;
    let next = |sim: &SimWorld| {
        let charge = sim.player_rent().unwrap().next.unwrap();
        (charge.due, charge.total())
    };
    let [first, second, third] = [7, 14, 21].map(|day| SimTime::at(day, 8, 0));
    assert_eq!(next(&sim), (first, gross));
    sim.run_until(first, true);
    assert_eq!(next(&sim), (first, gross), "der Tick steht noch aus");
    sim.step();
    assert_eq!(next(&sim), (second, gross));
    let rent = sim.player_rent().unwrap();
    assert_eq!(
        (rent.arrears, rent.dunning),
        (Money::ZERO, DunningStage::None)
    );

    let radiator = object_id("mini", "a_flat_2_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let id = sim.defects().open_at(radiator).unwrap().id;
    // Ohne Frist, sonst kommt der Handwerker.
    let report = crate::maintenance::DefectReport {
        reported_at: sim.now(),
        reporter: sim.player().unwrap(),
        household: sim.player_household(),
        deadline: None,
    };
    let mut open = sim.world_mut().resource_mut::<Defects>();
    open.open.get_mut(&id).unwrap().report = Some(report);
    let preview = next(&sim);
    assert!(preview.0 == second && preview.1 < gross, "{preview:?}");
    sim.run_until(second + 1, true);
    let contract = sim.contracts().of_tenant(sim.player_household().unwrap());
    let contract = contract.unwrap();
    let charged = contract.last_charge.unwrap();
    assert_eq!((charged.due, charged.total()), preview);

    let id = contract.id;
    assert!(sim.force_eviction_for_test(id, third));
    let rent = sim.player_rent().unwrap();
    assert_eq!((rent.next, rent.eviction_at), (None, Some(third)));
    assert_eq!(rent.dunning, DunningStage::Terminated);
    assert!(sim.force_eviction_for_test(id, third + SimTime::TICKS_PER_DAY));
    assert_eq!(next(&sim).0, third);
}
