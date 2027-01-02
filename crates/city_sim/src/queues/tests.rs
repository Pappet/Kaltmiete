//! Tests der Warteschlangen (Entwurf #48).

use super::*;
use crate::ai::Personality;
use crate::execution::{
    AbortReason, BeginOutcome, TaskChoice, TaskEvent, TaskEventKind, TaskPhase, begin_task,
};
use crate::objects::ActiveInteraction;
use crate::tasks::{CompensationKind, TaskPenalties};
use crate::test_support::*;
use crate::world::SimWorld;
use city_content::{
    Actor, DurationSpec, GameDuration, Interruptibility, ObjectType, Registry, Slot,
};
use proptest::prelude::*;

const COUNTER: ObjectId = ObjectId(1);
const QUEUE: ObjectId = ObjectId(2);
/// Erste von [`SPOTS`] Ablagen (je ein Platz).
const SPOT: ObjectId = ObjectId(10);
const SPOTS: u32 = 8;
const BAKER: AgentId = AgentId(100);
const GUEST: AgentId = AgentId(50);
const BUY: &str = "test.buy_at_counter";
const SERVE: &str = "test.serve_counter";
const TOUCH: &str = "test.touch";
const HANDOVER: &str = "counter.handover";

/// Kundin: zum Laden, kurz etwas anfassen (mit Kompensation), dann der
/// Baustein `shop.queue_at_counter`. Personal: mehrere Übergaben an der
/// Theke hintereinander (ohne Ruf; Rufe prüft `events::tests`). Beide haben
/// Eingaben und sind deshalb nie Kandidaten der Aktionswahl.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_at_counter",
            inputs: ["shop"],
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                GoTo("$shop"),
                Interact(id: "test.touch", at: "$shop", bind: "spot", compensate: Test("$spot")),
                SubTask(task: "shop.queue_at_counter", pass: { "shop": "$shop" }),
            ],
            max_duration: Hours(3),
        ),
        Task(
            id: "test.serve_counter",
            inputs: ["counter"],
            advertises: { "duty": 40 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
            ],
            max_duration: Minutes(120),
        ),
    ],
)
"#;

/// Content plus Testviertel, Testaufgaben und die Ein-Minuten-Interaktion
/// `test.touch` an der Ablage `test_spot`. Das Frühstück dauert fest drei
/// Minuten.
fn test_registry() -> Registry {
    let mut reg = registry();
    reg.insert_interaction(Interaction {
        id: TOUCH.into(),
        name: TOUCH.into(),
        tags: vec!["test".into()],
        actors: vec![Actor {
            slot: "any".into(),
            or_slots: Vec::new(),
            animation: "test".into(),
        }],
        conditions: Vec::new(),
        duration: DurationSpec::Fixed(GameDuration::Minutes(1)),
        modes: vec![city_content::ExecutionMode::Npc],
        interruptible: Interruptibility::Priority(90),
        effects: Vec::new(),
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    })
    .unwrap();
    reg.insert_object(ObjectType {
        id: "test_spot".into(),
        name: "Ablage".into(),
        model: String::new(),
        tags: Vec::new(),
        state: BTreeMap::new(),
        wear: Default::default(),
        slots: vec![Slot {
            id: "any".into(),
            offset: (0.0, 0.0, 0.0),
            facing: 0.0,
            pose: city_content::SlotPose::Stand,
            binding: SlotBinding::Any,
        }],
        interactions: vec![TOUCH.into()],
        price: 0,
        footprint: None,
        container: None,
    })
    .unwrap();
    reg.load_tasks_str(TASKS).unwrap();
    reg.interactions.get_mut("test.breakfast").unwrap().duration =
        DurationSpec::Fixed(GameDuration::Minutes(3));
    reg.validate().unwrap();
    reg
}

/// Bäckerei mit Theke, Schlange und Ablagen, Montag 07:30 (offen). Der Bäcker
/// steht im Laden, wählt bis zum Abend nicht selbst und ist außer Dienst:
/// Er wird nicht gerufen (#48), die Tests steuern ihn selbst.
fn setup(reg: &Registry, seed: u64) -> (SimWorld, Entity) {
    setup_with(reg, seed, |_| {})
}

/// Wie [`setup`]; `prepare` läuft vor dem Aufstellen der Objekte.
fn setup_with(
    reg: &Registry,
    seed: u64,
    prepare: impl FnOnce(&mut SimWorld),
) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(seed, reg);
    sim.run_until(SimTime::at(0, 7, 30), true);
    prepare(&mut sim);
    let bakery = bakery(&sim);
    sim.spawn_object(COUNTER, "bakery_counter", bakery).unwrap();
    sim.spawn_object(QUEUE, "queue", bakery).unwrap();
    for i in 0..SPOTS {
        sim.spawn_object(ObjectId(SPOT.raw() + i), "test_spot", bakery)
            .unwrap();
    }
    let baker = spawn_role_agent(&mut sim, BAKER.raw(), "baker", Some(bakery), bakery);
    set_needs(&mut sim, baker, &[]);
    off_duty(&mut sim, baker);
    quiet(&mut sim, BAKER, baker);
    (sim, baker)
}

fn bakery(sim: &SimWorld) -> PlaceId {
    place(sim, "bakery_floor")
}

/// Kein eigener Entscheid bis zum Abend.
fn quiet(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(0, 23, 0));
}

/// Kundin im Laden, satt (keine Ablenkung), geduldig: gewissenhaft, nicht
/// aktiv (Ungeduld 8 · 1.3 ≈ 10 Minuten).
fn spawn_customer(sim: &mut SimWorld, id: AgentId) -> Entity {
    let entity = sim.spawn_agent(id);
    let known = home_known(sim);
    let bakery = bakery(sim);
    sim.place_agent(entity, bakery, known);
    set_needs(sim, entity, &[]);
    sim.world_mut().entity_mut(entity).insert(Personality {
        conscientiousness: 1.0,
        activity: 0.0,
        ..Personality::default()
    });
    quiet(sim, id, entity);
    entity
}

/// Beginnt einen Test-Task mit den Bindings `bindings` und schreibt die
/// Schlangen fest, wie es `settle_queues` am Tickende täte.
fn begin_with(
    sim: &mut SimWorld,
    id: AgentId,
    entity: Entity,
    task: &str,
    bindings: &[(&str, Binding)],
) -> BeginOutcome {
    let access = agent_access(sim.world(), entity);
    let choice = TaskChoice {
        task_id: task.into(),
        bindings: bindings
            .iter()
            .map(|(k, b)| ((*k).to_owned(), *b))
            .collect(),
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), id, entity, choice, &access);
    settle_queues(sim.world_mut());
    outcome
}

fn begin_buy(sim: &mut SimWorld, id: AgentId, entity: Entity) -> BeginOutcome {
    let shop = Binding::Place(bakery(sim));
    begin_with(sim, id, entity, BUY, &[("shop", shop)])
}

fn begin_serve(sim: &mut SimWorld, baker: Entity) -> BeginOutcome {
    begin_with(
        sim,
        BAKER,
        baker,
        SERVE,
        &[("counter", Binding::Object(COUNTER))],
    )
}

fn queues(sim: &SimWorld) -> &Queues {
    sim.world().resource::<Queues>()
}

fn of(events: &[TaskEvent], agent: AgentId) -> Vec<(SimTime, TaskEventKind)> {
    events
        .iter()
        .filter(|e| e.agent == agent)
        .map(|e| (e.at, e.kind.clone()))
        .collect()
}

fn aborts(events: &[TaskEvent], agent: AgentId) -> Vec<(SimTime, AbortReason)> {
    of(events, agent)
        .into_iter()
        .filter_map(|(at, kind)| match kind {
            TaskEventKind::Aborted(reason) => Some((at, reason)),
            _ => None,
        })
        .collect()
}

/// `(Zeit, Agent)` jedes `QueueLeft { served: true }` in Reihenfolge.
fn served(events: &[TaskEvent]) -> Vec<(SimTime, AgentId)> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                TaskEventKind::QueueLeft {
                    queue: QUEUE,
                    served: true
                }
            )
        })
        .map(|e| (e.at, e.agent))
        .collect()
}

/// Läuft bis `until` (mit oder ohne Ereignissprung) und sammelt die
/// Ereignisse.
fn run(sim: &mut SimWorld, until: SimTime, fast_path: bool) -> Vec<TaskEvent> {
    sim.run_until(until, fast_path);
    sim.drain_task_events()
}

/// Nichts hält mehr etwas an der Theke oder in der Schlange.
fn assert_released(sim: &SimWorld) {
    assert!(queues(sim).is_empty(), "{:?}", queues(sim));
    assert!(queues(sim).is_settled());
    assert!(sim.world().resource::<Reservations>().is_empty());
    assert!(sim.world().resource::<Joints>().is_empty());
    let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
    let state = sim.world().get::<ObjectState>(counter).unwrap();
    assert!(
        state.occupied_slots.is_empty(),
        "{:?}",
        state.occupied_slots
    );
}

// --- Datenstruktur ---------------------------------------------------------

/// Operation auf [`Queues`] im Modelltest.
#[derive(Clone, Debug)]
enum Op {
    /// Agent kommt an Schlange (Index in `QUEUES`) an.
    Arrive(u32, usize),
    /// Ankünfte festschreiben (Tickende).
    Commit,
    /// Agent verlässt seine Schlange.
    Leave(u32),
    /// Uhr weiter.
    Tick,
    /// Ort berühren.
    Touch(usize),
}

/// Schlangen im Modell: `(Schlange, Ort)`; zwei an Ort 10, eine an Ort 11.
const QUEUES: [(ObjectId, PlaceId); 3] = [
    (ObjectId(1), PlaceId(10)),
    (ObjectId(2), PlaceId(10)),
    (ObjectId(3), PlaceId(11)),
];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0u32..6, 0usize..3).prop_map(|(a, q)| Op::Arrive(a, q)),
        2 => Just(Op::Commit),
        2 => (0u32..6).prop_map(Op::Leave),
        2 => Just(Op::Tick),
        1 => (0usize..3).prop_map(Op::Touch),
    ]
}

proptest! {
    /// Abnahme 4a: `Queues` gegen ein einfaches Modell (Listen je Schlange,
    /// Ankünfte getrennt): FIFO nach `(Ankunft, AgentId)`, jeder Agent in
    /// höchstens einer Schlange, Länge, Vorderster, Platz, Index je Ort, und
    /// markierte Orte nur bei Änderungen an nicht leeren Schlangen.
    #[test]
    fn prop_queue_model(ops in prop::collection::vec(op(), 1..80)) {
        let mut queues = Queues::default();
        let mut members: BTreeMap<ObjectId, Vec<AgentId>> = BTreeMap::new();
        let mut arrivals: Vec<(SimTime, AgentId, ObjectId)> = Vec::new();
        let mut now = SimTime(1000);
        for op in ops {
            match op {
                Op::Arrive(a, q) => {
                    let agent = AgentId(a);
                    if queues.queue_of(agent).is_some() {
                        continue;
                    }
                    let (queue, place) = QUEUES[q];
                    queues.arrive(Arrival {
                        at: now,
                        agent,
                        queue,
                        place,
                        serves: "x".into(),
                        patience_until: now + 10,
                    });
                    arrivals.push((now, agent, queue));
                    prop_assert!(!queues.is_settled());
                }
                Op::Commit => {
                    let committed = queues.commit_arrivals();
                    let mut expected = std::mem::take(&mut arrivals);
                    expected.sort_by_key(|&(at, agent, _)| (at, agent));
                    let mut got = Vec::new();
                    for (_, agent, queue) in expected {
                        let list = members.entry(queue).or_default();
                        got.push((agent, queue, list.len() as u16));
                        list.push(agent);
                    }
                    prop_assert_eq!(committed, got);
                }
                Op::Leave(a) => {
                    let agent = AgentId(a);
                    let left = queues.leave(agent);
                    let pending = arrivals.iter().position(|&(_, x, _)| x == agent);
                    match pending {
                        Some(i) => {
                            let (_, _, queue) = arrivals.remove(i);
                            prop_assert_eq!(left, Some(Left { queue, committed: false }));
                        }
                        None => {
                            let found = members
                                .iter_mut()
                                .find(|(_, list)| list.contains(&agent));
                            match found {
                                Some((&queue, list)) => {
                                    list.retain(|&x| x != agent);
                                    prop_assert_eq!(left, Some(Left { queue, committed: true }));
                                }
                                None => prop_assert_eq!(left, None),
                            }
                        }
                    }
                }
                Op::Tick => {
                    // Tickende: alles festgeschrieben, Orte abgearbeitet.
                    let _ = queues.commit_arrivals();
                    let mut pending = std::mem::take(&mut arrivals);
                    pending.sort_by_key(|&(at, agent, _)| (at, agent));
                    for (_, agent, queue) in pending {
                        members.entry(queue).or_default().push(agent);
                    }
                    while queues.pop_dirty().is_some() {}
                    prop_assert!(queues.is_settled());
                    now = now + 1;
                }
                Op::Touch(q) => {
                    let (_, place) = QUEUES[q];
                    let was_settled = queues.is_settled();
                    queues.touch(place);
                    let nonempty = QUEUES.iter().any(|&(queue, p)| {
                        p == place
                            && (members.get(&queue).is_some_and(|l| !l.is_empty())
                                || arrivals.iter().any(|&(_, _, x)| x == queue))
                    });
                    prop_assert_eq!(queues.is_settled(), was_settled && !nonempty);
                }
            }
            // Abgleich mit dem Modell.
            let mut in_queue = BTreeSet::new();
            for &(queue, place) in &QUEUES {
                let list = members.get(&queue).cloned().unwrap_or_default();
                let pending = arrivals.iter().filter(|&&(_, _, q)| q == queue).count();
                let got: Vec<AgentId> = queues.members(queue).iter().map(|m| m.agent).collect();
                prop_assert_eq!(&got, &list);
                prop_assert_eq!(queues.len(queue), list.len() + pending);
                prop_assert_eq!(queues.front(queue), list.first().copied());
                prop_assert_eq!(queues.get(queue).is_some(), !list.is_empty());
                for (i, &agent) in list.iter().enumerate() {
                    prop_assert!(in_queue.insert(agent), "{:?} doppelt", agent);
                    prop_assert_eq!(queues.position(agent), Some(i));
                    prop_assert_eq!(queues.queue_of(agent), Some(queue));
                }
                let nonempty = |p: PlaceId| {
                    QUEUES.iter().filter(|&&(_, x)| x == p).any(|&(q, _)| {
                        members.get(&q).is_some_and(|l| !l.is_empty())
                            || arrivals.iter().any(|&(_, _, x)| x == q)
                    })
                };
                prop_assert_eq!(queues.nonempty_at(place), nonempty(place));
                let at_place = queues.at_place(place);
                prop_assert_eq!(
                    at_place.contains(&queue),
                    !list.is_empty() || pending > 0
                );
            }
            for &(_, agent, queue) in &arrivals {
                prop_assert!(in_queue.insert(agent), "{:?} doppelt", agent);
                prop_assert_eq!(queues.queue_of(agent), Some(queue));
                prop_assert_eq!(queues.position(agent), None);
            }
            prop_assert_eq!(queues.is_empty(), in_queue.is_empty());
        }
    }
}

// --- In der Welt ------------------------------------------------------------

/// Abnahme 3: Ohne Personal reiht sich die Kundin ein (Platz 0, Phase
/// `Queued`) und bricht genau bei ihrer Ungeduldsgrenze mit „Ungeduld“ ab:
/// `QueueLeft` nicht bedient, Schlange leer, Malus auf den obersten Task,
/// genau eine Kompensation (für den Schritt vor der Schlange).
#[test]
fn leaves_queue_impatient_without_staff() {
    let reg = test_registry();
    for fast_path in [false, true] {
        let (mut sim, _) = setup(&reg, 3);
        let id = AgentId(1);
        let customer = spawn_customer(&mut sim, id);
        let t0 = sim.now();
        assert!(matches!(
            begin_buy(&mut sim, id, customer),
            BeginOutcome::Interacting { .. }
        ));
        // Nach der Ablage (1 Minute) steht sie an.
        let queued_at = t0 + SimTime::TICKS_PER_MINUTE;
        let events = run(&mut sim, queued_at + 1, fast_path);
        let member = queues(&sim).members(QUEUE).to_vec();
        assert_eq!(member.len(), 1, "{events:?}");
        assert_eq!(member[0].agent, id);
        assert_eq!(member[0].joined_at, queued_at);
        let until = member[0].patience_until;
        let patience = until.ticks() - queued_at.ticks();
        // Satt, gewissenhaft und nicht aktiv: etwa 8 · 1.3 Minuten.
        assert!(
            (10 * SimTime::TICKS_PER_MINUTE..11 * SimTime::TICKS_PER_MINUTE).contains(&patience),
            "{patience}"
        );
        let task = sim.world().get::<CurrentTask>(customer).unwrap();
        assert_eq!(
            task.phase,
            TaskPhase::Queued {
                queue: QUEUE,
                until
            }
        );
        assert_eq!(task.expected_end, until);
        assert!(
            of(&events, id).contains(&(
                queued_at,
                TaskEventKind::QueueJoined {
                    queue: QUEUE,
                    position: 0,
                    expected_wait_ticks: 0,
                }
            )),
            "{events:?}"
        );

        let events = run(&mut sim, until + 2, fast_path);
        assert_eq!(aborts(&events, id), vec![(until, AbortReason::Impatience)]);
        let mine = of(&events, id);
        assert!(mine.contains(&(
            until,
            TaskEventKind::QueueLeft {
                queue: QUEUE,
                served: false
            }
        )));
        let compensations: Vec<_> = mine
            .iter()
            .filter_map(|(_, k)| match k {
                TaskEventKind::CompensationRan { kind, target, .. } => Some((*kind, *target)),
                _ => None,
            })
            .collect();
        assert_eq!(
            compensations,
            vec![(CompensationKind::Test, Binding::Object(SPOT))]
        );
        assert!(
            sim.world()
                .get::<TaskPenalties>(customer)
                .is_some_and(|p| p.active(BUY, sim.now())),
            "Malus auf den obersten Task"
        );
        assert_released(&sim);
    }
}

/// Der Spieler drängelt sich nicht vor: Steht jemand an, stellt er sich mit
/// derselben Wahl hinten an, statt direkt an die Theke zu kommen.
#[test]
fn player_does_not_jump_the_queue() {
    use crate::player::PlayerEventKind::Queued;
    let mut reg = test_registry();
    let handover = reg.interactions.get_mut(HANDOVER).unwrap();
    handover.modes.push(city_content::ExecutionMode::PlayerAuto);
    let (mut sim, _) = setup(&reg, 21);
    let player = AgentId(9);
    let entity = spawn_customer(&mut sim, player);
    sim.world_mut()
        .entity_mut(entity)
        .insert(crate::components::PlayerControlled);
    let answer = |sim: &mut SimWorld, intent: city_core::Intent| {
        sim.push_intent(sim.now(), intent).unwrap();
        sim.step();
        let kinds = sim.drain_player_events().into_iter().map(|e| e.kind);
        kinds.collect::<Vec<_>>()
    };
    let choose = city_core::Intent::ChooseInteraction {
        object: COUNTER,
        interaction: HANDOVER.into(),
    };
    // Ohne Schlange ist er der Erste.
    assert_eq!(answer(&mut sim, choose.clone()), [Queued { ahead: 0 }]);
    answer(&mut sim, city_core::Intent::AbortInteraction);

    let waiting = AgentId(3);
    let customer = spawn_customer(&mut sim, waiting);
    let shop = Binding::Place(bakery(&sim));
    begin_with(
        &mut sim,
        waiting,
        customer,
        "shop.queue_at_counter",
        &[("shop", shop)],
    );
    assert_eq!(queues(&sim).queue_of(waiting), Some(QUEUE));
    assert_eq!(answer(&mut sim, choose), [Queued { ahead: 1 }]);
    assert_eq!(queues(&sim).queue_of(player), Some(QUEUE));
    assert_eq!(queues(&sim).queue_of(waiting), Some(QUEUE));
}

/// Ergebnis eines Laufs von Abnahme 8: Bedien-Reihenfolge, Abbrüche und der
/// Zustands-Hash am Ende.
type ServeRun = (Vec<(SimTime, AgentId)>, Vec<(AgentId, AbortReason)>, u64);

/// Ein Lauf von Abnahme 8, mit oder ohne Ereignissprung und Frühstücksgast.
fn serve_run(reg: &Registry, fast_path: bool, guest: bool) -> ServeRun {
    let (mut sim, baker) = setup(reg, 8);
    let mut all = Vec::new();
    // Kundinnen 3 und 2 im selben Tick (Reihenfolge nach AgentId), Kundin 1
    // zwei Ticks später.
    let customers: Vec<(AgentId, Entity)> = [3, 2, 1]
        .into_iter()
        .map(|i| (AgentId(i), spawn_customer(&mut sim, AgentId(i))))
        .collect();
    for &(id, entity) in &customers[..2] {
        begin_buy(&mut sim, id, entity);
    }
    let t = sim.now() + 2;
    all.extend(run(&mut sim, t, fast_path));
    begin_buy(&mut sim, customers[2].0, customers[2].1);
    // Ein Frühstücksgast nimmt direkt den Kunden-Slot (eine Person, kein
    // Vordrängeln): Die Schlange wartet, bis er fertig ist.
    if guest {
        let entity = spawn_customer(&mut sim, GUEST);
        let access = agent_access(sim.world(), entity);
        let choice = TaskChoice {
            task_id: "test.breakfast".into(),
            bindings: BTreeMap::from([(
                crate::tasks::OBJECT_BINDING.to_owned(),
                Binding::Object(COUNTER),
            )]),
            first_target: None,
        };
        let outcome = begin_task(sim.world_mut(), GUEST, entity, choice, &access);
        assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
        settle_queues(sim.world_mut());
    }
    // Alle stehen an, dann kommt der Bäcker.
    let t = sim.now() + 2 * SimTime::TICKS_PER_MINUTE;
    all.extend(run(&mut sim, t, fast_path));
    assert_eq!(queues(&sim).members(QUEUE).len(), 3, "{all:?}");
    let outcome = begin_serve(&mut sim, baker);
    assert!(
        matches!(outcome, BeginOutcome::AwaitingPartners { .. }),
        "{all:?}"
    );
    let t = sim.now() + 20 * SimTime::TICKS_PER_MINUTE;
    all.extend(run(&mut sim, t, fast_path));
    let mut aborted = Vec::new();
    for &(id, entity) in &customers {
        assert!(
            sim.world()
                .get::<CurrentTask>(entity)
                .is_none_or(|t| t.task_id != BUY)
        );
        assert!(
            sim.world()
                .get::<ActiveInteraction>(entity)
                .is_none_or(|a| a.interaction_id != HANDOVER)
        );
        aborted.extend(
            all.iter()
                .filter(|e| e.agent == id && e.task_id == BUY)
                .filter_map(|e| match e.kind {
                    TaskEventKind::Aborted(reason) => Some((id, reason)),
                    _ => None,
                }),
        );
        // Die Übergabe endet für Kundin und Bäcker im selben Tick.
        let finished = |agent: AgentId, task: &str| {
            all.iter()
                .filter(|e| e.agent == agent && e.task_id == task)
                .filter(|e| matches!(e.kind, TaskEventKind::StepFinished))
                .map(|e| e.at)
                .collect::<BTreeSet<_>>()
        };
        let mine = finished(id, BUY);
        let last = *mine.last().unwrap_or_else(|| panic!("{id:?}: {all:?}"));
        assert!(finished(BAKER, SERVE).contains(&last), "{id:?}: {all:?}");
        assert!(
            all.iter().any(|e| e.agent == id
                && e.task_id == BUY
                && e.at == last
                && e.kind == TaskEventKind::Finished),
            "{id:?}: {all:?}"
        );
    }
    assert!(queues(&sim).is_empty());
    (served(&all), aborted, sim.state_hash())
}

/// Abnahme 8: Ein Bäcker bedient die ganze Schlange in ihrer Reihenfolge
/// (gleicher Tick nach `AgentId`), jede ohne Abbruch; Vordrängeln gibt es
/// nicht, auch nicht durch einen Frühstücksgast am Kunden-Slot. Mit und ohne
/// Ereignissprung gleich.
#[test]
fn serves_whole_queue_in_order() {
    let reg = test_registry();
    for guest in [false, true] {
        let (order, aborted, hash) = serve_run(&reg, false, guest);
        let agents: Vec<AgentId> = order.iter().map(|&(_, a)| a).collect();
        assert_eq!(
            agents,
            vec![AgentId(2), AgentId(3), AgentId(1)],
            "{order:?}"
        );
        assert!(order.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(aborted, Vec::new());
        assert_eq!(serve_run(&reg, true, guest), (order, aborted, hash));
    }
}

/// Issue #54 (13.1 Nr. 2a): Fällt die Theke nach einer Übergabe aus, steht
/// das Flag im Abschlusstick; der Defekt (Herkunft `Use`) entsteht nach der
/// Schleife, die Schlange wird geweckt. Der Bäcker bricht den nächsten
/// Schritt an der Theke im selben Tick mit `ObjectBroken` ab. Die Wartenden
/// verlassen die Schlange über den bestehenden Weg aus #48: Ohne zulässiges
/// Objekt (`admissible_objects` leer) weckt `settle_place` die Erste, ihr
/// `Queue`-Schritt scheitert mit `ContractFailed` (nicht `ObjectBroken`,
/// wie Entwurf 3.1 annahm; beide zählen als Abbruch mit Malus). Mit und
/// ohne Ereignissprung gleich.
#[test]
fn failure_blocks_further_use_and_wakes_queue() {
    use crate::maintenance::{FailureOrigin, MaintenanceEventKind, OwnerDirectory};
    let mut reg = test_registry();
    reg.objects.get_mut("bakery_counter").unwrap().wear = city_content::WearProfile {
        per_use: 0.1,
        per_day: 0.0,
        failure_below: 35,
        failure_scale: 1.0,
    };
    let run_once = |fast_path: bool| {
        let (mut sim, baker) = setup_with(&reg, 8, |sim| {
            let place = bakery(sim);
            sim.world_mut()
                .resource_mut::<OwnerDirectory>()
                .by_place
                .insert(place, crate::economy::AccountId::owner("test", "owner"));
        });
        assert!(sim.set_object_condition_for_test(COUNTER, 0));
        let customers: Vec<(AgentId, Entity)> = [1, 2, 3]
            .into_iter()
            .map(|i| (AgentId(i), spawn_customer(&mut sim, AgentId(i))))
            .collect();
        for &(id, entity) in &customers {
            begin_buy(&mut sim, id, entity);
        }
        let mut all = Vec::new();
        let t = sim.now() + 2 * SimTime::TICKS_PER_MINUTE;
        all.extend(run(&mut sim, t, fast_path));
        assert_eq!(queues(&sim).members(QUEUE).len(), 3, "{all:?}");
        begin_serve(&mut sim, baker);
        let t = sim.now() + 30 * SimTime::TICKS_PER_MINUTE;
        all.extend(run(&mut sim, t, fast_path));
        let defect = sim.defects().open_at(COUNTER).cloned().expect("Defekt");
        let events = sim.drain_maintenance_events();
        (all, defect, events, sim.state_hash())
    };
    let (all, defect, events, hash) = run_once(false);
    assert_eq!(defect.origin, FailureOrigin::Use);
    let served_at = served(&all);
    assert_eq!(served_at.len(), 1, "{all:?}");
    // Ausfall im Tick der ersten Übergabe.
    let first_end = all
        .iter()
        .filter(|e| e.agent == AgentId(1) && e.kind == TaskEventKind::Finished)
        .map(|e| e.at)
        .next()
        .unwrap_or_else(|| panic!("{all:?}"));
    assert_eq!(defect.failed_at, first_end);
    assert!(matches!(
        events.as_slice(),
        [e] if e.at == first_end
            && matches!(e.kind, MaintenanceEventKind::Failed { origin: FailureOrigin::Use, .. })
    ));
    assert!(
        aborts(&all, BAKER)
            .iter()
            .any(|&(at, r)| at == first_end && r == AbortReason::ObjectBroken),
        "{:?}",
        of(&all, BAKER)
    );
    for id in [AgentId(2), AgentId(3)] {
        assert_eq!(
            aborts(&all, id).first().map(|&(_, r)| r),
            Some(AbortReason::ContractFailed),
            "{id:?}: {:?}",
            of(&all, id)
        );
    }
    assert_eq!(run_once(true).3, hash);
}

/// Eine Kundin in Abnahme 4b: Startversatz in Ticks, Aktivität (kürzere
/// Geduld) und optional ein Abbruch von außen nach so vielen Minuten.
type Shopper = (u64, f32, Option<u64>);

/// Invarianten nach jedem Tick (Abnahme 4b): höchstens so viele Mitglieder
/// wie Warteplätze, jedes Mitglied in `Queued` dieser Schlange, nichts
/// offen in der Sammelstelle; wer keinen Task hat, steht in keiner Schlange
/// und in keinem Joint.
fn check_tick(sim: &SimWorld, agents: &[(AgentId, Entity)]) {
    let q = queues(sim);
    assert!(q.is_settled());
    assert!(q.len(QUEUE) <= capacity(sim.world(), QUEUE));
    for m in q.members(QUEUE) {
        let entity = sim.world().resource::<AgentIndex>().0[&m.agent];
        let phase = sim.world().get::<CurrentTask>(entity).map(|t| &t.phase);
        assert!(
            matches!(phase, Some(TaskPhase::Queued { queue: QUEUE, until }) if *until == m.patience_until),
            "{:?}: {phase:?}",
            m.agent
        );
    }
    for &(id, entity) in agents {
        if sim.world().get::<CurrentTask>(entity).is_none() {
            assert_eq!(q.queue_of(id), None, "{id:?}");
            assert!(
                sim.world().resource::<Joints>().of_agent(id).is_none(),
                "{id:?}"
            );
        }
    }
}

/// Ein Lauf von Abnahme 4b: Kundinnen nach `shoppers`, der Bäcker kommt
/// nach `baker_after` Minuten oder nie. Ohne Ereignissprung wird Tick für
/// Tick geprüft ([`check_tick`]). Liefert alle Ereignisse und den Hash.
fn world_run(
    seed: u64,
    shoppers: &[Shopper],
    baker_after: Option<u64>,
    fast_path: bool,
) -> (Vec<TaskEvent>, u64) {
    let reg = test_registry();
    let (mut sim, baker) = setup(&reg, seed);
    let t0 = sim.now();
    let customers: Vec<(AgentId, Entity)> = shoppers
        .iter()
        .enumerate()
        .map(|(i, &(_, activity, _))| {
            let id = AgentId(i as u32 + 1);
            let entity = spawn_customer(&mut sim, id);
            sim.world_mut()
                .get_mut::<Personality>(entity)
                .unwrap()
                .activity = activity;
            (id, entity)
        })
        .collect();
    let mut watched = customers.clone();
    watched.push((BAKER, baker));
    // Eingriffe in Zeitfolge: Beginn, Abbruch von außen, Bäcker.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Act {
        Begin(usize),
        Abort(usize),
        Baker,
    }
    let mut acts: Vec<(SimTime, Act)> = Vec::new();
    for (i, &(offset, _, abort)) in shoppers.iter().enumerate() {
        acts.push((t0 + offset, Act::Begin(i)));
        if let Some(minutes) = abort {
            let at = t0 + offset + minutes * SimTime::TICKS_PER_MINUTE;
            acts.push((at, Act::Abort(i)));
        }
    }
    if let Some(minutes) = baker_after {
        acts.push((t0 + minutes * SimTime::TICKS_PER_MINUTE, Act::Baker));
    }
    acts.sort();
    let end = t0 + 50 * SimTime::TICKS_PER_MINUTE;
    let mut all = Vec::new();
    let advance = |sim: &mut SimWorld, until: SimTime, all: &mut Vec<TaskEvent>| {
        if fast_path {
            all.extend(run(sim, until, true));
        } else {
            while sim.now() < until {
                sim.step();
                check_tick(sim, &watched);
            }
            all.extend(sim.drain_task_events());
        }
    };
    for (at, act) in acts {
        advance(&mut sim, at, &mut all);
        match act {
            Act::Begin(i) => {
                let (id, entity) = customers[i];
                begin_buy(&mut sim, id, entity);
            }
            Act::Abort(i) => {
                let (id, entity) = customers[i];
                let task = sim.world().get::<CurrentTask>(entity).cloned();
                if let Some(task) = task.filter(|t| t.task_id == BUY) {
                    crate::execution::abort_task(
                        sim.world_mut(),
                        id,
                        entity,
                        &task,
                        AbortReason::Interrupted,
                    );
                    settle_queues(sim.world_mut());
                }
            }
            Act::Baker => {
                begin_serve(&mut sim, baker);
            }
        }
    }
    advance(&mut sim, end, &mut all);
    // Keine Kundin hält noch etwas.
    assert!(queues(&sim).is_empty(), "{:?}", queues(&sim));
    assert!(queues(&sim).is_settled());
    for &(id, entity) in &customers {
        assert!(
            sim.world()
                .get::<CurrentTask>(entity)
                .is_none_or(|t| t.task_id != BUY)
        );
        assert!(
            sim.world()
                .resource::<Reservations>()
                .iter()
                .all(|(agent, _)| agent != id)
        );
    }
    (all, sim.state_hash())
}

fn shopper() -> impl Strategy<Value = Shopper> {
    (
        0u64..4,
        prop::sample::select(vec![0.0f32, 0.5, 1.0]),
        prop::option::weighted(0.25, 0u64..12),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    /// Abnahme 4b: Kundinnen (bis eine mehr als Warteplätze) mit
    /// zufälligem Start und Abbrüchen von außen, der Bäcker kommt zu
    /// zufälliger Zeit oder nie. Jede Kundin wird höchstens einmal
    /// eingereiht, nach `(Ankunft, AgentId)`, und verlässt die Schlange genau
    /// einmal; bedient wird in der Reihenfolge der Schlange (Verlassende
    /// ausgenommen); wer nicht bedient wird, geht aus Ungeduld oder durch den
    /// Abbruch, wer keinen Platz bekommt, mit „Bedingung nicht erfüllt“. Am
    /// Ende hält keine mehr etwas. Mit und ohne Ereignissprung gleich.
    #[test]
    fn prop_queue_in_world(
        seed in 0u64..1000,
        shoppers in prop::collection::vec(shopper(), 1..8),
        baker_after in prop::option::weighted(0.8, 0u64..16),
    ) {
        let (events, hash) = world_run(seed, &shoppers, baker_after, false);
        let joined: Vec<(SimTime, AgentId)> = events
            .iter()
            .filter(|e| matches!(e.kind, TaskEventKind::QueueJoined { queue: QUEUE, .. }))
            .map(|e| (e.at, e.agent))
            .collect();
        // Einreihung nach (Ankunft, AgentId), jede höchstens einmal.
        prop_assert!(joined.windows(2).all(|w| w[0] < w[1]), "{:?}", joined);
        prop_assert_eq!(
            joined.iter().map(|&(_, a)| a).collect::<BTreeSet<_>>().len(),
            joined.len()
        );
        let mut served = Vec::new();
        for (i, &(_, _, abort)) in shoppers.iter().enumerate() {
            let agent = AgentId(i as u32 + 1);
            let left: Vec<bool> = events
                .iter()
                .filter(|e| e.agent == agent)
                .filter_map(|e| match e.kind {
                    TaskEventKind::QueueLeft { queue: QUEUE, served } => Some(served),
                    _ => None,
                })
                .collect();
            let buy_aborts: Vec<AbortReason> = events
                .iter()
                .filter(|e| e.agent == agent && e.task_id == BUY)
                .filter_map(|e| match e.kind {
                    TaskEventKind::Aborted(reason) => Some(reason),
                    _ => None,
                })
                .collect();
            let was_aborted = abort.is_some();
            if !joined.iter().any(|&(_, a)| a == agent) {
                prop_assert_eq!(left.len(), 0);
                prop_assert_eq!(buy_aborts.len(), 1, "{:?}: {:?}", agent, events);
                prop_assert!(
                    buy_aborts[0] == AbortReason::ContractFailed
                        || (was_aborted && buy_aborts[0] == AbortReason::Interrupted),
                    "{:?}: {:?}", agent, buy_aborts
                );
                continue;
            }
            prop_assert_eq!(left.len(), 1, "{:?}: {:?}", agent, events);
            if left[0] {
                served.push(agent);
                prop_assert!(
                    buy_aborts.is_empty()
                        || (was_aborted && buy_aborts == vec![AbortReason::Interrupted]),
                    "{:?}: {:?}", agent, buy_aborts
                );
            } else {
                prop_assert_eq!(buy_aborts.len(), 1, "{:?}: {:?}", agent, events);
                prop_assert!(
                    buy_aborts[0] == AbortReason::Impatience
                        || (was_aborted && buy_aborts[0] == AbortReason::Interrupted),
                    "{:?}: {:?}", agent, buy_aborts
                );
            }
        }
        if baker_after.is_none() {
            prop_assert!(served.is_empty());
        }
        // Bedient wird in der Reihenfolge der Schlange.
        let order: Vec<AgentId> = joined
            .iter()
            .map(|&(_, a)| a)
            .filter(|a| served.contains(a))
            .collect();
        let served_order: Vec<AgentId> =
            self::served(&events).into_iter().map(|(_, a)| a).collect();
        prop_assert_eq!(&served_order, &order);
        // Ereignissprung ändert nichts.
        let (fast, fast_hash) = world_run(seed, &shoppers, baker_after, true);
        prop_assert_eq!(fast_hash, hash);
        prop_assert_eq!(fast, events);
    }
}

/// Vordrängeln (Entwurf #48, Abschnitt 2.2): Steht jemand an, darf eine
/// Kundin die Übergabe nicht direkt beginnen (nicht begonnen, kein Slot);
/// das Personal schon. Bedient wird dann die Wartende.
#[test]
fn no_cutting_in_while_queue_is_nonempty() {
    let reg = test_registry();
    let (mut sim, baker) = setup(&reg, 9);
    let first = AgentId(1);
    let waiting = spawn_customer(&mut sim, first);
    begin_buy(&mut sim, first, waiting);
    let t = sim.now() + SimTime::TICKS_PER_MINUTE + 1;
    run(&mut sim, t, true);
    assert_eq!(queues(&sim).front(QUEUE), Some(first));

    let late = AgentId(2);
    let entity = spawn_customer(&mut sim, late);
    let access = agent_access(sim.world(), entity);
    let choice = TaskChoice {
        task_id: HANDOVER.into(),
        bindings: BTreeMap::from([(
            crate::tasks::OBJECT_BINDING.to_owned(),
            Binding::Object(COUNTER),
        )]),
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), late, entity, choice, &access);
    settle_queues(sim.world_mut());
    assert!(matches!(outcome, BeginOutcome::SlotTaken));
    assert!(sim.world().get::<CurrentTask>(entity).is_none());
    let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
    assert!(
        sim.world()
            .get::<ObjectState>(counter)
            .unwrap()
            .occupied_slots
            .is_empty()
    );

    // Das Personal kommt an den Staff-Slot, bedient wird die Wartende.
    assert!(matches!(
        begin_serve(&mut sim, baker),
        BeginOutcome::AwaitingPartners { .. }
    ));
    let t = sim.now() + 5 * SimTime::TICKS_PER_MINUTE;
    let events = run(&mut sim, t, true);
    assert_eq!(
        served(&events)
            .into_iter()
            .map(|(_, a)| a)
            .collect::<Vec<_>>(),
        vec![first]
    );
}

/// Wählbarer Task mit nur dem Baustein (Abnahme 5): kein `GoTo`, keine
/// Ablage, damit die Formel der Schätzung unverstellt bleibt.
const TASKS_PLAIN: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_plain",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                SubTask(task: "shop.queue_at_counter", pass: { "shop": "$shop" }),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;
const PLAIN: &str = "test.buy_plain";

fn plain_candidate(sim: &SimWorld, id: AgentId) -> Option<crate::ai::CandidateScore> {
    crate::ai::candidates_for_test(sim.world(), id)
        .into_iter()
        .find(|c| c.task_id == PLAIN)
}

fn set_patience(sim: &mut SimWorld, min: u32, max: u32) {
    let mut rules = sim.world_mut().resource_mut::<QueueRules>();
    rules.0.patience_min_minutes = min;
    rules.0.patience_max_minutes = max;
}

/// Abnahme 5: Die Schätzung rechnet mit Länge mal mittlerer Bediendauer,
/// aus derselben Funktion wie das Ereignis `QueueJoined` der Ausführung:
/// Bei drei Wartenden ist die erwartete Dauer Weg + 3·exp + exp. Ist die
/// geschätzte Wartezeit größer als die Geduld, ist der Task kein Kandidat.
/// Ein Task, der mit `Queue` beginnt, konkurriert um keinen Slot.
#[test]
fn queue_wait_estimate_matches_execution() {
    let mut reg = test_registry();
    reg.load_tasks_str(TASKS_PLAIN).unwrap();
    reg.validate().unwrap();
    let (mut sim, _) = setup(&reg, 5);
    let exp = crate::tasks::expected_ticks(&reg.interactions[HANDOVER]);
    assert_eq!(exp, 130, "(40 s + 90 s) / 2");

    // Die Vierte: zu Hause, hungrig, kennt die Bäckerei.
    let id = AgentId(4);
    let entity = sim.spawn_agent(id);
    let mut known = home_known(&sim);
    known.remember(bakery(&sim));
    let living = place(&sim, "apt_1_living");
    sim.place_agent(entity, living, known);
    set_needs(&mut sim, entity, &[("hunger", 30.0)]);
    quiet(&mut sim, id, entity);

    let enqueue = |sim: &mut SimWorld, i: u32| {
        let entity = spawn_customer(sim, AgentId(i));
        begin_buy(sim, AgentId(i), entity);
        let t = sim.now() + SimTime::TICKS_PER_MINUTE + 1;
        run(sim, t, true);
    };
    enqueue(&mut sim, 1);
    enqueue(&mut sim, 2);
    assert_eq!(queues(&sim).len(QUEUE), 2);
    // Geduld fest 3 Minuten (360 Ticks): zwei vor ihr (260) gehen, drei
    // (390) nicht.
    set_patience(&mut sim, 3, 3);
    assert!(plain_candidate(&sim, id).is_some());
    enqueue(&mut sim, 3);
    assert_eq!(queues(&sim).len(QUEUE), 3);
    assert!(
        plain_candidate(&sim, id).is_none(),
        "Wartezeit über der Geduld"
    );
    set_patience(&mut sim, 2, 20);

    let c = plain_candidate(&sim, id).expect("Kandidat");
    assert!(c.route_ticks > 0);
    assert_eq!(c.duration_ticks, c.route_ticks + 3 * exp + exp);
    // Ankunft an der Schlange nach dem Weg, an der Theke nach der Wartezeit.
    let at_queue = sim.now() + c.route_ticks;
    assert_eq!(c.last_arrival, at_queue + 3 * exp);
    assert_eq!(c.claim_route_ticks, None, "kein Anspruch auf einen Slot");
    assert_eq!(c.object_id, COUNTER);
    assert_eq!(c.slot, "customer");

    // Ausführung: dieselbe Wartezeit im Ereignis, Ankunft wie geschätzt.
    let (_, outcome) = crate::ai::begin_candidate_for_test(sim.world_mut(), id, PLAIN).unwrap();
    settle_queues(sim.world_mut());
    assert!(matches!(
        outcome,
        crate::ai::DecisionOutcome::Travelling { arrival } if arrival == at_queue
    ));
    let events = run(&mut sim, at_queue + 1, true);
    assert!(
        of(&events, id).contains(&(
            at_queue,
            TaskEventKind::QueueJoined {
                queue: QUEUE,
                position: 3,
                expected_wait_ticks: 3 * exp,
            }
        )),
        "{events:?}"
    );
    let member = queues(&sim).members(QUEUE)[3].clone();
    assert_eq!(member.agent, id);
    let task = sim.world().get::<CurrentTask>(entity).unwrap();
    assert_eq!(task.expected_end, member.patience_until);
}

/// Volle Schlange (Kapazität = Zahl der Warteplätze, hier 6): Die Siebte
/// bekommt keinen Platz und bricht mit „Bedingung nicht erfüllt“ ab, ohne
/// `QueueJoined`; die Schlange bleibt bei sechs.
#[test]
fn full_queue_turns_away() {
    let reg = test_registry();
    let (mut sim, _) = setup(&reg, 11);
    assert_eq!(capacity(sim.world(), QUEUE), 6);
    let customers: Vec<(AgentId, Entity)> = (1..=7)
        .map(|i| (AgentId(i), spawn_customer(&mut sim, AgentId(i))))
        .collect();
    let t0 = sim.now();
    for &(id, entity) in &customers {
        begin_buy(&mut sim, id, entity);
    }
    let at_queue = t0 + SimTime::TICKS_PER_MINUTE;
    let events = run(&mut sim, at_queue + 1, true);
    assert_eq!(queues(&sim).len(QUEUE), 6);
    assert!(is_full(sim.world(), QUEUE));
    let last = AgentId(7);
    assert_eq!(queues(&sim).queue_of(last), None);
    let mine = of(&events, last);
    assert!(
        !mine
            .iter()
            .any(|(_, k)| matches!(k, TaskEventKind::QueueJoined { .. }))
    );
    assert_eq!(
        aborts(&events, last),
        vec![(at_queue, AbortReason::ContractFailed)]
    );
}

/// Umfang des Issues, „Grenze aus Persönlichkeit und Bedürfnissen“: Die
/// Dringlichkeit der beworbenen Bedürfnisse verlängert die Geduld um den
/// Faktor `1 + 0.5·u`; nicht beworbene zählen nicht. Unter- und Obergrenze
/// klemmen.
#[test]
fn patience_grows_with_urgency_and_is_clamped() {
    use crate::ai::NeedCurves;
    use crate::components::Needs;
    let reg = registry();
    let curves = NeedCurves::from_registry(&reg);
    let rules = QueueRules::from_registry(&reg);
    assert_eq!(rules.0.patience_base_minutes, 8);
    let calm = Personality {
        conscientiousness: 0.0,
        activity: 0.0,
        ..Personality::default()
    };
    let hunger = |value: f32| Needs {
        values: BTreeMap::from([("hunger".to_owned(), value)]),
        updated_at: SimTime(0),
    };
    let eat = BTreeMap::from([("hunger".to_owned(), 40)]);
    let duty = BTreeMap::from([("duty".to_owned(), 40)]);
    let minutes = |p: &Personality, n: &Needs, a: &BTreeMap<String, i32>, r: &QueueRules| {
        patience_ticks(p, n, a, &curves, r) as f32 / SimTime::TICKS_PER_MINUTE as f32
    };
    // Hunger 100: u = 0; Hunger 40: u = 0.5; Hunger 0: u = 1.
    assert_eq!(minutes(&calm, &hunger(100.0), &eat, &rules), 8.0);
    assert_eq!(minutes(&calm, &hunger(40.0), &eat, &rules), 10.0);
    assert_eq!(minutes(&calm, &hunger(0.0), &eat, &rules), 12.0);
    // Hunger, den der Task nicht bewirbt, verlängert nichts.
    assert_eq!(minutes(&calm, &hunger(0.0), &duty, &rules), 8.0);

    // Obergrenze: 15 · 1.3 · 1.5 = 29.25 → 20.
    let mut long = rules.clone();
    long.0.patience_base_minutes = 15;
    let careful = Personality {
        conscientiousness: 1.0,
        ..calm
    };
    assert_eq!(minutes(&careful, &hunger(0.0), &eat, &long), 20.0);
    // Untergrenze: 2 · 0.7 = 1.4 → 2.
    let mut short = rules.clone();
    short.0.patience_base_minutes = 2;
    let restless = Personality {
        activity: 1.0,
        ..calm
    };
    assert_eq!(minutes(&restless, &hunger(100.0), &eat, &short), 2.0);

    // Issue #58: Jeder Faktor kommt aus `balance.ron` und wirkt an seiner Stelle.
    let mut own = rules.clone();
    own.0.patience_conscientiousness = 0.25;
    own.0.patience_activity = 0.125;
    own.0.patience_urgency = 1.0;
    assert_eq!(minutes(&careful, &hunger(100.0), &eat, &own), 10.0);
    assert_eq!(minutes(&restless, &hunger(100.0), &eat, &own), 7.0);
    assert_eq!(minutes(&calm, &hunger(0.0), &eat, &own), 16.0);
}
