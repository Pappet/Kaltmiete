use super::*;
use crate::ai::agent_access;
use crate::status::{ActiveStatus, StatusSource};
use crate::world::SimWorld;
use city_content::Registry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

/// `mini` am ersten Dienstag um `hour` Uhr.
fn mini(reg: &Registry, hour: u64) -> SimWorld {
    let mut sim = SimWorld::new(1, reg);
    sim.populate_district(reg, "mini").unwrap();
    sim.run_until(SimTime::at(1, hour, 0), true);
    sim
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

fn residents(sim: &SimWorld) -> Vec<(AgentId, Entity)> {
    let index = &sim.world().resource::<AgentIndex>().0;
    index.iter().map(|(&id, &e)| (id, e)).collect()
}

/// Stellt den Bewohner untätig nach `key`.
fn stand(sim: &mut SimWorld, entity: Entity, key: &str) {
    let place = place(sim, key);
    let mut entity = sim.world_mut().entity_mut(entity);
    entity.remove::<(CurrentTask, ActiveInteraction)>();
    entity.insert(Location { place });
}

/// Alle Bewohner aus dem Weg: jeder zu Hause.
fn send_all_home(sim: &mut SimWorld) {
    for (_, entity) in residents(sim) {
        let home = sim.world().get::<KnownPlaces>(entity).unwrap().home;
        let place = home.unwrap();
        let mut entity = sim.world_mut().entity_mut(entity);
        entity.remove::<(CurrentTask, ActiveInteraction)>();
        entity.insert(Location { place });
    }
}

/// Wohin ein Untätiger ginge: Task und Ziele.
fn goes(
    sim: &SimWorld,
    (id, entity): (AgentId, Entity),
    block: BlockKind,
    departure: Option<SimTime>,
) -> Option<(String, Vec<PlaceId>)> {
    let world = sim.world();
    let who = Idler {
        id,
        entity,
        access: &agent_access(world, entity),
        block: Some(block),
        departure,
        moving: false,
    };
    let choice = outing(world, who)?;
    let goals = choice.bindings.values().map(|b| match b {
        Binding::Place(p) => *p,
        other => panic!("{other:?}"),
    });
    Some((choice.task_id, goals.collect()))
}

/// Was der Bewohner laut Regel im laufenden Abschnitt täte.
fn planned(sim: &SimWorld, (id, entity): (AgentId, Entity)) -> Pastime {
    let world = sim.world();
    let rules = &world.resource::<PastimeRules>().0;
    let personality = *world.get::<Personality>(entity).unwrap();
    let (slot, _) = slot_at(rules, 1, id, sim.now());
    pastime_in(rules, 1, id, &personality, slot)
}

fn wants(sim: &SimWorld, pastime: Pastime) -> Vec<(AgentId, Entity)> {
    let mut all = residents(sim);
    all.retain(|&who| planned(sim, who) == pastime);
    all
}

/// Zwei Abschnitte hintereinander spaziert niemand und steht niemand im Laden. Jeder tut
/// über eine Woche alles drei, und nicht alle dasselbe zur selben Zeit.
#[test]
fn pastimes_alternate_and_vary() {
    let rules = registry().balance.pastime;
    let calm = Personality::default();
    let mut columns = BTreeMap::<u64, BTreeSet<Pastime>>::new();
    for id in (1..=30).map(AgentId) {
        let week: Vec<Pastime> = (0..168)
            .map(|slot| pastime_in(&rules, 1, id, &calm, slot))
            .collect();
        for pair in week.windows(2) {
            assert!(pair[0] != pair[1] || pair[0] == Pastime::Home, "{pair:?}");
        }
        for (slot, &pastime) in (0..).zip(&week) {
            columns.entry(slot).or_default().insert(pastime);
        }
        let kinds: BTreeSet<_> = week.into_iter().collect();
        assert_eq!(kinds.len(), 3);
    }
    let varied = columns.values().filter(|c| c.len() == 3).count();
    assert!(varied > 120, "{varied}");
    // Die Etappen eines Spaziergangs füllen seinen Abschnitt.
    let (now, end) = (SimTime::at(3, 5, 0), SimTime::at(3, 5, 50));
    assert_eq!(stage_end(&rules, now, end), SimTime::at(3, 5, 5));
    assert_eq!(
        stage_end(&rules, SimTime::at(3, 5, 5), end),
        SimTime::at(3, 5, 20)
    );
    assert_eq!(stage_end(&rules, SimTime(end.0 - 1), end), end);
    // Die Abschnitte sind lückenlos, auch über den Versatz hinweg.
    let id = AgentId(7);
    let (slot, end) = slot_at(&rules, 1, id, SimTime::at(3, 5, 0));
    assert_eq!(slot_at(&rules, 1, id, SimTime(end.0 - 1)), (slot, end));
    assert_eq!(slot_at(&rules, 1, id, end).0, slot + 1);
}

/// Aktive spazieren öfter, Gesellige stehen öfter im Laden.
#[test]
fn personality_shifts_the_weights() {
    let rules = registry().balance.pastime;
    let count = |personality: Personality, want: Pastime| {
        (0..4_000)
            .filter(|&slot| draw(&rules, 1, AgentId(1), &personality, slot) == want)
            .count()
    };
    let with = |activity, sociability| Personality {
        activity,
        sociability,
        ..Personality::default()
    };
    assert!(count(with(1.0, 0.0), Pastime::Walk) > 2 * count(with(-1.0, 0.0), Pastime::Walk));
    assert!(count(with(0.0, 1.0), Pastime::Shop) > 2 * count(with(0.0, -1.0), Pastime::Shop));
}

/// Mittags in der Freizeit geht jeder, wohin sein Abschnitt will. In der Schicht, kurz vor
/// dem Aufbruch und ohne Plan bleibt er stehen, sonst geht er heim.
#[test]
fn idlers_go_where_the_slot_says() {
    let mut sim = mini(&registry(), 12);
    send_all_home(&mut sim);
    let (shop, mut seen) = (place(&sim, "kiosk_shop"), BTreeSet::new());
    let now = sim.now();
    for who in residents(&sim) {
        stand(&mut sim, who.1, "bakery_shop");
        let home = sim.world().get::<KnownPlaces>(who.1).unwrap().home.unwrap();
        let going_home = Some((PASTIME_HOME_TASK.to_owned(), vec![home]));
        let pastime = planned(&sim, who);
        seen.insert(pastime);
        let got = goes(&sim, who, BlockKind::Leisure, None);
        match pastime {
            Pastime::Home => assert_eq!(got, going_home),
            Pastime::Shop => assert_eq!(got, Some((PASTIME_SHOP_TASK.to_owned(), vec![shop]))),
            Pastime::Walk => {
                let (task, goals) = got.unwrap();
                assert_eq!((task.as_str(), goals.len()), (PASTIME_WALK_TASK, 1));
                let places = sim.world().resource::<PlaceIndex>();
                let category = places.meta(goals[0]).unwrap().category;
                let PlaceCategory::Outdoor(kind) = category else {
                    panic!("{category:?}");
                };
                assert_ne!(kind, OutdoorZoneKind::Street);
            }
        }
        for block in [BlockKind::Night, BlockKind::Sick, BlockKind::Dinner] {
            assert_eq!(goes(&sim, who, block, None), going_home);
        }
        assert_eq!(goes(&sim, who, BlockKind::Work, None), None);
        // Für den Weg reichte es, aber zu bleiben lohnte nicht.
        let soon = Some(now + MIN_STAY_TICKS);
        assert_eq!(goes(&sim, who, BlockKind::Leisure, soon), None);
        // Zu Hause gibt es keinen Heimweg.
        let place = home;
        sim.world_mut().entity_mut(who.1).insert(Location { place });
        assert_eq!(goes(&sim, who, BlockKind::Night, None), None);
    }
    assert_eq!(seen.len(), 3);
}

/// Voller oder geschlossener Laden und Krankheit: heim.
#[test]
fn full_closed_or_ill_means_home() {
    let reg = registry();
    let mut sim = mini(&reg, 12);
    send_all_home(&mut sim);
    let shoppers = wants(&sim, Pastime::Shop);
    let others = wants(&sim, Pastime::Home);
    let who = shoppers[0];
    stand(&mut sim, who.1, "sidewalk_d");
    let task = |sim: &SimWorld| goes(sim, who, BlockKind::Leisure, None).unwrap().0;
    assert_eq!(task(&sim), PASTIME_SHOP_TASK);
    let limit = reg.balance.pastime.max_per_shop as usize;
    for (n, &(_, other)) in others.iter().take(limit).enumerate() {
        assert_eq!(task(&sim), PASTIME_SHOP_TASK, "{n} im Laden");
        stand(&mut sim, other, "kiosk_shop");
    }
    assert_eq!(task(&sim), PASTIME_HOME_TASK);
    send_all_home(&mut sim);
    stand(&mut sim, who.1, "sidewalk_d");
    let cold = ActiveStatus {
        intensity: 0.5,
        remaining: SimTime::TICKS_PER_DAY,
        since: sim.now(),
        source: StatusSource::LowNeed,
        sick_note: false,
        asleep: false,
    };
    let effects = StatusEffects {
        active: BTreeMap::from([("cold".into(), cold)]),
        ..StatusEffects::default()
    };
    sim.world_mut().entity_mut(who.1).insert(effects);
    assert_eq!(task(&sim), PASTIME_HOME_TASK);

    let mut sim = mini(&reg, 20);
    send_all_home(&mut sim);
    let shoppers = wants(&sim, Pastime::Shop);
    assert!(!shoppers.is_empty());
    for who in shoppers {
        stand(&mut sim, who.1, "sidewalk_d");
        let got = goes(&sim, who, BlockKind::Leisure, None);
        assert_eq!(got.unwrap().0, PASTIME_HOME_TASK);
    }
}

/// Ohne Wohnung ist der Saal das Zuhause; die Notunterkunft gehört dazu.
#[test]
fn homeless_go_to_the_hall() {
    let mut sim = mini(&registry(), 12);
    send_all_home(&mut sim);
    let who = wants(&sim, Pastime::Home)[0];
    let hall = place(&sim, "community_hall");
    let mut known = sim.world_mut().get_mut::<KnownPlaces>(who.1).unwrap();
    known.home = None;
    stand(&mut sim, who.1, "kiosk_shop");
    let want = Some((PASTIME_HOME_TASK.to_owned(), vec![hall]));
    assert_eq!(goes(&sim, who, BlockKind::Leisure, None), want);
    for inside in ["community_hall", "shelter_dorm"] {
        stand(&mut sim, who.1, inside);
        assert_eq!(goes(&sim, who, BlockKind::Leisure, None), None);
    }
}

/// Ohne Abschnitt in `balance.ron` bleibt jeder, wo er ist.
#[test]
fn nothing_without_rules() {
    let mut reg = registry();
    reg.balance.pastime = PastimeBalance::default();
    let mut sim = mini(&reg, 12);
    for who in residents(&sim) {
        stand(&mut sim, who.1, "bakery_shop");
        assert_eq!(goes(&sim, who, BlockKind::Leisure, None), None);
    }
}
