use super::*;
use crate::world::SimWorld;
use city_core::Weekday;
use std::path::Path;

/// Kleines Testviertel: Wohnung (Wohnraum, Bad) und Bäckerei (Mo–Sa 07:00–18:00)
/// im selben Haus, verbunden über die Straße.
const DISTRICT: &str = r#"
DistrictDef(
    id: "ai_test",
    name: "KI-Testviertel",
    buildings: [
        BuildingDef(
            id: "house_a",
            name: "Haus A",
            address: "Teststraße 1",
            owner: "landlord_a",
            floors: 1,
            units: [
                UnitDef(
                    id: "apt_1",
                    kind: Apartment,
                    name: "Wohnung 1",
                    rooms: [
                        RoomDef(
                            id: "apt_1_living",
                            kind: "living",
                            floor: 0,
                            rect: GridRect(x: 0, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 4,
                        ),
                        RoomDef(
                            id: "apt_1_bath",
                            kind: "bath",
                            floor: 0,
                            rect: GridRect(x: 8, y: 0, w: 4, h: 8),
                            access: HouseholdOnly,
                            capacity: 1,
                        ),
                    ],
                ),
                UnitDef(
                    id: "shop_bakery",
                    kind: Shop,
                    name: "Bäckerei",
                    rooms: [
                        RoomDef(
                            id: "bakery_floor",
                            kind: "bakery",
                            floor: 0,
                            rect: GridRect(x: 12, y: 0, w: 8, h: 8),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 420,
                                close_minute: 1080,
                            )),
                            capacity: 10,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(
            id: "street_main",
            kind: Street,
            rect: GridRect(x: 0, y: 8, w: 20, h: 6),
        ),
    ],
    portals: [
        PortalDef(a: "apt_1_living", b: "apt_1_bath", kind: Passage, position: Some((4.0, 2.0))),
        PortalDef(a: "apt_1_living", b: "street_main", kind: Door(lockable: true), position: Some((2.0, 4.0))),
        PortalDef(a: "bakery_floor", b: "street_main", kind: Door(lockable: true), position: Some((8.0, 4.0))),
    ],
)
"#;

fn registry() -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    reg.load_district_str(DISTRICT).unwrap();
    reg
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    let places = sim.world().resource::<PlaceIndex>();
    places
        .layouts
        .get("ai_test")
        .and_then(|l| l.place_id(key))
        .unwrap_or_else(|| panic!("Ort `{key}` fehlt"))
}

/// Setzt alle Bedürfnisse auf 90 (keine Ablenkung) und dann die angegebenen Werte.
fn set_needs(sim: &mut SimWorld, agent: Entity, values: &[(&str, f32)]) {
    let now = sim.now();
    let mut needs = sim.world_mut().get_mut::<Needs>(agent).unwrap();
    for v in needs.values.values_mut() {
        *v = 90.0;
    }
    for (k, v) in values {
        needs.values.insert((*k).to_owned(), *v);
    }
    needs.updated_at = now;
}

/// Weckt den Agenten im aktuellen Tick und lässt genau diesen Tick laufen.
fn decide_now(sim: &mut SimWorld, agent: Entity) {
    let now = sim.now();
    let id = sim.world().get::<Agent>(agent).unwrap().id;
    sim.world_mut().get_mut::<SimLod>(agent).unwrap().next_wake = now;
    sim.world_mut()
        .resource_mut::<WakeQueue>()
        .schedule(id, now);
    sim.step();
}

fn chosen(sim: &SimWorld, agent: Entity) -> Option<ChosenTask> {
    sim.world().get::<ChosenTask>(agent).cloned()
}

fn home_known(sim: &SimWorld) -> KnownPlaces {
    KnownPlaces {
        home: Some(place(sim, "apt_1_living")),
        recent: Vec::new(),
    }
}

/// Abnahme #10: Hungriger Agent wählt Essen vor Fernsehen (und umgekehrt,
/// wenn Spaß fehlt, nicht Hunger).
#[test]
fn hungry_agent_prefers_food_over_tv() {
    for (needs, expected) in [
        ([("hunger", 10.0), ("fun", 90.0)], "stove.cook"),
        ([("hunger", 95.0), ("fun", 10.0)], "tv.watch"),
    ] {
        let mut sim = SimWorld::new(3, &registry());
        sim.set_decision_logging(true);
        let living = place(&sim, "apt_1_living");
        sim.spawn_object(ObjectId(1), "stove", living).unwrap();
        sim.spawn_object(ObjectId(2), "tv", living).unwrap();
        let agent = sim.spawn_agent(AgentId(1));
        let known = home_known(&sim);
        sim.place_agent(agent, living, known);
        set_needs(&mut sim, agent, &needs);

        decide_now(&mut sim, agent);

        let task = chosen(&sim, agent).expect("Agent muss wählen");
        assert_eq!(task.interaction_id, expected, "Bedürfnisse {needs:?}");
        assert!(task.started, "Ziel im selben Raum startet sofort");
        let active = sim.world().get::<ActiveInteraction>(agent).unwrap();
        assert_eq!(active.interaction_id, expected);
        let decision = sim.decision_log(agent).unwrap().latest().unwrap();
        assert_eq!(decision.trigger, DecisionTrigger::Start);
        assert!(decision.roll.is_some());
        assert_eq!(decision.considered, 2);
    }
}

fn spawn_role_agent(
    sim: &mut SimWorld,
    id: u32,
    role: &str,
    workplace: Option<PlaceId>,
    at: PlaceId,
) -> Entity {
    let agent = sim
        .spawn_agent_with_role(AgentId(id), role, workplace)
        .unwrap();
    let known = home_known(sim);
    sim.place_agent(agent, at, known);
    agent
}

/// Abnahme #10: Während eines harten Arbeitsblocks gewinnt die Pflichtaufgabe
/// gegen das Frühstück; ohne Arbeitsblock frühstückt man.
#[test]
fn duty_wins_during_hard_work_block() {
    let mut sim = SimWorld::new(5, &registry());
    sim.set_decision_logging(true);
    // Montag 05:20: Schicht des Bäckers (05:00 ± 10 min) läuft, Laden noch zu.
    sim.run_until(SimTime::at(0, 5, 20), true);
    assert_eq!(sim.now().weekday(), Weekday::Monday);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
        .unwrap();
    sim.spawn_object(ObjectId(2), "bakery_oven", bakery)
        .unwrap();
    let baker = spawn_role_agent(&mut sim, 1, "baker", Some(bakery), bakery);
    set_needs(&mut sim, baker, &[("hunger", 40.0)]);
    let block = sim
        .world()
        .get::<DayPlans>(baker)
        .unwrap()
        .block_at(sim.now())
        .unwrap()
        .clone();
    assert_eq!(
        (block.kind, block.hardness),
        (BlockKind::Work, BlockHardness::Hard)
    );

    decide_now(&mut sim, baker);

    let task = chosen(&sim, baker).unwrap();
    assert!(
        ["oven.bake", "counter.serve"].contains(&task.interaction_id.as_str()),
        "{task:?}"
    );
    let decision = sim.decision_log(baker).unwrap().latest().unwrap();
    let breakfast = decision
        .candidates
        .iter()
        .find(|c| c.interaction_id == "bakery.breakfast")
        .expect("Frühstück ist ein Kandidat (Personal darf vor Öffnung hinein)");
    assert_eq!(breakfast.plan_penalty, PLAN_PENALTY_HARD);
    assert!(breakfast.total < 0.0, "{breakfast:?}");
    let duty = decision.chosen_candidate().unwrap();
    assert!(duty.duty > 0.0 && duty.plan_penalty == 0.0, "{duty:?}");

    // Gegenprobe: ohne Arbeitsblock (arbeitslos, 08:00, Laden offen) frühstückt
    // derselbe Hunger; Personal-Slots stehen nicht zur Wahl.
    let mut sim = SimWorld::new(5, &registry());
    sim.run_until(SimTime::at(0, 8, 0), true);
    sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
        .unwrap();
    sim.spawn_object(ObjectId(2), "bakery_oven", bakery)
        .unwrap();
    let guest = spawn_role_agent(&mut sim, 1, "unemployed", None, bakery);
    set_needs(&mut sim, guest, &[("hunger", 40.0)]);
    decide_now(&mut sim, guest);
    assert_eq!(
        chosen(&sim, guest).unwrap().interaction_id,
        "bakery.breakfast"
    );
}

/// Abnahme #10: Eine geschlossene Bäckerei wird nicht gewählt; maßgeblich ist
/// die Öffnungszeit bei Ankunft.
#[test]
fn closed_bakery_is_not_chosen() {
    let run = |at: SimTime| {
        let mut sim = SimWorld::new(9, &registry());
        sim.set_decision_logging(true);
        sim.run_until(at, true);
        let living = place(&sim, "apt_1_living");
        let bakery = place(&sim, "bakery_floor");
        sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
            .unwrap();
        // Ohne Tagesplan: keine Planabweichung, nur die Öffnungszeit zählt.
        let agent = sim.spawn_agent(AgentId(1));
        let mut known = home_known(&sim);
        known.remember(bakery);
        sim.place_agent(agent, living, known);
        set_needs(&mut sim, agent, &[("hunger", 15.0)]);
        decide_now(&mut sim, agent);
        let decision = sim.decision_log(agent).unwrap().latest().unwrap().clone();
        (chosen(&sim, agent), decision, bakery)
    };

    // Montag 06:00 und Sonntag 10:00: geschlossen, kein Kandidat.
    for at in [SimTime::at(0, 6, 0), SimTime::at(6, 10, 0)] {
        let (task, decision, _) = run(at);
        assert!(task.is_none(), "{at:?}: {task:?}");
        assert!(decision.candidates.is_empty(), "{at:?}");
        assert_eq!(decision.outcome, DecisionOutcome::Idle);
    }

    // Montag 07:30: offen; das Ziel liegt woanders, Bewegung folgt mit #11.
    let (task, decision, bakery) = run(SimTime::at(0, 7, 30));
    let task = task.expect("offene Bäckerei wird gewählt");
    assert_eq!(task.interaction_id, "bakery.breakfast");
    assert_eq!(task.place, bakery);
    assert!(!task.started);
    let c = decision.chosen_candidate().unwrap();
    assert!(c.route_ticks > 0 && c.route_cost > 0.0, "{c:?}");
    assert_eq!(c.tier, CandidateTier::Building);

    // Einen Tick vor Öffnung losgehen: bei Ankunft ist offen.
    let (task, ..) = run(SimTime(SimTime::at(0, 7, 0).ticks() - 1));
    assert_eq!(task.unwrap().interaction_id, "bakery.breakfast");
}

/// Kleine Welt mit Wohnungen, Bäckerei, Bäcker, Arbeitslosen und Rentnern.
fn busy_world(seed: u64, logging: bool) -> SimWorld {
    let mut sim = SimWorld::new(seed, &registry());
    sim.set_decision_logging(logging);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    for (id, (ty, at)) in [
        ("bed", living),
        ("stove", living),
        ("tv", living),
        ("sofa", living),
        ("faucet", living),
        ("toilet", bath),
        ("shower", bath),
        ("bakery_counter", bakery),
        ("bakery_oven", bakery),
    ]
    .into_iter()
    .enumerate()
    {
        sim.spawn_object(ObjectId(id as u32 + 1), ty, at).unwrap();
    }
    spawn_role_agent(&mut sim, 1, "baker", Some(bakery), living);
    for (i, role) in ["unemployed", "retiree", "unemployed", "retiree"]
        .into_iter()
        .enumerate()
    {
        spawn_role_agent(&mut sim, i as u32 + 2, role, None, living);
    }
    sim.spawn_agent(AgentId(40)); // ohne Ort: wartet nur
    sim
}

fn checkpoints() -> [SimTime; 5] {
    [
        SimTime::at(0, 5, 0) + 7,
        SimTime::at(0, 8, 0),
        SimTime::at(0, 19, 30) + 3,
        SimTime::at(1, 4, 0) + 9,
        SimTime::at(1, 8, 0),
    ]
}

/// Abnahme #10: Der `DecisionLog` ändert den Zustands-Hash nicht.
#[test]
fn decision_log_does_not_change_the_hash() {
    let mut with_log = busy_world(17, true);
    let mut without_log = busy_world(17, false);
    for t in checkpoints() {
        with_log.run_until(t, true);
        without_log.run_until(t, true);
        assert_eq!(with_log.state_hash(), without_log.state_hash(), "{t:?}");
    }
    let mut logged = 0;
    let mut started = 0;
    for (&id, &entity) in &with_log.world().resource::<AgentIndex>().0 {
        let log = with_log.decision_log(entity).unwrap();
        assert!(log.entries.len() <= LOG_CAPACITY);
        logged += log.entries.len();
        started += log
            .entries
            .iter()
            .filter(|d| matches!(d.outcome, DecisionOutcome::Started { .. }))
            .count();
        assert!(
            without_log
                .decision_log(without_log_entity(&without_log, id))
                .unwrap()
                .entries
                .is_empty()
        );
    }
    assert!(
        logged > 0 && started > 0,
        "{logged} Einträge, {started} Starts"
    );
}

fn without_log_entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

/// Aktionswahl mit Ereignissprung: Hash an jedem Prüfpunkt identisch zum vollen Lauf.
#[test]
fn ai_with_fast_path_matches_full_run() {
    let mut full = busy_world(23, false);
    let mut fast = busy_world(23, false);
    for t in checkpoints() {
        full.run_until(t, false);
        fast.run_until(t, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{t:?}");
    }
    assert!(fast.schedule_runs() * 10 < full.schedule_runs());
}

/// Zwei Agenten wollen im selben Tick denselben Herd: die kleinere `AgentId`
/// bekommt ihn, unabhängig von der Spawn-Reihenfolge; der andere wählt im
/// Folgetick neu.
#[test]
fn same_tick_conflict_goes_to_lower_id() {
    for order in [[1u32, 2], [2, 1]] {
        let mut sim = SimWorld::new(2, &registry());
        sim.set_decision_logging(true);
        let living = place(&sim, "apt_1_living");
        sim.spawn_object(ObjectId(1), "stove", living).unwrap();
        let agents: Vec<(u32, Entity)> = order
            .iter()
            .map(|&id| {
                let e = sim.spawn_agent(AgentId(id));
                let known = home_known(&sim);
                sim.place_agent(e, living, known);
                set_needs(&mut sim, e, &[("hunger", 5.0)]);
                (id, e)
            })
            .collect();
        let now = sim.now();
        for &(id, e) in &agents {
            sim.world_mut().get_mut::<SimLod>(e).unwrap().next_wake = now;
            sim.world_mut()
                .resource_mut::<WakeQueue>()
                .schedule(AgentId(id), now);
        }
        sim.step();
        let by_id = |id: u32| agents.iter().find(|(i, _)| *i == id).unwrap().1;
        let first = sim.decision_log(by_id(1)).unwrap().latest().unwrap();
        let second = sim.decision_log(by_id(2)).unwrap().latest().unwrap();
        assert!(matches!(first.outcome, DecisionOutcome::Started { .. }));
        assert_eq!(second.outcome, DecisionOutcome::SlotTaken);
        assert_eq!(second.next_wake, now + 1);
    }
}

#[test]
fn personality_is_deterministic_and_in_range() {
    for id in 0..200 {
        let p = Personality::generate(7, AgentId(id));
        assert_eq!(p, Personality::generate(7, AgentId(id)));
        for v in [
            p.sociability,
            p.conscientiousness,
            p.activity,
            p.thrift,
            p.curiosity,
        ] {
            assert!((-1.0..1.0).contains(&v), "{p:?}");
        }
    }
    assert_ne!(
        Personality::generate(7, AgentId(1)),
        Personality::generate(8, AgentId(1))
    );
}

fn candidate(total: f32) -> CandidateScore {
    CandidateScore {
        object_id: ObjectId(1),
        object_entity: Entity::PLACEHOLDER,
        interaction_id: String::new(),
        place: PlaceId(0),
        tier: CandidateTier::CurrentRoom,
        route_ticks: 0,
        is_staff: false,
        need_terms: Vec::new(),
        duty: 0.0,
        route_cost: 0.0,
        plan_penalty: 0.0,
        preference: 0.0,
        total,
    }
}

#[test]
fn selection_pool_takes_top_three_positive_near_best() {
    let c: Vec<_> = [50.0, 40.0, 30.0, 29.0].map(candidate).into();
    assert_eq!(selection_pool(&c), vec![0, 1, 2]);
    let c: Vec<_> = [50.0, 20.0, 10.0].map(candidate).into();
    assert_eq!(selection_pool(&c), vec![0]);
    let c: Vec<_> = [-1.0, -2.0].map(candidate).into();
    assert!(selection_pool(&c).is_empty());
    assert!(selection_pool(&[]).is_empty());

    let c: Vec<_> = [30.0, 20.0, 10.0].map(candidate).into();
    let pool = [0, 1, 2];
    assert_eq!(weighted_pick(&c, &pool, 0.0), 0);
    assert_eq!(weighted_pick(&c, &pool, 0.49), 0);
    assert_eq!(weighted_pick(&c, &pool, 0.51), 1);
    assert_eq!(weighted_pick(&c, &pool, 0.999_999), 2);
}

#[test]
fn known_places_remember_without_duplicates() {
    let mut k = KnownPlaces {
        home: Some(PlaceId(0)),
        recent: Vec::new(),
    };
    k.remember(PlaceId(0));
    assert!(k.recent.is_empty(), "Wohnung zählt nicht als besucht");
    for p in 1..=10 {
        k.remember(PlaceId(p));
    }
    k.remember(PlaceId(5));
    assert_eq!(k.recent.len(), RECENT_PLACES);
    assert_eq!(k.recent.last(), Some(&PlaceId(5)));
    assert_eq!(k.recent.iter().filter(|&&p| p == PlaceId(5)).count(), 1);
}

/// Review #25: Spieler wählen selbst; die Aktionswahl verbraucht keinen Zufall,
/// plant keine Weckung und protokolliert nichts.
#[test]
fn player_is_left_alone() {
    let mut sim = SimWorld::new(4, &registry());
    sim.set_decision_logging(true);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(1), "stove", living).unwrap();
    let player = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(player, living, known);
    sim.world_mut().entity_mut(player).insert(PlayerControlled);
    set_needs(&mut sim, player, &[("hunger", 5.0)]);
    let rng_before = sim
        .world()
        .get::<AgentRng>(player)
        .unwrap()
        .0
        .get_word_pos();
    let now = sim.now();

    decide_now(&mut sim, player);

    assert_eq!(
        sim.world()
            .get::<AgentRng>(player)
            .unwrap()
            .0
            .get_word_pos(),
        rng_before
    );
    assert_eq!(sim.world().get::<SimLod>(player).unwrap().next_wake, now);
    assert!(sim.decision_log(player).unwrap().entries.is_empty());
    assert!(sim.world().get::<ActiveInteraction>(player).is_none());
    assert!(chosen(&sim, player).is_none());
}

/// Review #25: `staff_access` gilt wie bei `can_enter` nur für stabile IDs,
/// nicht für den Raumtyp. Ein Bäcker ohne diesen Arbeitsplatz ist in einer
/// fremden Bäckerei (Raumtyp „bakery“) Kunde, kein Personal.
#[test]
fn staff_access_does_not_match_room_kind() {
    let mut sim = SimWorld::new(6, &registry());
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(ObjectId(1), "bakery_oven", bakery)
        .unwrap();
    sim.spawn_object(ObjectId(2), "bakery_counter", bakery)
        .unwrap();
    let baker = spawn_role_agent(&mut sim, 1, "baker", None, bakery);
    set_needs(&mut sim, baker, &[("hunger", 30.0)]);
    decide_now(&mut sim, baker);
    let decision = sim.decision_log(baker).unwrap().latest().unwrap();
    assert!(
        decision
            .candidates
            .iter()
            .all(|c| !c.is_staff && c.interaction_id == "bakery.breakfast"),
        "{:?}",
        decision.candidates
    );
}
