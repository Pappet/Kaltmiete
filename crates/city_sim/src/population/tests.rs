use super::*;
use crate::ai::{Location, Personality};
use crate::day_plan::Role;
use crate::execution::TaskEventKind;
use crate::objects::{ObjectIndex, SmartObject};
use crate::scheduler::AgentIndex;
use crate::test_support::registry;
use crate::world::SimWorld;
use city_content::{DistrictDef, PlacedObjectDef, Registry};
use city_core::SimTime;
use std::path::Path;

fn populated(seed: u64) -> (Registry, SimWorld) {
    let reg = registry();
    let mut sim = SimWorld::new(seed, &reg);
    let summary = sim.populate_district(&reg, "mini").unwrap();
    assert_eq!(
        summary,
        PopulationSummary {
            objects: reg.district_layout("mini").unwrap().placed_objects().len(),
            households: 13,
            residents: 30,
        }
    );
    (reg, sim)
}

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

/// Eine Zeile je Bewohner: ID, Wohnung, Rolle, Name, Geschlecht, Alter.
fn residents(sim: &SimWorld) -> Vec<String> {
    let mut out = Vec::new();
    for hh in sim.world().resource::<Households>().0.values() {
        for &id in &hh.members {
            let e = entity(sim, id);
            let i = sim.world().get::<Identity>(e).unwrap();
            let r = sim.world().get::<Role>(e).unwrap();
            out.push(format!(
                "{} {} {} {} {:?} {}",
                id.raw(),
                hh.unit,
                r.role_id,
                i.full_name(),
                i.gender,
                i.age
            ));
        }
    }
    out
}

/// Abnahme #13: Gleicher Seed ergibt die identische Bewohnerliste.
///
/// Der Snapshot ändert sich gewollt, wenn sich Namenslisten, Altersspannen,
/// die Belegung in `mini.ron` oder das ID-Schema ändern. Dann neu erzeugen und
/// die Änderung im PR begründen.
#[test]
fn same_seed_gives_the_snapshot_resident_list() {
    let expected = [
        "2362577990 c_flat_1 commuter Frank Krüger Male 29",
        "2362576181 c_flat_1 commuter Magdalena Krüger Female 25",
        "2362576864 c_flat_1 unemployed Sandra Krüger Female 31",
        "2559572979 c_flat_2 retiree Helga Jovanović Female 79",
        "2559572228 c_flat_2 unemployed Emre Jovanović Male 62",
        "3070908836 a_flat_5 baker Peter Schwarz Male 42",
        "3070909275 a_flat_5 commuter Elif Schwarz Female 41",
        "3070896962 a_flat_5 unemployed Florian Schwarz Male 25",
        "3070896369 a_flat_5 unemployed Petra Schwarz Female 54",
        "2311341299 a_flat_4 unemployed Jasmin Zimmermann Female 47",
        "3959693304 a_flat_1 commuter Piotr Schulz Male 41",
        "3959691439 a_flat_1 commuter Anna Schulz Female 54",
        "3959691926 a_flat_1 unemployed Irina Schulz Female 39",
        "2384681189 a_flat_6 commuter Amira Ferrari Female 57",
        "2384681782 a_flat_6 retiree Mustafa Ferrari Male 86",
        "2880995250 a_flat_3 retiree Ayşe Richter Female 79",
        "2880994657 a_flat_3 retiree Sofia Richter Female 73",
        "3020307476 b_flat_6 shopkeeper Mustafa Klein Male 61",
        "3020307399 b_flat_6 commuter Günter Klein Male 26",
        "4212149256 b_flat_2 retiree Sebastian Braun Male 74",
        "2431394185 b_flat_5 retiree Ingrid Müller Female 78",
        "2431395542 b_flat_5 retiree Jan Müller Male 80",
        "2629124862 b_flat_4 baker Tobias Becker Male 60",
        "2629127601 b_flat_4 commuter Jürgen Becker Male 26",
        "2629124504 b_flat_4 unemployed Monika Becker Female 63",
        "2337204659 b_flat_3 commuter Karin Şahin Female 32",
        "2337204736 b_flat_3 commuter Jasmin Şahin Female 28",
        "2262010141 b_flat_1 shopkeeper Peter Petrović Male 62",
        "2262005354 b_flat_1 commuter Markus Petrović Male 40",
        "2262006455 b_flat_1 unemployed Marco Petrović Male 34",
    ];
    let (_, a) = populated(1);
    let (_, b) = populated(1);
    assert_eq!(residents(&a), expected);
    assert_eq!(residents(&b), expected);
}

/// Abnahme #13: Ein anderer Seed ergibt andere Bewohner. Wohnungen, Rollen
/// und IDs kommen aus dem Content und bleiben gleich, Namen, Alter und
/// Persönlichkeit nicht.
#[test]
fn other_seed_gives_other_residents() {
    let (_, a) = populated(1);
    let (_, b) = populated(2);
    let people = |sim: &SimWorld| -> Vec<(AgentId, String, u8, Personality)> {
        let ids: Vec<AgentId> = sim
            .world()
            .resource::<Households>()
            .0
            .values()
            .flat_map(|h| h.members.clone())
            .collect();
        ids.into_iter()
            .map(|id| {
                let e = entity(sim, id);
                let i = sim.world().get::<Identity>(e).unwrap();
                (
                    id,
                    i.full_name(),
                    i.age,
                    *sim.world().get::<Personality>(e).unwrap(),
                )
            })
            .collect()
    };
    let (pa, pb) = (people(&a), people(&b));
    let ids = |p: &[(AgentId, String, u8, Personality)]| p.iter().map(|x| x.0).collect::<Vec<_>>();
    assert_eq!(ids(&pa), ids(&pb), "IDs hängen nicht vom Seed ab");
    let differ = |f: fn(&(AgentId, String, u8, Personality)) -> String| {
        pa.iter().zip(&pb).filter(|(x, y)| f(x) != f(y)).count()
    };
    assert!(differ(|p| p.1.clone()) > 20, "Namen");
    assert!(differ(|p| p.2.to_string()) > 20, "Alter");
    assert!(differ(|p| format!("{:?}", p.3)) == 30, "Persönlichkeit");
}

/// Abnahme #13: Jede Wohnung hat die vorgegebene Haushaltsgröße und
/// Rollenmischung; Rollen passen zu den Arbeitsorten.
#[test]
fn households_match_occupancy_and_roles_match_workplaces() {
    let (reg, sim) = populated(3);
    let layout = reg.district_layout("mini").unwrap();
    let households = &sim.world().resource::<Households>().0;
    let mut seen_units = BTreeSet::new();
    for unit in reg
        .district("mini")
        .unwrap()
        .buildings
        .iter()
        .flat_map(|b| &b.units)
    {
        let hh = households.values().find(|h| h.unit == unit.id);
        let Some(Occupancy::Household { members }) = &unit.occupancy else {
            assert!(hh.is_none(), "{}: Haushalt ohne Belegung", unit.id);
            continue;
        };
        let hh = hh.unwrap_or_else(|| panic!("{}: kein Haushalt", unit.id));
        assert!(seen_units.insert(unit.id.clone()));
        assert_eq!(hh.id, household_id("mini", &unit.id));
        let roles: Vec<String> = hh
            .members
            .iter()
            .map(|&id| {
                sim.world()
                    .get::<Role>(entity(&sim, id))
                    .unwrap()
                    .role_id
                    .clone()
            })
            .collect();
        assert_eq!(&roles, members, "{}", unit.id);
        assert_eq!(
            layout.place_meta(hh.home).unwrap().unit_id.as_deref(),
            Some(unit.id.as_str())
        );
        let mut family = BTreeSet::new();
        for &id in &hh.members {
            let e = entity(&sim, id);
            assert_eq!(
                sim.world().get::<HouseholdMember>(e),
                Some(&HouseholdMember(hh.id))
            );
            assert_eq!(sim.world().get::<Location>(e).unwrap().place, hh.home);
            let identity = sim.world().get::<Identity>(e).unwrap();
            family.insert(identity.last_name.clone());
            let role = sim.world().get::<Role>(e).unwrap();
            let def = &reg.roles[&role.role_id];
            let (min, max) = def.age_range;
            assert!((min..=max).contains(&identity.age), "{identity:?}");
            match (&def.workplace_kind, role.workplace) {
                (Some(kind), Some(w)) => assert_eq!(&layout.place_meta(w).unwrap().kind, kind),
                (None, None) => {}
                other => panic!("{}: Arbeitsort passt nicht: {other:?}", role.role_id),
            }
        }
        assert_eq!(family.len(), 1, "{}: ein Familienname je Haushalt", unit.id);
    }
    assert_eq!(seen_units.len(), 13);
    let last_names: BTreeSet<_> = households
        .values()
        .map(|h| {
            sim.world()
                .get::<Identity>(entity(&sim, h.members[0]))
                .unwrap()
                .last_name
                .clone()
        })
        .collect();
    assert_eq!(last_names.len(), 13, "Familiennamen im Viertel eindeutig");
}

/// Möbel stehen mit stabilen IDs an ihrem Ort, auch in Wohnungen ohne Bewohner.
#[test]
fn furniture_is_spawned_with_stable_ids() {
    let (reg, sim) = populated(1);
    let layout = reg.district_layout("mini").unwrap();
    let index = &sim.world().resource::<ObjectIndex>().0;
    for obj in layout.placed_objects() {
        let id = object_id("mini", &obj.key);
        assert!(id.raw() & GENERATED_ID_BIT != 0);
        let e = index[&id];
        let so = sim.world().get::<SmartObject>(e).unwrap();
        assert_eq!(
            (so.type_id.as_str(), so.place),
            (obj.object_type.as_str(), obj.place)
        );
    }
    let bruchbude = layout.place_id("a_flat_2_room").unwrap();
    assert!(
        layout
            .placed_objects()
            .iter()
            .any(|o| o.place == bruchbude && o.object_type == "bed")
    );
}

/// Ein Registry mit dem Content des Repos, aber einem abgewandelten Mini-Viertel.
fn registry_with_mini(edit: impl FnOnce(&mut DistrictDef)) -> Registry {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let base = Registry::load_dir(&root).unwrap();
    let mut reg = Registry::default();
    for n in base.needs.values() {
        reg.insert_need(n.clone()).unwrap();
    }
    for r in base.roles.values() {
        reg.insert_role(r.clone()).unwrap();
    }
    for i in base.interactions.values() {
        reg.insert_interaction(i.clone()).unwrap();
    }
    for o in base.objects.values() {
        reg.insert_object(o.clone()).unwrap();
    }
    reg.names = base.names.clone();
    let mut def = base.district("mini").unwrap().clone();
    edit(&mut def);
    reg.insert_district(def).unwrap();
    reg.validate().unwrap();
    reg
}

fn ids(
    reg: &Registry,
) -> (
    BTreeSet<ObjectId>,
    BTreeSet<AgentId>,
    BTreeMap<AgentId, Identity>,
) {
    let mut sim = SimWorld::new(1, reg);
    sim.populate_district(reg, "mini").unwrap();
    let objects = sim
        .world()
        .resource::<ObjectIndex>()
        .0
        .keys()
        .copied()
        .collect();
    let agents: BTreeSet<AgentId> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    let identities = agents
        .iter()
        .map(|&id| {
            (
                id,
                sim.world()
                    .get::<Identity>(entity(&sim, id))
                    .unwrap()
                    .clone(),
            )
        })
        .collect();
    (objects, agents, identities)
}

/// Notiz 0011: Ein neues Objekt und ein angehängter Bewohner lassen alle
/// anderen IDs und Identitäten unverändert.
#[test]
fn adding_content_keeps_other_ids() {
    let (objects, agents, identities) = ids(&registry_with_mini(|_| {}));
    let edited = registry_with_mini(|def| {
        def.outdoor[0].objects.push(PlacedObjectDef {
            id: "aaa_new_bench".into(),
            object_type: "sofa".into(),
        });
        let unit = def
            .buildings
            .iter_mut()
            .flat_map(|b| &mut b.units)
            .find(|u| u.id == "a_flat_4")
            .unwrap();
        let Some(Occupancy::Household { members }) = &mut unit.occupancy else {
            panic!("a_flat_4 ist bewohnt");
        };
        members.push("retiree".into());
    });
    let (objects2, agents2, identities2) = ids(&edited);
    assert!(objects2.is_superset(&objects));
    assert_eq!(objects2.len(), objects.len() + 1);
    assert!(agents2.is_superset(&agents));
    assert_eq!(agents2.len(), agents.len() + 1);
    for (id, identity) in &identities {
        assert_eq!(&identities2[id], identity, "{id}");
    }
}

/// Fehler lassen die Welt unverändert; ein Viertel wird nur einmal bevölkert.
#[test]
fn errors_leave_the_world_unchanged() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    assert_eq!(
        sim.populate_district(&reg, "nowhere"),
        Err(PopulationError::UnknownDistrict("nowhere".into()))
    );

    // Kollision mit einem schon vergebenen Agenten.
    let taken = resident_id("mini", "b_flat_6", 1);
    sim.spawn_agent(taken);
    let before = sim.state_hash();
    assert!(matches!(
        sim.populate_district(&reg, "mini"),
        Err(PopulationError::IdCollision {
            kind: "Bewohner",
            ..
        })
    ));
    assert_eq!(sim.state_hash(), before);
    assert_eq!(sim.world().resource::<ObjectIndex>().0.len(), 0);

    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    assert_eq!(
        sim.populate_district(&reg, "mini"),
        Err(PopulationError::AlreadyPopulated("mini".into()))
    );

    let mut no_names = registry_with_mini(|_| {});
    no_names.names = None;
    let mut sim = SimWorld::new(1, &no_names);
    assert_eq!(
        sim.populate_district(&no_names, "mini"),
        Err(PopulationError::MissingNames)
    );
}

/// Ortswissen: Wohnung, Arbeitsort und die Läden der eigenen Straße. Die
/// Läden bleiben bekannt, auch wenn `recent` voll läuft.
#[test]
fn residents_know_home_workplace_and_street_shops() {
    let (reg, mut sim) = populated(5);
    let layout = reg.district_layout("mini").unwrap();
    let shops: Vec<PlaceId> = [
        "agency_office",
        "bakery_shop",
        "kiosk_shop",
        "community_hall",
    ]
    .iter()
    .map(|k| layout.place_id(k).unwrap())
    .collect::<BTreeSet<_>>()
    .into_iter()
    .collect();
    let check = |sim: &SimWorld| {
        for &e in sim.world().resource::<AgentIndex>().0.values() {
            let known = sim.world().get::<KnownPlaces>(e).unwrap();
            assert_eq!(known.permanent, shops);
            let home = known.home.unwrap();
            let member = sim.world().get::<HouseholdMember>(e).unwrap();
            assert_eq!(sim.world().resource::<Households>().0[&member.0].home, home);
        }
    };
    check(&sim);
    sim.run_until(SimTime::at(3, 0, 0), true);
    check(&sim);
}

/// Bevölkert: Fast Path und voller Lauf ergeben denselben Zustand.
#[test]
fn populated_world_fast_path_matches_full_run() {
    let (_, mut fast) = populated(9);
    let (_, mut full) = populated(9);
    let target = SimTime::at(0, 12, 0);
    fast.run_until(target, true);
    full.run_until(target, false);
    assert_eq!(fast.state_hash(), full.state_hash());
}

/// Bevölkert: Bäcker, Verkäufer und Pendler arbeiten am ersten Tag.
#[test]
fn residents_go_to_work_on_the_first_day() {
    let (_, mut sim) = populated(1);
    sim.run_until(SimTime::at(0, 18, 0), true);
    let events = sim.drain_task_events();
    let roles: BTreeMap<AgentId, String> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, sim.world().get::<Role>(e).unwrap().role_id.clone()))
        .collect();
    for (role, duty) in [
        ("baker", "oven.bake"),
        ("shopkeeper", "counter.serve"),
        ("commuter", "work.commuter_shift"),
    ] {
        let workers: BTreeSet<AgentId> = events
            .iter()
            .filter(|e| matches!(e.kind, TaskEventKind::Arrived { .. }))
            .filter(|e| e.interaction_id == duty && roles[&e.agent] == role)
            .map(|e| e.agent)
            .collect();
        let expected = roles.values().filter(|r| *r == role).count();
        assert_eq!(workers.len(), expected, "{role} bei {duty}");
    }
}

/// Identität, Haushalt und dauerhaftes Ortswissen gehören zum Zustand.
#[test]
fn identity_household_and_permanent_places_are_hashed() {
    let (_, mut sim) = populated(1);
    let base = sim.state_hash();
    let id = resident_id("mini", "a_flat_1", 0);
    let e = entity(&sim, id);
    let mut changed = Vec::new();

    sim.world_mut().get_mut::<Identity>(e).unwrap().age += 1;
    changed.push(("Identität", sim.state_hash()));
    sim.world_mut().get_mut::<Identity>(e).unwrap().age -= 1;

    let own = *sim.world().get::<HouseholdMember>(e).unwrap();
    sim.world_mut().get_mut::<HouseholdMember>(e).unwrap().0 = household_id("mini", "b_flat_1");
    changed.push(("Haushaltszugehörigkeit", sim.state_hash()));
    *sim.world_mut().get_mut::<HouseholdMember>(e).unwrap() = own;

    let reverse = |sim: &mut SimWorld| {
        sim.world_mut()
            .resource_mut::<Households>()
            .0
            .get_mut(&own.0)
            .unwrap()
            .members
            .reverse();
    };
    reverse(&mut sim);
    changed.push(("Haushalte", sim.state_hash()));
    reverse(&mut sim);

    let removed = sim
        .world_mut()
        .get_mut::<KnownPlaces>(e)
        .unwrap()
        .permanent
        .pop();
    changed.push(("dauerhafte Orte", sim.state_hash()));
    sim.world_mut()
        .get_mut::<KnownPlaces>(e)
        .unwrap()
        .permanent
        .extend(removed);

    assert_eq!(
        sim.state_hash(),
        base,
        "Rücksetzen stellt den Hash wieder her"
    );
    for (what, hash) in changed {
        assert_ne!(hash, base, "{what} fehlt im Hash");
    }
}

/// Die Aktionswahl nutzt das dauerhafte Ortswissen: Eine hungrige Rentnerin,
/// die noch nie in der Bäckerei war, zieht sie in Betracht.
#[test]
fn street_shops_are_candidates_without_a_visit() {
    use crate::test_support::{decide_now, set_needs};
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.set_decision_logging(true);
    // Bevölkert erst um 08:00, damit die Bäckerei offen ist und niemand
    // schon unterwegs war.
    sim.run_until(SimTime::at(0, 8, 0), true);
    sim.populate_district(&reg, "mini").unwrap();
    let e = entity(&sim, resident_id("mini", "a_flat_3", 0));
    assert!(sim.world().get::<KnownPlaces>(e).unwrap().recent.is_empty());
    set_needs(&mut sim, e, &[("hunger", 5.0)]);
    decide_now(&mut sim, e);
    let bakery = reg
        .district_layout("mini")
        .unwrap()
        .place_id("bakery_shop")
        .unwrap();
    let decision = sim.decision_log(e).unwrap().latest().unwrap();
    assert!(
        decision
            .candidates
            .iter()
            .any(|c| c.place == bakery && c.interaction_id == "bakery.breakfast"),
        "{:?}",
        decision
            .candidates
            .iter()
            .map(|c| (&c.interaction_id, c.place))
            .collect::<Vec<_>>()
    );
}

/// Notiz 0011: Ein neuer Haushalt (die Bruchbude wird bewohnt) lässt alle
/// anderen IDs unverändert. Familiennamen dürfen sich dabei verschieben.
#[test]
fn new_household_keeps_other_ids() {
    let (objects, agents, _) = ids(&registry_with_mini(|_| {}));
    let edited = registry_with_mini(|def| {
        let unit = def
            .buildings
            .iter_mut()
            .flat_map(|b| &mut b.units)
            .find(|u| u.id == "a_flat_2")
            .unwrap();
        unit.occupancy = Some(Occupancy::Household {
            members: vec!["unemployed".into()],
        });
    });
    let (objects2, agents2, _) = ids(&edited);
    assert_eq!(objects2, objects);
    assert!(agents2.is_superset(&agents));
    assert_eq!(
        agents2.difference(&agents).copied().collect::<Vec<_>>(),
        [resident_id("mini", "a_flat_2", 0)]
    );
}

/// Ausgezogene Bewohner verschwinden aus ihrem Haushalt; ein leerer Haushalt
/// verschwindet ganz.
#[test]
fn despawn_removes_the_resident_from_the_household() {
    let (_, mut sim) = populated(1);
    let hh = household_id("mini", "b_flat_5");
    let members = sim.world().resource::<Households>().0[&hh].members.clone();
    assert_eq!(members.len(), 2);
    assert!(sim.despawn_agent(members[0]));
    assert_eq!(
        sim.world().resource::<Households>().0[&hh].members,
        [members[1]]
    );
    assert!(sim.despawn_agent(members[1]));
    assert!(!sim.world().resource::<Households>().0.contains_key(&hh));
    assert_eq!(sim.world().resource::<Households>().0.len(), 12);
}

/// Review #29: Familiennamen sind garantiert eindeutig, solange die Liste
/// reicht, auch wenn sie genau so lang ist wie die Zahl der Haushalte.
#[test]
fn family_names_are_unique_while_the_list_suffices() {
    let mut reg = registry_with_mini(|_| {});
    let names = reg.names.as_mut().unwrap();
    names.family.truncate(13);
    for seed in 0..20 {
        let mut sim = SimWorld::new(seed, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        let last_names: BTreeSet<String> = sim
            .world()
            .resource::<Households>()
            .0
            .values()
            .map(|h| {
                let e = entity(&sim, h.members[0]);
                sim.world().get::<Identity>(e).unwrap().last_name.clone()
            })
            .collect();
        assert_eq!(last_names.len(), 13, "Seed {seed}");
    }
}
