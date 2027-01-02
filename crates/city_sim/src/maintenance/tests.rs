use super::*;
use crate::economy::AccountId;
use crate::objects::{CONDITION_MAX_MILLI, ObjectIndex, ObjectStart, ObjectState};
use crate::population::object_id;
use crate::world::SimWorld;
use city_content::{ObjectOverride, ScenarioDef};
use rand_chacha::rand_core::Rng;
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

fn state<'a>(sim: &'a SimWorld, key: &str) -> &'a ObjectState {
    let entity = sim.world().resource::<ObjectIndex>().0[&object_id("mini", key)];
    sim.world().get::<ObjectState>(entity).unwrap()
}

/// Entwurf 1.2, 2.1: Profile in Tausendsteln; Toilette, Dusche und Backofen
/// verschleißen nicht, die vier Typen des Issues und ihre Varianten (#272) können ausfallen, die
/// Heizung passiv.
#[test]
fn wear_catalog_converts_profiles_to_milli() {
    let catalog = WearCatalog::from_registry(&registry());
    assert_eq!(
        catalog.0.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "bed",
            "bed_metal",
            "faucet",
            "kitchen_sink",
            "radiator",
            "stove"
        ]
    );
    assert_eq!(
        catalog.0["faucet"],
        WearSpec {
            per_use_milli: 150,
            per_day_milli: 100,
            failure_below_milli: 35_000,
            failure_scale: 400,
        }
    );
    assert_eq!(catalog.0["bed"].per_day_milli, 50);
    assert_eq!(catalog.0["stove"].per_use_milli, 250);
    assert!(catalog.0.values().all(WearSpec::can_fail));
    let passive: Vec<_> = catalog
        .0
        .iter()
        .filter(|(_, s)| s.passive())
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(passive, ["radiator"]);
    // Ohne Schwelle verschleißt ein Typ, fällt aber nicht aus.
    let spec = WearSpec::from_profile(&WearProfile {
        per_use: 0.05,
        per_day: 0.0,
        failure_below: 0,
        failure_scale: 1.0,
    });
    assert!(spec.wears() && !spec.can_fail() && !spec.passive());
    assert_eq!(spec.per_use_milli, 50);
}

/// Entwurf 1.6: Orte von Gebäuden mit Eigentümerkonto, nicht die der Stadt,
/// keine Außenzonen; je Kopie ein eigenes Konto.
#[test]
fn owner_directory_maps_building_places_to_owner_accounts() {
    let mut reg = registry();
    reg.copy_district("mini", 2).unwrap();
    let place = |district: &str, key: &str| reg.place_id(district, key).unwrap();
    let owners: BTreeMap<_, _> = OwnerDirectory::plan(&reg, "mini").into_iter().collect();
    assert_eq!(
        owners.get(&place("mini", "a_flat_1_living")),
        Some(&AccountId::owner("mini", "landlord_a"))
    );
    assert_eq!(
        owners.get(&place("mini", "c_flat_1_living")),
        Some(&AccountId::owner("mini", "landlord_c"))
    );
    assert_eq!(
        owners.get(&place("mini", "bakery_shop")),
        Some(&AccountId::owner("mini", "bakery_owner"))
    );
    // Gemeindezentrum der Stadt und die Straße: kein Eigentümerkonto.
    assert!(!owners.contains_key(&place("mini", "shelter_bath")));
    let street = reg
        .district_layout("mini")
        .unwrap()
        .place_ids()
        .values()
        .copied()
        .find(|&p| {
            reg.district_layout("mini")
                .unwrap()
                .place_meta(p)
                .is_some_and(|m| m.building_id.is_none())
        })
        .unwrap();
    assert!(!owners.contains_key(&street));
    let copy: BTreeMap<_, _> = OwnerDirectory::plan(&reg, "mini_2").into_iter().collect();
    assert_eq!(
        copy.get(&place("mini_2", "a_flat_1_living")),
        Some(&AccountId::owner("mini_2", "landlord_a"))
    );
    assert!(OwnerDirectory::plan(&reg, "gibt_es_nicht").is_empty());
}

/// Entwurf 1.1, 3.5, O19: Einen eigenen Zufall bekommen genau die
/// ausfallfähigen Objekte an Orten mit Eigentümerkonto, aus `object_rng`
/// und unberührt. Die Menge steht ab Commit 2 im Hash.
#[test]
fn wear_rng_only_for_failing_types_with_owner_account() {
    let reg = registry();
    let sim = mini(&reg);
    for key in [
        "a_flat_1_faucet",
        "b_flat_1_radiator",
        "b_flat_5_bed_1",
        "b_flat_2_stove",
        "bakery_radiator",
    ] {
        let s = state(&sim, key);
        let rng = s.wear_rng.as_ref().unwrap_or_else(|| panic!("{key}"));
        assert_eq!(rng.get_word_pos(), 0, "{key}");
        let mut expected = crate::determinism::object_rng(1, object_id("mini", key));
        assert_eq!(rng.clone().next_u64(), expected.next_u64(), "{key}");
        assert_eq!(s.condition_milli, CONDITION_MAX_MILLI, "{key}");
    }
    // Stadt (Notunterkunft), Typen ohne Verschleiß, Typen ohne Profil.
    for key in [
        "shelter_faucet",
        "shelter_bed_1",
        "community_radiator",
        "a_flat_1_toilet",
        "a_flat_1_shower",
        "bakery_oven_1",
        "a_flat_1_sofa",
    ] {
        assert!(state(&sim, key).wear_rng.is_none(), "{key}");
    }
}

/// Entwurf 1.3: Der Startzustand aus dem Szenario kommt im Objekt an;
/// `broken` setzt in Commit 2 nur das Flag.
#[test]
fn start_state_from_scenario_reaches_object() {
    let mut reg = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.objects.insert(
        "b_flat_1_faucet".into(),
        ObjectOverride {
            condition: Some(34),
            broken: None,
        },
    );
    scenario.objects.insert(
        "b_flat_1_radiator".into(),
        ObjectOverride {
            condition: None,
            broken: Some(true),
        },
    );
    scenario.apply(&mut reg).unwrap();
    let sim = mini(&reg);
    let faucet = state(&sim, "b_flat_1_faucet");
    assert_eq!(faucet.condition_milli, 34_000);
    assert_eq!(faucet.condition(), 34);
    assert!(!faucet.flag("broken"));
    let radiator = state(&sim, "b_flat_1_radiator");
    assert_eq!(radiator.condition(), 100);
    assert!(radiator.flag("broken"));
    assert!(!state(&sim, "b_flat_2_radiator").flag("broken"));
}

/// `ObjectState::new` hält die Reihenfolge Typ, Start, Zufall ein;
/// `from_type` ist der volle Zustand ohne Zufall.
#[test]
fn object_state_new_applies_start() {
    let reg = registry();
    let faucet = &reg.objects["faucet"];
    let plain = ObjectState::from_type(faucet);
    assert_eq!(plain.condition_milli, CONDITION_MAX_MILLI);
    assert!(plain.wear_rng.is_none() && !plain.flag("broken"));
    let start = ObjectStart {
        condition: Some(7),
        broken: Some(true),
    };
    let rng = crate::determinism::object_rng(5, city_core::ObjectId(3));
    let s = ObjectState::new(faucet, start, Some(rng));
    assert_eq!((s.condition_milli, s.condition()), (7_000, 7));
    assert!(s.flag("broken") && s.wear_rng.is_some());
    // Über 100 wird gekappt (die Ladeprüfung lässt es nicht zu).
    let over = ObjectStart {
        condition: Some(200),
        broken: None,
    };
    assert_eq!(
        ObjectState::new(faucet, over, None).condition_milli,
        CONDITION_MAX_MILLI
    );
}

// ---------------------------------------------------------------------------
// Verschleiß, Ausfall, Defekte (Commit 3)
// ---------------------------------------------------------------------------

use crate::objects::InteractionContext;
use crate::world::SimWorld as Sim;
use city_core::{AgentId, ObjectId, SimTime};

fn object(sim: &Sim, id: ObjectId) -> &ObjectState {
    let entity = sim.world().resource::<ObjectIndex>().0[&id];
    sim.world().get::<ObjectState>(entity).unwrap()
}

/// Welt ohne Viertel mit Eigentümerkonto an `PlaceId(0)`, damit Objekte dort
/// einen eigenen Zufall bekommen.
fn bare(reg: &Registry, seed: u64) -> Sim {
    let mut sim = Sim::new(seed, reg);
    sim.world_mut()
        .resource_mut::<OwnerDirectory>()
        .by_place
        .insert(PlaceId(0), AccountId::owner("test", "landlord"));
    sim
}

fn faucet_spec() -> WearSpec {
    WearCatalog::from_registry(&registry()).0["faucet"]
}

/// 13.1 Nr. 1a: Verschleiß je Nutzung nach Profil, in Tausendsteln; im
/// Abschluss einer Interaktion genau einmal.
#[test]
fn wear_on_use_subtracts_profile_in_milli() {
    let reg = registry();
    let spec = faucet_spec();
    let mut s = ObjectState::from_type(&reg.objects["faucet"]);
    wear_on_use(&mut s, &spec);
    assert_eq!(s.condition_milli, 99_850);
    for _ in 0..9 {
        wear_on_use(&mut s, &spec);
    }
    assert_eq!(s.condition_milli, 98_500);
    s.condition_milli = 100;
    wear_on_use(&mut s, &spec);
    assert_eq!(s.condition_milli, 0, "gesättigt");

    // Im Lauf: Abschluss von `faucet.drink` zieht 150 ab.
    let mut sim = bare(&reg, 1);
    let agent = sim.spawn_agent(AgentId(1));
    let faucet = sim
        .spawn_object(ObjectId(21), "faucet", PlaceId(0))
        .unwrap();
    let end = sim
        .start_interaction_with_duration(
            agent,
            faucet,
            "faucet.drink",
            InteractionContext::npc(true, false),
            Some(10),
        )
        .unwrap();
    sim.run_until(end, false);
    assert_eq!(object(&sim, ObjectId(21)).condition_milli, 100_000);
    sim.step();
    assert_eq!(object(&sim, ObjectId(21)).condition_milli, 99_850);
}

/// 13.1 Nr. 1b: Tagesverschleiß genau in der Staffel des Objekts (ID 21:
/// 21 % 16 = 5, also 04:25), einmal je Tag, im vollen Lauf wie im
/// Ereignissprung.
#[test]
fn wear_per_day_subtracts_in_staggered_slot() {
    let reg = registry();
    for fast in [false, true] {
        let mut sim = bare(&reg, 1);
        sim.spawn_object(ObjectId(21), "radiator", PlaceId(0))
            .unwrap();
        let slot_tick = SimTime::at(0, 4, 25);
        assert_eq!(wear_slot(ObjectId(21)), 5);
        sim.run_until(SimTime::at(0, 4, 0), true);
        sim.run_until(slot_tick, fast);
        assert_eq!(object(&sim, ObjectId(21)).condition_milli, 100_000);
        sim.run_until(slot_tick + 1, fast);
        assert_eq!(object(&sim, ObjectId(21)).condition_milli, 99_400);
        sim.run_until(SimTime::at(1, 4, 25), true);
        assert_eq!(object(&sim, ObjectId(21)).condition_milli, 99_400);
        sim.run_until(SimTime::at(1, 6, 0), fast);
        assert_eq!(object(&sim, ObjectId(21)).condition_milli, 98_800);
    }
    // Die Staffeln decken 04:00 bis 05:15 ab, nur auf dem Raster.
    assert_eq!(daily_wear_slot(SimTime::at(2, 4, 0)), Some(0));
    assert_eq!(daily_wear_slot(SimTime::at(2, 5, 15)), Some(15));
    assert_eq!(daily_wear_slot(SimTime::at(2, 5, 20)), None);
    assert_eq!(daily_wear_slot(SimTime::at(2, 3, 55)), None);
    assert_eq!(daily_wear_slot(SimTime::at(2, 4, 0) + 1), None);
}

/// 13.1 Nr. 1c: Über der Schwelle nie ein Ausfall und kein Zug.
#[test]
fn no_failure_above_threshold() {
    let reg = registry();
    let spec = faucet_spec();
    let mut s = ObjectState::new(
        &reg.objects["faucet"],
        ObjectStart::default(),
        Some(crate::determinism::object_rng(1, ObjectId(9))),
    );
    s.condition_milli = 35_000;
    assert_eq!(failure_ppm(&spec, 35_000), 0);
    for _ in 0..10_000 {
        assert!(!failure_roll_state(&mut s, &spec));
    }
    assert_eq!(s.wear_rng.as_ref().unwrap().get_word_pos(), 0);
    s.condition_milli = 34_999;
    assert_eq!(failure_ppm(&spec, 34_999), 2);
    failure_roll_state(&mut s, &spec);
    assert_eq!(s.wear_rng.as_ref().unwrap().get_word_pos(), 2);
    // Ein kaputtes Objekt würfelt nicht.
    s.set_flag("broken", true);
    s.condition_milli = 0;
    assert!(!failure_roll_state(&mut s, &spec));
    assert_eq!(s.wear_rng.as_ref().unwrap().get_word_pos(), 2);
}

/// 13.1 Nr. 1d: Die Rate folgt `(Schwelle − c) / scale`, ±4σ über 200
/// Seeds × 200 Würfe (deterministisch, die Seeds sind fest).
#[test]
fn failure_rate_matches_formula_across_seeds() {
    let spec = faucet_spec();
    let count = |condition_milli: u32| {
        let mut hits = 0u32;
        for seed in 0..200u64 {
            let mut rng = crate::determinism::object_rng(seed, ObjectId(77));
            for _ in 0..200 {
                hits += u32::from(failure_roll(&mut rng, &spec, condition_milli));
            }
        }
        hits
    };
    // c = 25: p = 10 / 400 = 2,5 %, erwartet 1000, σ ≈ 31.
    assert_eq!(failure_ppm(&spec, 25_000), 25_000);
    let hits = count(25_000);
    assert!((876..=1124).contains(&hits), "{hits}");
    // c = 0: p = 35 / 400 = 8,75 %, erwartet 3500, σ ≈ 56,5.
    assert_eq!(failure_ppm(&spec, 0), 87_500);
    let hits = count(0);
    assert!((3274..=3726).contains(&hits), "{hits}");
}

/// 13.1 Nr. 1e: Ein aktives Objekt (Herd) unter der Schwelle fällt ohne
/// Nutzung nie aus und zieht nicht; das passive (Heizung) würfelt einmal je
/// Tag in seiner Staffel. Spielerwohnung, dort benutzt niemand etwas.
#[test]
fn passive_object_rolls_daily_active_only_on_use() {
    let reg = registry();
    let mut sim = mini(&reg);
    let stove = object_id("mini", "a_flat_2_stove");
    let radiator = object_id("mini", "a_flat_2_radiator");
    sim.set_object_condition_for_test(stove, 0);
    sim.set_object_condition_for_test(radiator, 0);
    let slot = wear_slot(radiator) as u64;
    let rolled_at = SimTime::at(0, 4, 0) + slot * SimTime::NEEDS_PERIOD;
    sim.run_until(rolled_at, true);
    let pos = |sim: &Sim, id| object(sim, id).wear_rng.as_ref().unwrap().get_word_pos();
    assert_eq!(pos(&sim, radiator), 0);
    sim.run_until(rolled_at + 1, true);
    assert_eq!(pos(&sim, radiator), 2, "ein Wurf in der Staffel");
    sim.run_until(SimTime::at(1, 3, 59), true);
    assert_eq!(pos(&sim, radiator), 2, "kein Wurf außerhalb der Staffel");
    sim.run_until(SimTime::at(3, 0, 0), true);
    let broken = object(&sim, radiator).flag("broken");
    assert!(broken || pos(&sim, radiator) == 6, "drei Tage, drei Würfe");
    assert_eq!(pos(&sim, stove), 0);
    assert!(!object(&sim, stove).flag("broken"));
    assert_eq!(object(&sim, stove).condition_milli, 0);
}

/// Registry, in der jeder Wasserhahn unter der Schwelle sicher ausfällt
/// (`failure_scale` 1: 1000 ppm je Tausendstel unter der Schwelle).
fn certain_faucet_failure() -> Registry {
    let mut reg = registry();
    reg.objects.get_mut("faucet").unwrap().wear.failure_scale = 1.0;
    reg
}

/// 13.1 Nr. 2a: Ausfall nach Nutzung. Das Flag steht im Abschlusstick, der
/// Defekt hat die Herkunft `Use`, die nächste Nutzung scheitert am Vertrag.
#[test]
fn failure_blocks_further_use() {
    let reg = certain_faucet_failure();
    let mut sim = bare(&reg, 1);
    let first = sim.spawn_agent(AgentId(1));
    let second = sim.spawn_agent(AgentId(2));
    let faucet = sim
        .spawn_object(ObjectId(21), "faucet", PlaceId(0))
        .unwrap();
    sim.set_object_condition_for_test(ObjectId(21), 1_000);
    let ctx = InteractionContext::npc(true, false);
    let end = sim
        .start_interaction_with_duration(first, faucet, "faucet.drink", ctx, Some(10))
        .unwrap();
    sim.run_until(end + 1, false);
    assert!(object(&sim, ObjectId(21)).flag("broken"));
    let defect = sim.defects().open_at(ObjectId(21)).unwrap().clone();
    assert_eq!(defect.origin, FailureOrigin::Use);
    assert_eq!(defect.failed_at, end);
    assert_eq!(defect.owner, Some(AccountId::owner("test", "landlord")));
    assert_eq!(defect.unit, None, "Ort ohne Viertel");
    assert_eq!(sim.defects().counters.failures["faucet"], 1);
    assert_eq!(
        sim.start_interaction(second, faucet, "faucet.drink", ctx),
        Err(crate::objects::InteractionError::ConditionFailed(
            city_core::rules::Condition::NotObjectFlag("broken".into())
        ))
    );
    let events = sim.drain_maintenance_events();
    assert_eq!(
        events,
        [MaintenanceEvent {
            at: end,
            kind: MaintenanceEventKind::Failed {
                object: ObjectId(21),
                defect: defect.id,
                origin: FailureOrigin::Use,
            },
        }]
    );
}

/// 13.2: Startausfall läuft über denselben Weg wie ein Ausfall im Lauf,
/// genau einmal; `failed_at` ist der Start, die Wohnung eines Haushalts
/// steht im Index der ungemeldeten Defekte. Eine Kopie des Viertels erbt
/// die Überschreibung und hat einen eigenen Defekt.
#[test]
fn start_broken_registers_defect_once() {
    let mut reg = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.copies = 2;
    scenario.objects.insert(
        "a_flat_1_faucet".into(),
        ObjectOverride {
            condition: None,
            broken: Some(true),
        },
    );
    scenario.apply(&mut reg).unwrap();
    let mut sim = Sim::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    sim.populate_district(&reg, "mini_2").unwrap();
    let id = object_id("mini", "a_flat_1_faucet");
    let copy = object_id("mini_2", "a_flat_1_faucet");
    let defects = sim.defects();
    assert_eq!(defects.open.len(), 2);
    assert_eq!(defects.next_id, 2);
    let d = defects.open_at(id).unwrap();
    assert_eq!(
        (d.origin, d.failed_at, d.unit.as_ref().map(|u| u.0.as_str())),
        (FailureOrigin::Start, SimTime(0), Some("mini/a_flat_1"))
    );
    assert_eq!(d.owner, Some(AccountId::owner("mini", "landlord_a")));
    let c = defects.open_at(copy).unwrap();
    assert_eq!(c.unit.as_ref().unwrap().0, "mini_2/a_flat_1");
    assert_eq!(c.owner, Some(AccountId::owner("mini_2", "landlord_a")));
    let units = sim.world().resource::<UnitIndex>();
    let nr = units.unit_of(d.place).unwrap();
    assert_eq!(defects.unreported[&nr], BTreeSet::from([d.id]));
    assert_eq!(defects.counters.failures["kitchen_sink"], 2);
    // Ein zweiter Ausfall desselben Objekts legt nichts an.
    assert!(!sim.fail_object_for_test(id));
    assert_eq!(sim.defects().open.len(), 2);
    assert!(state(&sim, "a_flat_1_faucet").flag("broken"));
}

/// 13.2, O19: Objekte der Stadt verschleißen, fallen aber nie aus.
#[test]
fn city_objects_never_fail() {
    let reg = registry();
    let mut sim = mini(&reg);
    let id = object_id("mini", "shelter_faucet");
    let spec = faucet_spec();
    sim.set_object_condition_for_test(id, 0);
    let entity = sim.world().resource::<ObjectIndex>().0[&id];
    let mut s = sim.world_mut().get_mut::<ObjectState>(entity).unwrap();
    assert!(s.wear_rng.is_none());
    for _ in 0..10_000 {
        assert!(!failure_roll_state(&mut s, &spec));
    }
    s.condition_milli = 50_000;
    sim.run_until(SimTime::at(1, 6, 0), true);
    let s = state(&sim, "shelter_faucet");
    assert!(!s.flag("broken"));
    assert!(s.condition_milli < 50_000, "verschleißt weiter");
    assert!(sim.defects().open.is_empty());
}

/// 13.2 (B1), Schritt 1: Außerhalb des 5-Minuten-Rasters gibt es keinen
/// Tagesverschleiß, auch nicht in seinem Fenster. Die Schritte 3–5 prüft
/// `craft::tests::maintenance_tick_steps_only_on_grid`.
#[test]
fn daily_wear_runs_only_on_grid() {
    let reg = registry();
    let mut sim = bare(&reg, 1);
    sim.spawn_object(ObjectId(16), "radiator", PlaceId(0))
        .unwrap();
    let world = sim.world_mut();
    for tick in [SimTime::at(0, 4, 0) + 1, SimTime::at(0, 4, 2)] {
        world.resource_mut::<Clock>().now = tick;
        maintenance_tick(world);
        let e = world.resource::<ObjectIndex>().0[&ObjectId(16)];
        assert_eq!(
            world.get::<ObjectState>(e).unwrap().condition_milli,
            100_000
        );
    }
    world.resource_mut::<Clock>().now = SimTime::at(0, 4, 0);
    maintenance_tick(world);
    let e = world.resource::<ObjectIndex>().0[&ObjectId(16)];
    assert_eq!(world.get::<ObjectState>(e).unwrap().condition_milli, 99_400);
}

/// 13.2: Behobene Defekte bleiben `retain_closed_days` (14) und fallen dann
/// beim Takt um 04:00 heraus; die Zähler bleiben. „Anders heil“ über das
/// Flag schließt den Defekt.
#[test]
fn closed_defects_pruned_after_retention() {
    let reg = registry();
    let mut sim = bare(&reg, 1);
    sim.spawn_object(ObjectId(21), "faucet", PlaceId(0))
        .unwrap();
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert!(sim.fail_object_for_test(ObjectId(21)));
    sim.run_until(SimTime::at(0, 2, 0), true);
    assert!(sim.set_object_flag(ObjectId(21), "broken", false));
    let defects = sim.defects();
    assert!(defects.open.is_empty() && defects.by_object.is_empty());
    let closed = &defects.closed[&DefectId(0)];
    assert_eq!(
        (closed.origin, closed.failed_at, closed.fixed_at),
        (
            FailureOrigin::Test,
            SimTime::at(0, 1, 0),
            Some(SimTime::at(0, 2, 0))
        )
    );
    assert_eq!(defects.counters.fixes["faucet"], 1);
    sim.run_until(SimTime::at(14, 4, 0), true);
    assert_eq!(sim.defects().closed.len(), 1, "noch keine 14 Tage um 04:00");
    sim.run_until(SimTime::at(14, 4, 0) + 1, true);
    assert!(sim.defects().closed.is_empty());
    assert_eq!(sim.defects().counters.failures["faucet"], 1);
    assert_eq!(sim.defects().counters.fixes["faucet"], 1);
    // Ein neuer Ausfall bekommt die nächste ID.
    assert!(sim.fail_object_for_test(ObjectId(21)));
    assert_eq!(sim.defects().open_at(ObjectId(21)).unwrap().id, DefectId(1));
}

/// Offene vor behobenen Defekten, nur die der Einheit; Defekte ohne Einheit
/// gehören zu keiner.
#[test]
fn defects_of_unit_lists_open_then_closed() {
    let reg = registry();
    let mut sim = mini(&reg);
    let [first, second, other] =
        ["c_flat_1_faucet", "c_flat_1_stove", "c_flat_2_faucet"].map(|key| object_id("mini", key));
    for object in [first, second, other] {
        assert!(sim.fail_object_for_test(object));
    }
    assert!(sim.set_object_flag(first, "broken", false));
    // Ein Defekt ohne Einheit, wie an einem Objekt auf der Straße.
    let mut defects = sim.defects().clone();
    let mut street = defects.open_at(other).unwrap().clone();
    street.id = DefectId(99);
    street.unit = None;
    defects.open.insert(street.id, street);

    let of = |unit: &str| -> Vec<(ObjectId, bool)> {
        defects
            .of_unit(&UnitKey(unit.into()))
            .map(|d| (d.object, d.fixed_at.is_some()))
            .collect()
    };
    assert_eq!(of("mini/c_flat_1"), [(second, false), (first, true)]);
    assert_eq!(of("mini/c_flat_2"), [(other, false)]);
    assert!(of("mini/a_flat_1").is_empty());
    assert!(of("c_flat_1").is_empty(), "Schlüssel ohne Viertel");
}

/// 13.2: Die Zeitleiste ist auf 4096 Einträge gekappt, die ältesten fallen
/// heraus.
#[test]
fn maintenance_events_are_capped() {
    let mut events = MaintenanceEvents::default();
    for i in 0..=MAINTENANCE_EVENTS_CAP as u32 {
        events.push(
            SimTime(u64::from(i)),
            MaintenanceEventKind::Failed {
                object: ObjectId(i),
                defect: DefectId(i),
                origin: FailureOrigin::Test,
            },
        );
    }
    assert_eq!(events.0.len(), MAINTENANCE_EVENTS_CAP);
    assert_eq!(events.0.front().unwrap().at, SimTime(1));
}

/// 13.2: Einheiten und Staffeln aus dem Viertel. Räume einer Wohnung teilen
/// die Nummer; Melder gibt es in NPC-Wohnungen und Betrieben, nicht in der
/// Spielerwohnung. Jedes Objekt mit Verschleiß steht in seiner Staffel.
#[test]
fn unit_index_and_wear_slots_from_district() {
    let reg = registry();
    let mut sim = mini(&reg);
    let place = |key: &str| reg.place_id("mini", key).unwrap();
    let units = sim.world().resource::<UnitIndex>().clone();
    let a1 = units.unit_of(place("a_flat_1_living")).unwrap();
    assert_eq!(units.unit_of(place("a_flat_1_bedroom")), Some(a1));
    assert_eq!(units.key(a1).unwrap().0, "mini/a_flat_1");
    let a2 = units.unit_of(place("a_flat_2_room")).unwrap();
    let bakery = units.unit_of(place("bakery_shop")).unwrap();
    assert!(units.with_reporter.contains(&a1));
    assert!(!units.with_reporter.contains(&a2), "Spielerwohnung");
    assert!(units.with_reporter.contains(&bakery), "Personal");
    assert_eq!(
        units.with_reporter,
        units_with_reporter(sim.world_mut()),
        "Neubau aus dem Zustand"
    );
    let slots = sim.world().resource::<WearSlots>().clone();
    let catalog = sim.world().resource::<WearCatalog>().clone();
    let mut q = sim.world_mut().query::<&SmartObject>();
    let mut expected = WearSlots::default();
    for o in q.iter(sim.world()) {
        if catalog.0.contains_key(&o.type_id) {
            expected.insert(o.id);
        }
    }
    assert_eq!(slots, expected);
    assert!(slots.0.iter().map(Vec::len).sum::<usize>() > 50);
}

/// Mini mit sicheren Ausfällen: Heizungen und Wasserhähne mit
/// `failure_scale` 1 und Zustand 0, Herde mit Zustand 0 (10 % je Nutzung).
fn failing_mini(seed: u64) -> Sim {
    let mut reg = certain_faucet_failure();
    reg.objects.get_mut("radiator").unwrap().wear.failure_scale = 1.0;
    let mut sim = Sim::new(seed, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let ids: Vec<ObjectId> = {
        let mut q = sim.world_mut().query::<&SmartObject>();
        let mut ids: Vec<_> = q
            .iter(sim.world())
            .filter(|o| ["radiator", "faucet", "stove"].contains(&o.type_id.as_str()))
            .map(|o| o.id)
            .collect();
        ids.sort_unstable();
        ids
    };
    for id in ids {
        sim.set_object_condition_for_test(id, 0);
    }
    sim
}

/// 13.1 Nr. 8b und 13.2 `indexes_match_rebuild`: Tagesverschleiß, Ausfälle
/// nach Nutzung und im Tagestakt, ein Testausfall außerhalb des Rasters und
/// die Meldungen ergeben im vollen Lauf und im Ereignissprung denselben
/// Zustand, Stunde für Stunde von Tag 0 03:50 bis Tag 1 06:00 (zwei Fenster
/// des Tagesverschleißes); die abgeleiteten Indizes sind danach gleich ihrem
/// Neubau.
#[test]
fn daily_wear_and_failures_fast_path_matches_full_run() {
    let off_grid = SimTime::at(0, 5, 2) + 61;
    let bed = object_id("mini", "b_flat_5_bed_1");
    let mut runs = [failing_mini(3), failing_mini(3)];
    for sim in &mut runs {
        sim.run_until(SimTime::at(0, 3, 50), true);
    }
    let mut checkpoints = vec![off_grid];
    // Über zwei Fenster des Tagesverschleißes (Tag 0 und Tag 1, 04:00–05:15)
    // und den Tageswechsel.
    checkpoints.extend((4..24).map(|h| SimTime::at(0, h, 0)));
    checkpoints.extend((0..=6).map(|h| SimTime::at(1, h, 0)));
    checkpoints.sort_unstable();
    let mut saw_unreported = false;
    for &t in &checkpoints {
        for (i, sim) in runs.iter_mut().enumerate() {
            sim.run_until(t, i == 1);
            if t == off_grid {
                assert!(sim.fail_object_for_test(bed));
            }
            // Indizes = Neubau aus dem gehashten Zustand.
            let units = sim.world().resource::<UnitIndex>().clone();
            let defects = sim.defects();
            let (by_object, unreported) = defects.rebuilt_indexes(&units);
            assert_eq!(defects.by_object, by_object, "{t:?}");
            assert_eq!(defects.unreported, unreported, "{t:?}");
            saw_unreported |= !unreported.is_empty();
            assert_eq!(units.with_reporter, units_with_reporter(sim.world_mut()));
        }
        let [full, fast] = &mut runs;
        assert_eq!(full.defects(), fast.defects(), "{t:?}");
        assert_eq!(full.state_hash(), fast.state_hash(), "{t:?}");
    }
    assert!(saw_unreported);
    let [full, fast] = &mut runs;
    let events = full.drain_maintenance_events();
    assert_eq!(events, fast.drain_maintenance_events());
    let origins: Vec<FailureOrigin> = events
        .iter()
        .filter_map(|e| match e.kind {
            MaintenanceEventKind::Failed { origin, .. } => Some(origin),
            _ => None,
        })
        .collect();
    // Gemeldet wird bei der Aktionswahl, in beiden Läufen im selben Tick.
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, MaintenanceEventKind::Reported { .. })),
        "keine Meldung"
    );
    for origin in [FailureOrigin::Use, FailureOrigin::Day, FailureOrigin::Test] {
        assert!(origins.contains(&origin), "{origin:?} fehlt: {origins:?}");
    }
    let test_event = events
        .iter()
        .find(|e| matches!(e.kind, MaintenanceEventKind::Failed { object, .. } if object == bed))
        .unwrap();
    assert_eq!(test_event.at, off_grid);
}

// ---------------------------------------------------------------------------
// Mängelmeldung und Eigentümer-Politik (Commit 4)
// ---------------------------------------------------------------------------

/// Haushalt der Wohnung `unit` in `mini` mit seinen Mitgliedern.
fn household_of(sim: &Sim, unit: &str) -> (city_core::HouseholdId, Vec<AgentId>) {
    let hh = sim
        .world()
        .resource::<crate::population::Households>()
        .0
        .values()
        .find(|h| h.district == "mini" && h.unit == unit)
        .unwrap_or_else(|| panic!("{unit}"));
    (hh.id, hh.members.clone())
}

fn entity_of(sim: &Sim, id: AgentId) -> Entity {
    sim.world().resource::<crate::scheduler::AgentIndex>().0[&id]
}

fn report_of(sim: &Sim, object: ObjectId) -> Option<DefectReport> {
    sim.defects().open_at(object)?.report.clone()
}

/// 13.2 `report_by_household_member_on_first_pick` und
/// `deadline_rounded_to_grid`: Ein Ausfall nachts außerhalb des Rasters wird
/// bei der ersten Aktionswahl eines Mitglieds gemeldet, mit Haushalt und
/// Frist `ceil5(Meldung + 20 h)` (Haus A sparsam). Eine Behebung danach
/// zählt die Reaktionszeit.
#[test]
fn report_by_household_member_on_first_pick() {
    let reg = registry();
    let mut sim = mini(&reg);
    let faucet = object_id("mini", "a_flat_1_faucet");
    let (hh, members) = household_of(&sim, "a_flat_1");
    let failed_at = SimTime::at(0, 1, 0) + 7;
    sim.run_until(failed_at, true);
    assert!(sim.fail_object_for_test(faucet));
    sim.set_decision_logging(true);
    // Seit dem Handwerker in `mini` (Commit 6a) repariert er nach der Frist;
    // geprüft wird bis zur Meldung, die Behebung unten liegt vor der Frist.
    while report_of(&sim, faucet).is_none() && sim.now() < SimTime::at(0, 12, 0) {
        sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
    }
    let report = report_of(&sim, faucet).expect("gemeldet");
    assert!(members.contains(&report.reporter), "{report:?}");
    // Erste Aktionswahl eines Mitglieds nach dem Ausfall; wählen mehrere im
    // selben Tick, meldet das mit der kleinsten `AgentId`.
    let picks: Vec<(SimTime, AgentId)> = members
        .iter()
        .flat_map(|&id| {
            let log = sim.decision_log(entity_of(&sim, id)).unwrap();
            log.entries
                .iter()
                .filter(|d| d.at > failed_at && d.at <= report.reported_at)
                .map(move |d| (d.at, id))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        picks.iter().min(),
        Some(&(report.reported_at, report.reporter))
    );
    assert!(
        picks.iter().all(|&(at, _)| at == report.reported_at),
        "{picks:?}"
    );
    assert_eq!(report.household, Some(hh));
    assert!(report.reported_at > failed_at);
    let deadline = report.deadline.unwrap();
    assert_eq!(
        deadline,
        ceil_to_grid(report.reported_at + 20 * SimTime::TICKS_PER_HOUR)
    );
    assert!(deadline.is_aligned(SimTime::NEEDS_PERIOD));
    let defects = sim.defects();
    assert!(defects.unreported.is_empty());
    assert_eq!(defects.counters.reports["kitchen_sink"], 1);
    let events = sim.drain_maintenance_events();
    let reported: Vec<_> = events
        .iter()
        .filter(|e| matches!(e.kind, MaintenanceEventKind::Reported { .. }))
        .collect();
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].at, report.reported_at);
    assert_eq!(
        reported[0].kind,
        MaintenanceEventKind::Reported {
            defect: DefectId(0),
            reporter: report.reporter,
            urgent: true,
        }
    );
    // Anders heil: Behebung mit Reaktionszeit Meldung → Behebung, eine
    // Stunde vor der Frist, also ohne Auftrag.
    let fixed = SimTime::from_ticks(deadline.ticks() - SimTime::TICKS_PER_HOUR);
    sim.run_until(fixed, true);
    assert!(sim.craft_jobs().active.is_empty());
    assert!(sim.defects().open_at(faucet).is_some());
    sim.set_object_flag(faucet, "broken", false);
    let counters = &sim.defects().counters;
    assert_eq!(counters.reported_fixes["kitchen_sink"], 1);
    let ticks = fixed.ticks() - report.reported_at.ticks();
    assert_eq!(counters.reaction_ticks["kitchen_sink"], ticks);
    assert_eq!(counters.reaction_max_ticks["kitchen_sink"], ticks);
}

/// 13.2 (4.1): Wer nicht in der Wohnung wohnt, meldet dort nicht; ein
/// Mitglied meldet alle ungemeldeten Defekte der Einheit, in ID-Reihenfolge.
/// Das Bett im Schlafzimmer gehört zur selben Einheit und ist nicht dringend.
#[test]
fn only_members_or_staff_report() {
    let reg = registry();
    let mut sim = mini(&reg);
    let faucet = object_id("mini", "a_flat_1_faucet");
    let bed = object_id("mini", "a_flat_1_bed_1");
    assert!(sim.fail_object_for_test(faucet));
    assert!(sim.fail_object_for_test(bed));
    let living = reg.place_id("mini", "a_flat_1_living").unwrap();
    let (_, strangers) = household_of(&sim, "a_flat_3");
    let (hh, members) = household_of(&sim, "a_flat_1");
    let now = sim.now();
    let stranger = entity_of(&sim, strangers[0]);
    sim.world_mut()
        .entity_mut(stranger)
        .insert(crate::ai::Location { place: living });
    report_on_pick(sim.world_mut(), strangers[0], stranger, now);
    assert!(report_of(&sim, faucet).is_none());
    let member = entity_of(&sim, members[0]);
    report_on_pick(sim.world_mut(), members[0], member, now);
    for object in [faucet, bed] {
        let r = report_of(&sim, object).unwrap();
        assert_eq!((r.reporter, r.household), (members[0], Some(hh)));
    }
    let urgent: Vec<bool> = sim
        .drain_maintenance_events()
        .into_iter()
        .filter_map(|e| match e.kind {
            MaintenanceEventKind::Reported { urgent, .. } => Some(urgent),
            _ => None,
        })
        .collect();
    assert_eq!(urgent, [true, false], "Hahn dringend, Bett nicht");
}

/// 13.2 `report_by_staff_at_workplace`: Der Wasserhahn im Personalraum der
/// Bäckerei wird von Personal gemeldet, an `bakery_owner` (Standard
/// „normal“, 8 h).
#[test]
fn report_by_staff_at_workplace() {
    let reg = registry();
    let mut sim = mini(&reg);
    let faucet = object_id("mini", "bakery_staff_faucet");
    sim.run_until(SimTime::at(0, 3, 0), true);
    assert!(sim.fail_object_for_test(faucet));
    assert_eq!(
        sim.defects().open_at(faucet).unwrap().owner,
        Some(AccountId::owner("mini", "bakery_owner"))
    );
    // Bis zur Meldung; danach vergibt die Eigentümer-Regel an den Handwerker
    // in `mini` (Commit 6a), und der Defekt wäre bis 20:00 behoben.
    while report_of(&sim, faucet).is_none() && sim.now() < SimTime::at(0, 20, 0) {
        sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
    }
    let report = report_of(&sim, faucet).expect("gemeldet");
    assert_eq!(report.household, None, "Personal");
    let reporter = entity_of(&sim, report.reporter);
    assert!(sim.world().get::<crate::day_plan::Role>(reporter).is_some());
    assert_eq!(
        report.deadline,
        Some(ceil_to_grid(
            report.reported_at + 8 * SimTime::TICKS_PER_HOUR
        ))
    );
    // Seit Commit 6a: Nach der Frist repariert der Handwerker aus `a_flat_5`
    // noch am selben Tag.
    sim.run_until(SimTime::at(0, 20, 0), true);
    let craftsman = sim
        .world()
        .resource::<crate::craft::CraftCatalog>()
        .staff_of("mini")[0];
    assert!(
        sim.drain_maintenance_events().iter().any(|e| matches!(
            e.kind,
            MaintenanceEventKind::Repaired { object, agent, .. }
                if object == faucet && agent == craftsman
        ) && e.at > report.deadline.unwrap()),
        "repariert"
    );
    assert!(sim.defects().open_at(faucet).is_none());
    // Issue #189: Die Freigabe endet mit dem Auftrag, und der Personalraum
    // liegt hinter der Backstube (beide `StaffOnly`). Er kommt trotzdem hinaus.
    sim.run_until(SimTime::at(1, 4, 0), true);
    let staff_room = reg.place_id("mini", "bakery_staff_room").unwrap();
    let bakery = sim
        .world()
        .resource::<crate::ai::PlaceIndex>()
        .places_in_unit(staff_room);
    let here = sim
        .world()
        .get::<crate::ai::Location>(entity_of(&sim, craftsman))
        .unwrap()
        .place;
    assert!(
        bakery.contains(&staff_room) && !bakery.contains(&here),
        "Handwerker sitzt in der Bäckerei fest"
    );
}

/// 13.2 `player_flat_stays_unreported`: In der Spielerwohnung meldet
/// niemand; der Defekt bleibt offen und außerhalb des Index.
#[test]
fn player_flat_stays_unreported() {
    let reg = registry();
    let mut sim = mini(&reg);
    let faucet = object_id("mini", "a_flat_2_faucet");
    assert!(sim.fail_object_for_test(faucet));
    assert!(sim.defects().unreported.is_empty());
    sim.run_until(SimTime::at(1, 12, 0), true);
    let d = sim.defects().open_at(faucet).unwrap();
    assert!(d.report.is_none());
    assert_eq!(d.unit.as_ref().unwrap().0, "mini/a_flat_2");
    assert!(sim.defects().counters.reports.is_empty());
}

/// 5.1, O3: Politik je Eigentümerkonto aus `balance.ron`; die Stadt hat
/// keine. Eine Szenario-Überschreibung auf „nie“ meldet ohne Frist.
#[test]
fn owner_policies_and_never() {
    let reg = registry();
    let sim = mini(&reg);
    let policies = sim.world().resource::<OwnerPolicies>();
    let hours = |owner: &str| {
        policies
            .of(&AccountId::owner("mini", owner))
            .reaction
            .map(|t| t / SimTime::TICKS_PER_HOUR)
    };
    assert_eq!(hours("landlord_a"), Some(20));
    assert_eq!(hours("landlord_b"), Some(8));
    assert_eq!(hours("landlord_c"), Some(20));
    assert_eq!(hours("bakery_owner"), Some(8));
    assert!(
        !policies
            .by_owner
            .contains_key(&AccountId::owner("mini", "city"))
    );

    let mut reg = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.owners.insert("landlord_a".into(), "nie".into());
    scenario.apply(&mut reg).unwrap();
    let mut sim = mini(&reg);
    let faucet = object_id("mini", "a_flat_1_faucet");
    let (_, members) = household_of(&sim, "a_flat_1");
    assert!(sim.fail_object_for_test(faucet));
    let member = entity_of(&sim, members[0]);
    let now = sim.now();
    report_on_pick(sim.world_mut(), members[0], member, now);
    let report = report_of(&sim, faucet).unwrap();
    assert_eq!(report.deadline, None);
}

/// 13.2 `policy_never_keeps_defect_open`: Mit „nie“ für `landlord_a` bleibt
/// ein Ausfall in `a_flat_1` sieben Tage offen: gemeldet, ohne Frist, ohne
/// Auftrag, ohne Buchung, obwohl in `mini` seit Commit 6a ein Handwerker
/// arbeitet. Gegenprobe mit „gewissenhaft“: Am ersten Tag wird vergeben und
/// repariert.
#[test]
fn policy_never_keeps_defect_open() {
    let faucet = object_id("mini", "a_flat_1_faucet");
    let owner = AccountId::owner("mini", "landlord_a");
    let world = |policy: &str| {
        let mut reg = registry();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 7);
        scenario.owners.insert("landlord_a".into(), policy.into());
        scenario.apply(&mut reg).unwrap();
        let mut sim = mini(&reg);
        assert_eq!(
            sim.world()
                .resource::<crate::craft::CraftCatalog>()
                .staff_of("mini")
                .len(),
            1
        );
        assert!(sim.fail_object_for_test(faucet));
        sim
    };
    let ordered = |events: &[MaintenanceEvent]| {
        events.iter().any(|e| {
            matches!(
                e.kind,
                MaintenanceEventKind::Ordered { .. }
                    | MaintenanceEventKind::Assigned { .. }
                    | MaintenanceEventKind::Repaired { .. }
            )
        })
    };

    // Gegenprobe: gewissenhaft (2 h) vergibt und repariert am Montag.
    let mut control = world("gewissenhaft");
    control.run_until(SimTime::at(1, 0, 0), true);
    let events = control.drain_maintenance_events();
    assert!(
        events.iter().any(
            |e| matches!(e.kind, MaintenanceEventKind::Repaired { object, .. } if object == faucet)
        ),
        "{events:?}"
    );

    let mut sim = world("nie");
    let start = sim.ledger().balance(&owner).unwrap();
    let mut events = Vec::new();
    for day in 1..=7 {
        sim.run_until(SimTime::at(day, 0, 0), true);
        events.extend(sim.drain_maintenance_events());
        assert!(!ordered(&events), "Tag {day}: {events:?}");
    }
    let defect = sim.defects().open_at(faucet).expect("offen nach 7 Tagen");
    let report = defect.report.as_ref().expect("gemeldet");
    assert_eq!(report.deadline, None);
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, MaintenanceEventKind::Reported { .. }))
    );
    assert!(sim.craft_jobs().active.is_empty());
    assert_eq!(sim.craft_jobs().counters, Default::default());
    assert_eq!(sim.ledger().balance(&owner).unwrap(), start);
    assert!(is_broken_at(&sim, faucet));
}

fn is_broken_at(sim: &SimWorld, object: ObjectId) -> bool {
    let entity = sim.world().resource::<ObjectIndex>().0[&object];
    crate::household::is_broken(sim.world().get::<ObjectState>(entity).unwrap())
}

/// 4.2, 10.2: Fristen liegen auf dem 5-Minuten-Raster.
#[test]
fn deadline_rounded_to_grid() {
    let grid = SimTime::NEEDS_PERIOD;
    assert_eq!(ceil_to_grid(SimTime(0)), SimTime(0));
    assert_eq!(ceil_to_grid(SimTime(1)), SimTime(grid));
    assert_eq!(ceil_to_grid(SimTime(grid)), SimTime(grid));
    assert_eq!(ceil_to_grid(SimTime(grid + 1)), SimTime(2 * grid));
}

/// Entwurf 3.3: Ein passives Objekt (Heizung) würfelt nicht nach einer
/// Nutzung, auch unter der Schwelle; nur im Tagestakt.
#[test]
fn passive_object_does_not_roll_on_use() {
    use city_content::{
        Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, Interruptibility,
    };
    let mut reg = registry();
    reg.insert_interaction(Interaction {
        id: "test.touch_radiator".into(),
        name: "Heizung anfassen".into(),
        tags: vec!["test".into()],
        actors: vec![Actor {
            slot: "work".into(),
            or_slots: Vec::new(),
            animation: "test".into(),
        }],
        conditions: Vec::new(),
        duration: DurationSpec::Fixed(GameDuration::Minutes(1)),
        modes: vec![ExecutionMode::Npc],
        interruptible: Interruptibility::Priority(50),
        effects: Vec::new(),
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    })
    .unwrap();
    reg.objects
        .get_mut("radiator")
        .unwrap()
        .interactions
        .push("test.touch_radiator".into());
    let mut sim = bare(&reg, 1);
    let agent = sim.spawn_agent(AgentId(1));
    let radiator = sim
        .spawn_object(ObjectId(21), "radiator", PlaceId(0))
        .unwrap();
    sim.set_object_condition_for_test(ObjectId(21), 0);
    let end = sim
        .start_interaction_with_duration(
            agent,
            radiator,
            "test.touch_radiator",
            InteractionContext::npc(true, false),
            Some(10),
        )
        .unwrap();
    sim.run_until(end + 1, false);
    let s = object(&sim, ObjectId(21));
    assert_eq!(s.wear_rng.as_ref().unwrap().get_word_pos(), 0);
    assert!(!s.flag("broken"));
}

/// 13.2 `indexes_match_rebuild` (M7) für `UnitIndex` über zwei Viertel, in
/// umgekehrter Reihenfolge bevölkert: Jeder Ort mit Einheit steht mit dem
/// Schlüssel `<viertel>/<einheit>` im Index, sonst keiner; die Schlüssel sind
/// eindeutig; ein Neubau in derselben Reihenfolge ergibt denselben Index; die
/// Melder-Einheiten gleichen dem Neubau aus dem Zustand nach dem Bevölkern
/// und nach einem Tag. Nach einem Wegzug prüft das
/// `rent::tests::vacated_unit_leaves_reporter_index`.
#[test]
fn unit_index_matches_rebuild() {
    let mut reg = registry();
    let ids = reg.copy_district("mini", 2).unwrap();
    let order: Vec<String> = ids.iter().rev().cloned().collect();
    let mut sim = SimWorld::new(4, &reg);
    for id in &order {
        sim.populate_district(&reg, id).unwrap();
    }
    let units = sim.world().resource::<UnitIndex>().clone();
    let mut expected: BTreeMap<PlaceId, String> = BTreeMap::new();
    for id in &order {
        let layout = reg.district_layout(id).unwrap();
        for &place in layout.place_ids().values() {
            if let Some(unit) = layout.place_meta(place).and_then(|m| m.unit_id.as_ref()) {
                expected.insert(place, format!("{id}/{unit}"));
            }
        }
    }
    assert!(expected.len() > 20);
    let indexed: BTreeMap<PlaceId, String> = units
        .by_place
        .iter()
        .map(|(&p, &nr)| (p, units.key(nr).unwrap().0.clone()))
        .collect();
    assert_eq!(indexed, expected);
    let distinct: BTreeSet<&String> = units.keys.iter().map(|k| &k.0).collect();
    assert_eq!(distinct.len(), units.keys.len(), "Schlüssel eindeutig");
    let mut rebuilt = UnitIndex::default();
    for id in &order {
        rebuilt.add_district(&reg, id);
    }
    assert_eq!(rebuilt.by_place, units.by_place);
    assert_eq!(rebuilt.keys, units.keys);
    assert!(!units.with_reporter.is_empty());
    assert_eq!(units.with_reporter, units_with_reporter(sim.world_mut()));
    sim.run_until(SimTime::at(1, 0, 0), true);
    let after = sim.world().resource::<UnitIndex>().clone();
    assert_eq!(after, units);
    assert_eq!(after.with_reporter, units_with_reporter(sim.world_mut()));
}
