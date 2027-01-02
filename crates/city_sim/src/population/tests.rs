use super::*;
use crate::ai::{DecisionOutcome, Location, Personality};
use crate::day_plan::Role;
use crate::execution::TaskEventKind;
use crate::objects::{ObjectIndex, ObjectsByPlace, SmartObject};
use crate::scheduler::AgentIndex;
use crate::test_support::registry;
use crate::world::SimWorld;
use city_content::{DistrictDef, PlacedObjectDef, Registry};
use city_core::SimTime;
use std::path::Path;

/// Bevölkertes Mini-Viertel mit dem echten Content (nicht der Testfixture
/// aus `test_support::registry`): Diese Tests prüfen das Verhalten im
/// Viertel, und seit #49 laufen Frühstück und Imbiss dort über die Kasse.
/// Die Fixture setzt zusätzlich freie Testmahlzeiten an die Theken; diese
/// Mischung gibt es im Spiel nicht.
fn populated(seed: u64) -> (Registry, SimWorld) {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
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
        "3070896962 a_flat_5 craftsman Florian Schwarz Male 56",
        "3070896369 a_flat_5 publican Petra Schwarz Female 54",
        "2311341299 a_flat_4 unemployed Jasmin Zimmermann Female 47",
        "3959693304 a_flat_1 commuter Piotr Schulz Male 41",
        "3959691439 a_flat_1 commuter Anna Schulz Female 54",
        "3959691926 a_flat_1 bottle_collector Irina Schulz Female 39",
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
        "2629124504 b_flat_4 bar_staff Monika Becker Female 63",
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
            layout
                .place_meta(hh.home.unwrap())
                .unwrap()
                .unit_id
                .as_deref(),
            Some(unit.id.as_str())
        );
        let mut family = BTreeSet::new();
        for &id in &hh.members {
            let e = entity(&sim, id);
            assert_eq!(
                sim.world().get::<HouseholdMember>(e),
                Some(&HouseholdMember(hh.id))
            );
            assert_eq!(
                sim.world().get::<Location>(e).unwrap().place,
                hh.home.unwrap()
            );
            let identity = sim.world().get::<Identity>(e).unwrap();
            family.insert(identity.last_name.clone());
            let role = sim.world().get::<Role>(e).unwrap();
            let def = &reg.roles[&role.role_id];
            let (min, max) = def.age_range;
            assert!((min..=max).contains(&identity.age), "{identity:?}");
            // Der Flaschensammler hat statt einer Art von Ort einen festen Treffpunkt.
            if let Some(key) = &def.workplace_place {
                assert_eq!(role.workplace, layout.place_id(key), "{}", role.role_id);
                continue;
            }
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
            .any(|o| o.place == bruchbude && o.object_type == "bed_metal")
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
    // Warentypen (Issue #49): Ohne sie verweisen `goods.take_*` ins Leere.
    for g in base.goods.values() {
        reg.insert_good(g.clone()).unwrap();
    }
    // Betriebstypen (Issue #51): Bäckerei und Kiosk in `mini` verweisen
    // darauf; mit Betrieben ist `shop.leave` Pflicht.
    for b in base.businesses.values() {
        reg.insert_business(b.clone()).unwrap();
    }
    reg.insert_task(base.tasks[city_content::SHOP_LEAVE_TASK].clone())
        .unwrap();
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
            condition: None,
            broken: None,
            pose: None,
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
        "pub_taproom",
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
            assert_eq!(
                sim.world().resource::<Households>().0[&member.0].home,
                Some(home)
            );
        }
    };
    check(&sim);
    sim.run_until(SimTime::at(3, 0, 0), true);
    check(&sim);
}

/// Bevölkert: Fast Path und voller Lauf ergeben denselben Zustand. Die
/// Abschnitte reichen über das Personalessen im harten Arbeitsblock (Notiz
/// 0025, E1; auf Seed 9 Verkäufer Tag 1 16:58, Tag 2 Bäcker 10:14 und 12:30,
/// Verkäufer 16:52 und 17:24).
#[test]
fn populated_world_fast_path_matches_full_run() {
    let (_, mut fast) = populated(9);
    let (_, mut full) = populated(9);
    for target in [
        SimTime::at(0, 12, 0),
        SimTime::at(1, 9, 0),
        SimTime::at(2, 0, 0),
    ] {
        fast.run_until(target, true);
        full.run_until(target, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "bis {target}");
    }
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
            .filter(|e| e.interaction_id.as_deref() == Some(duty) && roles[&e.agent] == role)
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
            .any(|c| c.place == bakery && c.interaction_id == "test.breakfast"),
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

/// Tagesablauf der Beschäftigten im bevölkerten Mini-Viertel (Issue #30).
struct Routine {
    shifts: Vec<Shift>,
    /// Höchste Energie je (Tag, Agent), alle 30 Minuten gemessen.
    day_max_energy: BTreeMap<(u64, AgentId), f32>,
    /// Je (Tag, Agent): Interaktion, die zu Schichtbeginn lief.
    running: BTreeMap<(u64, AgentId), String>,
    /// Schlaf kürzer als 30 Minuten (Ankunftszeit, Agent).
    short_sleeps: Vec<(SimTime, AgentId)>,
}

/// Ein Arbeitstag eines Beschäftigten. Zeiten in Minuten relativ zum Beginn
/// des Arbeitsblocks; `None`, wenn es nicht dazu kam.
#[derive(Debug)]
struct Shift {
    day: u64,
    role: String,
    id: AgentId,
    /// Aufbruch zur ersten Pflicht-Interaktion des Tages.
    departure: Option<i64>,
    /// Ankunft an der ersten Pflicht-Interaktion des Tages.
    arrival: Option<i64>,
    /// Längste Zeit am Stück in Minuten, in der die Energie während des
    /// Arbeitsblocks unter [`EXHAUSTED`] lag (alle 10 Minuten gemessen).
    exhausted_minutes: u64,
    /// Energie zu Beginn des Arbeitsblocks (erste Messung im Block).
    start_energy: f32,
}

/// Energie, unter der ein Beschäftigter als erschöpft gilt (Issue #33).
const EXHAUSTED: f32 = 10.0;

fn routine(seed: u64, last_day: u64) -> Routine {
    use crate::day_plan::{BlockKind, RoleCatalog, generate_day_plan};
    let (_, mut sim) = populated(seed);
    let catalog = sim.world().resource::<RoleCatalog>().roles.clone();
    let duty_interactions: BTreeMap<String, BTreeSet<String>> = catalog
        .values()
        .map(|role| {
            let ids = sim
                .world()
                .resource::<crate::objects::ObjectCatalog>()
                .interactions
                .values()
                .filter(|i| i.tags.iter().any(|t| role.duty_tags.contains(t)))
                .map(|i| i.id.clone())
                .collect();
            (role.id.clone(), ids)
        })
        .collect();
    let agents: Vec<(AgentId, Entity, String)> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e, sim.world().get::<Role>(e).unwrap().role_id.clone()))
        .collect();
    let role_of: BTreeMap<AgentId, String> =
        agents.iter().map(|(id, _, r)| (*id, r.clone())).collect();

    let mut departures: BTreeMap<(u64, AgentId), SimTime> = BTreeMap::new();
    let mut arrivals: BTreeMap<(u64, AgentId), SimTime> = BTreeMap::new();
    let mut day_max_energy: BTreeMap<(u64, AgentId), f32> = BTreeMap::new();
    let mut started: BTreeMap<AgentId, Vec<(SimTime, String)>> = BTreeMap::new();
    let mut short_sleeps = Vec::new();
    let mut energy_samples: BTreeMap<AgentId, Vec<(SimTime, f32)>> = BTreeMap::new();
    let end = SimTime::at(last_day + 1, 0, 0);
    while sim.now() < end {
        sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
        for (id, e, _) in &agents {
            let energy = sim.needs_now(*e).unwrap().values["energy"];
            energy_samples
                .entry(*id)
                .or_default()
                .push((sim.now(), energy));
            let d = day_max_energy
                .entry((SimTime(sim.now().ticks() - 1).day(), *id))
                .or_insert(0.0);
            *d = d.max(energy);
        }
        for ev in sim.drain_task_events() {
            if let TaskEventKind::Arrived { ends_at } = ev.kind
                && ev.interaction_id.as_deref() == Some("bed.sleep")
                && ends_at.ticks() - ev.at.ticks() < 30 * SimTime::TICKS_PER_MINUTE
            {
                short_sleeps.push((ev.at, ev.agent));
            }
            if matches!(ev.kind, TaskEventKind::Started { .. }) {
                started
                    .entry(ev.agent)
                    .or_default()
                    .push((ev.at, ev.interaction_id.clone().unwrap_or_default()));
            }
            if duty_interactions[&role_of[&ev.agent]]
                .contains(ev.interaction_id.as_deref().unwrap_or_default())
            {
                let first = match ev.kind {
                    TaskEventKind::Started { .. } => &mut departures,
                    TaskEventKind::Arrived { .. } => &mut arrivals,
                    _ => continue,
                };
                first.entry((ev.at.day(), ev.agent)).or_insert(ev.at);
            }
        }
    }

    let mut shifts = Vec::new();
    let mut running = BTreeMap::new();
    for day in 0..=last_day {
        for (id, _, role) in &agents {
            let plan = generate_day_plan(seed, *id, day, &catalog[role]);
            let Some(work) = plan.blocks.iter().find(|b| b.kind == BlockKind::Work) else {
                continue;
            };
            let start = SimTime::at(day, 0, 0).ticks()
                + u64::from(work.start_minute) * SimTime::TICKS_PER_MINUTE;
            let minute = SimTime::TICKS_PER_MINUTE as i64;
            if let Some((_, i)) = started
                .get(id)
                .and_then(|v| v.iter().rev().find(|(at, _)| at.ticks() <= start))
            {
                running.insert((day, *id), i.clone());
            }
            let end = SimTime::at(day, 0, 0).ticks()
                + u64::from(work.end_minute) * SimTime::TICKS_PER_MINUTE;
            let mut streak = 0;
            let mut exhausted_minutes = 0;
            let mut start_energy = None;
            for &(at, energy) in &energy_samples[id] {
                if at.ticks() < start || at.ticks() >= end {
                    continue;
                }
                start_energy.get_or_insert(energy);
                streak = if energy < EXHAUSTED { streak + 10 } else { 0 };
                exhausted_minutes = exhausted_minutes.max(streak);
            }
            let rel = |t: Option<&SimTime>| t.map(|at| (at.ticks() as i64 - start as i64) / minute);
            shifts.push(Shift {
                day,
                role: role.clone(),
                id: *id,
                departure: rel(departures.get(&(day, *id))),
                arrival: rel(arrivals.get(&(day, *id))),
                exhausted_minutes,
                start_energy: start_energy.unwrap_or(f32::NAN),
            });
        }
    }
    Routine {
        shifts,
        day_max_energy,
        running,
        short_sleeps,
    }
}

/// Issues #30 und #32: Schlaf und lange Freizeit fressen den Schichtbeginn
/// nicht, und der Weg ist eingeplant. Über acht Tage (Montag bis Montag, mit
/// dem kurzen Sonntagsdienst der Bäcker) kommen alle Beschäftigten spätestens
/// 15 Spielminuten nach Beginn ihres Arbeitsblocks an ihrer Pflicht an; Schlaf
/// bleibt erhalten. Issues #33 und #36: Die Schicht erschöpft niemanden länger
/// als 30 Minuten am Stück.
#[test]
fn employees_reach_their_shift_and_still_sleep() {
    let roles = registry().roles;
    for seed in [1, 2, 3] {
        let r = routine(seed, 7);
        assert!(r.shifts.len() > 80, "Seed {seed}: zu wenige Schichten");
        for Shift {
            day,
            role,
            id,
            departure,
            arrival,
            exhausted_minutes,
            start_energy,
        } in &r.shifts
        {
            let running = r.running.get(&(*day, *id)).map_or("-", String::as_str);
            // Wer keine festen Zeiten hat, kommt nicht zu spät (wie `ShiftAttendance`).
            if roles[role].fixed_hours {
                let arr = arrival.unwrap_or_else(|| {
                    panic!("Seed {seed}, Tag {day}: {role} {id} nie angekommen ({running})")
                });
                assert!(
                    arr <= 15,
                    "Seed {seed}, Tag {day}: {role} {id} kommt {arr} min nach Schichtbeginn an \
                     (Aufbruch {departure:?} min, lief zu Schichtbeginn: {running})"
                );
            }
            // Issues #33 und #36: Niemand ist während der Schicht länger als
            // 30 min am Stück erschöpft, unabhängig von der Energie zu
            // Schichtbeginn.
            assert!(
                *exhausted_minutes <= 30,
                "Seed {seed}, Tag {day}: {role} {id} beginnt mit Energie \
                 {start_energy:.0} und ist {exhausted_minutes} min am Stück erschöpft"
            );
        }
        // „Nicht dauerhaft erschöpft“: an jedem Tag ist jeder Bewohner einmal
        // ausgeschlafen. Erschöpfung während der Schicht prüft die Zusicherung
        // oben.
        for ((day, id), max) in &r.day_max_energy {
            assert!(
                *max >= 60.0,
                "Seed {seed}, Tag {day}: {id} erreicht höchstens Energie {max:.1}"
            );
        }
        assert_eq!(
            r.short_sleeps,
            Vec::new(),
            "Seed {seed}: Schlaf kürzer als 30 Minuten (Wecker zu knapp)"
        );
    }
}

/// Weckzeit (Notiz 0012): Schlaf vor einer Schicht endet um Schichtbeginn
/// minus Weg und Puffer, auch bei vorgegebener Dauer; ohne Arbeitsplatz endet
/// er am Ende der Schlafenszeit (Notiz 0014).
#[test]
fn sleep_before_a_shift_ends_at_the_alarm() {
    use crate::ai::{KnownPlaces, PlaceIndex, agent_access};
    use crate::day_plan::DayPlans;
    use crate::objects::{InteractionContext, WAKE_BUFFER_TICKS};
    let (_, mut sim) = populated(1);
    let now = sim.now();
    let long = 10 * SimTime::TICKS_PER_HOUR;
    // Nächstes erreichbares Bett von zu Hause aus (Schlafzimmer der Wohnung).
    let bed_of = |sim: &SimWorld, agent: Entity| {
        let world = sim.world();
        let home = world.get::<KnownPlaces>(agent).unwrap().home.unwrap();
        let ctx = agent_access(world, agent);
        let places = world.resource::<PlaceIndex>();
        world
            .resource::<ObjectIndex>()
            .0
            .values()
            .copied()
            .filter_map(|e| {
                let o = world.get::<SmartObject>(e).unwrap();
                let route = places.route_ticks(home, o.place, &ctx)?;
                (o.type_id == "bed").then_some((route, e, o.place))
            })
            .min()
            .map(|(_, e, place)| (e, place))
            .unwrap()
    };
    let agents: Vec<Entity> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .values()
        .copied()
        .collect();
    let with_role = |role_id: &str| {
        agents
            .iter()
            .copied()
            .find(|&e| sim.world().get::<Role>(e).unwrap().role_id == role_id)
            .unwrap()
    };
    let (commuter, idle) = (with_role("commuter"), with_role("retiree"));

    let (bed, bedroom) = bed_of(&sim, commuter);
    let world = sim.world();
    let workplace = world.get::<Role>(commuter).unwrap().workplace.unwrap();
    let shift = world
        .get::<DayPlans>(commuter)
        .unwrap()
        .next_shift_start(now)
        .unwrap();
    let route = world
        .resource::<PlaceIndex>()
        .route_ticks(bedroom, workplace, &agent_access(world, commuter))
        .unwrap();
    let ends_at = sim
        .start_interaction_with_duration(
            commuter,
            bed,
            "bed.sleep",
            InteractionContext::npc(true, false),
            Some(long),
        )
        .unwrap();
    assert_eq!(ends_at, SimTime(shift.ticks() - route - WAKE_BUFFER_TICKS));
    assert!(ends_at > now && ends_at < now + long);

    let (idle_bed, _) = bed_of(&sim, idle);
    assert_ne!(idle_bed, bed, "eigenes Bett");
    let ends_at = sim
        .start_interaction_with_duration(
            idle,
            idle_bed,
            "bed.sleep",
            InteractionContext::npc(true, false),
            Some(long),
        )
        .unwrap();
    // Ohne Schicht gibt es keinen Wecker vor der Arbeit, aber die Weckzeit
    // am Ende der Schlafenszeit (Notiz 0014).
    let wake = sim
        .world()
        .get::<DayPlans>(idle)
        .unwrap()
        .bedtime_end(now)
        .unwrap();
    assert!(wake < now + long);
    assert_eq!(ends_at, wake, "ohne Schicht weckt der Plan");
}

/// Issue #37: Pendler bleiben über den Tag satt. Über acht Tage (Seeds 1–3,
/// alle 30 Minuten gemessen) liegt ihr mittlerer Hunger mindestens auf dem
/// Stand vor #32 (41,9; Notizen 0013, 0015). Seit Notiz 0016 wachen sie satter
/// auf und lassen das Frühstück öfter aus; ob die Morgenroutine mit dem Wecker
/// beginnt, prüft `alarm_starts_the_morning_routine`.
#[test]
fn commuters_stay_fed() {
    let (mut hunger, mut samples) = (0.0, 0.0);
    for seed in [1, 2, 3] {
        let (_, mut sim) = populated(seed);
        let commuters: Vec<Entity> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .values()
            .copied()
            .filter(|&e| sim.world().get::<Role>(e).unwrap().role_id == "commuter")
            .collect();
        while sim.now() < SimTime::at(8, 0, 0) {
            sim.run_until(sim.now() + 30 * SimTime::TICKS_PER_MINUTE, true);
            for &e in &commuters {
                hunger += f64::from(sim.needs_now(e).unwrap().values["hunger"]);
                samples += 1.0;
            }
        }
    }
    let mean = hunger / samples;
    assert!(mean >= 41.9, "mittlerer Hunger der Pendler {mean:.1}");
}

/// Notiz 0016, feste Szenario-Erwartung: Niemand liegt länger als zwei
/// Spielstunden am Stück unter 10 bei Hunger, Durst, Energie oder Blase
/// (sieben Tage, alle 10 Minuten gemessen, Seeds 1–12 parallel). Die Seeds 4,
/// 8, 10 und 11 waren mit nur einem Personaltisch je Betrieb und ohne
/// Personalessen im Arbeitsblock rot, Seed 7 auch mit zwei (Notiz 0025,
/// Robustheit nach F7); grün seit dem Personalessen im harten Arbeitsblock
/// (Notiz 0025, E1).
#[test]
fn nobody_stays_critical_for_two_hours() {
    let seeds: Vec<u64> = (1..=12).collect();
    assert_nobody_stays_critical_on(&seeds);
}

/// Prüft die Seeds parallel; der erste Fehlschlag wird weitergereicht.
fn assert_nobody_stays_critical_on(seeds: &[u64]) {
    std::thread::scope(|s| {
        let runs: Vec<_> = seeds
            .iter()
            .map(|&seed| s.spawn(move || assert_nobody_stays_critical(seed)))
            .collect();
        for run in runs {
            if let Err(panic) = run.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
}

fn assert_nobody_stays_critical(seed: u64) {
    const NEEDS: [&str; 4] = ["hunger", "thirst", "energy", "bladder"];
    let (_, mut sim) = populated(seed);
    let agents: Vec<(AgentId, Entity)> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .collect();
    let mut streaks: BTreeMap<(AgentId, &str), u64> = BTreeMap::new();
    while sim.now() < SimTime::at(7, 0, 0) {
        sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
        for &(id, e) in &agents {
            let needs = sim.needs_now(e).unwrap();
            for need in NEEDS {
                let streak = streaks.entry((id, need)).or_insert(0);
                *streak = if needs.values[need] < 10.0 {
                    *streak + 10
                } else {
                    0
                };
                assert!(
                    *streak <= 120,
                    "Seed {seed}: {id} seit {streak} min mit {need} unter 10 (bis {})",
                    sim.now()
                );
            }
        }
    }
}

/// Issue #64 (Notiz 0022): Niemand liegt länger als zwei Spielstunden am Stück
/// unter Hygiene 10, und niemand duscht zweimal kurz hintereinander (höchstens
/// eine Dusche je Morgenroutine). Jeder Bewohner duscht in sieben Tagen
/// mindestens sechsmal. Seeds 1–12, sieben Tage, alle 10 Minuten gemessen; die
/// Seeds laufen parallel. Gezählt wird die Ankunft an der Dusche, also der
/// Beginn der Interaktion, nicht der Aufbruch dorthin.
#[test]
fn everyone_showers_daily_but_not_twice_in_a_row() {
    /// Kürzester erlaubter Abstand zweier Duschen eines Bewohners.
    const MIN_GAP_TICKS: u64 = 2 * SimTime::TICKS_PER_HOUR;
    let check = |seed: u64| {
        let (_, mut sim) = populated(seed);
        let agents: Vec<(AgentId, Entity)> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .collect();
        let mut streaks: BTreeMap<AgentId, u64> = BTreeMap::new();
        let mut last_shower: BTreeMap<AgentId, SimTime> = BTreeMap::new();
        let mut showers: BTreeMap<AgentId, usize> = agents.iter().map(|&(id, _)| (id, 0)).collect();
        while sim.now() < SimTime::at(7, 0, 0) {
            sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
            for ev in sim.drain_task_events() {
                if !matches!(ev.kind, TaskEventKind::Arrived { .. })
                    || ev.interaction_id.as_deref() != Some("shower.use")
                {
                    continue;
                }
                *showers.entry(ev.agent).or_insert(0) += 1;
                if let Some(last) = last_shower.insert(ev.agent, ev.at) {
                    assert!(
                        ev.at.ticks() - last.ticks() >= MIN_GAP_TICKS,
                        "Seed {seed}: {} duscht um {} erneut (zuletzt {last})",
                        ev.agent,
                        ev.at
                    );
                }
            }
            for &(id, e) in &agents {
                let hygiene = sim.needs_now(e).unwrap().values["hygiene"];
                let streak = streaks.entry(id).or_insert(0);
                *streak = if hygiene < 10.0 { *streak + 10 } else { 0 };
                assert!(
                    *streak <= 120,
                    "Seed {seed}: {id} seit {streak} min mit Hygiene unter 10 (bis {})",
                    sim.now()
                );
            }
        }
        // Fast täglich eine Dusche je Bewohner; ein ausgefallener Morgen
        // (Notiz 0013) ist erlaubt.
        for (id, &n) in &showers {
            assert!(
                n >= 6,
                "Seed {seed}: {id} duscht nur {n}-mal in sieben Tagen"
            );
        }
    };
    std::thread::scope(|s| {
        let runs: Vec<_> = (1..=12).map(|seed| s.spawn(move || check(seed))).collect();
        for run in runs {
            if let Err(panic) = run.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
}

/// Issue #54 (Nachtrag zu Notiz 0022): Die Weckschwelle für Hygiene in
/// `bed.sleep` ist die Schwelle der Notdusche. Läge sie höher, legte sich der
/// Geweckte gleich wieder hin (Planstrafe), und der Weckreiz feuerte erneut.
#[test]
fn hygiene_wake_matches_night_floor() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let sleeping: Vec<_> = reg
        .interactions
        .values()
        .filter(|i| i.tags.iter().any(|t| t == crate::day_plan::SLEEP_TAG))
        .collect();
    assert!(!sleeping.is_empty());
    for i in sleeping {
        assert_eq!(
            i.wake_below.get("hygiene").copied(),
            Some(crate::ai::NIGHT_HYGIENE_FLOOR),
            "{}",
            i.id
        );
    }
}

/// Issue #54 (Nachtrag zu Notiz 0022): Wer ohne Dusche mit wenig Hygiene ins
/// Bett geht, wacht in der Schlafenszeit bei Hygiene unter 10 auf, duscht
/// trotz harter Planstrafe und schläft weiter. Die Strähne unter 10 bleibt
/// kurz, weit unter den 120 Minuten von `CriticalNeeds`.
#[test]
fn low_hygiene_wakes_sleeper_for_night_shower() {
    for seed in 1..=3 {
        let (_, mut sim) = populated(seed);
        let (agent, e) = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "retiree")
            .unwrap();
        // Müde und ungewaschen: Hygiene 18 fällt mit 3 je Stunde gegen 02:40
        // unter 10.
        crate::test_support::set_needs(&mut sim, e, &[("energy", 10.0), ("hygiene", 18.0)]);
        crate::test_support::decide_now(&mut sim, e);
        assert_eq!(
            crate::test_support::chosen(&sim, e).map(|t| t.task_id),
            Some("bed.sleep".to_owned()),
            "Seed {seed}"
        );
        let mut streak = 0;
        let mut longest = 0;
        let mut started: Vec<(SimTime, String)> = Vec::new();
        while sim.now() < SimTime::at(0, 6, 0) {
            sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
            for ev in sim.drain_task_events() {
                if ev.agent == agent && matches!(ev.kind, TaskEventKind::Started { .. }) {
                    started.push((ev.at, ev.task_id));
                }
            }
            let hygiene = sim.needs_now(e).unwrap().values["hygiene"];
            streak = if hygiene < 10.0 { streak + 10 } else { 0 };
            longest = longest.max(streak);
        }
        let shower = started
            .iter()
            .position(|(_, t)| t == "shower.use")
            .unwrap_or_else(|| panic!("Seed {seed}: keine Notdusche: {started:?}"));
        let at = started[shower].0;
        assert!(
            at > SimTime::at(0, 2, 0) && at < SimTime::at(0, 4, 0),
            "Seed {seed}: {started:?}"
        );
        assert!(longest <= 30, "Seed {seed}: {longest} min unter 10");
        assert!(
            started[shower..].iter().any(|(_, t)| t == "bed.sleep"),
            "Seed {seed}: danach wieder ins Bett: {started:?}"
        );
    }
}

/// Issue #46 (Notiz 0017): Wer eine Wohnung hat, schläft und wäscht sich nicht
/// in der Notunterkunft (Seeds 1–3, sieben Tage, alle Bewohner).
#[test]
fn housed_residents_never_use_the_shelter() {
    for seed in [1, 2, 3] {
        let (_, mut sim) = populated(seed);
        let shelter: Vec<PlaceId> = ["shelter_dorm", "shelter_bath"]
            .map(|key| {
                sim.world()
                    .resource::<crate::ai::PlaceIndex>()
                    .place_id(key)
                    .unwrap()
            })
            .to_vec();
        let mut starts = 0;
        for hour in 1..=7 * 24 {
            sim.run_until(SimTime::at(0, hour, 0), true);
            for ev in sim.drain_task_events() {
                if !matches!(ev.kind, TaskEventKind::Started { .. }) {
                    continue;
                }
                starts += 1;
                // Ohne Objekt nutzt niemand die Notunterkunft: `shop.leave`
                // (Issue #51) ist nur ein Weg zum Ausgang des Ladens,
                // `pantry.put_away` beginnt mit dem Weg nach Hause, die
                // Aufgaben rund ums Getränk mit dem Weg zum Kiosk (Issue #79), und
                // Freizeit besteht nur aus Wegen (Issue #246).
                let Some(object) = ev.object_id else {
                    let walks = [
                        city_content::SHOP_LEAVE_TASK,
                        "pantry.put_away",
                        "kiosk.buy_drink",
                        "kiosk.finish_drink",
                        "deposit.return_own",
                        city_content::PASTIME_HOME_TASK,
                        city_content::PASTIME_SHOP_TASK,
                        city_content::PASTIME_WALK_TASK,
                    ];
                    assert!(walks.contains(&ev.task_id.as_str()), "{ev:?}");
                    continue;
                };
                let world = sim.world();
                let agent = entity(&sim, ev.agent);
                let has_home = world
                    .get::<KnownPlaces>(agent)
                    .is_some_and(|k| k.home.is_some());
                let place = world
                    .get::<SmartObject>(world.resource::<ObjectIndex>().0[&object])
                    .unwrap()
                    .place;
                assert!(
                    !(has_home && shelter.contains(&place)),
                    "Seed {seed}: {} mit Wohnung nutzt {} in der Notunterkunft um {}",
                    ev.agent,
                    ev.task_id,
                    ev.at
                );
            }
        }
        assert!(starts > 1000, "Seed {seed}: nur {starts} Tasks");
    }
}

/// Issue #46 (Notiz 0017): Niemand nimmt dieselbe Mahlzeit (Tag `eat`) direkt
/// noch einmal, solange Hunger und Durst gedeckt sind (beide mindestens 80,
/// soweit die Mahlzeit sie bewirbt; Werte aus dem Entscheidungsprotokoll zum
/// Zeitpunkt der Wahl). Seeds 1–3, sieben Tage, alle Bewohner.
#[test]
fn nobody_repeats_a_meal_while_fed() {
    const FED: f32 = 80.0;
    for seed in [1, 2, 3] {
        let (reg, mut sim) = populated(seed);
        // Mahlzeiten: Interaktionen mit Tag `eat` und seit #49 die
        // zusammengesetzten Tasks mit `eat` in `allowed_in` (Frühstück und
        // Imbiss über die Kasse). Verglichen wird die Task-ID; bei
        // Ein-Schritt-Tasks ist sie die Interaktions-ID.
        let eats = |tags: &[String]| tags.iter().any(|t| t == "eat");
        let meals: BTreeSet<&str> = reg
            .interactions
            .values()
            .filter(|i| eats(&i.tags))
            .map(|i| i.id.as_str())
            .chain(
                reg.tasks
                    .values()
                    .filter(|t| eats(&t.allowed_in))
                    .map(|t| t.id.as_str()),
            )
            .collect();
        assert!(meals.contains("bakery.breakfast") && meals.contains("stove.cook"));
        sim.set_decision_logging(true);
        let agents: Vec<(AgentId, Entity)> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .collect();
        let mut seen: BTreeMap<AgentId, SimTime> = BTreeMap::new();
        let mut last: BTreeMap<AgentId, String> = BTreeMap::new();
        let mut meals_taken = 0;
        while sim.now() < SimTime::at(7, 0, 0) {
            sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
            for &(id, e) in &agents {
                let log = sim.decision_log(e).unwrap();
                let since = seen.get(&id).copied();
                // Kein Eintrag darf verloren gehen, sonst fehlt ein Glied der Kette.
                if let (Some(since), Some(first)) = (since, log.entries.front()) {
                    assert!(
                        first.at <= since || log.entries.len() < crate::ai::LOG_CAPACITY,
                        "Seed {seed}: Protokoll von {id} übergelaufen"
                    );
                }
                for d in log
                    .entries
                    .iter()
                    .filter(|d| since.is_none_or(|s| d.at > s))
                {
                    seen.insert(id, d.at);
                    if !matches!(
                        d.outcome,
                        DecisionOutcome::Started { .. } | DecisionOutcome::Travelling { .. }
                    ) {
                        continue;
                    }
                    let Some(c) = d.chosen_candidate() else {
                        continue;
                    };
                    let fed = c
                        .need_terms
                        .iter()
                        .filter(|t| t.need == "hunger" || t.need == "thirst")
                        .all(|t| t.value >= FED);
                    if meals.contains(c.task_id.as_str()) {
                        meals_taken += 1;
                        assert!(
                            !(fed && last.get(&id) == Some(&c.task_id)),
                            "Seed {seed}: {id} nimmt {} um {} erneut, satt: {:?}",
                            c.task_id,
                            d.at,
                            c.need_terms
                        );
                    }
                    last.insert(id, c.task_id.clone());
                }
            }
        }
        assert!(
            meals_taken > 100,
            "Seed {seed}: nur {meals_taken} Mahlzeiten"
        );
    }
}

/// Issue #133 (Sperre aus Notiz 0030): Personal mit eigener Ware steht hungrig
/// im eigenen Laden. Außerhalb der Kundenzeit ist kein Kunden-Slot Kandidat
/// und keiner wird gewählt, zur Kundenzeit steht `food.eat_out` am Stehtisch
/// zur Wahl. Ausgelieferter Content, fester Aufbau, keine Seed-Suche. Ohne die
/// Sperre in `score_agent` ist der Test rot.
#[test]
fn staff_with_own_goods_gets_no_customer_slot_in_closed_shop() {
    use crate::ai::candidates_for_test;
    use crate::economy::AccountId;
    use crate::goods::{CarrySlot, CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
    use crate::test_support::{decide_now, set_needs};
    use city_content::SlotBinding;
    use city_core::HouseholdId;
    // Dienstag; Kiosk 08:00–18:00, Bäckerei 07:00–13:00.
    for (role, shop, hour, minute, open) in [
        ("shopkeeper", "kiosk_shop", 7, 14, false),
        ("shopkeeper", "kiosk_shop", 9, 30, true),
        ("shopkeeper", "kiosk_shop", 18, 5, false),
        ("baker", "bakery_shop", 6, 30, false),
        ("baker", "bakery_shop", 9, 0, true),
        ("baker", "bakery_shop", 13, 5, false),
    ] {
        let label = format!("{role} {hour:02}:{minute:02}");
        let (_, mut sim) = populated(1);
        sim.run_until(SimTime::at(1, hour, minute), true);
        let shop = crate::test_support::place(&sim, shop);
        let id = AgentId(1);
        let agent = sim.spawn_agent_with_role(id, role, Some(shop)).unwrap();
        sim.place_agent(agent, shop, KnownPlaces::default());
        set_needs(&mut sim, agent, &[("hunger", 30.0)]);
        // Eigener Haushalt, den es im Viertel nicht gibt, mit bezahlter Ware
        // in der Tasche (wie nach einem Abbruch nach dem Bezahlen).
        let household = HouseholdId(1);
        sim.world_mut()
            .entity_mut(agent)
            .insert(HouseholdMember(household));
        sim.world_mut()
            .resource_mut::<Items>()
            .apply(&[ItemChange::Create {
                good: "breakfast".into(),
                qty: 1,
                owner: Some(AccountId::Household(household)),
                status: ItemStatus::Owned,
                at: ItemLocation::Carried {
                    agent: id,
                    slot: CarrySlot::Bag,
                },
                reason: CreateReason::Initial,
            }])
            .unwrap();
        let world = sim.world();
        assert!(crate::ai::agent_is_staff_at(world, agent, shop), "{label}");
        let customer_slots: Vec<String> = candidates_for_test(world, id)
            .into_iter()
            .filter(|c| c.is_staff && c.place == shop)
            .filter(|c| {
                let object = world.get::<SmartObject>(c.object_entity).unwrap();
                let def =
                    &world.resource::<crate::objects::ObjectCatalog>().objects[&object.type_id];
                def.slots
                    .iter()
                    .any(|s| s.id == c.slot && s.binding == SlotBinding::Customer)
            })
            .map(|c| c.task_id)
            .collect();
        if open {
            assert!(
                customer_slots.iter().any(|t| t == "food.eat_out"),
                "{label}: {customer_slots:?}"
            );
            continue;
        }
        assert!(customer_slots.is_empty(), "{label}: {customer_slots:?}");
        decide_now(&mut sim, agent);
        assert_ne!(
            crate::test_support::chosen(&sim, agent).map(|t| t.task_id),
            Some("food.eat_out".to_owned()),
            "{label}"
        );
    }
}

/// Issue #65 (Notiz 0030), Wächter im Viertel: Personal beginnt eine
/// Ein-Akteur-Interaktion an einem Kunden-Slot nur zur Kundenzeit (Kundensicht
/// von drinnen, also bis Ladenschluss, `CustomerHoursView::admits`). Sieben
/// Tage, alle 5 Minuten, Seeds 4, 7 und 13. Der Lauf sieht auch Wege, an die
/// kein Einheitstest denkt; ob er ohne die Sperre rot wird, hängt aber am
/// Ablauf (vor #115 auf keinem Seed, danach nur auf Seed 7). Den Schutz selbst
/// trägt deshalb `staff_with_own_goods_gets_no_customer_slot_in_closed_shop`
/// (Issue #133), dazu die Einheitstests in `ai`, `tasks` und `business`.
#[test]
fn staff_uses_no_customer_slot_outside_customer_hours() {
    use crate::business::CustomerHoursView;
    use crate::tasks::{ActorSide, actor_slot};
    use city_content::{AccessPurpose, SlotBinding};
    for seed in [4, 7, 13] {
        let (_, mut sim) = populated(seed);
        while sim.now() < SimTime::at(7, 0, 0) {
            sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
            for ev in sim.drain_task_events() {
                let (TaskEventKind::Arrived { .. }, Some(object), Some(interaction)) =
                    (&ev.kind, ev.object_id, ev.interaction_id.as_deref())
                else {
                    continue;
                };
                let world = sim.world();
                let agent = entity(&sim, ev.agent);
                let smart = world
                    .get::<SmartObject>(world.resource::<ObjectIndex>().0[&object])
                    .unwrap();
                let place = smart.place;
                if !crate::ai::agent_is_staff_at(world, agent, place) {
                    continue;
                }
                let catalog = world.resource::<crate::objects::ObjectCatalog>();
                let def = &catalog.objects[&smart.type_id];
                let interaction = &catalog.interactions[interaction];
                if interaction.actors.len() != 1 {
                    continue;
                }
                let slot = actor_slot(def, interaction, ActorSide::Auto { is_staff: true });
                if slot.is_none_or(|s| s.binding != SlotBinding::Customer) {
                    continue;
                }
                assert_ne!(
                    world.resource::<CustomerHoursView>().0.admits(
                        place,
                        ev.at,
                        Some(place),
                        AccessPurpose::Activity
                    ),
                    Some(false),
                    "Seed {seed}: Personal {} nutzt {} um {} außerhalb der Kundenzeit",
                    ev.agent,
                    interaction.id,
                    ev.at
                );
            }
        }
    }
}

/// Interaktionen, die Tasks nur als spätere Alternative eines `FirstOf`
/// erreichen und die auch kein impliziter Kandidat sind (sie wechseln Ware,
/// `goods::moves_goods`). Gelaufen wird über alle Tasks ohne Eingaben;
/// `SubTask` erbt die Lage seines Aufrufs, ein verschachteltes `FirstOf` auch.
/// `Interact(tag: …)` zählt für jede Interaktion mit dem Tag, `Queue` für
/// seinen Dienst. Eine Interaktion gehört nur dazu, wenn **jedes** Vorkommen
/// hinter der ersten Alternative liegt.
fn fallback_only_interactions(reg: &Registry) -> BTreeSet<String> {
    fn walk<'a>(
        reg: &'a Registry,
        steps: &'a [city_content::StepDef],
        fallback: bool,
        seen: &mut BTreeSet<(&'a str, bool)>,
        found: &mut BTreeMap<String, bool>,
    ) {
        use city_content::StepDef;
        let note = |id: &str, found: &mut BTreeMap<String, bool>| {
            let only = found.entry(id.to_owned()).or_insert(true);
            *only &= fallback;
        };
        for step in steps {
            match step {
                StepDef::Interact { id: Some(id), .. } => note(id, found),
                StepDef::Interact { tag: Some(tag), .. } => {
                    for i in reg.interactions.values().filter(|i| i.tags.contains(tag)) {
                        note(&i.id, found);
                    }
                }
                StepDef::Interact { .. }
                | StepDef::GoTo(_)
                | StepDef::Wait { .. }
                | StepDef::Order { .. } => {}
                StepDef::Queue { serves, .. } => note(serves, found),
                StepDef::FirstOf(alternatives) => {
                    for (n, alt) in alternatives.iter().enumerate() {
                        walk(
                            reg,
                            std::slice::from_ref(alt),
                            fallback || n > 0,
                            seen,
                            found,
                        );
                    }
                }
                // Jede Alternative kann als erste drankommen.
                StepDef::WeightedOf { steps, .. } => walk(reg, steps, fallback, seen, found),
                StepDef::SubTask { task, .. } => {
                    if let Some(def) = reg.tasks.get(task)
                        && seen.insert((def.id.as_str(), fallback))
                    {
                        walk(reg, &def.steps, fallback, seen, found);
                    }
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    for def in reg.tasks.values().filter(|t| t.inputs.is_empty()) {
        if seen.insert((def.id.as_str(), false)) {
            walk(reg, &def.steps, false, &mut seen, &mut found);
        }
    }
    found
        .into_iter()
        .filter(|(id, only)| {
            *only
                && reg
                    .interactions
                    .get(id.as_str())
                    .is_some_and(crate::goods::moves_goods)
        })
        .map(|(id, _)| id)
        .collect()
}

/// Auf dem echten Content gibt es keinen reinen Ausweichzweig mehr:
/// `pantry.store` steht in `shop.buy_bread` hinter `food.eat_now`, seit
/// Issue #52 aber auch als fester Schritt in `household.groceries` und
/// `pantry.put_away`. Kommt ein reiner Ausweichzweig dazu, prüft der
/// Wochen-Test ihn nur noch über die Vereinigung der Seeds; das soll eine
/// bewusste Änderung sein.
#[test]
fn fallback_only_interactions_of_the_content() {
    let reg = registry();
    assert_eq!(fallback_only_interactions(&reg), BTreeSet::new());
}

/// Issue #46 (Notiz 0017): Jede NPC-Interaktion eines im Mini-Viertel
/// platzierten Objekts startet in sieben Tagen mindestens einmal (je Seed 1–3).
/// Fängt Interaktionen, die die Anlass-Regel nie anbietet, etwa weil ihr
/// Hauptbedürfnis nie spürbar wird.
///
/// Ausnahme (Notiz 0025, E4): Interaktionen, die nur als spätere Alternative
/// eines `FirstOf` erreichbar sind ([`fallback_only_interactions`]; bis
/// Issue #52 `pantry.store`, heute keine), müssen nur auf **einem** der
/// Seeds 1–3 starten. Ob ein
/// solcher Zweig kommt, entscheidet der Zustand im Moment des `FirstOf`
/// (`pantry.store` nur, wenn jemand satt mit Brot heimkommt), nicht die
/// Anlass-Regel. Je Seed hinge der Test an wenigen Würfen: Ohne zweiten
/// Stehtisch im Kiosk startete `pantry.store` auf den Seeds 1 und 3 genau
/// einmal, mit ihm auf Seed 1 nie. Dass der Zweig funktioniert, sichert
/// `goods::gate_tests::satiated_buyer_stores_bread_hungry_buyer_eats`
/// deterministisch.
#[test]
fn every_placed_npc_interaction_starts_within_a_week() {
    let fallback = fallback_only_interactions(&registry());
    let mut started_anywhere: BTreeSet<String> = BTreeSet::new();
    let mut expected_anywhere: BTreeSet<String> = BTreeSet::new();
    for seed in [1, 2, 3] {
        let (reg, mut sim) = populated(seed);
        let placed: BTreeSet<&str> = reg
            .district_layout("mini")
            .unwrap()
            .placed_objects()
            .iter()
            .map(|o| o.object_type.as_str())
            .collect();
        let expected: BTreeSet<String> = placed
            .iter()
            .flat_map(|t| reg.objects[*t].interactions.iter())
            .filter(|id| {
                reg.interactions[id.as_str()]
                    .modes
                    .contains(&city_content::ExecutionMode::Npc)
            })
            // Reisen bewertet M1 nicht (kein Bedürfnis „travel“, Score nie
            // positiv); die Tram startet schon vor Notiz 0017 nie.
            .filter(|id| id.as_str() != "tram.board")
            // Mehrpersonen-Interaktionen sind keine impliziten Kandidaten
            // (Issue #48); `counter.handover` erreicht erst ein Task mit
            // Warteschlange (ab 2.3 in mini).
            .filter(|id| reg.interactions[id.as_str()].actors.len() <= 1)
            // Werkzeug und Ersatzteile (Issue #51, Notiz 0010) liegen nur als
            // Ware im Kiosk; ein Task nimmt sie erst mit der Selbstreparatur
            // (5.3).
            .filter(|id| !["goods.take_tools", "goods.take_spare_parts"].contains(&id.as_str()))
            // Den leeren Kasten (Issue #79) nimmt nur die Laufkundschaft.
            .filter(|id| id.as_str() != "goods.take_beer_crate")
            // Tafel (Issue #52, Entwurf 6.3, B3): In `mini` ist kein
            // Haushalt tafelberechtigt (Kasse überall weit über 50 € je
            // Mitglied), also startet `foodbank.take` nie. Den Weg prüfen
            // die Tafel-Tests in `household/tests.rs`.
            .filter(|id| id.as_str() != "foodbank.take")
            // Reparaturen (Issue #54) laufen nur als Schritt von `craft.job`
            // (`MayModify`, kein impliziter Kandidat); in `mini_7_tage` fällt
            // nichts aus.
            .filter(|id| !crate::ai::modifies_object(&reg.interactions[id.as_str()]))
            // Vorbereiten und Abschluss eines Auftrags (Issue #54) werben mit
            // nichts (`advertises: {}`, Score höchstens 0) und laufen nur als
            // Schritte von `craft.job`. Ohne Ausfall in `mini_7_tage` gibt es
            // keinen Auftrag; die Werkbank trägt dort nur die Bereitschaft.
            // Den Ausschluss prüft `craft::tests::prepare_and_report_are_never_chosen_alone`.
            .filter(|id| !["craft.prepare", "craft.report"].contains(&id.as_str()))
            // Kalt essen (Issue #111) gibt es nur am kaputten Herd; in
            // `mini_7_tage` fällt keiner aus. Den Weg prüft
            // `ai::tests::cold_meal_only_with_a_broken_stove`.
            .filter(|id| id.as_str() != "stove.eat_cold")
            // Mülleimer durchsuchen (Issue #79): nur der Spieler; der
            // Flaschensammler leert sie mit der ganzen Zone. Den Weg prüfen
            // `item_actions::tests::search` und `player::shop`.
            .filter(|id| id.as_str() != "trash_bin.search")
            // Um eine Stelle bewirbt sich nur der Spieler (Issue #167), siehe
            // `player::job::tests::autopilot_bewirbt_sich`.
            .filter(|id| !crate::player::job::concerns(&reg.interactions[id.as_str()]))
            // Gelegenheitsjobs (Issue #170) hat nur der Spieler, von Hand oder im Autopilot.
            // Den Weg prüfen `player::gig` und `city_headless/tests/gelegenheitsjobs.rs`.
            .filter(|id| !crate::player::gig::concerns(&reg.interactions[id.as_str()]))
            // Ohne Wohnung ist nur der Spieler nach einer Räumung (Issue #171). Den Weg prüfen
            // `player::lodging` und `city_headless/tests/raeumung.rs`.
            .filter(|id| !["foodbank.take_meals", "meal.eat", "home.rent"].contains(&id.as_str()))
            .cloned()
            .collect();
        // Gestartet: als eigener Task oder als Schritt eines Tasks (Ankunft
        // an der Interaktion). `goods.take_*` gibt es seit #49 nur als
        // Schritt (nur NPCs in Tasks, kein impliziter Kandidat).
        let mut started: BTreeSet<String> = BTreeSet::new();
        // Die Werkbank hat einen Slot ohne Bindung (`binding: Any`); die
        // Bereitschaft wählt trotzdem nur der Handwerker (Pflicht seiner
        // Rolle, Ort in der Außenwelt).
        let craftsmen = sim
            .world()
            .resource::<crate::craft::CraftCatalog>()
            .staff_of("mini")
            .to_vec();
        assert_eq!(craftsmen.len(), 1);
        for day in 1..=7 {
            sim.run_until(SimTime::at(day, 0, 0), true);
            for ev in sim.drain_task_events() {
                match ev.kind {
                    TaskEventKind::Started { .. } => {
                        if ev.task_id.starts_with("craft.") {
                            assert!(craftsmen.contains(&ev.agent), "Seed {seed}: {ev:?}");
                        }
                        started.insert(ev.task_id.clone());
                    }
                    TaskEventKind::Arrived { .. } => {
                        started.extend(ev.interaction_id.clone());
                    }
                    _ => {}
                }
            }
        }
        let missing: Vec<&String> = expected
            .difference(&started)
            .filter(|id| !fallback.contains(*id))
            .collect();
        assert!(
            missing.is_empty(),
            "Seed {seed}: nie gestartet: {missing:?}"
        );
        started_anywhere.extend(started);
        expected_anywhere.extend(expected.intersection(&fallback).cloned());
    }
    let missing: Vec<&String> = expected_anywhere.difference(&started_anywhere).collect();
    assert!(
        missing.is_empty(),
        "Seeds 1–3: Ausweichzweig nie gestartet: {missing:?}"
    );
}

/// Profil #42: Der gepflegte Index „Objekte nach Ort“ entspricht genau dem
/// früheren Neuaufbau aus `ObjectIndex` (je Ort aufsteigend nach
/// `ObjectId`), auch über mehrere Viertel hinweg.
#[test]
fn objects_by_place_matches_a_rebuild() {
    let mut reg = registry();
    let ids = reg.copy_district("mini", 3).unwrap();
    // Seed abseits von 1, damit nicht nur der Standardlauf abgedeckt ist.
    let mut sim = SimWorld::new(7, &reg);
    // Umgekehrte Reihenfolge: Die IDs der Viertel kommen nicht aufsteigend.
    for id in ids.iter().rev() {
        sim.populate_district(&reg, id).unwrap();
    }
    let world = sim.world();
    let mut rebuilt: BTreeMap<PlaceId, Vec<(ObjectId, Entity)>> = BTreeMap::new();
    for (&id, &entity) in &world.resource::<ObjectIndex>().0 {
        let place = world.get::<SmartObject>(entity).unwrap().place;
        rebuilt.entry(place).or_default().push((id, entity));
    }
    assert!(rebuilt.len() > 10);
    assert_eq!(world.resource::<ObjectsByPlace>().0, rebuilt);
}

/// Issue #65 (Notiz 0030, E1 B), Szenario: In jeder Entscheidung steht jeder
/// Task höchstens einmal im Protokoll und in der Auswahl (Schlüssel Task-ID
/// und Ruf), auch bei mehreren Betten, Theken, Öfen, Personaltischen und
/// Pendler-Plätzen. Seeds 1–3, sieben Tage, Protokoll alle 5 Minuten. Vor
/// #65 standen dort Betten und Pendler-Plätze mehrfach in der Auswahl
/// (Sonde `probe_selection_65` (a)).
#[test]
fn selection_offers_each_task_once() {
    for seed in [1, 2, 3] {
        let (_, mut sim) = populated(seed);
        sim.set_decision_logging(true);
        let agents: Vec<(AgentId, Entity)> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .collect();
        let mut seen: BTreeMap<AgentId, SimTime> = BTreeMap::new();
        let (mut decisions, mut merged) = (0, 0);
        while sim.now() < SimTime::at(7, 0, 0) {
            sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
            for &(id, e) in &agents {
                let log = sim.decision_log(e).unwrap();
                let since = seen.get(&id).copied();
                if let (Some(since), Some(first)) = (since, log.entries.front()) {
                    assert!(
                        first.at <= since || log.entries.len() < crate::ai::LOG_CAPACITY,
                        "Seed {seed}: Protokoll von {id} übergelaufen"
                    );
                }
                for d in log
                    .entries
                    .iter()
                    .filter(|d| since.is_none_or(|s| d.at > s))
                {
                    seen.insert(id, d.at);
                    decisions += 1;
                    let mut keys = BTreeSet::new();
                    for c in &d.candidates {
                        assert!(
                            keys.insert((c.task_id.as_str(), c.event.as_ref())),
                            "Seed {seed}: {id} um {}: {} doppelt in {:?}",
                            d.at,
                            c.task_id,
                            d.candidates
                                .iter()
                                .map(|c| (&c.task_id, c.object_id, c.total))
                                .collect::<Vec<_>>()
                        );
                    }
                    if d.considered > d.candidates.len() && d.candidates.len() < crate::ai::LOG_TOP
                    {
                        merged += 1;
                    }
                }
            }
        }
        // Zusammengefasst wurde wirklich: weniger protokolliert als bewertet,
        // obwohl die Liste nicht voll ist.
        assert!(decisions > 1000, "Seed {seed}: {decisions} Entscheidungen");
        assert!(merged > 100, "Seed {seed}: nur {merged} zusammengefasst");
    }
}
