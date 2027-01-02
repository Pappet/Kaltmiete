use super::*;
use crate::execution::TaskPhase;
use crate::objects::ObjectIndex;
use crate::scheduler::{SimLod, WakeQueue};
use crate::test_support::*;
use crate::world::SimWorld;
use city_core::Weekday;
use std::sync::LazyLock;

/// Die ausgelieferten Gewichte der Bewertung (`balance.ron`, `decision`).
static RULES: LazyLock<DecisionBalance> = LazyLock::new(DecisionBalance::default);

/// Abnahme #10: Hungriger Agent wählt Essen vor Fernsehen (und umgekehrt,
/// wenn Spaß fehlt, nicht Hunger).
#[test]
fn hungry_agent_prefers_food_over_tv() {
    for (needs, expected) in [
        ([("hunger", 10.0), ("fun", 90.0)], "stove.cook"),
        ([("hunger", 95.0), ("fun", 10.0)], "tv.watch"),
    ] {
        let mut reg = registry();
        free_cooking(&mut reg);
        let mut sim = SimWorld::new(3, &reg);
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
        assert_eq!(
            task.interaction_id(),
            Some(expected),
            "Bedürfnisse {needs:?}"
        );
        assert!(
            matches!(task.phase, TaskPhase::Interacting { .. }),
            "Ziel im selben Raum startet sofort"
        );
        let active = sim.world().get::<ActiveInteraction>(agent).unwrap();
        assert_eq!(active.interaction_id, expected);
        let decision = sim.decision_log(agent).unwrap().latest().unwrap();
        assert_eq!(decision.trigger, DecisionTrigger::Start);
        assert!(decision.roll.is_some());
        // Das jeweils andere Bedürfnis ist fast gedeckt: kein Anlass (Notiz 0017).
        assert_eq!(decision.considered, 1);
    }
}

/// Notiz 0017 (Issue #46): Ohne Anlass wird nichts angeboten. Ein Rest wie
/// `social` beim Frühstück oder eine Vorliebe (Kochen bei Sparsamen) trägt
/// keine Mahlzeit, solange Hunger und Durst gedeckt sind.
#[test]
fn nothing_is_offered_without_occasion() {
    let mut reg = registry();
    free_cooking(&mut reg);
    let mut sim = SimWorld::new(3, &reg);
    sim.set_decision_logging(true);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(1), "stove", living).unwrap();
    sim.spawn_object(ObjectId(2), "bakery_counter", living)
        .unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(agent, living, known);
    sim.world_mut().entity_mut(agent).insert(Personality {
        thrift: 1.0,
        sociability: 1.0,
        ..Personality::default()
    });

    // Satt, aber einsam: Weder Frühstück (nur `social` fehlt) noch Kochen
    // (nur die Vorliebe) wird angeboten; der Agent wartet.
    set_needs(
        &mut sim,
        agent,
        &[("hunger", 100.0), ("thirst", 100.0), ("social", 0.0)],
    );
    decide_now(&mut sim, agent);
    let decision = sim.decision_log(agent).unwrap().latest().unwrap();
    assert_eq!(decision.considered, 0, "{:?}", decision.candidates);
    assert_eq!(decision.outcome, DecisionOutcome::Idle);

    // Hungrig: beides wird wieder angeboten.
    set_needs(&mut sim, agent, &[("hunger", 30.0)]);
    let world = sim.world();
    let id = AgentId(1);
    let eval = evaluate(world, id, agent, objects_by_place(world));
    let offered: BTreeSet<&str> = eval
        .candidates
        .iter()
        .map(|c| c.interaction_id.as_str())
        .collect();
    assert!(offered.contains("stove.cook"), "{offered:?}");
    assert!(offered.contains("test.breakfast"), "{offered:?}");
}

/// Abnahme #10: Während eines harten Arbeitsblocks gewinnt die Pflichtaufgabe
/// gegen das Frühstück; ohne Arbeitsblock frühstückt man. Seit #65 sieht
/// Personal den Kunden-Slot der Theke erst zur Kundenzeit (Fall vor der
/// Öffnung: `staff_takes_no_customer_slot_outside_customer_hours`), daher
/// 07:30 statt 05:20.
#[test]
fn duty_wins_during_hard_work_block() {
    let mut sim = SimWorld::new(5, &registry());
    sim.set_decision_logging(true);
    // Montag 07:30: Schicht des Bäckers (05:00–13:00) läuft, Laden offen.
    sim.run_until(SimTime::at(0, 7, 30), true);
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
        ["oven.bake", "counter.serve"].contains(&task.interaction_id().unwrap()),
        "{task:?}"
    );
    let decision = sim.decision_log(baker).unwrap().latest().unwrap();
    let breakfast = decision
        .candidates
        .iter()
        .find(|c| c.interaction_id == "test.breakfast")
        .expect("Frühstück ist ein Kandidat (Laden offen)");
    assert_eq!(breakfast.plan_penalty, RULES.plan_penalty_hard);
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
        chosen(&sim, guest).unwrap().interaction_id(),
        Some("test.breakfast")
    );
}

/// Abnahme #65 (Notiz 0030): Personal nimmt Kunden-Slots nur zur Kundenzeit.
/// Ein Bäcker steht um 05:00 in der eigenen, noch geschlossenen Bäckerei:
/// Weder das Frühstück am Kunden-Slot der Theke (`test.breakfast`) noch
/// `food.eat_out` am Stehtisch mit eigener Ware in der Tasche (etwa nach
/// einem Abbruch nach dem Bezahlen, Notiz 0025) ist Kandidat. Um 08:00
/// (offen) sind beide Kandidaten. Gegenprobe: Kundschaft (arbeitslos) sieht
/// um 05:00 schon vorher nichts, um 08:00 beides.
#[test]
fn staff_takes_no_customer_slot_outside_customer_hours() {
    let offered = |role: &str, at: SimTime| -> BTreeSet<String> {
        let mut sim = SimWorld::new(5, &registry());
        sim.run_until(at, true);
        let bakery = place(&sim, "bakery_floor");
        sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
            .unwrap();
        sim.spawn_object(ObjectId(2), "standing_table", bakery)
            .unwrap();
        let workplace = (role == "baker").then_some(bakery);
        let agent = spawn_role_agent(&mut sim, 1, role, workplace, bakery);
        set_needs(&mut sim, agent, &[("hunger", 30.0)]);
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
                    agent: AgentId(1),
                    slot: CarrySlot::Bag,
                },
                reason: CreateReason::Initial,
            }])
            .unwrap();
        candidates_for_test(sim.world(), AgentId(1))
            .into_iter()
            .map(|c| c.task_id)
            .collect()
    };
    let (early, open) = (SimTime::at(0, 5, 0), SimTime::at(0, 8, 0));
    for (role, at, expected) in [
        ("baker", early, false),
        ("baker", open, true),
        ("unemployed", early, false),
        ("unemployed", open, true),
    ] {
        let ids = offered(role, at);
        for task in [TEST_BREAKFAST, "food.eat_out"] {
            assert_eq!(
                ids.contains(task),
                expected,
                "{role} {at:?} {task}: {ids:?}"
            );
        }
    }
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

    // Montag 07:30: offen; das Ziel liegt woanders, der Agent macht sich auf den Weg.
    let (task, decision, bakery) = run(SimTime::at(0, 7, 30));
    let task = task.expect("offene Bäckerei wird gewählt");
    assert_eq!(task.interaction_id(), Some("test.breakfast"));
    assert_eq!(task.place, bakery);
    assert!(task.is_travelling(), "{task:?}");
    let c = decision.chosen_candidate().unwrap();
    assert!(c.route_ticks > 0 && c.route_cost > 0.0, "{c:?}");
    assert_eq!(c.tier, CandidateTier::Building);

    // Einen Tick vor Öffnung losgehen: bei Ankunft ist offen.
    let (task, ..) = run(SimTime(SimTime::at(0, 7, 0).ticks() - 1));
    assert_eq!(task.unwrap().interaction_id(), Some("test.breakfast"));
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

/// Monitor #16: Die Anteile der Auswahl ergeben 1, und der Zufallswurf
/// trifft mit ihnen genau den gewählten Kandidaten.
#[test]
fn selection_shares_explain_the_roll() {
    let mut sim = busy_world(17, true);
    sim.run_until(checkpoints().last().copied().unwrap(), true);
    let mut checked = 0;
    for &entity in sim.world().resource::<AgentIndex>().0.values() {
        for d in &sim.decision_log(entity).unwrap().entries {
            let shares = d.selection_shares();
            assert_eq!(shares.len(), d.candidates.len());
            let Some(roll) = d.roll else {
                assert!(shares.iter().all(|&s| s == 0.0), "{d:?}");
                continue;
            };
            let picked = d.chosen_candidate().or(d.awaited_candidate());
            let picked = picked.expect("Wurf ohne Wahl");
            let chosen = d.candidates.iter().position(|c| c == picked).unwrap();
            assert!(
                (shares.iter().sum::<f64>() - 1.0).abs() < 1e-9,
                "{shares:?}"
            );
            let mut acc = 0.0;
            let hit = shares
                .iter()
                .position(|&s| {
                    acc += s;
                    s > 0.0 && roll < acc
                })
                .unwrap_or(chosen);
            assert_eq!(hit, chosen, "Wurf {roll} bei {shares:?}");
            checked += 1;
        }
    }
    assert!(checked > 10, "{checked}");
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
        let mut reg = registry();
        free_cooking(&mut reg);
        let mut sim = SimWorld::new(2, &reg);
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
        slot: String::new(),
        item: None,
        place: PlaceId(0),
        tier: CandidateTier::CurrentRoom,
        route_ticks: 0,
        is_staff: false,
        need_terms: Vec::new(),
        duty: 0.0,
        route_cost: 0.0,
        money_cost: 0.0,
        plan_penalty: 0.0,
        plan_bonus: 0.0,
        preference: 0.0,
        total,
        task_id: String::new(),
        bindings: Default::default(),
        claim_route_ticks: Some(0),
        last_arrival: SimTime(0),
        duration_ticks: 0,
        abort_penalty: 0.0,
        event_bonus: 0.0,
        event: None,
        free_at: None,
        status_bonus: 0.0,
    }
}

/// Ein Gelegenheitsjob wartet auf Abhilfe für ein niedriges Bedürfnis, aber nur, wenn es
/// welche gibt: Wer Hunger und kein Geld hat, muss es verdienen können.
#[test]
fn gig_waits_for_relief() {
    let rules = DecisionBalance::default();
    let gig = task_candidate("gig.carry_crate", 1, 45.0);
    let help = |need: &str, value: f32, score: f32| CandidateScore {
        need_terms: vec![NeedTerm {
            need: need.to_owned(),
            value,
            urgency: 0.5,
            weight: 1.0,
            gain: 15.0,
            score,
        }],
        ..task_candidate("faucet.wash_hands", 2, 7.0)
    };
    let waits = |other: CandidateScore| relief_first(&rules, &[gig.clone(), other]);
    let floor = rules.pre_shift_floor;
    assert!(waits(help("hygiene", floor - 1.0, 7.0)));
    assert!(waits(help("hunger", floor - 1.0, 7.0)));
    assert!(!waits(help("hygiene", floor, 7.0)), "nicht niedrig");
    assert!(!waits(help("hygiene", floor - 1.0, 0.0)), "hilft nicht");
    assert!(!waits(help("fun", 0.0, 7.0)), "Freizeit wartet");
    let hopeless = CandidateScore {
        total: -1.0,
        ..help("hygiene", 0.0, 7.0)
    };
    assert!(!waits(hopeless), "käme nie dran");
    assert!(!relief_first(&rules, std::slice::from_ref(&gig)), "allein");
}

/// Kandidat eines Tasks an einem Objekt (Notiz 0030); `candidate` bleibt
/// ohne Task-ID für die Tests der Auswahl.
fn task_candidate(task: &str, object: u32, total: f32) -> CandidateScore {
    CandidateScore {
        object_id: ObjectId(object),
        interaction_id: task.to_owned(),
        task_id: task.to_owned(),
        ..candidate(total)
    }
}

/// Notiz 0030 (Issue #65, E1 B): je Task nur die beste Instanz, bei
/// gleichem Score die erste der sortierten Liste (kleinste `ObjectId`);
/// Ereignis-Kandidaten derselben Task-ID bleiben daneben erhalten.
#[test]
fn distinct_candidates_keeps_best_instance_per_task() {
    let picked = |c: Vec<CandidateScore>| -> Vec<(String, u32, bool)> {
        distinct_candidates(c)
            .into_iter()
            .map(|c| (c.task_id, c.object_id.0, c.event.is_some()))
            .collect()
    };
    let entry = |task: &str, object: u32, event: bool| (task.to_owned(), object, event);

    // Bitgleiche Instanzen: nur die erste (kleinste `ObjectId`).
    let mut c = vec![
        task_candidate("faucet.drink", 1, 30.0),
        task_candidate("faucet.drink", 2, 30.0),
        task_candidate("faucet.drink", 3, 30.0),
        task_candidate("tv.watch", 4, 20.0),
    ];
    sort_candidates(&mut c);
    assert_eq!(
        picked(c),
        [entry("faucet.drink", 1, false), entry("tv.watch", 4, false)]
    );

    // Gleicher Task an verschiedenen Orten (Wegkosten): die bessere Instanz,
    // auch wenn ihre `ObjectId` größer ist.
    let mut c = vec![
        task_candidate("faucet.drink", 1, 25.0),
        task_candidate("faucet.drink", 9, 27.0),
        task_candidate("toilet.use", 5, 26.0),
    ];
    sort_candidates(&mut c);
    assert_eq!(
        picked(c),
        [
            entry("faucet.drink", 9, false),
            entry("toilet.use", 5, false)
        ]
    );

    // Ereignis-Kandidat (Ruf) derselben Task-ID: eigener Schlüssel; zwei
    // Rufe an verschiedene Objekte bleiben getrennt.
    let call = |object: u32| {
        let mut c = task_candidate("counter.handover", object, 40.0);
        c.event = Some(CallKey {
            object: ObjectId(object),
            interaction: "counter.handover".into(),
        });
        c
    };
    let mut c = vec![
        call(7),
        call(8),
        task_candidate("counter.handover", 7, 35.0),
        task_candidate("counter.handover", 8, 35.0),
    ];
    sort_candidates(&mut c);
    assert_eq!(
        picked(c),
        [
            entry("counter.handover", 7, true),
            entry("counter.handover", 8, true),
            entry("counter.handover", 7, false),
        ]
    );

    assert!(distinct_candidates(Vec::new()).is_empty());
}

/// Abnahme #65 (Notiz 0030): Ein zweites und drittes gleiches Objekt erhöht
/// die Chance des Tasks nicht und verdrängt keinen anderen Kandidaten aus der
/// Auswahl. Wohnraum mit N ∈ {1, 2, 3} Wasserhähnen und einem Fernseher;
/// Durst und Spaß so, dass beide Tasks in der Auswahl liegen. Ohne das
/// Zusammenfassen belegen bei N = 3 die Hähne alle drei Plätze.
#[test]
fn duplicate_objects_do_not_raise_the_odds() {
    let mut seen: Option<(f64, f64, Option<String>)> = None;
    for n in 1..=3u32 {
        let mut sim = SimWorld::new(3, &registry());
        sim.set_decision_logging(true);
        let living = place(&sim, "apt_1_living");
        for i in 1..=n {
            sim.spawn_object(ObjectId(i), "faucet", living).unwrap();
        }
        sim.spawn_object(ObjectId(10), "tv", living).unwrap();
        let agent = sim.spawn_agent(AgentId(1));
        let known = home_known(&sim);
        sim.place_agent(agent, living, known);
        // Hahn etwa 18, Fernseher etwa 17: beide in der Auswahl.
        set_needs(&mut sim, agent, &[("thirst", 52.0), ("fun", 28.0)]);

        decide_now(&mut sim, agent);

        let decision = sim.decision_log(agent).unwrap().latest().unwrap().clone();
        let shares = decision.selection_shares();
        let share_of = |task: &str| -> f64 {
            decision
                .candidates
                .iter()
                .zip(&shares)
                .filter(|(c, _)| c.task_id == task)
                .map(|(_, s)| s)
                .sum()
        };
        let (faucet, tv) = (share_of("faucet.drink"), share_of("tv.watch"));
        assert!(
            faucet > 0.0 && tv > 0.0,
            "N = {n}: beide in der Auswahl {shares:?}"
        );
        // Gleicher Wurf (gleicher Seed und Agent), gleiche Anteile, gleiche Wahl.
        let task = decision.chosen_candidate().map(|c| c.task_id.clone());
        assert!(decision.roll.is_some());
        match &seen {
            None => seen = Some((faucet, tv, task)),
            Some((f1, t1, task1)) => {
                assert!((faucet - f1).abs() < 1e-9, "N = {n}: {faucet} statt {f1}");
                assert!((tv - t1).abs() < 1e-9, "N = {n}: {tv} statt {t1}");
                assert_eq!(&task, task1, "N = {n}");
            }
        }
        // Bewertet werden alle Instanzen, protokolliert und gelost je Task eine.
        assert_eq!(decision.considered, n as usize + 1, "N = {n}");
        let tasks: Vec<(&str, u32)> = decision
            .candidates
            .iter()
            .map(|c| (c.task_id.as_str(), c.object_id.0))
            .collect();
        assert_eq!(tasks.len(), 2, "N = {n}: {tasks:?}");
        assert!(tasks.contains(&("faucet.drink", 1)), "N = {n}: {tasks:?}");
        assert!(tasks.contains(&("tv.watch", 10)), "N = {n}: {tasks:?}");
    }
}

#[test]
fn selection_pool_takes_top_three_positive_near_best() {
    let rules = PoolRules::from(&*RULES);
    let strict = PoolRules {
        min_share_of_best: 0.7,
        ..rules
    };
    let c: Vec<_> = [50.0, 40.0, 30.0, 29.0].map(candidate).into();
    assert_eq!(selection_pool(&c, &rules), vec![0, 1, 2]);
    // Der Anteil kommt aus `balance.ron`.
    assert_eq!(selection_pool(&c, &strict), vec![0, 1]);
    let c: Vec<_> = [50.0, 20.0, 10.0].map(candidate).into();
    assert_eq!(selection_pool(&c, &rules), vec![0]);
    let c: Vec<_> = [-1.0, -2.0].map(candidate).into();
    assert!(selection_pool(&c, &rules).is_empty());
    assert!(selection_pool(&[], &rules).is_empty());

    let c: Vec<_> = [30.0, 20.0, 10.0].map(candidate).into();
    let pool = [0, 1, 2];
    assert_eq!(weighted_pick(&c, &pool, 0.0), 0);
    assert_eq!(weighted_pick(&c, &pool, 0.49), 0);
    assert_eq!(weighted_pick(&c, &pool, 0.51), 1);
    assert_eq!(weighted_pick(&c, &pool, 0.999_999), 2);
}

/// Kandidat mit dem Score `total`, der `need` von `value` um `gain` hebt.
fn relief(total: f32, need: &str, value: f32, gain: f32) -> CandidateScore {
    CandidateScore {
        need_terms: vec![NeedTerm {
            need: need.into(),
            value,
            urgency: 1.0,
            weight: 1.0,
            gain,
            score: total,
        }],
        ..candidate(total)
    }
}

/// Issue #203: Steht bei Durst unter `critical_thirst` Trinken in der engeren
/// Wahl, gewinnt es bei jedem Wurf, auch vom letzten Platz aus. An der
/// Schwelle, bei zu kleinem Gewinn, für andere Bedürfnisse, mit Schwelle 0 und
/// ab Platz 4 gilt der gewöhnliche Wurf. Mehrere Durstlöscher losen unter sich.
#[test]
fn critical_thirst_beats_every_roll() {
    let rules = PoolRules::from(&*RULES);
    let off = PoolRules {
        critical_thirst: 0.0,
        ..rules
    };
    let floor = rules.critical_thirst;
    let gain = rules.pre_shift_min_gain;
    // Alle Plätze, die irgendein Wurf trifft.
    let hit = |rules: &PoolRules, c: &[CandidateScore]| -> BTreeSet<usize> {
        let pool = selection_pool(c, rules);
        (0..1000)
            .map(|i| weighted_pick(c, &pool, f64::from(i) / 1000.0))
            .collect()
    };
    let hungry = || relief(50.0, "hunger", 5.0, 60.0);
    let picked = |rules: &PoolRules, third| hit(rules, &[hungry(), candidate(45.0), third]);
    let all = BTreeSet::from([0, 1, 2]);
    let water = |value, gain| relief(40.0, "thirst", value, gain);
    assert_eq!(picked(&rules, water(floor - 1.0, gain)), [2].into());
    assert_eq!(picked(&rules, water(floor, gain)), all);
    assert_eq!(picked(&rules, water(floor - 1.0, gain - 1.0)), all);
    assert_eq!(picked(&off, water(0.0, gain)), all);
    // Außerhalb der engeren Wahl ändert Durst nichts: Dringenderes geht vor.
    let far = relief(20.0, "thirst", 0.0, gain);
    assert_eq!(picked(&rules, far), [0, 1].into());
    // Platz 4 gehört auch über dem Mindestanteil nicht zur engeren Wahl.
    let thirsty = || water(floor - 1.0, gain);
    let fourth = [hungry(), candidate(45.0), candidate(42.0), thirsty()];
    assert!(fourth[3].total >= rules.min_share_of_best * fourth[0].total);
    assert_eq!(hit(&rules, &fourth), all);
    // Zwei Durstlöscher: Der Wurf trifft beide, den Fremden dazwischen nie.
    let two = [
        relief(50.0, "thirst", floor - 1.0, gain),
        candidate(45.0),
        thirsty(),
    ];
    assert_eq!(hit(&rules, &two), [0, 2].into());
}

/// Issue #203 mit echtem Content: Durstig und hungrig zwischen Hahn und Herd
/// trinkt der Bewohner zuerst. Die Schwelle kommt aus `balance.ron`, und das
/// Protokoll nennt die Anteile, die wirklich galten.
#[test]
fn critical_thirst_comes_from_the_balance_and_shows_in_the_log() {
    let first_choices = |critical: f32| -> BTreeSet<String> {
        let mut reg = registry();
        free_cooking(&mut reg);
        reg.balance.decision.critical_thirst = critical;
        let choice = |seed| {
            let mut sim = SimWorld::new(seed, &reg);
            sim.set_decision_logging(true);
            let living = place(&sim, "apt_1_living");
            sim.spawn_object(ObjectId(1), "stove", living).unwrap();
            sim.spawn_object(ObjectId(2), "faucet", living).unwrap();
            let agent = sim.spawn_agent(AgentId(1));
            let known = home_known(&sim);
            sim.place_agent(agent, living, known);
            set_needs(&mut sim, agent, &[("thirst", 14.0), ("hunger", 14.0)]);
            decide_now(&mut sim, agent);
            let d = sim.decision_log(agent).unwrap().latest().unwrap();
            let task = d.chosen_candidate().unwrap().task_id.clone();
            let open = d.selection_shares().iter().filter(|&&s| s > 0.0).count();
            assert_eq!(open, if critical > 14.0 { 1 } else { 2 }, "{d:?}");
            task
        };
        (1..=20).map(choice).collect()
    };
    let drink = "faucet.drink".to_owned();
    assert_eq!(first_choices(15.0), [drink.clone()].into());
    assert_eq!(first_choices(14.0), [drink, "stove.cook".into()].into());
}

/// Issue #203: Ist der nahe Hahn nur kurz belegt, wartet der Durstige darauf,
/// statt sich an den Herd zu stellen. Das Protokoll nennt den Hahn.
#[test]
fn critical_thirst_awaits_the_busy_faucet() {
    for seed in 1..=10 {
        let mut reg = registry();
        free_cooking(&mut reg);
        let mut sim = SimWorld::new(seed, &reg);
        sim.set_decision_logging(true);
        sim.run_until(SimTime::at(0, 14, 0), true);
        let living = place(&sim, "apt_1_living");
        sim.spawn_object(ObjectId(1), "stove", living).unwrap();
        let faucet = sim.spawn_object(ObjectId(2), "faucet", living).unwrap();
        let agent = sim.spawn_agent(AgentId(1));
        let bakery = knows(&mut sim, agent, "bakery_floor");
        sim.spawn_object(ObjectId(3), "faucet", bakery).unwrap();
        let guest = sim.spawn_agent(AgentId(2));
        sim.place_agent(guest, living, KnownPlaces::default());
        set_needs(&mut sim, agent, &[("thirst", 14.0), ("hunger", 14.0)]);
        let busy_until = occupy(&mut sim, guest, faucet, "faucet.drink", 60);
        decide_now(&mut sim, agent);
        let first = sim.decision_log(agent).unwrap().latest().unwrap();
        let awaited = first.awaited_candidate().map(|c| c.task_id.as_str());
        assert_eq!(awaited, Some("faucet.drink"), "Seed {seed}: {first:?}");
        assert_eq!(first.next_wake, busy_until + 1);
    }
}

#[test]
fn known_places_remember_without_duplicates() {
    let mut k = KnownPlaces {
        home: Some(PlaceId(0)),
        recent: Vec::new(),
        permanent: Vec::new(),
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

    // Dauerhaft bekannte Orte landen nicht in `recent` und werden nie verdrängt.
    k.permanent = vec![PlaceId(99)];
    k.remember(PlaceId(99));
    assert!(!k.recent.contains(&PlaceId(99)));
    for p in 20..40 {
        k.remember(PlaceId(p));
    }
    assert_eq!(k.permanent, [PlaceId(99)]);
}

/// Review #25: Spieler wählen selbst; die Aktionswahl verbraucht keinen Zufall,
/// plant keine Weckung und protokolliert nichts.
#[test]
fn player_is_left_alone() {
    let mut reg = registry();
    free_cooking(&mut reg);
    let mut sim = SimWorld::new(4, &reg);
    sim.set_decision_logging(true);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(1), "stove", living).unwrap();
    let player = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(player, living, known);
    sim.world_mut()
        .entity_mut(player)
        .insert(crate::components::PlayerControlled);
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
            .all(|c| !c.is_staff && c.interaction_id == "test.breakfast"),
        "{:?}",
        decision.candidates
    );
}

/// Issue #79: Vor dem Kiosk des Viertels liegt der Gehweg D, nicht der Weg zum
/// Lager.
#[test]
fn front_of_the_kiosk_is_its_sidewalk() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    // Vom anderen Ende des Viertels, der Kiosk hat offen.
    let here = place(&sim, "main_street_west");
    let agents: Vec<Entity> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .values()
        .copied()
        .collect();
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(0, 10, 0);
    let world = sim.world();
    let front = Binding::Place(place(&sim, "sidewalk_d"));
    let source = BindingSource::FrontOf("kiosk".into());
    let bound: Vec<Binding> = agents
        .iter()
        .filter_map(|&agent| {
            let access = agent_access(world, agent);
            resolve_binding_source_in_world(world, agent, &source, here, &access)
        })
        .collect();
    // Nur wer den Kiosk kennt, findet hin.
    assert!(!bound.is_empty());
    assert!(bound.iter().all(|b| *b == front), "{bound:?}");
}

/// `FrontOf` nimmt nur Außenzonen: Ein Ausgang ins Haus zählt nicht, auch mit
/// der kleineren `PlaceId`.
#[test]
fn front_of_a_shop_is_outdoors() {
    let door = "PortalDef(a: \"bakery_floor\", b: \"street_main\"";
    let inner = "PortalDef(a: \"bakery_floor\", b: \"apt_1_bath\", kind: Passage, \
                 position: Some((6.0, 2.0))),";
    let district = DISTRICT.replace(door, &format!("{inner}\n        {door}"));
    let mut reg = Registry::load_dir("../../content").unwrap();
    reg.load_district_str(&district).unwrap();
    let places = PlaceIndex::from_registry(&reg);
    let [shop, bath, street] =
        ["bakery_floor", "apt_1_bath", "street_main"].map(|key| places.place_id(key).unwrap());
    assert_eq!(places.unit_exits(shop), [bath, street]);
    let front = front_of(&places, Binding::Place(shop));
    assert_eq!(front, Some(Binding::Place(street)));
}

/// Sicht eines Agenten ohne Rolle, Haushalt und Ort, nur für die Bewertung.
fn bare_view<'a>(
    needs: &[(&str, f32)],
    block: Option<&'a PlanBlock>,
    rates: &'a NeedRates,
) -> AgentView<'a> {
    let now = SimTime::at(0, 8, 0);
    let access = AccessContext::default();
    AgentView {
        id: AgentId(1),
        now,
        decision: &RULES,
        needs: Needs {
            values: needs.iter().map(|&(n, v)| (n.to_owned(), v)).collect(),
            updated_at: now,
        },
        personality: Personality::default(),
        location: None,
        known: None,
        visited: None,
        role: None,
        staff_role: None,
        block: block.map(|b| (b, now)),
        next_shift: None,
        departure: None,
        bedtime_end: None,
        route_memo: RouteMemo::new(&access),
        access,
        penalties: None,
        money: None,
        household: None,
        members: 0,
        pantry_need: 0,
        food_bank_need: 0,
        housed: None,
        owes_rent: false,
        household_id: None,
        pantry_stock: 0,
        carried: Vec::new(),
        capacity: CarryCapacity { bag_volume: 0 },
        rates: Cow::Borrowed(rates),
        rights: ActorRights::default(),
        statuses: Vec::new(),
        status_factors: BTreeMap::new(),
        job: None,
        job_places: Vec::new(),
        access_without_job: None,
        home_by: None,
    }
}

/// Issue #58: Die Werte aus `decision` erreichen die Welt und die Bewertung.
/// Jeder Wert ist hier ein anderer, damit eine Verwechslung auffällt.
#[test]
fn balance_decision_reaches_the_score() {
    let rules = DecisionBalance {
        route_cost_per_minute: 2.0,
        plan_penalty_hard: 7.0,
        plan_penalty_soft: 5.0,
        plan_penalty_open: 3.0,
        plan_bonus_morning: 11.0,
        preference_points: 4.0,
        ..DecisionBalance::default()
    };
    let mut reg = registry();
    reg.balance.decision = rules;
    let sim = SimWorld::new(1, &reg);
    assert_eq!(sim.world().resource::<DecisionRules>().0, rules);

    let curves = NeedCurves::from_registry(&reg);
    let rates = NeedRates::default();
    let block = |kind, hardness, tags: &[&str]| PlanBlock {
        kind,
        hardness,
        start_minute: 0,
        end_minute: 1440,
        allowed_tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    };
    let score = |rules: &'static DecisionBalance,
                 block: &PlanBlock,
                 needs: &[(&str, f32)],
                 tag: &str,
                 alarm| {
        let mut view = bare_view(needs, Some(block), &rates);
        view.decision = rules;
        view.personality.thrift = 1.0;
        let c = CandidateScore {
            route_ticks: 10 * SimTime::TICKS_PER_MINUTE,
            ..candidate(0.0)
        };
        let advertises = BTreeMap::from([(HYGIENE_NEED.to_owned(), 60)]);
        let tags = [tag.to_owned()];
        score_task(
            &view,
            &curves,
            &advertises,
            &tags,
            false,
            false,
            alarm,
            0.0,
            c,
        )
    };
    let rules: &'static DecisionBalance = Box::leak(Box::new(rules));
    let needs = [(HYGIENE_NEED, 80.0)];
    for (hardness, penalty) in [
        (BlockHardness::Hard, 7.0),
        (BlockHardness::Soft, 5.0),
        (BlockHardness::Open, 3.0),
    ] {
        let block = block(BlockKind::Leisure, hardness, &[]);
        let c = score(rules, &block, &needs, "cook", None);
        assert_eq!((c.route_cost, c.plan_penalty), (20.0, penalty));
        assert_eq!((c.plan_bonus, c.preference), (0.0, 4.0));
    }
    // Zu wenig Zeit bis zum Wecker zählt wie ein harter Block.
    let free = block(BlockKind::Leisure, BlockHardness::Open, &["cook"]);
    let alarm = Some(SimTime::at(0, 8, 30));
    assert_eq!(score(rules, &free, &needs, "cook", alarm).plan_penalty, 7.0);

    // Der Morgenbonus gilt bis zum geforderten Anteil: 20 von 60 Punkten.
    let morning = block(
        BlockKind::MorningRoutine,
        BlockHardness::Soft,
        &[MORNING_TAG],
    );
    let bonus = |rules| score(rules, &morning, &needs, MORNING_TAG, None).plan_bonus;
    assert_eq!(bonus(rules), 11.0);
    let strict = DecisionBalance {
        morning_min_gain_share: 0.4,
        ..*rules
    };
    assert_eq!(bonus(Box::leak(Box::new(strict))), 0.0);
}

/// Notiz 0107: Wer eine Wohnung mit Dusche hat, duscht lieber dort. Ohne Wohnung oder ohne eigene
/// Dusche gibt es keinen Abzug, und er gilt nur für Handlungen mit dem Tag.
#[test]
fn own_bath_beats_the_public_one() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let rates = NeedRates::default();
    let (world, places) = (sim.world(), sim.world().resource::<PlaceIndex>());
    let public = place(&sim, "community_washroom");
    let (shower, tv) = (
        &reg.interactions["shower.use"],
        &reg.interactions["tv.watch"],
    );
    let score = |home: &str, housed, at, interaction| {
        let known = KnownPlaces {
            home: Some(place(&sim, home)),
            ..KnownPlaces::default()
        };
        let mut view = bare_view(&[], None, &rates);
        (view.known, view.housed) = (Some(&known), Some(housed));
        away_bath(&view, places, world, at, interaction)
    };
    let own = place(&sim, "a_flat_1_bath");
    assert_eq!(score("a_flat_1_living", true, own, shower), 0.0);
    let away = -RULES.away_bath_points;
    assert_eq!(score("a_flat_1_living", true, public, shower), away);
    assert_eq!(score("a_flat_1_living", true, public, tv), 0.0);
    assert_eq!(score("a_flat_1_living", false, public, shower), 0.0);
    // Die Startwohnung des Spielers hat keine Dusche.
    assert_eq!(score("a_flat_2_room", true, public, shower), 0.0);
}

/// Issue #58: Anlass und Hauptbedürfnis folgen `min_occasion_urgency` und
/// `primary_need_share`, in der Bewertung wie in der Abkürzung davor.
#[test]
fn balance_decision_shapes_the_occasion() {
    let reg = registry();
    let curves = NeedCurves::from_registry(&reg);
    let rates = NeedRates::default();
    let mut def = reg.tasks["kiosk.buy_drink"].clone();
    def.advertises = BTreeMap::from([("hunger".to_owned(), 60), ("fun".to_owned(), 20)]);
    let offered = |share, min, needs: &[(&str, f32)]| {
        let rules = DecisionBalance {
            primary_need_share: share,
            min_occasion_urgency: min,
            ..DecisionBalance::default()
        };
        let mut view = bare_view(needs, None, &rates);
        view.decision = Box::leak(Box::new(rules));
        let scored = score_task(
            &view,
            &curves,
            &def.advertises,
            &def.allowed_in,
            false,
            false,
            None,
            0.0,
            candidate(0.0),
        );
        let offered = has_occasion(view.decision, &scored, &def.advertises);
        assert_eq!(
            offered,
            !lacks_occasion(&view, &curves, &def.allowed_in, &def.advertises, 0.0)
        );
        offered
    };
    // Satt, aber gelangweilt: `fun` bringt ein Drittel des größten Gewinns.
    let bored = [("hunger", 100.0), ("fun", 0.0)];
    assert!(!offered(0.5, 0.1, &bored));
    assert!(offered(0.3, 0.1, &bored));
    // Hunger 40 ist halb dringend.
    let peckish = [("hunger", 40.0), ("fun", 100.0)];
    assert!(offered(0.5, 0.4, &peckish));
    assert!(!offered(0.5, 0.6, &peckish));
}

/// `lacks_occasion` ist nur eine Abkürzung für [`has_occasion`]: Für jede
/// ausgelieferte Aufgabe, jeden Planblock und viele Bedürfnisstände lehnt sie
/// nichts ab, was die volle Bewertung anbietet. Umgekehrt übersieht sie nur
/// Aufgaben, denen ein Planbonus helfen könnte. Der Zuschlag eines
/// Status-Effekts schafft keinen Anlass.
#[test]
fn lacks_occasion_mirrors_the_full_score() {
    let mut reg = registry();
    // Zwei Aufgaben, die allein vom Planbonus leben können.
    for (id, need, tag) in [
        ("test.wash", HYGIENE_NEED, MORNING_TAG),
        ("test.nap", "energy", SLEEP_TAG),
    ] {
        let mut def = reg.tasks["kiosk.buy_drink"].clone();
        def.id = id.into();
        def.advertises = BTreeMap::from([(need.to_owned(), 60)]);
        def.allowed_in = vec![tag.into()];
        reg.tasks.insert(id.into(), def);
    }
    let curves = NeedCurves::from_registry(&reg);
    let rates = NeedRates::default();
    let factors = BTreeMap::from([SLEEP_TAG, "shop"].map(|tag| (tag.to_owned(), 2.0)));
    let block = |kind, hardness| PlanBlock {
        kind,
        hardness,
        start_minute: 0,
        end_minute: 1440,
        allowed_tags: Vec::new(),
    };
    let blocks = [
        None,
        Some(block(BlockKind::MorningRoutine, BlockHardness::Soft)),
        Some(block(BlockKind::Sleep, BlockHardness::Hard)),
        Some(block(BlockKind::Leisure, BlockHardness::Open)),
    ];
    let names: Vec<&str> = curves.0.keys().map(String::as_str).collect();
    let (mut skipped, mut saved) = (0, BTreeSet::new());
    for def in reg.tasks.values().filter(|t| t.inputs.is_empty()) {
        for low in &names {
            for value in 0..=100 {
                let needs: Vec<(&str, f32)> = names
                    .iter()
                    .map(|&n| (n, if n == *low { value as f32 } else { 100.0 }))
                    .collect();
                for block in &blocks {
                    let mut view = bare_view(&needs, block.as_ref(), &rates);
                    view.status_factors = factors.clone();
                    for household in [0.0, 1.0] {
                        let scored = score_task(
                            &view,
                            &curves,
                            &def.advertises,
                            &def.allowed_in,
                            false,
                            false,
                            None,
                            household,
                            candidate(0.0),
                        );
                        let offered = has_occasion(&RULES, &scored, &def.advertises);
                        let lacks = lacks_occasion(
                            &view,
                            &curves,
                            &def.allowed_in,
                            &def.advertises,
                            household,
                        );
                        let bonus = [SLEEP_TAG, MORNING_TAG]
                            .iter()
                            .any(|tag| def.allowed_in.iter().any(|t| t == tag));
                        let at = format!("{} bei {low} {value} in {block:?}", def.id);
                        assert!(!(lacks && offered), "{at}");
                        assert!(lacks || offered || bonus, "{at}");
                        skipped += usize::from(lacks);
                        let terms = scored.need_terms.iter();
                        let quiet = terms.fold(0.0, |max: f32, t| max.max(t.urgency));
                        if offered && quiet < RULES.min_occasion_urgency && scored.plan_bonus > 0.0
                        {
                            saved.insert(def.id.as_str());
                        }
                    }
                }
            }
        }
    }
    assert!(skipped > 0);
    assert!(
        saved.contains("test.wash") && saved.contains("test.nap"),
        "{saved:?}"
    );
}

/// Ein Task, der die eigene Rolle verlangt, ist auch fern vom Arbeitsort Pflicht
/// (Issue #79): voller Pflichtdruck in der Schicht, kein Planmalus auf dem Weg zu
/// ihr, außerhalb kein Druck. Ohne `HasRole` zählt weiter nur, wer Personal ist;
/// für Personal ändert `HasRole` nichts.
#[test]
fn own_role_tasks_are_duty_everywhere() {
    let reg = registry();
    let def = &reg.roles["craftsman"];
    let role = Role {
        role_id: def.id.clone(),
        workplace: None,
    };
    let job = &reg.tasks["craft.job"];
    let curves = NeedCurves::from_registry(&reg);
    let rates = NeedRates::default();
    let block = |kind, hardness| PlanBlock {
        kind,
        hardness,
        start_minute: 0,
        end_minute: 1440,
        allowed_tags: match kind {
            BlockKind::Work => def.duty_tags.clone(),
            _ => Vec::new(),
        },
    };
    let shift = block(BlockKind::Work, BlockHardness::Hard);
    let morning = block(BlockKind::MorningRoutine, BlockHardness::Soft);
    let score = |conditions: &[TaskCondition], is_staff, block, departure| {
        let mut view = bare_view(&[], Some(block), &rates);
        view.role = Some((&role, def));
        view.departure = departure;
        view.next_shift = departure;
        assert!(view.is_duty(&job.allowed_in));
        let c = CandidateScore {
            is_staff,
            ..candidate(0.0)
        };
        let own_role = view.has_own_role_condition(conditions);
        let c = score_task(
            &view,
            &curves,
            &job.advertises,
            &job.allowed_in,
            true,
            own_role,
            None,
            0.0,
            c,
        );
        (c.duty, c.plan_penalty)
    };
    let own = &job.conditions[..];
    let foreign = [TaskCondition::HasRole("baker".into())];
    let now = Some(SimTime::at(0, 8, 0));
    // Zu Beginn der Schicht gilt der halbe Druck, die Werbung ist 60.
    let pressure = |c: (f32, f32)| c.0 >= 30.0 && c.1 == 0.0;
    assert!(pressure(score(own, true, &shift, None)));
    for conditions in [own, &foreign, &[]] {
        assert_eq!(
            score(conditions, true, &shift, None),
            score(own, true, &shift, None),
            "am Arbeitsort"
        );
    }
    assert_eq!(
        score(own, false, &shift, None),
        score(own, true, &shift, None)
    );
    assert!(pressure(score(own, false, &morning, now)), "Aufbruch");
    for conditions in [&foreign[..], &[]] {
        assert_eq!(score(conditions, false, &shift, None), (0.0, 0.0));
        let leaving = score(conditions, false, &morning, now);
        assert_eq!(leaving, (0.0, RULES.plan_penalty_soft));
    }
    // Nach der Schicht drückt nichts mehr.
    assert_eq!(
        score(own, false, &morning, None),
        (0.0, RULES.plan_penalty_soft)
    );
}

/// Notiz 0012: Nach der Weckzeit bietet die Bewertung keinen Schlaf mehr an,
/// sonst schliefe ein erschöpfter NPC bis Schichtbeginn immer wieder einen
/// Tick lang. Vorher ist Schlaf im Angebot.
#[test]
fn no_sleep_offered_after_the_alarm() {
    use crate::day_plan::{DayPlans, Role};
    use crate::objects::WAKE_BUFFER_TICKS;
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, commuter) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "commuter")
        .unwrap();
    let shift = sim
        .world()
        .get::<DayPlans>(commuter)
        .unwrap()
        .next_shift_start(sim.now())
        .unwrap();
    for (now, offered) in [
        (SimTime(shift.ticks() - 3 * SimTime::TICKS_PER_HOUR), true),
        (SimTime(shift.ticks() - WAKE_BUFFER_TICKS), false),
    ] {
        sim.world_mut().resource_mut::<Clock>().now = now;
        set_needs(&mut sim, commuter, &[("energy", 0.0)]);
        let world = sim.world();
        let eval = evaluate(world, id, commuter, objects_by_place(world));
        assert_eq!(
            eval.candidates
                .iter()
                .any(|c| c.interaction_id == "bed.sleep"),
            offered,
            "um {now}"
        );
    }
}

/// Notiz 0014: In der Schlafenszeit legt sich auch ein ausgeruhter Bewohner
/// wieder hin; der Schlaf endet zur planmäßigen Weckzeit. Tagsüber gibt es
/// keinen Bonus.
#[test]
fn rested_resident_goes_back_to_bed_at_night() {
    use crate::day_plan::{DayPlans, Role};
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, retiree) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "retiree")
        .unwrap();
    // Tagsüber braucht Schlaf einen Anlass (Notiz 0017), also wenig Energie.
    for (now, energy, bonus) in [
        (SimTime::at(0, 3, 0), 100.0, PLAN_BONUS_BEDTIME),
        (SimTime::at(0, 14, 0), 40.0, 0.0),
    ] {
        sim.world_mut().resource_mut::<Clock>().now = now;
        set_needs(&mut sim, retiree, &[("energy", energy)]);
        let world = sim.world();
        let eval = evaluate(world, id, retiree, objects_by_place(world));
        let sleep = eval
            .candidates
            .iter()
            .find(|c| c.interaction_id == "bed.sleep")
            .unwrap_or_else(|| panic!("um {now} kein Bett angeboten"));
        assert_eq!(sleep.plan_bonus, bonus, "um {now}");
        if bonus == 0.0 {
            // Ausgeruht und ohne Schlafenszeit: kein Anlass, kein Bett.
            set_needs(&mut sim, retiree, &[("energy", 100.0)]);
            let world = sim.world();
            let eval = evaluate(world, id, retiree, objects_by_place(world));
            assert!(
                eval.candidates
                    .iter()
                    .all(|c| c.interaction_id != "bed.sleep"),
                "um {now}: ausgeruht kein Bett"
            );
        }
        if bonus > 0.0 {
            assert_eq!(
                eval.candidates[0].interaction_id, "bed.sleep",
                "um {now}: {:?}",
                eval.candidates[0]
            );
        }
    }
    // Startet der Schlaf um 03:00, endet er zur Weckzeit des Plans, nicht
    // erst nach 7–8 Stunden.
    let now = SimTime::at(0, 3, 0);
    sim.world_mut().resource_mut::<Clock>().now = now;
    let wake = sim
        .world()
        .get::<DayPlans>(retiree)
        .unwrap()
        .bedtime_end(now)
        .unwrap();
    assert!(wake < now + 7 * SimTime::TICKS_PER_HOUR, "Weckzeit {wake}");
    let world = sim.world();
    let eval = evaluate(world, id, retiree, objects_by_place(world));
    let bed = &eval.candidates[0];
    let ends_at = crate::objects::start_interaction_in_world(
        sim.world_mut(),
        retiree,
        bed.object_entity,
        "bed.sleep",
        None,
        crate::objects::InteractionContext::npc(true, false),
        None,
    )
    .unwrap();
    assert_eq!(ends_at, wake);
}

/// Notiz 0016: Wer durstig ist, trinkt vor dem Schlafen (Wasser ist nachts
/// erlaubt); ein Schlaf endet, bevor der Durst kritisch wird.
#[test]
fn thirst_wakes_the_sleeper() {
    use crate::day_plan::Role;
    use crate::needs::{NeedRates, needs_at};
    use crate::objects::{
        InteractionContext, ObjectCatalog, need_wake_time, start_interaction_in_world,
    };
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, retiree) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "retiree")
        .unwrap();
    // Schlafblock bis etwa 07:30.
    let now = SimTime::at(0, 2, 0);
    sim.world_mut().resource_mut::<Clock>().now = now;

    // Fast verdurstet: kein Schlaf, aber Wasser ohne Planstrafe.
    set_needs(&mut sim, retiree, &[("energy", 20.0), ("thirst", 12.0)]);
    let world = sim.world();
    let eval = evaluate(world, id, retiree, objects_by_place(world));
    assert!(
        !eval
            .candidates
            .iter()
            .any(|c| c.interaction_id == "bed.sleep"),
        "Schlaf trotz Durst angeboten"
    );
    let drink = eval
        .candidates
        .iter()
        .find(|c| c.interaction_id == "faucet.drink")
        .expect("Wasser angeboten");
    assert_eq!(drink.plan_penalty, 0.0);

    // Mit Durst 25 endet der Schlaf, wenn der Durst 15 erreicht: Netto
    // verliert ein Schlafender 10 − 7 = 3 pro Stunde.
    set_needs(&mut sim, retiree, &[("energy", 20.0), ("thirst", 25.0)]);
    let world = sim.world();
    let eval = evaluate(world, id, retiree, objects_by_place(world));
    let bed = eval
        .candidates
        .iter()
        .find(|c| c.interaction_id == "bed.sleep")
        .expect("Schlaf angeboten")
        .object_entity;
    let interaction = world.resource::<ObjectCatalog>().interactions["bed.sleep"].clone();
    let rates = world.resource::<NeedRates>();
    let needs = needs_at(
        world.get::<Needs>(retiree).unwrap(),
        now,
        rates,
        &Default::default(),
    );
    let wake = need_wake_time(&interaction.wake_below, &interaction, &needs, rates, now).unwrap();
    let expected = now + (10.0 / 3.0 * SimTime::TICKS_PER_HOUR as f64) as u64;
    assert!(
        wake.ticks().abs_diff(expected.ticks()) <= 1,
        "{wake} statt {expected}"
    );
    let ends_at = start_interaction_in_world(
        sim.world_mut(),
        retiree,
        bed,
        "bed.sleep",
        None,
        InteractionContext::npc(true, false),
        None,
    )
    .unwrap();
    assert_eq!(ends_at, wake);
}

/// Notiz 0016: Eine Pflicht im Arbeitsblock endet mit dem Block, auch wenn
/// die gezogene Dauer länger wäre (Pendelschicht in Abschnitten von 2–4 h).
#[test]
fn duty_ends_with_the_shift() {
    use crate::day_plan::{DayPlans, Role};
    use crate::objects::{
        InteractionContext, ObjectIndex, SmartObject, start_interaction_in_world,
    };
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let commuter = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .values()
        .copied()
        .find(|&e| sim.world().get::<Role>(e).unwrap().role_id == "commuter")
        .unwrap();
    let now = SimTime::at(0, 15, 0);
    sim.world_mut().resource_mut::<Clock>().now = now;
    let block = sim
        .world()
        .get::<DayPlans>(commuter)
        .unwrap()
        .block_at(now)
        .unwrap()
        .clone();
    assert_eq!(block.kind, BlockKind::Work);
    let shift_end = SimTime::at(0, 0, 0) + u64::from(block.end_minute) * SimTime::TICKS_PER_MINUTE;
    let work = sim
        .world()
        .resource::<ObjectIndex>()
        .0
        .values()
        .copied()
        .find(|&e| sim.world().get::<SmartObject>(e).unwrap().type_id == "outside_workplace")
        .unwrap();
    let ends_at = start_interaction_in_world(
        sim.world_mut(),
        commuter,
        work,
        "work.commuter_shift",
        None,
        InteractionContext::npc(true, true),
        Some(4 * SimTime::TICKS_PER_HOUR),
    )
    .unwrap();
    assert_eq!(ends_at, shift_end);
}

/// Notiz 0015: Der Wecker vor der Schicht beendet den Schlafblock; ab der
/// Weckzeit gilt die Morgenroutine, und das Bad kostet keine Planstrafe.
#[test]
fn alarm_starts_the_morning_routine() {
    use crate::day_plan::{DayPlans, Role};
    use crate::objects::WAKE_BUFFER_TICKS;
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, commuter) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "commuter")
        .unwrap();
    let world = sim.world();
    let shift = world
        .get::<DayPlans>(commuter)
        .unwrap()
        .next_shift_start(sim.now())
        .unwrap();
    let here = world.get::<Location>(commuter).unwrap().place;
    let work = world.get::<Role>(commuter).unwrap().workplace.unwrap();
    let route = world
        .resource::<PlaceIndex>()
        .route_ticks(here, work, &agent_access(world, commuter))
        .unwrap();
    let alarm = SimTime(shift.ticks() - route - WAKE_BUFFER_TICKS);
    for (now, kind, penalty) in [
        (
            SimTime(alarm.ticks() - SimTime::TICKS_PER_MINUTE),
            BlockKind::Sleep,
            RULES.plan_penalty_hard,
        ),
        (alarm, BlockKind::MorningRoutine, 0.0),
    ] {
        sim.world_mut().resource_mut::<Clock>().now = now;
        set_needs(&mut sim, commuter, &[("hygiene", 20.0)]);
        let world = sim.world();
        let eval = evaluate(world, id, commuter, objects_by_place(world));
        assert_eq!(eval.block.map(|b| b.0), Some(kind), "um {now}");
        let shower = eval
            .candidates
            .iter()
            .find(|c| c.interaction_id == "shower.use")
            .unwrap_or_else(|| panic!("um {now} keine Dusche angeboten"));
        assert_eq!(shower.plan_penalty, penalty, "um {now}");
    }
}

/// Notiz 0013: Zum Aufbruch (Schichtbeginn minus Weg und Vorlauf) zählt der
/// Pflichtdruck ohne Planstrafe, Untätige werden genau dann geweckt, und was
/// über den Aufbruch hinaus liefe, wird nicht angeboten.
#[test]
fn commuter_leaves_in_time_for_the_shift() {
    use crate::day_plan::{DayPlans, Role};
    let mut reg = registry();
    free_cooking(&mut reg);
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, commuter) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "commuter")
        .unwrap();
    let world = sim.world();
    let shift = world
        .get::<DayPlans>(commuter)
        .unwrap()
        .next_shift_start(sim.now())
        .unwrap();
    let here = world.get::<Location>(commuter).unwrap().place;
    let work = world.get::<Role>(commuter).unwrap().workplace.unwrap();
    let route = world
        .resource::<PlaceIndex>()
        .route_ticks(here, work, &agent_access(world, commuter))
        .unwrap();
    let departure = SimTime(shift.ticks() - route - DUTY_LEAD_TICKS);
    let minute = SimTime::TICKS_PER_MINUTE;

    let evaluate_at = |sim: &mut SimWorld, now: SimTime| {
        sim.world_mut().resource_mut::<Clock>().now = now;
        set_needs(sim, commuter, &[("hunger", 10.0)]);
        let world = sim.world();
        evaluate(world, id, commuter, objects_by_place(world))
    };
    let duty = |eval: &Evaluation| {
        eval.candidates
            .iter()
            .find(|c| c.interaction_id == "work.commuter_shift")
            .map(|c| (c.duty, c.plan_penalty))
            .unwrap()
    };

    let before = evaluate_at(&mut sim, SimTime(departure.ticks() - minute));
    assert_eq!(before.departure, Some(departure), "Weckung zum Aufbruch");
    assert_eq!(duty(&before).0, 0.0, "vor dem Aufbruch kein Pflichtdruck");
    let catalog = sim.world().resource::<ObjectCatalog>();
    for c in &before.candidates {
        let max = catalog.interactions[&c.interaction_id].duration.max_ticks();
        assert!(
            c.interaction_id == "work.commuter_shift"
                || before_end(departure, minute, c.route_ticks, max),
            "{} liefe über den Aufbruch hinaus",
            c.interaction_id
        );
    }
    assert!(
        !before
            .candidates
            .iter()
            .any(|c| c.interaction_id == "stove.cook"),
        "Kochen dauert zu lange"
    );

    let at = evaluate_at(&mut sim, departure);
    let (pressure, penalty) = duty(&at);
    assert!(pressure > 0.0, "zum Aufbruch zählt der Pflichtdruck");
    assert_eq!(penalty, 0.0, "der Weg beginnt noch in der Morgenroutine");
    assert_eq!(
        at.departure, None,
        "Aufbruch liegt nicht mehr in der Zukunft"
    );
}

/// Der erste Bewohner mit der Rolle `role`.
fn agent_with_role(sim: &SimWorld, role: &str) -> (AgentId, Entity) {
    let has = |e| sim.world().get::<crate::day_plan::Role>(e).unwrap().role_id == role;
    let agents = &sim.world().resource::<AgentIndex>().0;
    let found = agents.iter().find(|&(_, &e)| has(e));
    found.map(|(&id, &e)| (id, e)).unwrap()
}

/// Ein Pendler zu Hause am ersten Arbeitsmorgen im Mini-Viertel (Notiz 0053).
struct PreShift {
    sim: SimWorld,
    id: AgentId,
    commuter: Entity,
    /// Weckzeit: Beginn der Stunde vor dem Aufbruch.
    alarm: SimTime,
    departure: SimTime,
}

fn pre_shift_morning() -> PreShift {
    use crate::day_plan::{DayPlans, Role};
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    sim.set_decision_logging(true);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, commuter) = agent_with_role(&sim, "commuter");
    let world = sim.world();
    let shift = world
        .get::<DayPlans>(commuter)
        .unwrap()
        .next_shift_start(sim.now())
        .unwrap();
    let here = world.get::<Location>(commuter).unwrap().place;
    let work = world.get::<Role>(commuter).unwrap().workplace.unwrap();
    let route = world
        .resource::<PlaceIndex>()
        .route_ticks(here, work, &agent_access(world, commuter))
        .unwrap();
    PreShift {
        sim,
        id,
        commuter,
        alarm: SimTime(shift.ticks() - route - WAKE_BUFFER_TICKS),
        departure: SimTime(shift.ticks() - route - DUTY_LEAD_TICKS),
    }
}

impl PreShift {
    /// Kandidaten um `at` mit den Bedürfnissen `needs` (übrige bei 90).
    fn offered(&mut self, at: SimTime, needs: &[(&str, f32)]) -> BTreeSet<String> {
        self.sim.world_mut().resource_mut::<Clock>().now = at;
        set_needs(&mut self.sim, self.commuter, needs);
        candidates_for_test(self.sim.world(), self.id)
            .into_iter()
            .filter(|c| c.total > 0.0)
            .map(|c| c.task_id)
            .collect()
    }

    fn stove(&self) -> Entity {
        self.object("stove")
    }

    /// Das erste Objekt dieses Typs in der Wohnung.
    fn object(&self, type_id: &str) -> Entity {
        let world = self.sim.world();
        let here = world.get::<Location>(self.commuter).unwrap().place;
        let objects = objects_by_place(world);
        world
            .resource::<PlaceIndex>()
            .places_in_unit(here)
            .iter()
            .filter_map(|p| objects.get(p))
            .flatten()
            .map(|&(_, e)| e)
            .find(|&e| world.get::<SmartObject>(e).unwrap().type_id == type_id)
            .unwrap()
    }
}

/// Notiz 0053 (Issue #134): In der Stunde vor dem Aufbruch verdrängen
/// Bedürfnisse unter `pre_shift_floor` alles andere aus der Wahl, auch das
/// Händewaschen, das kaum hilft. Über der Schwelle und außerhalb dieser
/// Stunde bleibt die Auswahl offen.
#[test]
fn urgent_needs_come_first_before_the_shift() {
    let set = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let mut m = pre_shift_morning();
    let soon = m.alarm + 5 * SimTime::TICKS_PER_MINUTE;
    let low = RULES.pre_shift_floor - 1.0;
    // Dusche und Kochen fehlen beide: Durst und Blase warten.
    let needs = [
        ("hunger", low),
        ("hygiene", low),
        ("thirst", 35.0),
        ("bladder", 40.0),
    ];
    assert_eq!(m.offered(soon, &needs), set(&["food.cook", "shower.use"]));
    // Nur ein Bedürfnis liegt darunter: Es gewinnt sicher.
    let thirsty = [("thirst", low), ("hunger", 40.0), ("hygiene", 40.0)];
    assert_eq!(m.offered(soon, &thirsty), set(&["faucet.drink"]));
    let bladder = [("bladder", 25.0), ("thirst", 35.0), ("hunger", 40.0)];
    assert_eq!(m.offered(soon, &bladder), set(&["toilet.use"]));
    let hungry = [("hunger", 25.0), ("thirst", 35.0), ("bladder", 40.0)];
    assert_eq!(m.offered(soon, &hungry), set(&["food.cook"]));
    // Knapp über der Schwelle gilt die gewöhnliche Auswahl.
    let above = [
        ("hunger", RULES.pre_shift_floor),
        ("hygiene", RULES.pre_shift_floor),
        ("thirst", 35.0),
        ("bladder", 40.0),
    ];
    let ids = m.offered(soon, &above);
    for id in ["food.cook", "shower.use", "faucet.drink", "toilet.use"] {
        assert!(ids.contains(id), "{id}: {ids:?}");
    }
    // Vor dem Wecker (Schlafblock) und nach dem Aufbruch greift nichts.
    for at in [
        SimTime(m.alarm.ticks() - SimTime::TICKS_PER_MINUTE),
        m.departure,
    ] {
        let ids = m.offered(at, &needs);
        assert!(ids.len() > 2 || at == m.departure, "um {at}: {ids:?}");
        assert!(
            at != m.departure || ids.contains("work.commuter_shift"),
            "um {at}: {ids:?}"
        );
    }
}

/// Issue #58: Schwelle und geforderter Gewinn vor der Schicht kommen aus
/// `balance.ron` und sind zwei verschiedene Werte.
#[test]
fn pre_shift_floor_and_gain_come_from_the_balance() {
    let mut m = pre_shift_morning();
    let soon = m.alarm + 5 * SimTime::TICKS_PER_MINUTE;
    let needs = [("thirst", 40.0), ("hygiene", 60.0)];
    let mut offered = |floor, gain| {
        let mut rules = m.sim.world_mut().resource_mut::<DecisionRules>();
        rules.0.pre_shift_floor = floor;
        rules.0.pre_shift_min_gain = gain;
        m.offered(soon, &needs)
    };
    assert!(offered(30.0, 30.0).len() > 1);
    // Durst liegt jetzt unter der Schwelle, das Wasser bringt genug.
    let thirst = BTreeSet::from(["faucet.drink".to_owned()]);
    assert_eq!(offered(45.0, 30.0), thirst);
    // Verlangt die Regel mehr, als das Wasser bringt, hilft nichts mehr ab.
    assert_ne!(offered(45.0, 100.0), thirst);
}

/// Issue #58: Gibt es gerade keine Abhilfe, hält `pre_shift_floor` aus
/// `balance.ron` die Freizeit aus der Wahl.
#[test]
fn pre_shift_floor_from_the_balance_keeps_leisure_out() {
    let mut m = pre_shift_morning();
    let soon = m.alarm + 5 * SimTime::TICKS_PER_MINUTE;
    let mut offered = |floor| {
        let mut rules = m.sim.world_mut().resource_mut::<DecisionRules>();
        rules.0.pre_shift_floor = floor;
        // Mehr, als irgendeine Handlung bringt: Nichts gilt als Abhilfe.
        rules.0.pre_shift_min_gain = 200.0;
        // Ohne Abzug steht das Sofa auch am Morgen zur Wahl.
        rules.0.plan_penalty_soft = 0.0;
        m.offered(soon, &[("thirst", 40.0), ("fun", 5.0)])
    };
    assert!(offered(30.0).contains("sofa.relax"));
    let waiting = offered(45.0);
    assert!(waiting.contains("faucet.drink") && !waiting.contains("sofa.relax"));
}

/// Issue #58: Ob jemand vor der Schicht bald wieder nachsieht, hängt an
/// `min_occasion_urgency` aus `balance.ron`.
#[test]
fn pre_shift_recheck_follows_the_occasion_urgency() {
    let mut m = pre_shift_morning();
    let soon = m.alarm + 5 * SimTime::TICKS_PER_MINUTE;
    let mut recheck = |min_urgency| {
        let mut rules = m.sim.world_mut().resource_mut::<DecisionRules>();
        rules.0.min_occasion_urgency = min_urgency;
        m.offered(soon, &[("thirst", 40.0)]);
        let world = m.sim.world();
        evaluate(world, m.id, m.commuter, objects_by_place(world)).pre_shift_recheck
    };
    assert!(recheck(0.1));
    assert!(!recheck(1.0));
}

/// Issue #58: Wer in die engere Wahl kommt, entscheidet `min_share_of_best` aus
/// `balance.ron`, und das Protokoll nennt den Wert. Bei 1 gewinnt immer der beste
/// Score.
#[test]
fn choice_and_log_use_the_share_from_the_balance() {
    let run = |share: f32| {
        let mut reg = registry();
        reg.balance.decision.min_share_of_best = share;
        let mut sim = SimWorld::new(1, &reg);
        sim.set_decision_logging(true);
        sim.populate_district(&reg, "mini").unwrap();
        sim.run_until(SimTime::at(0, 12, 0), true);
        let world = sim.world();
        let agents = world.resource::<AgentIndex>().0.values();
        let logs = agents.flat_map(|&e| &world.get::<DecisionLog>(e).unwrap().entries);
        // Je Wahl: Hat ein schlechterer als der beste gewonnen?
        logs.filter_map(|d| {
            assert_eq!(d.pool_rules.min_share_of_best, share);
            let chosen = &d.candidates[d.chosen?];
            Some(chosen.total < d.candidates[0].total)
        })
        .collect::<Vec<bool>>()
    };
    let shipped = run(0.5);
    assert!(shipped.contains(&true), "{} Wahlen", shipped.len());
    let best = run(1.0);
    assert!(
        best.len() > 50 && !best.contains(&true),
        "{} Wahlen",
        best.len()
    );
}

/// Notiz 0053 (Issues #111, #134): Auch die kleineren Mahlzeiten haben
/// Vorrang, gerade bei großem Hunger: kalt essen am kaputten Herd und das
/// Personalessen des Bäckers, der vor der Schicht schon im Laden ist.
#[test]
fn small_meals_come_first_before_the_shift_too() {
    let mut m = pre_shift_morning();
    let soon = m.alarm + 5 * SimTime::TICKS_PER_MINUTE;
    let stove = m.stove();
    let world = m.sim.world_mut();
    let mut state = world.get_mut::<ObjectState>(stove).unwrap();
    state.set_flag("broken", true);
    for hunger in [20.0, 2.0] {
        let needs = [("hunger", hunger), ("thirst", 35.0), ("bladder", 40.0)];
        let ids = m.offered(soon, &needs);
        assert_eq!(
            ids,
            BTreeSet::from(["food.eat_cold".to_owned()]),
            "Hunger {hunger}"
        );
    }

    let mut sim = SimWorld::new(1, &registry());
    sim.populate_district(&registry(), "mini").unwrap();
    let (id, baker) = agent_with_role(&sim, "baker");
    let shop = place(&sim, "bakery_shop");
    sim.place_agent(baker, shop, KnownPlaces::default());
    let shift = sim
        .world()
        .get::<crate::day_plan::DayPlans>(baker)
        .unwrap()
        .next_shift_start(sim.now())
        .unwrap();
    let now = SimTime(shift.ticks() - 40 * SimTime::TICKS_PER_MINUTE);
    sim.world_mut().resource_mut::<Clock>().now = now;
    for hunger in [20.0, 2.0] {
        let needs = [("hunger", hunger), ("thirst", 35.0), ("bladder", 40.0)];
        set_needs(&mut sim, baker, &needs);
        let ids: Vec<String> = candidates_for_test(sim.world(), id)
            .into_iter()
            .map(|c| c.task_id)
            .collect();
        assert_eq!(
            ids.iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([&"staff.meal".to_owned()]),
            "Hunger {hunger}"
        );
    }
}

/// Notiz 0053: Am freien Sonntagmorgen gilt der Vorrang nicht, obwohl die
/// Schicht am Montag schon im Plan steht.
#[test]
fn no_priority_on_a_free_morning() {
    use crate::day_plan::{DayPlans, generate_day_plan};
    let mut m = pre_shift_morning();
    let role = registry().roles["commuter"].clone();
    let [sunday, monday] = [6, 7].map(|day| generate_day_plan(1, m.id, day, &role));
    let morning = sunday
        .blocks
        .iter()
        .find(|b| b.kind == BlockKind::MorningRoutine)
        .unwrap()
        .start_minute;
    let mut plans = m.sim.world_mut().get_mut::<DayPlans>(m.commuter).unwrap();
    (plans.current, plans.next) = (sunday, monday);
    let now = SimTime::at(6, 0, 0) + (u64::from(morning) + 5) * SimTime::TICKS_PER_MINUTE;
    let needs = [("hunger", 20.0), ("thirst", 35.0), ("bladder", 40.0)];
    let ids = m.offered(now, &needs);
    for id in ["food.cook", "faucet.drink", "toilet.use"] {
        assert!(ids.contains(id), "{id}: {ids:?}");
    }
}

/// Notiz 0053 (Issue #134): Der Herd ist belegt, Kochen also kein Kandidat.
/// Der hungrige Pendler sieht alle fünf Minuten wieder nach, statt bis zum
/// Aufbruch untätig zu bleiben, und kocht, sobald der Herd frei ist.
#[test]
fn hungry_commuter_rechecks_the_busy_stove() {
    let mut m = pre_shift_morning();
    let minute = SimTime::TICKS_PER_MINUTE;
    let stove = m.stove();
    let place = m.sim.world().get::<SmartObject>(stove).unwrap().place;
    m.sim.world_mut().resource_mut::<Clock>().now = m.alarm + 5 * minute;
    let guest = m.sim.spawn_agent(AgentId(1));
    m.sim.place_agent(guest, place, KnownPlaces::default());
    carry_groceries(&mut m.sim, guest, AgentId(1));
    let busy_until = crate::objects::start_interaction_in_world(
        m.sim.world_mut(),
        guest,
        stove,
        "stove.cook",
        None,
        crate::objects::InteractionContext::npc(true, false),
        Some(12 * minute),
    )
    .unwrap();
    set_needs(&mut m.sim, m.commuter, &[("hunger", 20.0)]);
    decide_now(&mut m.sim, m.commuter);
    let first = m.sim.decision_log(m.commuter).unwrap().latest().unwrap();
    assert_eq!(first.outcome, DecisionOutcome::Idle, "{first:?}");
    assert_eq!(first.next_wake, first.at + PRE_SHIFT_RECHECK_TICKS);

    // Danach auf den Tick genau (Issue #190).
    m.sim.run_until(busy_until + 2, true);
    assert_eq!(
        chosen_at(&m.sim, m.commuter, busy_until + 1).as_deref(),
        Some("food.cook"),
        "{:?}",
        m.sim.decision_log(m.commuter).unwrap().latest()
    );
}

/// Notiz 0053: Zum Wecker sind es genau 60 min bis zum Aufbruch, Fernsehen
/// (bis 60 min) passt also gerade noch. Ist die Dusche belegt und die Hygiene
/// niedrig, beginnt der Pendler es trotzdem nicht. Ohne dringendes Bedürfnis
/// darf er.
#[test]
fn no_leisure_while_the_shower_is_busy() {
    let mut m = pre_shift_morning();
    let at = m.alarm;
    let shower = m.object("shower");
    let bath = m.sim.world().get::<SmartObject>(shower).unwrap().place;
    m.sim.world_mut().resource_mut::<Clock>().now = at;
    let flatmate = m.sim.spawn_agent(AgentId(1));
    m.sim.place_agent(flatmate, bath, KnownPlaces::default());
    crate::objects::start_interaction_in_world(
        m.sim.world_mut(),
        flatmate,
        shower,
        "shower.use",
        None,
        crate::objects::InteractionContext::npc(true, false),
        Some(10 * SimTime::TICKS_PER_MINUTE),
    )
    .unwrap();
    let tv = "tv.watch";
    let urgent = m.offered(at, &[("hygiene", 24.0), ("fun", 0.0)]);
    assert!(!urgent.contains(tv), "{urgent:?}");
    let calm = m.offered(at, &[("hygiene", 90.0), ("fun", 0.0)]);
    assert!(calm.contains(tv), "{calm:?}");
}

/// Notiz 0053 (Issue #87): Wer kurz vor dem Wecker wach und untätig ist,
/// wacht zum Wecker auf und bekommt die ganze Morgenroutine, statt bis zu
/// einer Stunde weiter zu warten.
#[test]
fn idle_commuter_wakes_with_the_alarm() {
    let mut m = pre_shift_morning();
    let now = SimTime(m.alarm.ticks() - 5 * SimTime::TICKS_PER_MINUTE);
    m.sim.world_mut().resource_mut::<Clock>().now = now;
    set_needs(&mut m.sim, m.commuter, &[("hygiene", 25.0)]);
    decide_now(&mut m.sim, m.commuter);
    let log = m.sim.decision_log(m.commuter).unwrap();
    let decision = log.latest().unwrap();
    assert_eq!(decision.outcome, DecisionOutcome::Idle, "{decision:?}");
    assert_eq!(decision.next_wake, m.alarm);

    m.sim.run_until(m.alarm + 1, true);
    let log = m.sim.decision_log(m.commuter).unwrap();
    let decision = log.latest().unwrap();
    assert_eq!(decision.at, m.alarm);
    assert_eq!(decision.trigger, DecisionTrigger::PlanBlockChanged);
    assert_eq!(
        decision.chosen_candidate().map(|c| c.task_id.as_str()),
        Some("shower.use"),
        "{decision:?}"
    );
}

/// Endet eine Interaktion, die eine Minute vor `departure` beginnt, rechtzeitig?
fn before_end(departure: SimTime, minute: u64, route: u64, max: u64) -> bool {
    departure.ticks() - minute + route + max <= departure.ticks()
}

/// Wohnung mit Dusche und Wasserhahn, ein Rentner im Wohnraum, Uhr auf
/// `now` (Montag). Liefert Simulation, Rentner und Dusche (Notiz 0022).
fn retiree_with_shower(now: SimTime) -> (SimWorld, Entity, Entity) {
    let mut sim = SimWorld::new(1, &registry());
    sim.set_decision_logging(true);
    sim.world_mut().resource_mut::<Clock>().now = now;
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let shower = sim.spawn_object(ObjectId(1), "shower", bath).unwrap();
    sim.spawn_object(ObjectId(2), "faucet", living).unwrap();
    let retiree = spawn_role_agent(&mut sim, 1, "retiree", None, living);
    (sim, retiree, shower)
}

/// Notiz 0022 (Issue #64): In der Morgenroutine wird geduscht, auch ohne
/// spürbaren Hygienebedarf, aber nur einmal: Wer frisch geduscht ist, bekommt
/// keinen Bonus und keine Dusche. Außerhalb der Morgenroutine braucht die
/// Dusche weiter einen Anlass (Notiz 0017).
#[test]
fn morning_routine_showers_once_without_occasion() {
    // Rentner: Morgenroutine ab 07:30 ± 15 min für eine Stunde, 08:00 liegt
    // immer darin; 14:00 ist Freizeit.
    for (now, kind, hygiene, bonus) in [
        (
            SimTime::at(0, 8, 0),
            BlockKind::MorningRoutine,
            75.0,
            Some(RULES.plan_bonus_morning),
        ),
        (SimTime::at(0, 8, 0), BlockKind::MorningRoutine, 95.0, None),
        (SimTime::at(0, 14, 0), BlockKind::Leisure, 75.0, None),
    ] {
        let (mut sim, retiree, _) = retiree_with_shower(now);
        // Hygiene 75 ist ohne Morgenroutine kein Anlass (Dringlichkeit < 0,1).
        set_needs(&mut sim, retiree, &[("hygiene", hygiene)]);
        let world = sim.world();
        let eval = evaluate(world, AgentId(1), retiree, objects_by_place(world));
        assert_eq!(eval.block.map(|b| b.0), Some(kind), "um {now}");
        let shower = eval
            .candidates
            .iter()
            .find(|c| c.interaction_id == "shower.use");
        match bonus {
            Some(bonus) => {
                let shower = shower.unwrap_or_else(|| panic!("um {now} keine Dusche"));
                assert_eq!(shower.plan_bonus, bonus, "um {now}");
                assert_eq!(eval.candidates[0].interaction_id, "shower.use");
            }
            None => assert!(
                shower.is_none(),
                "um {now} mit Hygiene {hygiene} Dusche angeboten: {shower:?}"
            ),
        }
    }
}

/// Notiz 0022 (Issue #64): Ist die Dusche in der Morgenroutine belegt, wartet
/// der Agent, bis sie frei wird, und duscht dann, statt bis zum Blockende
/// untätig zu bleiben.
#[test]
fn occupied_morning_shower_is_awaited() {
    let now = SimTime::at(0, 8, 0);
    let (mut sim, retiree, shower) = retiree_with_shower(now);
    let flatmate = sim.spawn_agent(AgentId(2));
    let known = home_known(&sim);
    sim.place_agent(flatmate, place(&sim, "apt_1_bath"), known);
    let busy_until = crate::objects::start_interaction_in_world(
        sim.world_mut(),
        flatmate,
        shower,
        "shower.use",
        None,
        crate::objects::InteractionContext::npc(true, false),
        Some(10 * SimTime::TICKS_PER_MINUTE),
    )
    .unwrap();
    set_needs(&mut sim, retiree, &[("hygiene", 75.0)]);

    decide_now(&mut sim, retiree);
    let decision = sim.decision_log(retiree).unwrap().latest().unwrap();
    assert_eq!(decision.outcome, DecisionOutcome::Idle, "{decision:?}");
    assert_eq!(decision.next_wake, busy_until + 1, "wach, sobald frei");

    // Geweckt, sobald die Dusche frei ist; der Weg ins Bad dauert Sekunden.
    sim.run_until(busy_until + SimTime::TICKS_PER_MINUTE, true);
    let log = sim.decision_log(retiree).unwrap();
    assert!(
        log.entries.iter().any(|d| d.at == busy_until + 1
            && d.chosen_candidate().map(|c| c.interaction_id.as_str()) == Some("shower.use")),
        "{:?}",
        log.latest()
    );
    let active = sim.world().get::<ActiveInteraction>(retiree);
    assert_eq!(
        active.map(|a| a.interaction_id.as_str()),
        Some("shower.use"),
        "{:?}",
        sim.decision_log(retiree).unwrap().latest()
    );
}

/// Lässt `guest` das Objekt `ticks` lang benutzen; liefert das Ende.
fn occupy(
    sim: &mut SimWorld,
    guest: Entity,
    object: Entity,
    interaction: &str,
    ticks: u64,
) -> SimTime {
    crate::objects::start_interaction_in_world(
        sim.world_mut(),
        guest,
        object,
        interaction,
        None,
        crate::objects::InteractionContext::npc(true, false),
        Some(ticks),
    )
    .unwrap()
}

/// Gibt `guest` einen eigenen Haushalt und eine Zutat in die Tasche, damit er
/// am Herd kochen kann.
fn carry_groceries(sim: &mut SimWorld, guest: Entity, id: AgentId) {
    let household = HouseholdId(1);
    let world = sim.world_mut();
    world.entity_mut(guest).insert(HouseholdMember(household));
    world
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "groceries".into(),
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
}

/// Task, den `agent` genau zum Zeitpunkt `at` gewählt hat.
fn chosen_at(sim: &SimWorld, agent: Entity, at: SimTime) -> Option<String> {
    let log = sim.decision_log(agent).unwrap();
    let decision = log.entries.iter().find(|d| d.at == at)?;
    decision.chosen_candidate().map(|c| c.task_id.clone())
}

/// Montag 08:00: Rentner mit voller Blase im Wohnraum, sonst zufrieden,
/// Mitbewohner bei `guest_at`, eine Toilette im Bad.
fn retiree_with_toilet(guest_at: &str) -> (SimWorld, Entity, Entity, Entity) {
    retiree_with_toilet_at(SimTime::at(0, 8, 0), guest_at, "apt_1_bath")
}

/// [`retiree_with_toilet`] um `now`, die Toilette in `toilet_at`.
fn retiree_with_toilet_at(
    now: SimTime,
    guest_at: &str,
    toilet_at: &str,
) -> (SimWorld, Entity, Entity, Entity) {
    let (mut sim, retiree, _) = retiree_with_shower(now);
    let room = place(&sim, toilet_at);
    let toilet = sim.spawn_object(ObjectId(3), "toilet", room).unwrap();
    let flatmate = sim.spawn_agent(AgentId(2));
    let (at, known) = (place(&sim, guest_at), home_known(&sim));
    sim.place_agent(flatmate, at, known);
    set_needs(&mut sim, retiree, &[("bladder", 14.0), ("hygiene", 99.0)]);
    set_needs(&mut sim, flatmate, &[("bladder", 14.0)]);
    (sim, retiree, flatmate, toilet)
}

/// Der Bewohner ist im Wohnraum und kennt außerdem `other`.
fn knows(sim: &mut SimWorld, agent: Entity, other: &str) -> PlaceId {
    let (living, other) = (place(sim, "apt_1_living"), place(sim, other));
    let mut known = home_known(sim);
    known.permanent.push(other);
    sim.place_agent(agent, living, known);
    other
}

/// Issue #190 (Notiz 0022): Ist in der Morgenroutine die Toilette belegt und
/// sonst nichts zu tun, wacht auch ein Bewohner ohne Schicht im Tick nach dem
/// Freiwerden auf und benutzt sie.
#[test]
fn occupied_morning_toilet_is_awaited() {
    let (mut sim, retiree, flatmate, toilet) = retiree_with_toilet("apt_1_bath");
    let ticks = 7 * SimTime::TICKS_PER_MINUTE + 13;
    let busy_until = occupy(&mut sim, flatmate, toilet, "toilet.use", ticks);
    decide_now(&mut sim, retiree);
    let first = sim.decision_log(retiree).unwrap().latest().unwrap();
    assert_eq!(first.outcome, DecisionOutcome::Idle, "{first:?}");
    assert_eq!(first.next_wake, busy_until + 1);
    sim.run_until(busy_until + 2, true);
    let chosen = chosen_at(&sim, retiree, busy_until + 1);
    assert_eq!(chosen.as_deref(), Some("toilet.use"));
}

/// Issue #190: Dasselbe, wenn die Toilette erst reserviert ist, weil der
/// Mitbewohner noch auf dem Weg dorthin ist. Geweckt wird zu seiner Ankunft;
/// dann steht das Ende fest, und der Wartende wacht genau danach auf.
#[test]
fn reserved_morning_toilet_is_awaited() {
    let (mut sim, retiree, flatmate, _) = retiree_with_toilet("street_main");
    let (_, outcome) = begin_candidate_for_test(sim.world_mut(), AgentId(2), "toilet.use").unwrap();
    let DecisionOutcome::Travelling { arrival } = outcome else {
        panic!("{outcome:?}");
    };
    decide_now(&mut sim, retiree);
    let first = sim.decision_log(retiree).unwrap().latest().unwrap();
    assert_eq!(first.outcome, DecisionOutcome::Idle, "{first:?}");
    assert_eq!(first.next_wake, arrival + 1);
    sim.run_until(arrival + 2, true);
    let busy_until = sim.world().get::<ActiveInteraction>(flatmate).unwrap();
    let busy_until = busy_until.ends_at;
    let second = sim.decision_log(retiree).unwrap().latest().unwrap();
    assert_eq!((second.at, second.next_wake), (arrival + 1, busy_until + 1));
    sim.run_until(busy_until + 2, true);
    let chosen = chosen_at(&sim, retiree, busy_until + 1);
    assert_eq!(chosen.as_deref(), Some("toilet.use"));
}

/// Issue #190: Geweckt wird nur in der Morgenroutine und nur für ein Objekt im
/// selben Haus. Eine belegte Toilette am Nachmittag oder an einem entfernten
/// Ort lässt die übliche Untätigkeit.
#[test]
fn busy_slot_wakes_only_in_the_morning_and_at_home() {
    for (now, room) in [
        (SimTime::at(0, 14, 0), "apt_1_bath"),
        (SimTime::at(0, 8, 0), "street_main"),
    ] {
        let (mut sim, retiree, flatmate, toilet) = retiree_with_toilet_at(now, room, room);
        knows(&mut sim, retiree, "street_main");
        assert!(candidate_ids(&sim, AgentId(1)).contains(&"toilet.use".to_owned()));
        let ticks = 4 * SimTime::TICKS_PER_MINUTE;
        occupy(&mut sim, flatmate, toilet, "toilet.use", ticks);
        decide_now(&mut sim, retiree);
        let first = sim.decision_log(retiree).unwrap().latest().unwrap();
        assert_eq!(first.outcome, DecisionOutcome::Idle, "{room}: {first:?}");
        let idle = IDLE_MINUTES.0 * SimTime::TICKS_PER_MINUTE;
        assert!(first.next_wake >= now + idle, "{room}: {first:?}");
    }
}

/// Issue #190: Gewartet wird nur für [`PRE_SHIFT_NEEDS`]. Ein kurz belegtes
/// Sofa ersetzt das freie an einem anderen Ort nicht, eine Toilette schon.
#[test]
fn busy_sofa_does_not_replace_a_free_one_elsewhere() {
    let (mut sim, retiree, flatmate, toilet) =
        retiree_with_toilet_at(SimTime::at(0, 14, 0), "apt_1_bath", "apt_1_bath");
    let bakery = knows(&mut sim, retiree, "bakery_floor");
    let living = place(&sim, "apt_1_living");
    let sofa = sim.spawn_object(ObjectId(4), "sofa", living).unwrap();
    sim.spawn_object(ObjectId(5), "sofa", bakery).unwrap();
    sim.spawn_object(ObjectId(6), "toilet", bakery).unwrap();
    let needs = [("bladder", 14.0), ("comfort", 1.0), ("fun", 1.0)];
    set_needs(&mut sim, retiree, &needs);
    let guest = sim.spawn_agent(AgentId(3));
    sim.place_agent(guest, living, KnownPlaces::default());
    occupy(&mut sim, flatmate, toilet, "toilet.use", 60);
    occupy(&mut sim, guest, sofa, "sofa.relax", 60);
    let offered = |task: &str| -> Vec<(PlaceId, bool)> {
        let all = candidates_for_test(sim.world(), AgentId(1));
        let of_task = all.iter().filter(|c| c.task_id == task && c.total > 0.0);
        of_task.map(|c| (c.place, c.free_at.is_some())).collect()
    };
    assert_eq!(offered("sofa.relax"), [(bakery, false)]);
    assert_eq!(offered("toilet.use"), [(place(&sim, "apt_1_bath"), true)]);
}

/// Issue #190: Sind zwei Objekte belegt, weckt das früher freie, auch wenn der
/// Wurf auf das andere fiel (die Toilette tritt an die Stelle der entfernten).
#[test]
fn earliest_busy_slot_wakes_even_if_the_other_was_picked() {
    let (mut sim, retiree, flatmate, toilet) = retiree_with_toilet("apt_1_bath");
    let bakery = knows(&mut sim, retiree, "bakery_floor");
    sim.spawn_object(ObjectId(5), "toilet", bakery).unwrap();
    set_needs(&mut sim, retiree, &[("bladder", 14.0), ("hygiene", 20.0)]);
    let toilet_until = occupy(&mut sim, flatmate, toilet, "toilet.use", 100);
    let guest = sim.spawn_agent(AgentId(3));
    let bath = place(&sim, "apt_1_bath");
    sim.place_agent(guest, bath, KnownPlaces::default());
    let shower = sim.world().resource::<ObjectIndex>().0[&ObjectId(1)];
    let shower_until = occupy(&mut sim, guest, shower, "shower.use", 50);
    // Händewaschen fiele sonst neben der Toilette in den Wurf.
    let faucet = sim.world().resource::<ObjectIndex>().0[&ObjectId(2)];
    let mut state = sim.world_mut().get_mut::<ObjectState>(faucet).unwrap();
    state.set_flag("broken", true);
    decide_now(&mut sim, retiree);
    let first = sim.decision_log(retiree).unwrap().latest().unwrap();
    let awaited = first.awaited_candidate().expect("wartet");
    assert_eq!(awaited.task_id, "toilet.use");
    assert_eq!(awaited.free_at, Some(toilet_until + 1));
    assert_eq!(first.next_wake, shower_until + 1);
}

/// Issue #190: Warten zwei auf dieselbe Toilette, bekommt sie einer nach dem
/// anderen; der Ereignissprung ändert daran nichts.
#[test]
fn two_waiters_take_turns_with_and_without_fast_path() {
    let build = || {
        let (mut sim, retiree, flatmate, toilet) = retiree_with_toilet("apt_1_bath");
        let living = place(&sim, "apt_1_living");
        let second = spawn_role_agent(&mut sim, 3, "retiree", None, living);
        set_needs(&mut sim, second, &[("bladder", 14.0), ("hygiene", 99.0)]);
        let ticks = 3 * SimTime::TICKS_PER_MINUTE + 13;
        let free = occupy(&mut sim, flatmate, toilet, "toilet.use", ticks) + 1;
        let waiting = [retiree, second];
        for agent in waiting {
            decide_now(&mut sim, agent);
        }
        (sim, waiting, free)
    };
    let (mut full, ..) = build();
    let (mut fast, waiting, free) = build();
    for minute in 1..=30 {
        let t = SimTime::at(0, 8, minute);
        full.run_until(t, false);
        fast.run_until(t, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{t}");
    }
    let events = fast.drain_task_events();
    let starts = waiting.map(|e| {
        let id = fast.world().get::<Agent>(e).unwrap().id;
        let begins = |e: &&TaskEvent| {
            let started = matches!(e.kind, TaskEventKind::Started { .. });
            e.agent == id && e.task_id == "toilet.use" && started
        };
        events.iter().find(begins).expect("war auf der Toilette").at
    });
    assert_eq!(starts[0], free);
    // Der Zweite wartet höchstens einen Gang (2–5 min) länger.
    let next = free + 2 * SimTime::TICKS_PER_MINUTE..free + 6 * SimTime::TICKS_PER_MINUTE;
    assert!(next.contains(&starts[1]), "{starts:?}");
}

/// Issue #190: Kochen hat mehrere Schritte (Zutat holen, dann Herd). Ist der
/// Herd belegt, wacht der hungrige Bewohner ohne Schicht auf, sobald er frei
/// ist. Ohne Vorrat gibt es darauf nichts zu warten.
#[test]
fn occupied_stove_is_awaited_in_the_morning() {
    for pantry in [2, 0] {
        let (mut sim, id, entity) = cook_world_at(pantry, SimTime::at(0, 8, 0));
        sim.set_decision_logging(true);
        let guest = sim.spawn_agent(AgentId(9_999));
        let living = place(&sim, "apt_1_living");
        sim.place_agent(guest, living, KnownPlaces::default());
        let stove = sim.world().resource::<ObjectIndex>().0[&COOK_STOVE];
        let busy_until = sim.now() + 8 * SimTime::TICKS_PER_MINUTE + 13;
        carry_groceries(&mut sim, guest, AgentId(9_999));
        let ticks = busy_until - sim.now();
        assert_eq!(
            occupy(&mut sim, guest, stove, "stove.cook", ticks),
            busy_until
        );
        let blocked = candidate_ids(&sim, id);
        assert!(!blocked.iter().any(|t| t == "food.cook"), "{blocked:?}");
        decide_now(&mut sim, entity);
        let first = sim.decision_log(entity).unwrap().latest().unwrap();
        assert_eq!(first.outcome, DecisionOutcome::Idle, "{first:?}");
        if pantry == 0 {
            assert_ne!(first.next_wake, busy_until + 1);
            continue;
        }
        assert_eq!(first.next_wake, busy_until + 1);
        sim.run_until(busy_until + 2, true);
        let chosen = chosen_at(&sim, entity, busy_until + 1);
        assert_eq!(chosen.as_deref(), Some("food.cook"));
    }
}

/// Issue #190 (Notiz 0028): Der Handwerker sitzt durstig oder mit voller Blase
/// am Feierabend zu Hause, Hahn oder Toilette sind belegt. Ist das Objekt
/// früher frei, als er in der Werkstatt wäre, fährt er nicht, sondern wacht
/// auf, wenn es frei wird. Dauert es länger oder ist es kaputt, bleibt die
/// Werkstatt in der Wahl.
#[test]
fn craftsman_waits_at_home_instead_of_driving_to_the_workshop() {
    let minute = SimTime::TICKS_PER_MINUTE;
    for (need, type_id, task) in [
        ("thirst", "faucet", "faucet.drink"),
        ("bladder", "toilet", "toilet.use"),
    ] {
        // Nur reserviert: Der andere ist noch auf dem Weg dorthin.
        for (busy, reserved, broken, drives) in [
            (Some(4 * minute + 13), false, false, false),
            (None, true, false, false),
            (Some(50 * minute), false, false, true),
            (None, false, true, true),
        ] {
            let mut sim = SimWorld::new(1, &registry());
            sim.set_decision_logging(true);
            sim.populate_district(&registry(), "mini").unwrap();
            sim.world_mut().resource_mut::<Clock>().now = SimTime::at(0, 18, 0);
            let everyone: Vec<Entity> = {
                let index = sim.world().resource::<AgentIndex>();
                index.0.values().copied().collect()
            };
            for e in everyone {
                set_needs(&mut sim, e, &[]);
            }
            let (id, craftsman) = agent_with_role(&sim, "craftsman");
            set_needs(&mut sim, craftsman, &[(need, 14.0)]);
            let home = place(&sim, "a_flat_5_living");
            let known = sim.world().get::<KnownPlaces>(craftsman).unwrap().clone();
            sim.place_agent(craftsman, home, known);
            let object = {
                let key = format!("a_flat_5_{type_id}");
                let object = crate::population::object_id("mini", &key);
                sim.world().resource::<ObjectIndex>().0[&object]
            };
            let room = sim.world().get::<SmartObject>(object).unwrap().place;
            let guest = sim.spawn_agent(AgentId(1));
            sim.place_agent(guest, room, KnownPlaces::default());
            let mut busy_until = busy.map(|t| occupy(&mut sim, guest, object, task, t));
            if reserved {
                let (stairs, mut known) = (place(&sim, "a_stairs_0"), KnownPlaces::default());
                known.home = Some(home);
                sim.place_agent(guest, stairs, known);
                set_needs(&mut sim, guest, &[(need, 14.0)]);
                let (c, outcome) =
                    begin_candidate_for_test(sim.world_mut(), AgentId(1), task).unwrap();
                let DecisionOutcome::Travelling { arrival } = outcome else {
                    panic!("{outcome:?}");
                };
                assert_eq!(c.place, room);
                busy_until = Some(arrival);
            }
            if broken {
                let mut state = sim.world_mut().get_mut::<ObjectState>(object).unwrap();
                state.set_flag("broken", true);
            }
            let case = format!("{task}, belegt {busy:?}, reserviert {reserved}, kaputt {broken}");
            let shop = place(&sim, "craft_shop");
            let offered = candidates_for_test(sim.world(), id);
            let offered = offered.iter().filter(|c| c.task_id == task);
            let at: Vec<PlaceId> = offered.map(|c| c.place).collect();
            if drives {
                assert!(at.contains(&shop), "{case}: {at:?}");
                continue;
            }
            // Warten steht mit eigenem Gewicht zur Wahl, sonst gewänne neben
            // ihm z. B. Fernsehen.
            assert_eq!(at, [room], "{case}");
            let free = busy_until.unwrap() + 1;
            decide_now(&mut sim, craftsman);
            let first = sim.decision_log(craftsman).unwrap().latest().unwrap();
            assert_eq!(first.outcome, DecisionOutcome::Idle, "{case}: {first:?}");
            assert_eq!(first.next_wake, free, "{case}");
            let awaited = first.awaited_candidate().map(|c| c.task_id.as_str());
            assert_eq!(awaited, Some(task), "{case}");
            if reserved {
                continue;
            }
            sim.run_until(free + 1, true);
            let chosen = sim.world().get::<CurrentTask>(craftsman).unwrap();
            assert_eq!((chosen.task_id.as_str(), chosen.place), (task, room));
        }
    }
}

/// Notiz 0019: Der Geldkosten-Term hängt an der Haushaltskasse und an der
/// Sparsamkeit; `MoneyAtLeast` über dem Kassenstand nimmt den Kandidaten aus
/// der Wahl.
#[test]
fn money_cost_and_money_condition_shape_candidates() {
    use crate::day_plan::Role;
    use crate::economy::money_cost;
    use city_core::FlowCategory;
    use city_core::rules::{Condition, Effect, MoneyParty};
    let price = Money::from_euros(50);
    let mut reg = registry();
    free_cooking(&mut reg);
    let cook = reg.interactions["stove.cook"].clone();
    let mut paid = cook.clone();
    paid.id = "test.cook_paid".into();
    paid.effects.push(Effect::TransferMoney {
        from: MoneyParty::ActorHousehold,
        to: MoneyParty::OutsideWorld(FlowCategory::Wholesale),
        amount: price,
    });
    let mut locked = cook.clone();
    locked.id = "test.cook_locked".into();
    locked
        .conditions
        .push(Condition::MoneyAtLeast(Money::from_euros(1_000_000)));
    for interaction in [paid, locked] {
        reg.objects
            .get_mut("stove")
            .unwrap()
            .interactions
            .push(interaction.id.clone());
        reg.insert_interaction(interaction).unwrap();
    }
    reg.validate().unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let (id, retiree) = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| (id, e))
        .find(|&(_, e)| sim.world().get::<Role>(e).unwrap().role_id == "retiree")
        .unwrap();
    // Ohne Hunger fehlt dem Kochen seit #46 der Anlass, dann gäbe es keine Kandidaten.
    set_needs(&mut sim, retiree, &[("hunger", 10.0)]);
    let world = sim.world();
    let balance = crate::economy::household_balance(world, retiree).unwrap();
    assert!(balance > price);
    let thrift = world.get::<Personality>(retiree).unwrap().thrift;
    let eval = evaluate(world, id, retiree, objects_by_place(world));
    let find = |interaction: &str| {
        eval.candidates
            .iter()
            .filter(|c| c.interaction_id == interaction)
            .min_by_key(|c| c.route_ticks)
    };
    let (free, paid) = (find("stove.cook").unwrap(), find("test.cook_paid").unwrap());
    assert_eq!(free.object_id, paid.object_id);
    assert_eq!(free.money_cost, 0.0);
    assert_eq!(
        paid.money_cost,
        money_cost(price, Some(balance), thrift, &RULES)
    );
    assert!(paid.money_cost > 0.0);
    assert!(
        (free.total - paid.total - paid.money_cost).abs() < 1e-4,
        "{} vs {}",
        free.total,
        paid.total
    );
    assert!(find("test.cook_locked").is_none());
}

/// Entwurf 6.4: Der Besuch eines Ladens zählt über alle Orte seiner Einheit
/// (früheste Ankunft, spätestes Ende); ohne Besuch keiner.
#[test]
fn shop_visit_counts_over_the_unit() {
    let sim = SimWorld::new(1, &registry());
    let places = sim.world().resource::<PlaceIndex>();
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    let t = |h, m| SimTime::at(0, h, m);
    let visits = BTreeMap::from([
        (living, (t(8, 0), t(8, 10))),
        (bath, (t(7, 50), t(8, 5))),
        (bakery, (t(9, 0), t(9, 5))),
    ]);
    assert_eq!(
        visit_in_unit(places, &visits, living),
        Some((t(7, 50), t(8, 10)))
    );
    assert_eq!(
        visit_in_unit(places, &visits, bath),
        Some((t(7, 50), t(8, 10)))
    );
    assert_eq!(
        visit_in_unit(places, &visits, bakery),
        Some((t(9, 0), t(9, 5)))
    );
    assert_eq!(visit_in_unit(places, &BTreeMap::new(), bakery), None);
}

/// Entwurf 6.4: Öffnung und Personal gelten bei Ankunft **und** am Ende des
/// Aufenthalts.
#[test]
fn shop_conditions_hold_at_arrival_and_end() {
    let mut sim = SimWorld::new(1, &registry());
    sim.run_until(SimTime::at(0, 4, 30), true);
    let bakery = place(&sim, "bakery_floor");
    spawn_role_agent(&mut sim, 2, "baker", Some(bakery), bakery);
    let t = |h, m| SimTime::at(0, h, m);
    let places = sim.world().resource::<PlaceIndex>();
    let access = AccessContext::default();
    // Geöffnet 07–18.
    let open = |visit| admission_open(places, &access, bakery, visit);
    assert!(open((t(17, 0), t(17, 50))));
    assert!(!open((t(17, 0), t(18, 10))));
    assert!(!open((t(6, 50), t(7, 10))));
    // Schicht 05–13 (±10 Minuten); der Bäcker selbst zählt für sich nicht.
    let duty = |buyer, visit| staff_on_duty(sim.world(), buyer, bakery, visit);
    let buyer = AgentId(99);
    assert!(duty(buyer, (t(8, 0), t(12, 40))));
    assert!(!duty(buyer, (t(8, 0), t(13, 20))));
    assert!(!duty(buyer, (t(4, 40), t(8, 0))));
    assert!(!duty(AgentId(2), (t(8, 0), t(12, 40))));
}

/// Issue #51 (Entwurf 1.3): Mit Kundenfenster gilt bei Ankunft von außen der
/// letzte Einlass, wer schon im Laden ist, erreicht ihn als Weg immer, und
/// `admission_open` prüft die Ankunft vom Ort des Kontexts aus und das Ende
/// im Laden bis zum Ladenschluss.
#[test]
fn customer_window_steers_arrival_and_admission() {
    use city_content::{CustomerHours, CustomerWindow};
    let mut sim = SimWorld::new(1, &registry());
    let bakery = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    let t = |h, m| SimTime::at(0, h, m);
    let mut hours = CustomerHours::default();
    hours.unit_of.insert(bakery, 0);
    hours.windows.insert(
        bakery,
        BTreeMap::from([(
            0,
            vec![CustomerWindow {
                opens: t(7, 0),
                last_entry: t(12, 45),
                closes: t(13, 0),
            }],
        )]),
    );
    sim.world_mut()
        .insert_resource(CustomerHoursView(std::sync::Arc::new(hours)));
    let view = sim.world().resource::<CustomerHoursView>();
    let places = sim.world().resource::<PlaceIndex>();
    let outside = AccessContext {
        customer_hours: view.for_access(),
        inside: Some(street),
        ..AccessContext::default()
    };
    let r = places.route_ticks(street, bakery, &outside).unwrap();
    let before = |time: SimTime, ticks| SimTime::from_ticks(time.ticks() - ticks);
    // Ankunft genau vor dem letzten Einlass: erreichbar; genau dabei nicht.
    assert_eq!(
        places.route_ticks_on_arrival(street, bakery, before(t(12, 45), r + 1), &outside),
        Some(r)
    );
    assert_eq!(
        places.route_ticks_on_arrival(street, bakery, before(t(12, 45), r), &outside),
        None
    );
    // Schon drin: als Weg erreichbar, auch nachts.
    assert_eq!(
        places.route_ticks_on_arrival(bakery, bakery, t(20, 0), &outside),
        Some(0)
    );
    // Ankunft von außen bis zum letzten Einlass, Ende bis Ladenschluss.
    assert!(admission_open(
        places,
        &outside,
        bakery,
        (t(12, 0), t(12, 55))
    ));
    assert!(!admission_open(
        places,
        &outside,
        bakery,
        (t(12, 50), t(12, 55))
    ));
    assert!(!admission_open(
        places,
        &outside,
        bakery,
        (t(12, 0), t(13, 0))
    ));
    // Drin: Ankunft bis Ladenschluss.
    let inside = AccessContext {
        inside: Some(bakery),
        ..outside.clone()
    };
    assert!(admission_open(
        places,
        &inside,
        bakery,
        (t(12, 50), t(12, 59))
    ));
    assert!(!admission_open(
        places,
        &inside,
        bakery,
        (t(12, 50), t(13, 5))
    ));
    // Ohne Betrieb (leere Sicht) gelten die Öffnungszeiten (07–18).
    assert!(CustomerHoursView::default().for_access().is_none());
    let plain = AccessContext::default();
    assert!(admission_open(
        places,
        &plain,
        bakery,
        (t(15, 0), t(15, 10))
    ));
}

/// Issue #52 (Entwurf 3.5, K10): Seit `stove.cook` eine Zutat verbraucht,
/// unterscheidet sich `free_cooking` vom Content: ohne `ConsumeTag`, auch für
/// den Spieler. Die Registry bleibt gültig.
#[test]
fn free_cooking_differs_from_shipped_stove_cook() {
    let shipped = registry();
    let mut reg = registry();
    free_cooking(&mut reg);
    let free = &reg.interactions["stove.cook"];
    assert_ne!(free, &shipped.interactions["stove.cook"]);
    assert!(
        shipped.interactions["stove.cook"]
            .effects
            .contains(&city_core::rules::Effect::ConsumeTag("ingredient".into()))
    );
    assert!(
        !free
            .effects
            .iter()
            .any(|e| matches!(e, city_core::rules::Effect::ConsumeTag(_)))
    );
    assert_eq!(
        free.advertises,
        shipped.interactions["stove.cook"].advertises
    );
    reg.validate().unwrap();
}

// ---------------------------------------------------------------------------
// Kochen mit Vorrat (Issue #52, Entwurf 3, 14.2)
// ---------------------------------------------------------------------------

use crate::execution::{TaskEvent, TaskEventKind};
use crate::goods::{CarrySlot, CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
use crate::test_support::household_members;
use city_content::ExecutionMode;

/// Herd der Kochwelt.
const COOK_STOVE: ObjectId = ObjectId(2);

/// Kochwelt: Haushalt aus einem Arbeitslosen in `apt_1` mit Kühlschrank
/// ([`HH_FRIDGE`]) und Herd ([`COOK_STOVE`]) im Wohnraum, `pantry`
/// Portionen Startvorrat; Montag 12:00, vor jeder Haushaltsaufgabe. Liefert
/// die Welt, den Agenten und seine Entity.
fn cook_world(pantry: u32) -> (SimWorld, AgentId, Entity) {
    cook_world_at(pantry, SimTime::at(0, 12, 0))
}

/// [`cook_world`] mit der Uhr auf `start`.
fn cook_world_at(pantry: u32, start: SimTime) -> (SimWorld, AgentId, Entity) {
    let mut reg = household_registry(&["unemployed"], 30);
    reg.balance.household.start_pantry_per_member = pantry;
    let mut sim = household_world_from(&reg, 3, start);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(COOK_STOVE, "stove", living).unwrap();
    let (_, members) = household_members(&sim);
    let id = members[0];
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    set_needs(&mut sim, entity, &[("hunger", 15.0)]);
    (sim, id, entity)
}

fn fridge_qty(sim: &SimWorld) -> u32 {
    sim.world()
        .resource::<Items>()
        .in_object(HH_FRIDGE)
        .map(|(_, i)| i.qty)
        .sum()
}

fn carried_qty(sim: &SimWorld, id: AgentId) -> u32 {
    sim.world()
        .resource::<Items>()
        .carried_by(id)
        .map(|(_, i)| i.qty)
        .sum()
}

fn consumed_groceries(sim: &SimWorld) -> u64 {
    sim.world()
        .resource::<Items>()
        .counters()
        .consumed
        .get("groceries")
        .copied()
        .unwrap_or(0)
}

fn candidate_ids(sim: &SimWorld, id: AgentId) -> Vec<String> {
    candidates_for_test(sim.world(), id)
        .into_iter()
        .map(|c| c.task_id)
        .collect()
}

/// `food.cook` nimmt genau eine Portion aus dem Kühlschrank und verbraucht
/// sie am Herd (Entwurf 3.1): Vorrat −1, Verbrauch +1, Hunger +65.
#[test]
fn cook_task_consumes_one_portion() {
    let (mut sim, id, entity) = cook_world(2);
    assert_eq!(fridge_qty(&sim), 2);
    assert!(candidate_ids(&sim, id).iter().any(|t| t == "food.cook"));
    let (_, outcome) = begin_candidate_for_test(sim.world_mut(), id, "food.cook").unwrap();
    assert!(
        matches!(
            outcome,
            DecisionOutcome::Started { .. } | DecisionOutcome::Travelling { .. }
        ),
        "{outcome:?}"
    );
    let mut events = Vec::new();
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id && e.task_id == "food.cook" && matches!(e.kind, TaskEventKind::Finished)
    });
    assert_eq!(fridge_qty(&sim), 1);
    assert_eq!(carried_qty(&sim, id), 0);
    assert_eq!(consumed_groceries(&sim), 1);
    let hunger = sim.world().get::<Needs>(entity).unwrap().values["hunger"];
    assert!(hunger > 70.0, "Hunger {hunger}");
}

/// Issue #94: Isst jemand am Kühlschrank (Slot `use` belegt), ist Kochen
/// weiter Kandidat, und die Zutat kommt neben ihm heraus.
#[test]
fn cook_takes_ingredient_while_someone_eats_at_the_fridge() {
    let (mut sim, id, _) = cook_world(2);
    let fridge = sim.world().resource::<ObjectIndex>().0[&HH_FRIDGE];
    sim.world_mut()
        .get_mut::<ObjectState>(fridge)
        .unwrap()
        .occupied_slots
        .insert("use".into(), AgentId(9_999));
    assert!(candidate_ids(&sim, id).iter().any(|t| t == "food.cook"));
    begin_candidate_for_test(sim.world_mut(), id, "food.cook").unwrap();
    let mut events = Vec::new();
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id && e.task_id == "food.cook" && matches!(e.kind, TaskEventKind::Finished)
    });
    assert_eq!(fridge_qty(&sim), 1);
}

/// Ohne Vorrat ist Kochen kein Kandidat, weder als Task noch am Herd
/// (Entwurf 3.1, 5.12).
#[test]
fn no_cook_candidate_without_pantry() {
    let (sim, id, _) = cook_world(0);
    let ids = candidate_ids(&sim, id);
    assert!(
        !ids.iter().any(|t| t == "food.cook" || t == "stove.cook"),
        "{ids:?}"
    );
}

/// Issue #111 (Notiz 0053): Ist der Herd kaputt, isst der Bewohner eine
/// Zutat kalt und wird davon halb satt. Bei heilem Herd ist das nie Kandidat,
/// mit einer Zutat in der Tasche auch nicht am Herd selbst; ohne Vorrat gibt
/// es auch am kaputten Herd nichts.
#[test]
fn cold_meal_only_with_a_broken_stove() {
    let cold = |ids: &[String]| {
        ids.iter()
            .any(|t| t == "food.eat_cold" || t == "stove.eat_cold")
    };
    let break_stove = |sim: &mut SimWorld| {
        let stove = sim.world().resource::<crate::objects::ObjectIndex>().0[&COOK_STOVE];
        sim.world_mut()
            .get_mut::<ObjectState>(stove)
            .unwrap()
            .set_flag("broken", true);
    };
    let (mut sim, id, entity) = cook_world(2);
    assert!(!cold(&candidate_ids(&sim, id)), "Herd heil");
    break_stove(&mut sim);
    let ids = candidate_ids(&sim, id);
    assert!(ids.iter().any(|t| t == "food.eat_cold"), "{ids:?}");
    assert!(!ids.iter().any(|t| t == "food.cook"), "{ids:?}");
    begin_candidate_for_test(sim.world_mut(), id, "food.eat_cold").unwrap();
    let mut events = Vec::new();
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id && e.task_id == "food.eat_cold" && matches!(e.kind, TaskEventKind::Finished)
    });
    assert_eq!(fridge_qty(&sim), 1);
    assert_eq!(consumed_groceries(&sim), 1);
    let hunger = sim.world().get::<Needs>(entity).unwrap().values["hunger"];
    assert!((40.0..=50.0).contains(&hunger), "Hunger {hunger}");

    let (mut empty, id, _) = cook_world(0);
    break_stove(&mut empty);
    assert!(!cold(&candidate_ids(&empty, id)), "ohne Vorrat");
}

/// Der Herd verbraucht die in `pantry.take` gebundene Zutat aus der Tasche,
/// nicht den Rest im Kühlschrank (Entwurf 3.1: Task-Ware zuerst).
#[test]
fn cook_consumes_the_bound_ingredient() {
    let (mut sim, id, _) = cook_world(3);
    begin_candidate_for_test(sim.world_mut(), id, "food.cook").unwrap();
    let mut events = Vec::new();
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id
            && matches!(e.kind, TaskEventKind::Arrived { .. })
            && e.interaction_id.as_deref() == Some("stove.cook")
    });
    // Beim Kochen: eine Portion in der Tasche, zwei im Kühlschrank.
    assert_eq!(carried_qty(&sim, id), 1);
    assert_eq!(fridge_qty(&sim), 2);
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id && e.task_id == "food.cook" && matches!(e.kind, TaskEventKind::Finished)
    });
    assert_eq!(carried_qty(&sim, id), 0);
    assert_eq!(fridge_qty(&sim), 2);
    assert_eq!(consumed_groceries(&sim), 1);
}

/// Eine getragene eigene Zutat (Rest nach Abbruch, Entwurf 3.3) macht den
/// Herd allein zum Kandidaten; er verbraucht sie.
#[test]
fn leftover_ingredient_is_cooked_by_stove() {
    let (mut sim, id, _) = cook_world(0);
    let (hh, _) = household_members(&sim);
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "groceries".into(),
            qty: 1,
            owner: Some(AccountId::Household(hh)),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: id,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    let ids = candidate_ids(&sim, id);
    assert!(ids.iter().any(|t| t == "stove.cook"), "{ids:?}");
    begin_candidate_for_test(sim.world_mut(), id, "stove.cook").unwrap();
    let mut events = Vec::new();
    run_until_event(&mut sim, &mut events, |e| {
        e.agent == id && e.task_id == "stove.cook" && matches!(e.kind, TaskEventKind::Finished)
    });
    assert_eq!(carried_qty(&sim, id), 0);
    assert_eq!(consumed_groceries(&sim), 1);
}

/// Brot im Kühlschrank ist keine Zutat (Entwurf 5.3): kein Vorrat, kein
/// Kochen.
#[test]
fn bread_is_not_counted_as_pantry() {
    let (mut sim, id, _) = cook_world(0);
    let (hh, _) = household_members(&sim);
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "bread".into(),
            qty: 3,
            owner: Some(AccountId::Household(hh)),
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object: HH_FRIDGE },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    assert_eq!(crate::household::pantry_stock(sim.world(), hh), 0);
    let ids = candidate_ids(&sim, id);
    assert!(
        !ids.iter().any(|t| t == "food.cook" || t == "stove.cook"),
        "{ids:?}"
    );
}

/// Der Spieler kocht wie ein Bewohner mit einer Zutat: ohne geht es nicht, mit
/// ihr wird genau eine verbraucht (vorher Entwurf 3.4, `stove.cook_player`).
#[test]
fn player_cooks_with_ingredient() {
    use crate::components::PlayerControlled;
    use crate::objects::{InteractionContext, InteractionError};
    let reg = registry();
    let mut sim = SimWorld::new(3, &reg);
    let living = place(&sim, "apt_1_living");
    let stove = sim.spawn_object(ObjectId(1), "stove", living).unwrap();
    let player = sim.spawn_agent(AgentId(1));
    sim.world_mut().entity_mut(player).insert(PlayerControlled);
    let known = home_known(&sim);
    sim.place_agent(player, living, known);
    let household = HouseholdId(1);
    sim.world_mut()
        .entity_mut(player)
        .insert(HouseholdMember(household));
    set_needs(&mut sim, player, &[("hunger", 15.0)]);
    let ctx = InteractionContext {
        mode: ExecutionMode::PlayerActive,
        room_accessible: true,
        is_staff: false,
        customer_admitted: true,
        from_queue: false,
    };
    assert!(matches!(
        sim.start_interaction(player, stove, "stove.cook", ctx),
        Err(InteractionError::Goods(_))
    ));
    let groceries = ItemChange::Create {
        good: "groceries".into(),
        qty: 2,
        owner: Some(AccountId::Household(household)),
        status: ItemStatus::Owned,
        at: ItemLocation::Carried {
            agent: AgentId(1),
            slot: CarrySlot::Bag,
        },
        reason: CreateReason::Initial,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&[groceries]).unwrap();
    sim.start_interaction(player, stove, "stove.cook", ctx)
        .unwrap();
    sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
    let hunger = sim.world().get::<Needs>(player).unwrap().values["hunger"];
    assert!(hunger > 70.0, "Hunger {hunger}");
    let items = sim.world().resource::<Items>();
    assert_eq!(
        items
            .carried_by(AgentId(1))
            .map(|(_, i)| i.qty)
            .sum::<u32>(),
        1,
        "genau eine Portion verbraucht"
    );
}

/// Der Kühlschrank bietet `pantry.take` an (B2), der Herd
/// das Kochen mit Zutat.
#[test]
fn fridge_offers_pantry_take() {
    let reg = registry();
    assert!(
        reg.objects["fridge"]
            .interactions
            .iter()
            .any(|i| i == "pantry.take")
    );
    let stove = &reg.objects["stove"].interactions;
    assert!(stove.iter().any(|i| i == "stove.cook"));
    assert!(!stove.iter().any(|i| i == "stove.cook_player"));
}

/// Issue #88: Die vorberechneten Tabellen des `PlaceIndex` liefern dasselbe
/// wie das Layout (Metadaten je Ort, Orte je Raumtyp, aufsteigend, jeder
/// Ort einmal, auch bei doppelt genannten Raumtypen).
#[test]
fn place_index_tables_match_the_layout() {
    let reg = registry();
    let index = PlaceIndex::from_registry(&reg);
    let layout = reg.district_layout("mini").unwrap();
    let all: Vec<PlaceId> = layout.place_ids().values().copied().collect();
    let mut every: Vec<PlaceId> = reg
        .districts()
        .keys()
        .filter_map(|id| reg.district_layout(id))
        .flat_map(|l| l.place_ids().values().copied())
        .collect();
    every.sort_unstable();
    assert_eq!(index.places().collect::<Vec<_>>(), every);
    for &p in &all {
        assert_eq!(index.meta(p), layout.place_meta(p));
    }
    assert!(index.meta(PlaceId(u32::MAX)).is_none());
    let mut kinds: Vec<String> = all
        .iter()
        .map(|&p| layout.place_meta(p).unwrap().kind.clone())
        .collect();
    kinds.sort();
    kinds.dedup();
    let brute = |wanted: &[String]| {
        let mut out: Vec<PlaceId> = all
            .iter()
            .copied()
            .filter(|&p| wanted.contains(&layout.place_meta(p).unwrap().kind))
            .collect();
        out.sort_unstable();
        out
    };
    for kind in &kinds {
        let one = [kind.clone()];
        assert_eq!(index.places_of_kind(all[0], &one), brute(&one), "{kind}");
    }
    let mixed = [
        kinds[0].clone(),
        "unbekannt".to_owned(),
        kinds[kinds.len() - 1].clone(),
        kinds[0].clone(),
    ];
    assert_eq!(index.places_of_kind(all[0], &mixed), brute(&mixed));
    assert!(index.places_of_kind(PlaceId(u32::MAX), &kinds).is_empty());
}
