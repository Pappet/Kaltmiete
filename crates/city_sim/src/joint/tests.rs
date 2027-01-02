//! Tests der Mehrpersonen-Interaktionen (Entwurf #48, Abnahme 1).

use super::*;
use crate::ai::{agent_access, candidates_for_test};
use crate::components::Needs;
use crate::execution::{
    BeginOutcome, TaskChoice, TaskEvent, TaskEventKind, TaskPhase, begin_task, schedule_wake,
};
use crate::objects::{ActiveInteraction, draw_duration_ticks};
use crate::scheduler::AgentRng;
use crate::tasks::{
    ActorSide, Binding, InteractionMatch, OBJECT_BINDING, StepTarget, TaskPenalties,
    target_at_object,
};
use crate::test_support::*;
use crate::world::SimWorld;
use city_content::{
    Actor, DurationSpec, GameDuration, Interaction, Interruptibility, ObjectType, Slot, SlotBinding,
};
use city_core::rules::{Condition, Effect};
use rand_chacha::rand_core::Rng;

const COUNTER: ObjectId = ObjectId(1);
const TRIPLE: ObjectId = ObjectId(2);
const CUSTOMER: AgentId = AgentId(1);
const BAKER: AgentId = AgentId(2);
const HANDOVER: &str = "counter.handover";
/// Test-Interaktion mit zwei Akteuren und Effekten über die Zeit.
const OVER_TIME: &str = "test.handover_over_time";
/// Test-Interaktion mit drei Akteuren am Objekttyp `test_triple`.
const THREE: &str = "test.three_actors";

/// Content plus Test-Interaktionen: zwei Akteure an der Bäckerei-Theke mit
/// `ChangeNeedOverTime` (anteilige Wirkung, `counter.handover` hat keine)
/// und drei Akteure an einem eigenen Objekttyp.
fn test_registry() -> Registry {
    let mut reg = registry();
    // Im Content bleibt die Übergabe den Bewohnern; hier prüft sie das Warten des
    // Spielers ohne Schlange.
    let handover = reg.interactions.get_mut(HANDOVER).unwrap();
    handover.modes.push(city_content::ExecutionMode::PlayerAuto);
    let interaction = |id: &str, slots: &[&str], effects: Vec<Effect>| Interaction {
        id: id.into(),
        name: id.into(),
        tags: vec!["test".into()],
        actors: slots
            .iter()
            .map(|s| Actor {
                slot: (*s).into(),
                or_slots: Vec::new(),
                animation: "test".into(),
            })
            .collect(),
        conditions: Vec::new(),
        duration: DurationSpec::Fixed(GameDuration::Minutes(60)),
        modes: vec![city_content::ExecutionMode::Npc],
        interruptible: Interruptibility::Priority(90),
        effects,
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    };
    reg.insert_interaction(interaction(
        OVER_TIME,
        &["customer", "staff"],
        vec![
            Effect::ChangeNeedOverTime("social".into(), 30.0),
            Effect::ChangeNeed("hunger".into(), 30),
        ],
    ))
    .unwrap();
    reg.objects
        .get_mut("bakery_counter")
        .unwrap()
        .interactions
        .push(OVER_TIME.into());
    reg.insert_interaction(interaction(THREE, &["a", "b", "c"], Vec::new()))
        .unwrap();
    let slot = |id: &str| Slot {
        id: id.into(),
        offset: (0.0, 0.0, 0.0),
        facing: 0.0,
        pose: city_content::SlotPose::Stand,
        binding: SlotBinding::Any,
    };
    reg.insert_object(ObjectType {
        id: "test_triple".into(),
        name: "Drei Plätze".into(),
        model: String::new(),
        tags: Vec::new(),
        state: BTreeMap::new(),
        wear: Default::default(),
        slots: vec![slot("a"), slot("b"), slot("c")],
        interactions: vec![THREE.into()],
        price: 0,
        footprint: None,
        container: None,
    })
    .unwrap();
    reg.validate().unwrap();
    reg
}

/// Theke und Drei-Plätze-Objekt in der Bäckerei, eine Kundin und ein Bäcker
/// dort. Beide wählen in diesem Test nicht selbst (Weckung am Abend).
fn setup(reg: &Registry, seed: u64) -> (SimWorld, Entity, Entity) {
    let mut sim = SimWorld::new(seed, reg);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(COUNTER, "bakery_counter", bakery).unwrap();
    sim.spawn_object(TRIPLE, "test_triple", bakery).unwrap();
    let customer = sim.spawn_agent(CUSTOMER);
    let known = home_known(&sim);
    sim.place_agent(customer, bakery, known);
    let baker = spawn_role_agent(&mut sim, BAKER.raw(), "baker", Some(bakery), bakery);
    for (id, entity) in [(CUSTOMER, customer), (BAKER, baker)] {
        set_needs(&mut sim, entity, &[]);
        quiet(&mut sim, id, entity);
    }
    (sim, customer, baker)
}

/// Kein eigener Entscheid bis zum Abend.
fn quiet(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(0, 23, 0));
}

fn entity_of(sim: &SimWorld, object: ObjectId) -> Entity {
    sim.world().resource::<ObjectIndex>().0[&object]
}

/// Beginnt die Interaktion `interaction` an `object` als impliziten Task,
/// ohne Kandidat und ohne Zufallswahl. Mit `slot` auf diesem Slot, sonst auf
/// dem Slot, den die Ausführung wählt (`ActorSide::Auto`).
fn begin(
    sim: &mut SimWorld,
    id: AgentId,
    entity: Entity,
    object: ObjectId,
    interaction: &str,
    slot: Option<&str>,
) -> BeginOutcome {
    let access = agent_access(sim.world(), entity);
    let object_entity = entity_of(sim, object);
    let first_target = slot.map(|slot| StepTarget {
        object_id: object,
        object_entity,
        interaction_id: interaction.into(),
        slot: slot.into(),
        item: None,
    });
    let choice = TaskChoice {
        task_id: interaction.into(),
        bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Object(object))]),
        first_target,
    };
    let outcome = begin_task(sim.world_mut(), id, entity, choice, &access);
    crate::queues::settle_queues(sim.world_mut());
    outcome
}

fn kinds(events: &[TaskEvent], agent: AgentId) -> Vec<(SimTime, TaskEventKind)> {
    events
        .iter()
        .filter(|e| e.agent == agent)
        .map(|e| (e.at, e.kind.clone()))
        .collect()
}

fn aborts(events: &[TaskEvent], agent: AgentId) -> Vec<(SimTime, AbortReason)> {
    events
        .iter()
        .filter(|e| e.agent == agent)
        .filter_map(|e| match e.kind {
            TaskEventKind::Aborted(reason) => Some((e.at, reason)),
            _ => None,
        })
        .collect()
}

fn occupant(sim: &SimWorld, object: ObjectId, slot: &str) -> Option<AgentId> {
    sim.world()
        .get::<ObjectState>(entity_of(sim, object))
        .unwrap()
        .occupied_slots
        .get(slot)
        .copied()
}

fn joints(sim: &SimWorld) -> &Joints {
    sim.world().resource::<Joints>()
}

fn phase(sim: &SimWorld, entity: Entity) -> Option<TaskPhase> {
    sim.world()
        .get::<CurrentTask>(entity)
        .map(|t| t.phase.clone())
}

fn penalized(sim: &SimWorld, entity: Entity, task: &str) -> bool {
    sim.world()
        .get::<TaskPenalties>(entity)
        .is_some_and(|p| p.active(task, sim.now()))
}

fn next_draw(sim: &SimWorld, entity: Entity) -> u64 {
    sim.world()
        .get::<AgentRng>(entity)
        .unwrap()
        .0
        .clone()
        .next_u64()
}

fn partner_wait(sim: &SimWorld) -> u64 {
    sim.world().resource::<QueueRules>().partner_wait_ticks()
}

/// Abnahme 1: Die Übergabe beginnt erst, wenn Kundin und Personal am Slot
/// stehen, und endet für beide im selben Tick. Die Kundin kommt zuerst
/// (direkt `Interact counter.handover`, ohne Ruf) und wartet; der Bäcker
/// vervollständigt. Variante (c): Nur er zieht die Dauer.
#[test]
fn starts_only_when_all_slots_filled_and_ends_together() {
    let reg = test_registry();
    let (mut sim, customer, baker) = setup(&reg, 7);
    let t0 = sim.now();
    let until = t0 + partner_wait(&sim);
    assert_eq!(until, t0 + 10 * SimTime::TICKS_PER_MINUTE);

    let outcome = begin(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER, None);
    assert!(matches!(outcome, BeginOutcome::AwaitingPartners { until: u } if u == until));
    // Wartend: Slot belegt, keine Interaktion, Joint ohne Ende.
    assert!(sim.world().get::<ActiveInteraction>(customer).is_none());
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(CUSTOMER));
    assert_eq!(occupant(&sim, COUNTER, "staff"), None);
    assert_eq!(
        phase(&sim, customer),
        Some(TaskPhase::AwaitingPartners { until })
    );
    assert_eq!(
        sim.world()
            .get::<CurrentTask>(customer)
            .unwrap()
            .expected_end,
        until
    );
    let (key, joint) = joints(&sim).of_agent(CUSTOMER).unwrap();
    assert_eq!(key.object, COUNTER);
    assert_eq!(key.interaction, HANDOVER);
    assert_eq!(joint.ends_at, None);
    assert_eq!(joint.agents(), vec![CUSTOMER]);
    let events = sim.drain_task_events();
    assert_eq!(
        kinds(&events, CUSTOMER),
        vec![
            (t0, TaskEventKind::Started { route_ticks: 0 }),
            (t0, TaskEventKind::StepStarted { route_ticks: 0 }),
            (t0, TaskEventKind::AwaitingPartners { until }),
        ],
        "kein `Arrived` beim Warten"
    );

    // Einige Ticks später tritt der Bäcker bei (Staff-Slot über seine Seite).
    sim.run_until(t0 + 37, true);
    let t1 = sim.now();
    let customer_draw = next_draw(&sim, customer);
    let mut baker_rng = sim.world().get::<AgentRng>(baker).unwrap().0.clone();
    let duration = draw_duration_ticks(&mut baker_rng, &reg.interactions[HANDOVER]);
    let ends_at = t1 + duration;
    let outcome = begin(&mut sim, BAKER, baker, COUNTER, HANDOVER, None);
    assert!(matches!(outcome, BeginOutcome::Interacting { ends_at: e } if e == ends_at));
    for (agent, slot) in [(customer, "customer"), (baker, "staff")] {
        let active = sim.world().get::<ActiveInteraction>(agent).unwrap();
        assert_eq!(active.ends_at, ends_at, "{slot}: gemeinsames Ende");
        assert_eq!(active.slot, slot);
        assert_eq!(active.started_at, t1);
        assert_eq!(phase(&sim, agent), Some(TaskPhase::Interacting { ends_at }));
    }
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(CUSTOMER));
    assert_eq!(occupant(&sim, COUNTER, "staff"), Some(BAKER));
    assert_eq!(
        joints(&sim).of_agent(BAKER).unwrap().1.ends_at,
        Some(ends_at)
    );
    // (c) Zufallsstrom: Die Wartende hat nichts gezogen, der Bäcker genau
    // einmal (die Dauer).
    assert_eq!(next_draw(&sim, customer), customer_draw);
    assert_eq!(next_draw(&sim, baker), baker_rng.next_u64());
    let events = sim.drain_task_events();
    assert_eq!(
        kinds(&events, CUSTOMER),
        vec![(t1, TaskEventKind::Arrived { ends_at })]
    );
    assert_eq!(
        kinds(&events, BAKER),
        vec![
            (t1, TaskEventKind::Started { route_ticks: 0 }),
            (t1, TaskEventKind::StepStarted { route_ticks: 0 }),
            (t1, TaskEventKind::Arrived { ends_at }),
        ]
    );

    // Gemeinsames Ende: beide im selben Tick fertig, alles frei.
    let social = |sim: &SimWorld, e| sim.world().get::<Needs>(e).unwrap().values["social"];
    let before = (social(&sim, customer), social(&sim, baker));
    sim.run_until(ends_at + 1, true);
    let events = sim.drain_task_events();
    for agent in [CUSTOMER, BAKER] {
        assert_eq!(
            kinds(&events, agent).last(),
            Some(&(ends_at, TaskEventKind::Finished)),
            "{agent}"
        );
        assert!(aborts(&events, agent).is_empty());
    }
    for agent in [customer, baker] {
        assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
        assert!(sim.world().get::<CurrentTask>(agent).is_none());
    }
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert_eq!(occupant(&sim, COUNTER, "staff"), None);
    assert!(joints(&sim).is_empty());
    // `ChangeNeed("social", 2)` wirkt auf jeden Akteur (minus Grundabbau).
    assert!(social(&sim, customer) > before.0 + 1.5);
    assert!(social(&sim, baker) > before.1 + 1.5);
}

/// Variante (a): Kommt das Personal nie, bricht die Kundin genau bei ihrer
/// Frist mit „Mitakteur fehlt“ ab, mit Malus; Slot und Joint sind frei.
#[test]
fn customer_alone_aborts_at_deadline_with_penalty() {
    let reg = test_registry();
    let (mut sim, customer, _) = setup(&reg, 8);
    let until = sim.now() + partner_wait(&sim);
    begin(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER, None);
    sim.drain_task_events();
    sim.run_until(until + 1, true);
    let events = sim.drain_task_events();
    assert_eq!(
        aborts(&events, CUSTOMER),
        vec![(until, AbortReason::PartnerMissing)]
    );
    assert!(penalized(&sim, customer, HANDOVER), "eigene Frist: Malus");
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert!(joints(&sim).is_empty());
    assert!(sim.world().get::<CurrentTask>(customer).is_none());
}

/// Variante (b): Bricht das Personal die laufende Interaktion ab, bricht die
/// Kundin im selben Tick mit „Mitakteur fehlt“ ab, ohne Malus. Effekte über
/// die Zeit gelten anteilig, Abschlusseffekte nicht; beide Slots sind frei.
#[test]
fn partner_abort_ends_the_interaction_for_everyone() {
    let reg = test_registry();
    let (mut sim, customer, baker) = setup(&reg, 9);
    set_needs(&mut sim, customer, &[("social", 50.0), ("hunger", 50.0)]);
    begin(&mut sim, CUSTOMER, customer, COUNTER, OVER_TIME, None);
    let outcome = begin(&mut sim, BAKER, baker, COUNTER, OVER_TIME, None);
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    sim.drain_task_events();

    sim.run_until(sim.now() + 20 * SimTime::TICKS_PER_MINUTE, true);
    let now = sim.now();
    let task = sim.world().get::<CurrentTask>(baker).cloned().unwrap();
    abort_task(
        sim.world_mut(),
        BAKER,
        baker,
        &task,
        AbortReason::ContractFailed,
    );

    let events = sim.drain_task_events();
    assert_eq!(
        aborts(&events, BAKER),
        vec![(now, AbortReason::ContractFailed)]
    );
    assert_eq!(
        aborts(&events, CUSTOMER),
        vec![(now, AbortReason::PartnerMissing)]
    );
    assert!(penalized(&sim, baker, OVER_TIME));
    assert!(
        !penalized(&sim, customer, OVER_TIME),
        "Abbruch durch den Partner: kein Malus"
    );
    for agent in [customer, baker] {
        assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
        assert!(sim.world().get::<CurrentTask>(agent).is_none());
    }
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert_eq!(occupant(&sim, COUNTER, "staff"), None);
    assert!(joints(&sim).is_empty());
    // 20 min mit +30/h (abzüglich Grundabbau): anteilig gewonnen; der
    // Abschlusseffekt (+30 Hunger) greift nicht.
    let needs = sim.needs_now(customer).unwrap();
    assert!(needs.values["social"] > 55.0, "{}", needs.values["social"]);
    assert!(needs.values["hunger"] < 50.0, "{}", needs.values["hunger"]);
}

/// Variante (d): Drei Akteure. Verlässt einer einen noch nicht gestarteten
/// Joint, warten die anderen weiter. Bricht einer die laufende Interaktion
/// ab, brechen die beiden anderen genau einmal ab (keine Rekursion).
#[test]
fn three_actors_abort_each_partner_exactly_once() {
    let reg = test_registry();
    let (mut sim, ..) = setup(&reg, 10);
    let bakery = place(&sim, "bakery_floor");
    let agents: Vec<(AgentId, Entity)> = [11, 12, 13]
        .into_iter()
        .map(|raw| {
            let id = AgentId(raw);
            let e = sim.spawn_agent(id);
            let known = home_known(&sim);
            sim.place_agent(e, bakery, known);
            set_needs(&mut sim, e, &[]);
            quiet(&mut sim, id, e);
            (id, e)
        })
        .collect();
    let [(a, ea), (b, eb), (c, ec)] = agents[..] else {
        unreachable!()
    };

    // Nicht gestartet: A geht, B wartet weiter.
    begin(&mut sim, a, ea, TRIPLE, THREE, Some("a"));
    begin(&mut sim, b, eb, TRIPLE, THREE, Some("b"));
    let task = sim.world().get::<CurrentTask>(ea).cloned().unwrap();
    abort_task(sim.world_mut(), a, ea, &task, AbortReason::ContractFailed);
    assert_eq!(occupant(&sim, TRIPLE, "a"), None);
    assert_eq!(occupant(&sim, TRIPLE, "b"), Some(b));
    assert!(matches!(
        phase(&sim, eb),
        Some(TaskPhase::AwaitingPartners { .. })
    ));
    assert_eq!(joints(&sim).of_agent(b).unwrap().1.agents(), vec![b]);
    assert!(!joints(&sim).contains(a));

    // A kommt wieder, C vervollständigt: alle drei laufen gemeinsam.
    quiet(&mut sim, a, ea);
    begin(&mut sim, a, ea, TRIPLE, THREE, Some("a"));
    let outcome = begin(&mut sim, c, ec, TRIPLE, THREE, Some("c"));
    let BeginOutcome::Interacting { ends_at } = outcome else {
        panic!("Joint muss mit dem dritten Akteur starten");
    };
    for e in [ea, eb, ec] {
        assert_eq!(phase(&sim, e), Some(TaskPhase::Interacting { ends_at }));
    }
    sim.drain_task_events();

    // B bricht ab: A und C genau einmal „Mitakteur fehlt“, ohne Malus.
    let a_penalty = sim.world().get::<TaskPenalties>(ea).cloned().unwrap();
    sim.run_until(sim.now() + 5, true);
    let now = sim.now();
    let task = sim.world().get::<CurrentTask>(eb).cloned().unwrap();
    abort_task(sim.world_mut(), b, eb, &task, AbortReason::ContractFailed);
    let events = sim.drain_task_events();
    assert_eq!(aborts(&events, b), vec![(now, AbortReason::ContractFailed)]);
    for id in [a, c] {
        assert_eq!(
            aborts(&events, id),
            vec![(now, AbortReason::PartnerMissing)],
            "{id}"
        );
    }
    // Kein neuer Malus für die Partner; A behält nur den aus seinem ersten
    // Abbruch.
    assert!(!penalized(&sim, ec, THREE));
    assert_eq!(sim.world().get::<TaskPenalties>(ea), Some(&a_penalty));
    for e in [ea, eb, ec] {
        assert!(sim.world().get::<ActiveInteraction>(e).is_none());
        assert!(sim.world().get::<CurrentTask>(e).is_none());
    }
    for slot in ["a", "b", "c"] {
        assert_eq!(occupant(&sim, TRIPLE, slot), None, "{slot}");
    }
    assert!(joints(&sim).is_empty());
}

/// `despawn_agent` gibt den Joint frei: Ein wartender Slot wird frei, und
/// der Partner einer laufenden Interaktion bricht mit „Mitakteur fehlt“ ab.
#[test]
fn despawn_releases_joints() {
    let reg = test_registry();
    let (mut sim, customer, baker) = setup(&reg, 11);
    begin(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER, None);
    assert!(sim.despawn_agent(CUSTOMER));
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert!(joints(&sim).is_empty());

    let bakery = place(&sim, "bakery_floor");
    let other = AgentId(5);
    let second = sim.spawn_agent(other);
    let known = home_known(&sim);
    sim.place_agent(second, bakery, known);
    quiet(&mut sim, other, second);
    begin(&mut sim, other, second, COUNTER, HANDOVER, None);
    begin(&mut sim, BAKER, baker, COUNTER, HANDOVER, None);
    sim.drain_task_events();
    let now = sim.now();
    assert!(sim.despawn_agent(BAKER));
    let events = sim.drain_task_events();
    assert_eq!(
        aborts(&events, other),
        vec![(now, AbortReason::PartnerMissing)]
    );
    assert!(!penalized(&sim, second, HANDOVER));
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert_eq!(occupant(&sim, COUNTER, "staff"), None);
    assert!(joints(&sim).is_empty());
}

/// Mehrpersonen-Interaktionen sind keine impliziten Kandidaten, und die
/// Auflösung über einen Tag überspringt sie; über ihre ID sind sie
/// erreichbar, mit dem Slot der Seite.
#[test]
fn several_actors_are_no_candidates_and_skipped_by_tag() {
    let reg = test_registry();
    let (mut sim, ..) = setup(&reg, 12);
    sim.run_until(SimTime::at(0, 9, 0), true);
    // Der Bäcker hat seine Pflicht an der Theke als Kandidat, aber nur in
    // der Ein-Akteur-Variante.
    let baker_candidates = candidates_for_test(sim.world(), BAKER);
    assert!(
        baker_candidates
            .iter()
            .any(|c| c.interaction_id == "counter.serve" && c.object_id == COUNTER)
    );
    for (id, who) in [(CUSTOMER, "Kundin"), (BAKER, "Bäcker")] {
        let candidates = candidates_for_test(sim.world(), id);
        assert!(
            candidates
                .iter()
                .all(|c| reg.interactions[&c.interaction_id].actors.len() <= 1),
            "{who}: {:?}",
            candidates
                .iter()
                .map(|c| &c.interaction_id)
                .collect::<Vec<_>>()
        );
    }
    let world = sim.world();
    let tag = target_at_object(
        world,
        COUNTER,
        InteractionMatch::Tag("counter.serve"),
        ActorSide::Auto { is_staff: true },
    )
    .unwrap();
    assert_eq!(tag.0.interaction_id, "counter.serve");
    assert_eq!(tag.1, place(&sim, "bakery_floor"));
    for (side, slot) in [
        (ActorSide::Auto { is_staff: true }, "staff"),
        (ActorSide::Auto { is_staff: false }, "customer"),
    ] {
        let (target, _) =
            target_at_object(world, COUNTER, InteractionMatch::Id(HANDOVER), side).unwrap();
        assert_eq!(target.interaction_id, HANDOVER);
        assert_eq!(target.slot, slot);
    }
}

/// Wer zum Slot reist, wartet erst bei Ankunft (`arrive_at`): Reservierung
/// unterwegs, bei Ankunft Belegung, Phase `AwaitingPartners` ab der Ankunft
/// und kein `Arrived`.
#[test]
fn travelling_customer_awaits_partners_on_arrival() {
    let reg = test_registry();
    let (mut sim, customer, _) = setup(&reg, 13);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let living = place(&sim, "apt_1_living");
    let known = home_known(&sim);
    sim.place_agent(customer, living, known);
    let outcome = begin(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER, None);
    let BeginOutcome::Travelling { arrival, .. } = outcome else {
        panic!("Kundin muss zur Theke gehen");
    };
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert!(
        sim.world()
            .resource::<crate::reservations::Reservations>()
            .check(
                &crate::reservations::SlotKey::new(COUNTER, "customer").into(),
                BAKER
            )
            .is_err(),
        "Kunden-Slot ist unterwegs reserviert"
    );
    sim.drain_task_events();
    sim.run_until(arrival + 1, true);
    let until = arrival + partner_wait(&sim);
    assert_eq!(
        phase(&sim, customer),
        Some(TaskPhase::AwaitingPartners { until })
    );
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(CUSTOMER));
    assert!(joints(&sim).contains(CUSTOMER));
    let events = sim.drain_task_events();
    assert_eq!(
        kinds(&events, CUSTOMER),
        vec![(arrival, TaskEventKind::AwaitingPartners { until })]
    );
}

/// Ist der nächste Schritt eines Mitglieds dieselbe Interaktion am selben
/// Objekt, tritt es nach dem regulären Ende einem neuen Joint bei, nicht dem
/// beendeten: Der Partner wird normal fertig (mit `Finished`), das Mitglied
/// wartet neu.
#[test]
fn same_interaction_again_opens_a_new_joint() {
    let mut reg = test_registry();
    reg.load_tasks_str(
        r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.handover_twice",
            name: "Zweimal übergeben",
            inputs: ["object"],
            advertises: { "social": 10 },
            allowed_in: ["test"],
            steps: [
                Interact(id: "counter.handover", at: "$object"),
                Interact(id: "counter.handover", at: "$object"),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#,
    )
    .unwrap();
    let (mut sim, customer, baker) = setup(&reg, 14);
    // Die Kundin (kleinere `AgentId`) endet im gemeinsamen Tick zuerst.
    let outcome = begin(
        &mut sim,
        CUSTOMER,
        customer,
        COUNTER,
        "test.handover_twice",
        None,
    );
    assert!(matches!(outcome, BeginOutcome::AwaitingPartners { .. }));
    let BeginOutcome::Interacting { ends_at } =
        begin(&mut sim, BAKER, baker, COUNTER, HANDOVER, None)
    else {
        panic!("Übergabe muss starten");
    };
    sim.drain_task_events();
    sim.run_until(ends_at + 1, true);
    let events = sim.drain_task_events();
    assert_eq!(
        kinds(&events, BAKER),
        vec![
            (ends_at, TaskEventKind::StepFinished),
            (ends_at, TaskEventKind::Finished),
        ]
    );
    let until = ends_at + partner_wait(&sim);
    assert_eq!(
        phase(&sim, customer),
        Some(TaskPhase::AwaitingPartners { until })
    );
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(CUSTOMER));
    assert_eq!(occupant(&sim, COUNTER, "staff"), None);
    let (_, joint) = joints(&sim).of_agent(CUSTOMER).unwrap();
    assert_eq!(joint.agents(), vec![CUSTOMER]);
    assert_eq!(joint.ends_at, None);
    assert_eq!(joint.opened_at, ends_at);
    assert!(!joints(&sim).contains(BAKER));
}

/// Der Spieler nutzt denselben Weg (`Intent::ChooseInteraction`) und wartet wie
/// ein Bewohner am Slot: Kommt das Personal, beginnt die Übergabe für beide;
/// bricht er vorher ab oder kommt niemand, ist der Slot wieder frei.
#[test]
fn player_waits_for_partner() {
    use crate::player::PlayerEventKind as Kind;
    use city_core::Intent;
    let reg = test_registry();
    let (mut sim, _, baker) = setup(&reg, 15);
    // Vor der Öffnung dürfte er im Laden nichts beginnen.
    sim.run_until(SimTime::at(0, 9, 0), true);
    let player = AgentId(9);
    let bakery = place(&sim, "bakery_floor");
    let entity = sim.spawn_agent(player);
    sim.world_mut()
        .entity_mut(entity)
        .insert(crate::components::PlayerControlled);
    let known = home_known(&sim);
    sim.place_agent(entity, bakery, known);
    let choose = Intent::ChooseInteraction {
        object: COUNTER,
        interaction: HANDOVER.into(),
    };
    let send = |sim: &mut SimWorld, intent: &Intent| {
        sim.push_intent(sim.now(), intent.clone()).unwrap();
        sim.step();
        let kinds = sim.drain_player_events().into_iter().map(|e| e.kind);
        kinds.collect::<Vec<_>>()
    };
    let wait = sim.world().resource::<QueueRules>().partner_wait_ticks();

    // Abbruch beim Warten. Der Bäcker ist fort: Im Laden käme er sofort, denn der
    // wartende Spieler ruft ihn wie jede Kundin.
    let known = home_known(&sim);
    let street = place(&sim, "street_main");
    sim.place_agent(baker, street, known.clone());
    let until = sim.now() + wait;
    assert_eq!(send(&mut sim, &choose), [Kind::AwaitingPartners { until }]);
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(player));
    let aborted = Kind::Aborted(crate::AbortReason::PlayerAborted);
    assert_eq!(send(&mut sim, &Intent::AbortInteraction), [aborted]);
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert!(joints(&sim).is_empty());

    // Niemand kommt: dieselbe Frist wie für Bewohner.
    let until = sim.now() + wait;
    assert_eq!(send(&mut sim, &choose).len(), 1);
    sim.run_until(until + 1, true);
    let kinds: Vec<_> = sim.drain_player_events();
    assert_eq!(kinds.len(), 1);
    assert_eq!(kinds[0].at, until);
    assert_eq!(
        kinds[0].kind,
        Kind::Aborted(crate::AbortReason::PartnerMissing)
    );
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);

    // Das Personal kommt dazu.
    sim.place_agent(baker, bakery, known);
    assert_eq!(send(&mut sim, &choose).len(), 1);
    sim.run_until(sim.now() + 2, true);
    let kinds: Vec<_> = sim.drain_player_events();
    let [ref started] = kinds[..] else {
        panic!("{kinds:?}");
    };
    let Kind::Started { ends_at } = started.kind else {
        panic!("Übergabe beginnt nicht: {started:?}");
    };
    let active = sim.world().get::<ActiveInteraction>(entity).unwrap();
    assert_eq!(active.ends_at, ends_at);
    assert_eq!(phase(&sim, baker), Some(TaskPhase::Interacting { ends_at }));
    sim.run_until(ends_at + 1, true);
    let kinds: Vec<_> = sim
        .drain_player_events()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, [Kind::Finished]);

    // Das Personal wartet schon: Die Wahl des Spielers beginnt sofort, ohne
    // „wartet“ davor.
    let staff = begin(&mut sim, BAKER, baker, COUNTER, HANDOVER, None);
    assert!(matches!(staff, BeginOutcome::AwaitingPartners { .. }));
    let kinds = send(&mut sim, &choose);
    let [Kind::Started { ends_at }] = kinds[..] else {
        panic!("genau eine Antwort: {kinds:?}");
    };
    for member in [entity, baker] {
        let active = sim.world().get::<ActiveInteraction>(member).unwrap();
        assert_eq!(active.ends_at, ends_at);
    }
}

/// Bricht der Spieler eine laufende Übergabe ab, endet sie auch für das Personal.
/// Geht er beim Warten aus dem Laden, wird sein Slot frei.
#[test]
fn player_abort_frees_partner_and_slot() {
    use crate::AbortReason::{PartnerMissing, PlayerAborted};
    use city_core::Intent;
    let reg = test_registry();
    let (mut sim, _, baker) = setup(&reg, 15);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let player = AgentId(9);
    let bakery = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    let known = home_known(&sim);
    let entity = sim.spawn_agent(player);
    sim.world_mut()
        .entity_mut(entity)
        .insert(crate::components::PlayerControlled);
    sim.place_agent(entity, bakery, known.clone());
    let choose = Intent::ChooseInteraction {
        object: COUNTER,
        interaction: HANDOVER.into(),
    };
    let aborts = |sim: &mut SimWorld| -> Vec<_> {
        let events = sim.drain_task_events().into_iter();
        events
            .filter_map(|e| match e.kind {
                TaskEventKind::Aborted(reason) => Some((e.agent, reason)),
                _ => None,
            })
            .collect()
    };

    // Der Bäcker folgt dem Ruf, die Übergabe läuft.
    sim.push_intent(sim.now(), choose.clone()).unwrap();
    sim.run_until(sim.now() + 3, true);
    assert_eq!(occupant(&sim, COUNTER, "staff"), Some(BAKER));
    aborts(&mut sim);
    sim.push_intent(sim.now(), Intent::AbortInteraction)
        .unwrap();
    sim.step();
    assert_eq!(
        aborts(&mut sim),
        [(player, PlayerAborted), (BAKER, PartnerMissing)]
    );
    assert!(joints(&sim).is_empty());
    for slot in ["customer", "staff"] {
        assert_eq!(occupant(&sim, COUNTER, slot), None, "{slot}");
    }

    // Der Bäcker ist fort, der Spieler wartet und geht.
    sim.place_agent(baker, street, known.clone());
    sim.push_intent(sim.now(), choose).unwrap();
    sim.step();
    assert_eq!(occupant(&sim, COUNTER, "customer"), Some(player));
    sim.place_agent(entity, street, known);
    sim.step();
    assert_eq!(aborts(&mut sim), [(player, PlayerAborted)]);
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);
    assert!(joints(&sim).is_empty());
}

/// Das gemeinsame Ende ist das Minimum der Klemmen je Mitglied: Kurz vor
/// Feierabend des Bäckers endet die Übergabe für beide mit seinem
/// Arbeitsblock, obwohl die Kundin sie startet und keine Klemme hat.
#[test]
fn common_end_is_the_earliest_clamp_of_any_member() {
    use crate::day_plan::{BlockKind, DayPlans};
    let reg = test_registry();
    let (mut sim, customer, baker) = setup(&reg, 16);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let block = sim
        .world()
        .get::<DayPlans>(baker)
        .and_then(|p| p.block_at(sim.now()))
        .cloned()
        .expect("Bäcker hat um 09:00 einen Planblock");
    assert_eq!(block.kind, BlockKind::Work);
    let block_end = SimTime::at(0, 0, 0) + u64::from(block.end_minute) * SimTime::TICKS_PER_MINUTE;
    // Kürzer als die kürzeste Übergabe (40 s).
    sim.run_until(SimTime(block_end.ticks() - 30), true);
    for (id, entity) in [(CUSTOMER, customer), (BAKER, baker)] {
        quiet(&mut sim, id, entity);
    }
    // Der Bäcker wartet, die Kundin vervollständigt: Auch die Klemme eines
    // Mitglieds, das nicht zieht, zählt.
    begin(&mut sim, BAKER, baker, COUNTER, HANDOVER, None);
    let outcome = begin(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER, None);
    assert!(
        matches!(outcome, BeginOutcome::Interacting { ends_at } if ends_at == block_end),
        "Ende beim Feierabend des Bäckers"
    );
    for entity in [customer, baker] {
        assert_eq!(
            sim.world()
                .get::<ActiveInteraction>(entity)
                .unwrap()
                .ends_at,
            block_end
        );
    }
}

/// Issue #57: `HasStatus` und `SetStatus` gelten nur für den ersten Akteur.
/// Der Partner braucht den Effekt nicht und bekommt ihn nicht.
#[test]
fn status_condition_and_effect_apply_to_the_first_actor_only() {
    let mut reg = test_registry();
    let interaction = reg.interactions.get_mut(OVER_TIME).unwrap();
    interaction
        .conditions
        .push(Condition::HasStatus("exhaustion".into()));
    interaction.effects.push(Effect::SetStatus {
        status: "exhaustion".into(),
        intensity: 0.9,
    });
    reg.validate().unwrap();
    let intensity = |sim: &SimWorld, entity| {
        sim.world()
            .get::<crate::status::StatusEffects>(entity)
            .and_then(|s| s.active.get("exhaustion"))
            .map(|a| a.intensity)
    };

    // Nur der Bäcker hat den Effekt: Die Kundin kann nicht beginnen.
    let (mut sim, customer, _) = setup(&reg, 7);
    assert!(sim.set_status_for_test(BAKER, "exhaustion", 0.5));
    begin(&mut sim, CUSTOMER, customer, COUNTER, OVER_TIME, None);
    assert_eq!(occupant(&sim, COUNTER, "customer"), None);

    // Nur die Kundin hat ihn: Beide beginnen, nur bei ihr wirkt `SetStatus`.
    let (mut sim, customer, baker) = setup(&reg, 7);
    assert!(sim.set_status_for_test(CUSTOMER, "exhaustion", 0.5));
    begin(&mut sim, CUSTOMER, customer, COUNTER, OVER_TIME, None);
    let BeginOutcome::Interacting { ends_at } =
        begin(&mut sim, BAKER, baker, COUNTER, OVER_TIME, None)
    else {
        panic!("Übergabe muss starten");
    };
    assert_eq!(intensity(&sim, customer), Some(0.5));
    sim.run_until(ends_at + 1, true);
    assert_eq!(intensity(&sim, customer), Some(0.9));
    assert_eq!(intensity(&sim, baker), None);
}
