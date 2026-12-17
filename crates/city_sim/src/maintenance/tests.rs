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
/// verschleißen nicht, die vier Typen des Issues können ausfallen, die
/// Heizung passiv.
#[test]
fn wear_catalog_converts_profiles_to_milli() {
    let catalog = WearCatalog::from_registry(&registry());
    assert_eq!(
        catalog.0.keys().map(String::as_str).collect::<Vec<_>>(),
        ["bed", "faucet", "radiator", "stove"]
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
        "c_flat_1_radiator",
        "b_flat_5_bed_1",
        "c_flat_2_stove",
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
        "c_flat_1_faucet".into(),
        ObjectOverride {
            condition: Some(34),
            broken: None,
        },
    );
    scenario.objects.insert(
        "c_flat_1_radiator".into(),
        ObjectOverride {
            condition: None,
            broken: Some(true),
        },
    );
    scenario.apply(&mut reg).unwrap();
    let sim = mini(&reg);
    let faucet = state(&sim, "c_flat_1_faucet");
    assert_eq!(faucet.condition_milli, 34_000);
    assert_eq!(faucet.condition(), 34);
    assert!(!faucet.flag("broken"));
    let radiator = state(&sim, "c_flat_1_radiator");
    assert_eq!(radiator.condition(), 100);
    assert!(radiator.flag("broken"));
    assert!(!state(&sim, "c_flat_2_radiator").flag("broken"));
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
