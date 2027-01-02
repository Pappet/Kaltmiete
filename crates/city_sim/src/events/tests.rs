//! Tests der Ereignisse (Entwurf #48).

use super::*;
use crate::ai::{DecisionLog, DecisionOutcome, Personality, agent_access, candidates_for_test};
use crate::execution::{
    AbortReason, BeginOutcome, TaskChoice, TaskEvent, TaskEventKind, TaskPhase, begin_task,
};
use crate::objects::ActiveInteraction;
use crate::queues::settle_queues;
use crate::tasks::{
    ABORT_PENALTY, CompensationKind, InteractionMatch, OBJECT_BINDING, TaskPenalties,
    target_at_object,
};
use crate::test_support::{chosen, home_known, off_duty, place, set_needs, spawn_role_agent};
use crate::world::SimWorld;
use city_content::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, ObjectType, Registry, Slot,
};
use city_core::rules::Effect;
use std::path::Path;

/// Ausgelieferte Priorität von „Kunde wartet“.
fn customer_waiting() -> u8 {
    DecisionRules::default().0.customer_waiting_priority
}

const COUNTER: ObjectId = ObjectId(1);
const QUEUE: ObjectId = ObjectId(2);
const OVEN: ObjectId = ObjectId(3);
/// Zweite Theke ([`called_to_second_counter`]).
const COUNTER_2: ObjectId = ObjectId(5);
/// Brett im Backraum (`test.knead`, Personal-Slot).
const BOARD: ObjectId = ObjectId(4);
/// Ablage im Backraum (`test.touch` mit Kompensation).
const SPOT: ObjectId = ObjectId(10);
/// Ablage im Laden (`test.hold`, nie unterbrechbar).
const FLOOR_SPOT: ObjectId = ObjectId(11);
const BAKER: AgentId = AgentId(100);
const BAKER_2: AgentId = AgentId(101);
const CUSTOMER: AgentId = AgentId(1);
const CUSTOMER_2: AgentId = AgentId(2);
const HANDOVER: &str = "counter.handover";
const BAKE: &str = "oven.bake";
const SERVE: &str = "counter.serve";
const TOUCH: &str = "test.touch";
const HOLD: &str = "test.hold";
const KNEAD: &str = "test.knead";
const BAKE_SHIFT: &str = "test.bake_shift";
const QUEUE_TASK: &str = "shop.queue_at_counter";
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

/// Bäckerei mit Laden (öffentlich, Mo–Sa 07:00–18:00) und Backraum (nur
/// Personal) in derselben Einheit, dazu eine Wohnung für `home_known`.
const DISTRICT: &str = r#"
DistrictDef(
    id: "event_test",
    name: "Ereignis-Testviertel",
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
                        RoomDef(
                            id: "bakehouse",
                            kind: "bakehouse",
                            floor: 0,
                            rect: GridRect(x: 20, y: 0, w: 6, h: 8),
                            access: StaffOnly,
                            capacity: 4,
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
            rect: GridRect(x: 0, y: 8, w: 26, h: 6),
        ),
    ],
    portals: [
        PortalDef(a: "apt_1_living", b: "street_main", kind: Door(lockable: true), position: Some((2.0, 4.0))),
        PortalDef(a: "bakery_floor", b: "street_main", kind: Door(lockable: true), position: Some((8.0, 4.0))),
        PortalDef(a: "bakery_floor", b: "bakehouse", kind: Passage, position: Some((20.0, 4.0))),
    ],
)
"#;

/// Schicht im Backraum: kurz etwas anfassen (mit Kompensation), dann backen.
/// Hat Eingaben, ist also nie Kandidat der Aktionswahl.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.bake_shift",
            inputs: ["room", "oven"],
            advertises: { "duty": 45 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "test.touch", at: "$room", bind: "spot", compensate: Test("$spot")),
                Interact(id: "oven.bake", at: "$oven"),
            ],
            max_duration: Hours(2),
        ),
    ],
)
"#;

fn interaction(
    id: &str,
    slot: &str,
    minutes: u64,
    interruptible: Interruptibility,
    effects: Vec<Effect>,
) -> Interaction {
    Interaction {
        id: id.into(),
        name: id.into(),
        tags: vec!["test".into()],
        actors: vec![Actor {
            slot: slot.into(),
            or_slots: Vec::new(),
            animation: "test".into(),
        }],
        conditions: Vec::new(),
        duration: DurationSpec::Fixed(GameDuration::Minutes(minutes)),
        modes: vec![ExecutionMode::Npc],
        interruptible,
        effects,
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    }
}

fn object_type(id: &str, slot: &str, binding: SlotBinding, interactions: &[&str]) -> ObjectType {
    ObjectType {
        id: id.into(),
        name: id.into(),
        model: String::new(),
        tags: Vec::new(),
        state: BTreeMap::new(),
        wear: Default::default(),
        slots: vec![Slot {
            id: slot.into(),
            offset: (0.0, 0.0, 0.0),
            facing: 0.0,
            pose: city_content::SlotPose::Stand,
            binding,
        }],
        interactions: interactions.iter().map(|&i| i.into()).collect(),
        price: 0,
        footprint: None,
        container: None,
    }
}

/// Content plus Ereignis-Testviertel und Testobjekte: Ablage (`test.touch`,
/// eine Minute; `test.hold`, eine Stunde, nie unterbrechbar) und Brett
/// (`test.knead`, eine Stunde, +12 Energie je Stunde, `Priority(40)`).
fn test_registry() -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    reg.load_district_str(DISTRICT).unwrap();
    for i in [
        interaction(TOUCH, "any", 1, Interruptibility::Priority(90), Vec::new()),
        interaction(HOLD, "any", 60, Interruptibility::Never, Vec::new()),
        interaction(
            KNEAD,
            "work",
            60,
            Interruptibility::Priority(40),
            vec![Effect::ChangeNeedOverTime("energy".into(), 12.0)],
        ),
    ] {
        reg.insert_interaction(i).unwrap();
    }
    reg.insert_object(object_type(
        "test_spot",
        "any",
        SlotBinding::Any,
        &[TOUCH, HOLD],
    ))
    .unwrap();
    reg.insert_object(object_type(
        "test_board",
        "work",
        SlotBinding::Staff,
        &[KNEAD],
    ))
    .unwrap();
    reg.load_tasks_str(TASKS).unwrap();
    reg.validate().unwrap();
    reg
}

/// Montag 07:30 (Laden offen, Bäcker im Dienst): Theke, Schlange und eine
/// Ablage im Laden, Ofen, Brett und eine Ablage im Backraum.
fn setup(reg: &Registry, seed: u64) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let floor = place(&sim, "bakery_floor");
    let bakehouse = place(&sim, "bakehouse");
    sim.spawn_object(COUNTER, "bakery_counter", floor).unwrap();
    sim.spawn_object(QUEUE, "queue", floor).unwrap();
    sim.spawn_object(FLOOR_SPOT, "test_spot", floor).unwrap();
    sim.spawn_object(OVEN, "bakery_oven", bakehouse).unwrap();
    sim.spawn_object(BOARD, "test_board", bakehouse).unwrap();
    sim.spawn_object(SPOT, "test_spot", bakehouse).unwrap();
    sim
}

/// Kein eigener Entscheid bis zum Abend.
fn quiet(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(0, 23, 0));
}

/// Bäcker (Arbeitsplatz Laden) am Ort `at`, satt und ausgeruht, ohne
/// eigenen Entscheid bis zum Abend.
fn spawn_baker(sim: &mut SimWorld, id: AgentId, at: &str) -> Entity {
    let floor = place(sim, "bakery_floor");
    let at = place(sim, at);
    let entity = spawn_role_agent(sim, id.raw(), "baker", Some(floor), at);
    set_needs(sim, entity, &[]);
    quiet(sim, id, entity);
    settle_queues(sim.world_mut());
    entity
}

/// Kundin im Laden, satt, geduldig (Ungeduld ≈ 10 Minuten).
fn spawn_customer(sim: &mut SimWorld, id: AgentId) -> Entity {
    let entity = sim.spawn_agent(id);
    let known = home_known(sim);
    let floor = place(sim, "bakery_floor");
    sim.place_agent(entity, floor, known);
    set_needs(sim, entity, &[]);
    sim.world_mut().entity_mut(entity).insert(Personality {
        conscientiousness: 1.0,
        activity: 0.0,
        ..Personality::default()
    });
    quiet(sim, id, entity);
    settle_queues(sim.world_mut());
    entity
}

fn begin_choice(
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
    begin_task(sim.world_mut(), id, entity, choice, &access)
}

/// Beginnt die Interaktion `interaction` an `object` als impliziten Task
/// (wie ein Kandidat der Aktionswahl) und schließt die Schlangen ab.
fn begin_implicit(
    sim: &mut SimWorld,
    id: AgentId,
    entity: Entity,
    object: ObjectId,
    interaction: &str,
) -> BeginOutcome {
    let outcome = begin_choice(
        sim,
        id,
        entity,
        interaction,
        &[(OBJECT_BINDING, Binding::Object(object))],
    );
    settle_queues(sim.world_mut());
    outcome
}

/// Kundin stellt sich an der Theke an. Die Ankunft ist noch nicht
/// festgeschrieben (das tut `settle_queues`).
fn begin_queue(sim: &mut SimWorld, id: AgentId, entity: Entity) -> BeginOutcome {
    let floor = place(sim, "bakery_floor");
    begin_choice(
        sim,
        id,
        entity,
        QUEUE_TASK,
        &[("shop", Binding::Place(floor))],
    )
}

fn key() -> CallKey {
    CallKey {
        object: COUNTER,
        interaction: HANDOVER.into(),
    }
}

fn call(sim: &SimWorld) -> Option<&Call> {
    sim.world().resource::<Calls>().get(&key())
}

fn inbox(sim: &SimWorld, entity: Entity) -> Vec<CallKey> {
    sim.world()
        .get::<Inbox>(entity)
        .map(|i| i.0.iter().map(SimEvent::key).collect())
        .unwrap_or_default()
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

fn interrupted_by(events: &[TaskEvent], agent: AgentId) -> Vec<(SimTime, u8)> {
    of(events, agent)
        .into_iter()
        .filter_map(|(at, kind)| match kind {
            TaskEventKind::InterruptedBy {
                kind: EventKind::CustomerWaiting,
                priority,
            } => Some((at, priority)),
            _ => None,
        })
        .collect()
}

fn served(events: &[TaskEvent], agent: AgentId) -> bool {
    of(events, agent).iter().any(|(_, k)| {
        *k == TaskEventKind::QueueLeft {
            queue: QUEUE,
            served: true,
        }
    })
}

fn members(sim: &SimWorld) -> Vec<AgentId> {
    sim.world()
        .resource::<Queues>()
        .members(QUEUE)
        .iter()
        .map(|m| m.agent)
        .collect()
}

fn run(sim: &mut SimWorld, until: SimTime) -> Vec<TaskEvent> {
    sim.run_until(until, true);
    sim.drain_task_events()
}

fn penalized(sim: &SimWorld, entity: Entity, task: &str) -> bool {
    sim.world()
        .get::<TaskPenalties>(entity)
        .is_some_and(|p| p.active(task, sim.now()))
}

fn energy(sim: &SimWorld, entity: Entity) -> f32 {
    sim.needs_now(entity).unwrap().values["energy"]
}

fn latest_decision(sim: &SimWorld, entity: Entity) -> crate::ai::Decision {
    sim.world()
        .get::<DecisionLog>(entity)
        .and_then(|l| l.latest())
        .cloned()
        .expect("Entscheidung protokolliert")
}

/// Issue #203: Wartet Kundschaft, geht die Übergabe auch einem Bäcker mit
/// kritischem Durst am freien Hahn vor: Trinken liegt weit unter dem Ruf und
/// steht nicht in der engeren Wahl.
#[test]
fn waiting_customer_comes_before_critical_thirst() {
    let reg = test_registry();
    for seed in 1..=5 {
        let mut sim = setup(&reg, seed);
        let bakehouse = place(&sim, "bakehouse");
        sim.spawn_object(ObjectId(12), "faucet", bakehouse).unwrap();
        let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
        set_needs(&mut sim, baker, &[("thirst", 1.0)]);
        let customer = spawn_customer(&mut sim, CUSTOMER);
        begin_queue(&mut sim, CUSTOMER, customer);
        settle_queues(sim.world_mut());
        let until = sim.now() + 2;
        run(&mut sim, until);
        let decision = latest_decision(&sim, baker);
        let picked = decision.chosen_candidate().unwrap();
        assert_eq!(picked.task_id, HANDOVER, "Seed {seed}: {decision:?}");
        let shares = decision.selection_shares();
        let drink = |c: &crate::ai::CandidateScore| c.task_id == "faucet.drink";
        let drink = decision.candidates.iter().position(drink).unwrap();
        assert_eq!(shares[drink], 0.0, "Seed {seed}");
    }
}

/// Mit seiner Stelle geht der Spieler beim Ruf vor, auch mit längerem Weg (Notiz 0063).
#[test]
fn the_helper_is_called_first() {
    use crate::player::job::{Employment, Post};
    for (employed, first) in [(false, BAKER), (true, BAKER_2)] {
        let mut sim = setup(&test_registry(), 1);
        spawn_baker(&mut sim, BAKER, "bakery_floor");
        let helper = spawn_baker(&mut sim, BAKER_2, "bakehouse");
        if employed {
            let post = Post {
                business: crate::economy::AccountId::business("event_test", "shop_bakery"),
                first_day: 0,
                shift: None,
            };
            sim.world_mut().entity_mut(helper).insert(Employment {
                post: Some(post),
                ..Default::default()
            });
        }
        let customer = spawn_customer(&mut sim, CUSTOMER);
        begin_queue(&mut sim, CUSTOMER, customer);
        settle_queues(sim.world_mut());
        assert_eq!(call(&sim).unwrap().recipient, Some(first));
    }
}

/// Abnahme 2: „Kunde wartet“ (80) unterbricht das Backen (40) im selben
/// Tick: `InterruptedBy`, `Aborted(Interrupted)`, Marke, Ereignis in der
/// `Inbox`, kein Malus, Kompensation genau einmal, kein Abschlusseffekt. Im
/// Folgetick wählt der Bäcker die Übergabe am Staff-Slot (unabhängig vom
/// Seed), die Kundin wird bedient.
#[test]
fn customer_waiting_interrupts_baking() {
    let reg = test_registry();
    for seed in 1..=5 {
        let mut sim = setup(&reg, seed);
        let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
        set_needs(&mut sim, baker, &[("energy", 50.0)]);
        let customer = spawn_customer(&mut sim, CUSTOMER);
        let bakehouse = place(&sim, "bakehouse");
        begin_choice(
            &mut sim,
            BAKER,
            baker,
            BAKE_SHIFT,
            &[
                ("room", Binding::Place(bakehouse)),
                ("oven", Binding::Object(OVEN)),
            ],
        );
        settle_queues(sim.world_mut());
        let until = sim.now() + 2 * MINUTE;
        run(&mut sim, until);
        assert_eq!(
            sim.world()
                .get::<ActiveInteraction>(baker)
                .map(|a| a.interaction_id.clone()),
            Some(BAKE.to_owned()),
            "Seed {seed}"
        );

        let t = sim.now();
        let before = energy(&sim, baker);
        begin_queue(&mut sim, CUSTOMER, customer);
        settle_queues(sim.world_mut());
        let events = sim.drain_task_events();
        assert_eq!(interrupted_by(&events, BAKER), vec![(t, 80)], "{events:?}");
        assert_eq!(aborts(&events, BAKER), vec![(t, AbortReason::Interrupted)]);
        let compensations: Vec<_> = of(&events, BAKER)
            .into_iter()
            .filter_map(|(_, k)| match k {
                TaskEventKind::CompensationRan { kind, target, .. } => Some((kind, target)),
                _ => None,
            })
            .collect();
        assert_eq!(
            compensations,
            vec![(CompensationKind::Test, Binding::Object(SPOT))]
        );
        let marker = sim.world().get::<Interrupted>(baker).cloned().unwrap();
        assert_eq!(marker.event, key());
        assert_eq!(marker.resume_task, BAKE_SHIFT);
        assert_eq!(inbox(&sim, baker), vec![key()]);
        assert!(!penalized(&sim, baker, BAKE_SHIFT), "kein Malus");
        assert!(!penalized(&sim, baker, BAKE), "kein Malus");
        assert!(sim.world().get::<CurrentTask>(baker).is_none());
        // Kein Abschlusseffekt (−3 Energie).
        assert!((energy(&sim, baker) - before).abs() < 0.01);
        let c = call(&sim).unwrap();
        assert_eq!(c.recipient, Some(BAKER));
        assert_eq!(c.queue, Some(QUEUE));
        assert_eq!(c.slot, "staff");

        // Folgetick: Übergabe am Staff-Slot, Ruf angenommen.
        let events = run(&mut sim, t + 2);
        let task = chosen(&sim, baker).expect("Übergabe gewählt");
        assert_eq!(task.task_id, HANDOVER, "Seed {seed}: {events:?}");
        let target = task.target.clone().unwrap();
        assert_eq!((target.object_id, target.slot.as_str()), (COUNTER, "staff"));
        assert!(inbox(&sim, baker).is_empty());
        assert!(sim.world().get::<Interrupted>(baker).is_none());
        let decision = latest_decision(&sim, baker);
        let picked = decision.chosen_candidate().unwrap();
        assert_eq!(picked.event, Some(key()));
        assert_eq!(picked.event_bonus, 160.0);
        assert_eq!(call(&sim).unwrap().recipient, Some(BAKER));

        // Weg zur Theke, Warten auf die Kundin, Übergabe.
        let events = run(&mut sim, t + 10 * MINUTE);
        assert!(
            of(&events, BAKER)
                .iter()
                .any(|(_, k)| matches!(k, TaskEventKind::AwaitingPartners { .. })),
            "{events:?}"
        );
        assert!(served(&events, CUSTOMER), "{events:?}");
        assert!(call(&sim).is_none(), "Dienst da: Ruf weg");
        for agent in [BAKER, CUSTOMER] {
            assert!(aborts(&events, agent).is_empty(), "Seed {seed}: {events:?}");
        }
    }
}

/// Abnahme 2, Priorität 30: unterbricht das Backen (40) nicht, bleibt in der
/// `Inbox` und ist nach dem Backen Kandidat mit 60 Bonuspunkten.
#[test]
fn customer_waiting_priority_30_does_not_interrupt() {
    let mut reg = test_registry();
    // Kürzer als die Geduld der Kundin.
    reg.interactions.get_mut(BAKE).unwrap().duration =
        DurationSpec::Fixed(GameDuration::Minutes(5));
    let mut sim = setup(&reg, 3);
    let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
    let customer = spawn_customer(&mut sim, CUSTOMER);
    let BeginOutcome::Interacting { ends_at } = begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE)
    else {
        panic!("backt nicht");
    };
    let before = chosen(&sim, baker).unwrap();
    sim.drain_task_events();

    let t = sim.now();
    begin_queue(&mut sim, CUSTOMER, customer);
    let event = SimEvent {
        kind: EventKind::CustomerWaiting,
        priority: 30,
        raised_at: t,
        object: COUNTER,
        interaction: HANDOVER.into(),
        slot: "staff".into(),
    };
    deliver_event_for_test(sim.world_mut(), BAKER, event, Some(QUEUE));
    let events = sim.drain_task_events();
    assert!(interrupted_by(&events, BAKER).is_empty(), "{events:?}");
    assert!(aborts(&events, BAKER).is_empty(), "{events:?}");
    assert_eq!(chosen(&sim, baker), Some(before));
    assert_eq!(inbox(&sim, baker), vec![key()]);
    assert!(sim.world().get::<Interrupted>(baker).is_none());
    let c = call(&sim).unwrap();
    assert_eq!((c.recipient, c.priority), (Some(BAKER), 30));

    // Nach dem Backen: Ereignis-Kandidat mit 2 · 30 Punkten.
    run(&mut sim, ends_at + 2);
    let log = sim.world().get::<DecisionLog>(baker).unwrap();
    let decision = log
        .entries
        .iter()
        .find(|d| d.at >= ends_at)
        .expect("Wahl nach dem Backen");
    let candidate = decision
        .candidates
        .iter()
        .find(|c| c.event == Some(key()))
        .expect("Ereignis-Kandidat");
    assert_eq!(candidate.event_bonus, 60.0);
    assert_eq!(candidate.abort_penalty, 0.0);
}

/// Issue #58: Priorität und Punkte des Rufs und die Dringlichkeit des Haushalts
/// kommen aus `balance.ron`. Mit 30 stört die wartende Kundin das Backen (40)
/// nicht.
#[test]
fn customer_waiting_priority_and_points_come_from_the_balance() {
    let mut reg = test_registry();
    reg.balance.decision.customer_waiting_priority = 30;
    reg.balance.decision.event_points_per_priority = 3.0;
    reg.balance.household.base_urgency = 0.75;
    let household = crate::needs::HOUSEHOLD_PRESSURE;
    let handover = reg.interactions.get_mut(HANDOVER).unwrap();
    handover.advertises.insert(household.to_owned(), 15);
    reg.interactions.get_mut(BAKE).unwrap().duration =
        DurationSpec::Fixed(GameDuration::Minutes(5));
    let mut sim = setup(&reg, 3);
    let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
    let customer = spawn_customer(&mut sim, CUSTOMER);
    let BeginOutcome::Interacting { ends_at } = begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE)
    else {
        panic!("backt nicht");
    };
    begin_queue(&mut sim, CUSTOMER, customer);
    settle_queues(sim.world_mut());
    let events = sim.drain_task_events();
    assert!(interrupted_by(&events, BAKER).is_empty(), "{events:?}");
    let c = call(&sim).unwrap();
    assert_eq!((c.recipient, c.priority), (Some(BAKER), 30));

    run(&mut sim, ends_at + 2);
    let log = sim.world().get::<DecisionLog>(baker).unwrap();
    let candidate = (log.entries.iter().filter(|d| d.at >= ends_at))
        .flat_map(|d| &d.candidates)
        .find(|c| c.event == Some(key()))
        .expect("Ereignis-Kandidat");
    assert_eq!(candidate.event_bonus, 90.0);
    let mut terms = candidate.need_terms.iter();
    let term = terms.find(|t| t.need == household).expect("Haushalt");
    assert_eq!(term.urgency, 0.75);
}

/// Review zu Abnahme 2: Ein Ruf, der nur eingereiht wurde, weil der aktuelle
/// Schritt nicht unterbrechbar ist (`test.touch`, `Priority(90)`), unterbricht
/// den Empfänger, sobald dessen nächster Schritt es erlaubt (`oven.bake`,
/// `Priority(40)`): im Tick, in dem das Backen beginnt. Die Kundin wird
/// bedient; mit und ohne Ereignissprung gleich.
#[test]
fn enqueued_call_interrupts_once_the_next_step_allows_it() {
    let reg = test_registry();
    let run_case = |fast_path: bool| {
        let mut sim = setup(&reg, 13);
        let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
        set_needs(&mut sim, baker, &[("energy", 50.0)]);
        let customer = spawn_customer(&mut sim, CUSTOMER);
        let bakehouse = place(&sim, "bakehouse");
        let outcome = begin_choice(
            &mut sim,
            BAKER,
            baker,
            BAKE_SHIFT,
            &[
                ("room", Binding::Place(bakehouse)),
                ("oven", Binding::Object(OVEN)),
            ],
        );
        assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
        settle_queues(sim.world_mut());
        let touching = sim
            .world()
            .get::<ActiveInteraction>(baker)
            .cloned()
            .unwrap();
        assert_eq!(touching.interaction_id, TOUCH);

        // Während `test.touch` (90 ≥ 80): nur eingereiht.
        begin_queue(&mut sim, CUSTOMER, customer);
        settle_queues(sim.world_mut());
        let mut events = sim.drain_task_events();
        assert!(interrupted_by(&events, BAKER).is_empty(), "{events:?}");
        assert_eq!(inbox(&sim, baker), vec![key()]);
        assert_eq!(call(&sim).unwrap().recipient, Some(BAKER));

        sim.run_until(sim.now() + 20 * MINUTE, fast_path);
        events.extend(sim.drain_task_events());
        // Das Backen beginnt mit dem zweiten Schritt und wird im selben Tick
        // unterbrochen.
        let bake_started = of(&events, BAKER)
            .into_iter()
            .filter(|(_, k)| matches!(k, TaskEventKind::StepStarted { .. }))
            .map(|(at, _)| at)
            .nth(1)
            .expect("zweiter Schritt beginnt");
        assert!(bake_started >= touching.ends_at, "{events:?}");
        assert_eq!(
            interrupted_by(&events, BAKER),
            vec![(bake_started, 80)],
            "{events:?}"
        );
        assert_eq!(
            aborts(&events, BAKER).first(),
            Some(&(bake_started, AbortReason::Interrupted))
        );
        let compensations = of(&events, BAKER)
            .into_iter()
            .filter(|(_, k)| matches!(k, TaskEventKind::CompensationRan { .. }))
            .count();
        assert_eq!(compensations, 1, "{events:?}");
        assert!(served(&events, CUSTOMER), "{events:?}");
        assert!(aborts(&events, CUSTOMER).is_empty(), "{events:?}");
        events
    };
    assert_eq!(run_case(true), run_case(false));
}

/// `counter.handover` mit Bezahlung: verlangt `MoneyAtLeast(5 €)` und bucht
/// 3 € aus der Haushaltskasse.
fn paid_handover_registry() -> Registry {
    use city_core::rules::{Condition, MoneyParty};
    use city_core::{FlowCategory, Money};
    let mut reg = test_registry();
    let handover = reg.interactions.get_mut(HANDOVER).unwrap();
    handover
        .conditions
        .push(Condition::MoneyAtLeast(Money::from_euros(5)));
    handover.effects.push(Effect::TransferMoney {
        from: MoneyParty::ActorHousehold,
        to: MoneyParty::OutsideWorld(FlowCategory::WalkInCustomers),
        amount: Money::from_euros(3),
    });
    reg.validate().unwrap();
    reg
}

/// Eigener Haushalt `household` mit `euros` Startguthaben für `entity`.
fn open_household(sim: &mut SimWorld, entity: Entity, household: u32, euros: i64) {
    use crate::economy::{AccountId, Ledger};
    use crate::population::HouseholdMember;
    use city_core::{HouseholdId, Money};
    let household = HouseholdId(household);
    sim.world_mut()
        .entity_mut(entity)
        .insert(HouseholdMember(household));
    sim.world_mut()
        .resource_mut::<Ledger>()
        .open_account(
            AccountId::Household(household),
            Money::from_euros(euros),
            false,
        )
        .unwrap();
}

/// Review zu Mehrpersonen-Interaktionen mit Geld: `MoneyAtLeast` gilt nur für
/// das zahlende Mitglied (Slot des ersten Akteurs), und gezahlt wird genau
/// einmal aus dessen Kasse. Ein Bäcker ohne Haushaltskasse bedient eine
/// zahlende Kundin, in beiden `AgentId`-Reihenfolgen; ein Bäcker mit eigener
/// Kasse zahlt nichts.
#[test]
fn money_condition_binds_only_the_paying_member() {
    use crate::economy::household_balance;
    use city_core::Money;
    let reg = paid_handover_registry();
    for (customer_id, baker_money) in [
        (CUSTOMER, None),
        (AgentId(200), None),
        (CUSTOMER, Some(100)),
    ] {
        let mut sim = setup(&reg, 13);
        let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
        if let Some(euros) = baker_money {
            open_household(&mut sim, baker, 2, euros);
        }
        let customer = spawn_customer(&mut sim, customer_id);
        open_household(&mut sim, customer, 1, 100);
        begin_queue(&mut sim, customer_id, customer);
        settle_queues(sim.world_mut());
        let until = sim.now() + 20 * MINUTE;
        let events = run(&mut sim, until);
        assert!(
            of(&events, BAKER)
                .iter()
                .any(|(_, k)| *k == TaskEventKind::Finished),
            "Kunde {customer_id:?}, Bäcker {baker_money:?}: {events:?}"
        );
        assert!(served(&events, customer_id), "{events:?}");
        assert!(aborts(&events, customer_id).is_empty(), "{events:?}");
        assert_eq!(
            household_balance(sim.world(), customer),
            Some(Money::from_euros(97))
        );
        assert_eq!(
            household_balance(sim.world(), baker),
            baker_money.map(Money::from_euros)
        );
    }
}

/// Bewertung auf der Staff-Seite: Ein zusammengesetzter Personal-Task über
/// die bezahlte Übergabe ist für einen Bäcker ohne Kasse Kandidat und kostet
/// einen Bäcker mit Kasse nichts (Preis nur für das zahlende Mitglied, wie
/// in der Ausführung).
#[test]
fn staff_estimate_carries_no_price_of_the_customer() {
    let mut reg = paid_handover_registry();
    reg.load_tasks_str(
        r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.staff_handover",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "duty": 40 },
            allowed_in: ["counter.serve"],
            steps: [Interact(id: "counter.handover", at: "$shop")],
            max_duration: Hours(1),
        ),
    ],
)
"#,
    )
    .unwrap();
    reg.validate().unwrap();
    for baker_money in [None, Some(100)] {
        let mut sim = setup(&reg, 13);
        let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
        if let Some(euros) = baker_money {
            open_household(&mut sim, baker, 2, euros);
        }
        let candidate = candidates_for_test(sim.world(), BAKER)
            .into_iter()
            .find(|c| c.task_id == "test.staff_handover")
            .unwrap_or_else(|| panic!("Bäcker {baker_money:?}: kein Kandidat"));
        assert_eq!(candidate.slot, "staff");
        assert_eq!(candidate.money_cost, 0.0, "Bäcker {baker_money:?}");
    }
}

/// Zu Abnahme 2: Effekte über die Zeit gelten bei einer Unterbrechung
/// anteilig, genau wie ohne Unterbrechung bis zu diesem Tick.
#[test]
fn interrupt_applies_over_time_effects_pro_rata() {
    let reg = test_registry();
    let energy_at_half = |interrupt: bool| {
        let mut sim = setup(&reg, 4);
        let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
        set_needs(&mut sim, baker, &[("energy", 50.0)]);
        let customer = spawn_customer(&mut sim, CUSTOMER);
        let outcome = begin_implicit(&mut sim, BAKER, baker, BOARD, KNEAD);
        assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
        let half = sim.now() + 30 * MINUTE;
        run(&mut sim, half);
        if interrupt {
            begin_queue(&mut sim, CUSTOMER, customer);
            settle_queues(sim.world_mut());
            let events = sim.drain_task_events();
            assert_eq!(aborts(&events, BAKER).len(), 1, "{events:?}");
            assert!(sim.world().get::<ActiveInteraction>(baker).is_none());
        } else {
            assert!(sim.world().get::<ActiveInteraction>(baker).is_some());
        }
        energy(&sim, baker)
    };
    let interrupted = energy_at_half(true);
    let running = energy_at_half(false);
    assert!(
        (interrupted - running).abs() < 1e-3,
        "{interrupted} gegen {running}"
    );
    // Halber Gewinn (+6) gegen den Grundabbau einer halben Stunde.
    assert!(interrupted > 53.0, "{interrupted}");
}

/// Entscheidung 4.4: Nach einer Unterbrechung kein Malus. „Weitermachen“
/// (`oven.bake`, gleiches Objekt) ist gleich danach und nach dem Bedienen
/// Kandidat ohne Malus, nach dem Bedienen im Auswahlpool. Gegenstück: ein
/// Abbruch aus eigenem Grund hat den Malus.
#[test]
fn baker_returns_to_oven_after_serving() {
    let reg = test_registry();
    let mut returned = 0;
    for seed in 1..=5 {
        let mut sim = setup(&reg, seed);
        let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
        let customer = spawn_customer(&mut sim, CUSTOMER);
        let outcome = begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE);
        assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
        begin_queue(&mut sim, CUSTOMER, customer);
        settle_queues(sim.world_mut());
        let events = sim.drain_task_events();
        assert_eq!(aborts(&events, BAKER).len(), 1, "{events:?}");
        assert!(!penalized(&sim, baker, BAKE));
        let oven = |sim: &SimWorld| {
            candidates_for_test(sim.world(), BAKER)
                .into_iter()
                .find(|c| c.task_id == BAKE && c.object_id == OVEN)
        };
        let resume = oven(&sim).expect("Weitermachen ist Kandidat");
        assert_eq!(resume.abort_penalty, 0.0);
        // Mit der Marke nur Ereignis und Weitermachen.
        assert!(
            candidates_for_test(sim.world(), BAKER)
                .iter()
                .all(|c| c.event.is_some() || c.task_id == BAKE)
        );

        // Bis die Übergabe endet; gleich danach ist der Ofen wieder dran.
        let deadline = sim.now() + 15 * MINUTE;
        let mut finished = None;
        while sim.now() < deadline && finished.is_none() {
            sim.step();
            let events = sim.drain_task_events();
            finished = events
                .iter()
                .find(|e| {
                    e.agent == BAKER && e.task_id == HANDOVER && e.kind == TaskEventKind::Finished
                })
                .map(|e| e.at);
        }
        let finished = finished.expect("Übergabe beendet");
        assert!(chosen(&sim, baker).is_none(), "Seed {seed}");
        let candidates = candidates_for_test(sim.world(), BAKER);
        let best = candidates[0].total;
        let resume = oven(&sim).expect("Ofen ist Kandidat");
        assert_eq!(resume.abort_penalty, 0.0);
        assert!(resume.total >= 0.5 * best, "{resume:?} gegen {best}");

        // Plausibilität: Der Bäcker kehrt meist bald zum Ofen zurück.
        let events = run(&mut sim, finished + 60 * MINUTE);
        if events.iter().any(|e| {
            e.agent == BAKER && e.task_id == BAKE && matches!(e.kind, TaskEventKind::Started { .. })
        }) {
            returned += 1;
        }
    }
    assert!(returned >= 3, "nur {returned} von 5 Seeds zurück am Ofen");

    // Gegenstück: Abbruch aus eigenem Grund (Vertrag) hat den Malus.
    let mut sim = setup(&reg, 1);
    let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
    begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE);
    let task = chosen(&sim, baker).unwrap();
    abort_task(
        sim.world_mut(),
        BAKER,
        baker,
        &task,
        AbortReason::ContractFailed,
    );
    settle_queues(sim.world_mut());
    let resume = candidates_for_test(sim.world(), BAKER)
        .into_iter()
        .find(|c| c.task_id == BAKE && c.object_id == OVEN)
        .expect("Ofen ist Kandidat");
    assert_eq!(resume.abort_penalty, ABORT_PENALTY);
}

/// Abnahme 9 (a): Der Empfänger verliert den Staff-Slot in derselben
/// Aktionswahl an `counter.serve` eines anderen Bäckers. Er wird abgelehnt
/// (`declined`), der Eintrag bleibt, und im selben Tick geht der Ruf an den
/// anderen (Klasse 0: er belegt den Slot selbst), der unterbrochen wird.
/// Der Abgelehnte wird nicht erneut gerufen.
#[test]
fn lost_claim_releases_call() {
    let reg = test_registry();
    let mut sim = setup(&reg, 5);
    // Ohne Ofen bleibt dem anderen Bäcker nur die Theke.
    assert!(sim.set_object_flag(OVEN, "broken", true));
    // BAKER (kleinere Id) ist beschäftigt und nie unterbrechbar, BAKER_2
    // untätig.
    let holder = spawn_baker(&mut sim, BAKER, "bakery_floor");
    let idle = spawn_baker(&mut sim, BAKER_2, "bakery_floor");
    let customer = spawn_customer(&mut sim, CUSTOMER);
    let outcome = begin_implicit(&mut sim, BAKER, holder, FLOOR_SPOT, HOLD);
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));

    let t = sim.now();
    begin_queue(&mut sim, CUSTOMER, customer);
    settle_queues(sim.world_mut());
    assert_eq!(call(&sim).unwrap().recipient, Some(BAKER_2));
    assert_eq!(inbox(&sim, idle), vec![key()]);
    assert!(inbox(&sim, holder).is_empty());

    // Der Beschäftigte wird frei und wählt im selben Tick wie der Gerufene.
    let task = chosen(&sim, holder).unwrap();
    abort_task(
        sim.world_mut(),
        BAKER,
        holder,
        &task,
        AbortReason::ContractFailed,
    );
    settle_queues(sim.world_mut());
    assert_eq!(call(&sim).unwrap().recipient, Some(BAKER_2));
    sim.drain_task_events();

    let events = run(&mut sim, t + 2);
    let lost = latest_decision(&sim, idle);
    assert_eq!(lost.outcome, DecisionOutcome::SlotTaken, "{events:?}");
    assert_eq!(lost.chosen_candidate().unwrap().event, Some(key()));
    let won = latest_decision(&sim, holder);
    assert_eq!(
        won.chosen_candidate().map(|c| c.interaction_id.as_str()),
        Some(SERVE),
        "{events:?}"
    );
    let c = call(&sim).unwrap();
    assert!(c.declined.contains(&BAKER_2));
    assert_eq!(c.recipient, Some(BAKER));
    assert_eq!(interrupted_by(&events, BAKER), vec![(t + 1, 80)]);
    assert!(inbox(&sim, idle).is_empty());
    assert_eq!(inbox(&sim, holder), vec![key()]);

    // BAKER übernimmt; BAKER_2 wird nicht wieder gerufen.
    let mut all = Vec::new();
    for _ in 0..10 * MINUTE {
        sim.step();
        all.extend(sim.drain_task_events());
        assert!(inbox(&sim, idle).is_empty());
    }
    assert!(served(&all, CUSTOMER), "{all:?}");
    assert!(interrupted_by(&all, BAKER_2).is_empty());
}

/// Abnahme 9 (a), Variante mit einem Bäcker: Sein Ereignis-Kandidat ist
/// ungültig (Slot fremd reserviert), er lehnt ab. Der Eintrag ruht ohne
/// Empfänger, auch nachdem die Reservierung verfallen ist; erst ein neues
/// Mitglied der Schlange ruft ihn wieder.
#[test]
fn declined_call_rests_until_new_member() {
    let reg = test_registry();
    let mut sim = setup(&reg, 6);
    let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
    let customer = spawn_customer(&mut sim, CUSTOMER);
    let second = spawn_customer(&mut sim, CUSTOMER_2);
    let t = sim.now();
    begin_queue(&mut sim, CUSTOMER, customer);
    settle_queues(sim.world_mut());
    assert_eq!(call(&sim).unwrap().recipient, Some(BAKER));

    // Ein Fremder reserviert den Staff-Slot, bevor der Bäcker wählt.
    sim.world_mut()
        .resource_mut::<crate::reservations::Reservations>()
        .reserve(
            AgentId(999),
            crate::reservations::SlotKey::new(COUNTER, "staff"),
            t + 2 * MINUTE,
        )
        .unwrap();
    run(&mut sim, t + 2);
    let c = call(&sim).expect("ruhender Eintrag");
    assert_eq!(c.recipient, None);
    assert!(c.declined.contains(&BAKER));
    assert!(inbox(&sim, baker).is_empty());

    // Die Reservierung verfällt; der Abgelehnte wird nicht gerufen.
    let expiry = sim
        .world()
        .resource::<crate::reservations::Reservations>()
        .next_expiry()
        .unwrap();
    while sim.now() < expiry + 2 {
        sim.step();
        assert!(inbox(&sim, baker).is_empty());
        assert_eq!(call(&sim).unwrap().recipient, None);
    }
    assert!(
        sim.world()
            .resource::<crate::reservations::Reservations>()
            .is_empty()
    );

    // Neues Mitglied: Abgelehnte dürfen wieder gerufen werden.
    begin_queue(&mut sim, CUSTOMER_2, second);
    settle_queues(sim.world_mut());
    let c = call(&sim).expect("neuer Ruf");
    assert_eq!(c.recipient, Some(BAKER));
    assert!(c.declined.is_empty());
}

/// Abnahme 9 (b): Ein Bäcker im Dienst steht in der eigenen Schlange vorn,
/// sonst gibt es kein Personal: kein Ruf, keine Unterbrechung, er geht aus
/// Ungeduld. Über die Kundenseite ist sein Slot `customer`.
#[test]
fn staff_queueing_in_own_shop_is_not_recipient() {
    let reg = test_registry();
    let mut sim = setup(&reg, 7);
    let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
    begin_queue(&mut sim, BAKER, baker);
    settle_queues(sim.world_mut());
    assert_eq!(members(&sim), vec![BAKER]);
    assert!(sim.world().resource::<Calls>().is_empty());
    let (target, _) = target_at_object(
        sim.world(),
        COUNTER,
        InteractionMatch::Id(HANDOVER),
        ActorSide::Customer,
    )
    .unwrap();
    assert_eq!(target.slot, "customer");

    let mut all = Vec::new();
    let end = sim.now() + 40 * MINUTE;
    while sim.now() < end {
        sim.step();
        all.extend(sim.drain_task_events());
        assert!(sim.world().resource::<Calls>().is_empty());
    }
    assert!(interrupted_by(&all, BAKER).is_empty());
    assert_eq!(
        aborts(&all, BAKER)
            .into_iter()
            .map(|(_, r)| r)
            .collect::<Vec<_>>(),
        vec![AbortReason::Impatience],
        "{all:?}"
    );
}

/// Abnahme 9 (c): Die Theke geht kaputt. Der Vorderste bricht im Folgetick
/// mit `ContractFailed` ab, der Nächste rückt auf.
#[test]
fn front_without_admissible_object_leaves() {
    let reg = test_registry();
    let mut sim = setup(&reg, 8);
    let first = spawn_customer(&mut sim, CUSTOMER);
    let second = spawn_customer(&mut sim, CUSTOMER_2);
    begin_queue(&mut sim, CUSTOMER, first);
    settle_queues(sim.world_mut());
    sim.run_until(sim.now() + 1, true);
    begin_queue(&mut sim, CUSTOMER_2, second);
    settle_queues(sim.world_mut());
    assert_eq!(members(&sim), vec![CUSTOMER, CUSTOMER_2]);
    sim.drain_task_events();

    let t = sim.now();
    assert!(sim.set_object_flag(COUNTER, "broken", true));
    let events = run(&mut sim, t + 2);
    assert_eq!(
        aborts(&events, CUSTOMER),
        vec![(t + 1, AbortReason::ContractFailed)]
    );
    assert!(aborts(&events, CUSTOMER_2).is_empty());
    assert_eq!(members(&sim), vec![CUSTOMER_2]);
    assert!(matches!(
        chosen(&sim, second).map(|t| t.phase),
        Some(TaskPhase::Queued { .. })
    ));
}

/// Personal außer Dienst wird nicht gerufen (Abnahme 3 mit Bäcker im Laden).
#[test]
fn off_duty_staff_is_not_called() {
    let reg = test_registry();
    let mut sim = setup(&reg, 9);
    let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
    off_duty(&mut sim, baker);
    let customer = spawn_customer(&mut sim, CUSTOMER);
    begin_queue(&mut sim, CUSTOMER, customer);
    settle_queues(sim.world_mut());
    assert!(sim.world().resource::<Calls>().is_empty());
    assert!(inbox(&sim, baker).is_empty());
}

// --- Hash und Ereignissprung (Abnahme 6) -------------------------------------

/// Ein Ruf an der Theke mit Empfänger `recipient` und Abgelehnten `declined`.
fn test_call(sim: &SimWorld, recipient: Option<AgentId>, declined: &[AgentId]) -> Call {
    Call {
        kind: EventKind::CustomerWaiting,
        place: place(sim, "bakery_floor"),
        slot: "staff".into(),
        queue: Some(QUEUE),
        recipient,
        raised_at: sim.now(),
        priority: customer_waiting(),
        declined: declined.iter().copied().collect(),
    }
}

/// Abnahme 6 (a): Zwei gleiche Welten (zwei Kundinnen in der Schlange,
/// Bäcker außer Dienst, kein Ruf). Vertauschte Mitglieder, ein
/// `Inbox`-Eintrag, eine Marke `Interrupted`, ein `Calls`-Eintrag, ein
/// anderer Empfänger (auch `None` gegen `Some`), ein Abgelehnter oder ein
/// offener Joint ändern jeweils den Hash.
#[test]
fn queues_and_events_change_the_hash() {
    let reg = test_registry();
    let base = || {
        let mut sim = setup(&reg, 2);
        let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
        off_duty(&mut sim, baker);
        for id in [CUSTOMER, CUSTOMER_2] {
            let entity = spawn_customer(&mut sim, id);
            begin_queue(&mut sim, id, entity);
        }
        settle_queues(sim.world_mut());
        assert_eq!(members(&sim), vec![CUSTOMER, CUSTOMER_2]);
        assert!(sim.world().resource::<Calls>().is_empty());
        (sim, baker)
    };
    let reference = base().0.state_hash();
    assert_eq!(base().0.state_hash(), reference, "gleiche Welten");

    let event = |sim: &SimWorld| SimEvent {
        kind: EventKind::CustomerWaiting,
        priority: customer_waiting(),
        raised_at: sim.now(),
        object: COUNTER,
        interaction: HANDOVER.into(),
        slot: "staff".into(),
    };
    type Change<'a> = (&'a str, Box<dyn Fn(&mut SimWorld, Entity)>);
    let changes: Vec<Change> = vec![
        (
            "Mitglieder vertauscht",
            Box::new(|sim, _| {
                sim.world_mut()
                    .resource_mut::<Queues>()
                    .swap_front_for_test(QUEUE);
            }),
        ),
        (
            "Inbox",
            Box::new(move |sim, baker| {
                let e = event(sim);
                sim.world_mut().entity_mut(baker).insert(Inbox(vec![e]));
            }),
        ),
        (
            "Interrupted",
            Box::new(|sim, baker| {
                sim.world_mut().entity_mut(baker).insert(Interrupted {
                    event: key(),
                    resume_task: BAKE.into(),
                    resume_bindings: BTreeMap::from([(
                        OBJECT_BINDING.to_owned(),
                        Binding::Object(OVEN),
                    )]),
                });
            }),
        ),
        (
            "Ruf an BAKER",
            Box::new(|sim, _| {
                let call = test_call(sim, Some(BAKER), &[]);
                sim.world_mut().resource_mut::<Calls>().insert(key(), call);
            }),
        ),
        (
            "Ruf an einen anderen",
            Box::new(|sim, _| {
                let call = test_call(sim, Some(BAKER_2), &[]);
                sim.world_mut().resource_mut::<Calls>().insert(key(), call);
            }),
        ),
        (
            "Ruf ohne Empfänger",
            Box::new(|sim, _| {
                let call = test_call(sim, None, &[]);
                sim.world_mut().resource_mut::<Calls>().insert(key(), call);
            }),
        ),
        (
            "Ruf an BAKER, BAKER_2 abgelehnt",
            Box::new(|sim, _| {
                let call = test_call(sim, Some(BAKER), &[BAKER_2]);
                sim.world_mut().resource_mut::<Calls>().insert(key(), call);
            }),
        ),
        (
            "ruhender Eintrag",
            Box::new(|sim, _| {
                let call = test_call(sim, None, &[BAKER]);
                sim.world_mut().resource_mut::<Calls>().insert(key(), call);
            }),
        ),
        (
            "offener Joint",
            Box::new(|sim, _| {
                let now = sim.now();
                sim.world_mut().resource_mut::<Joints>().join(
                    JointKey {
                        object: COUNTER,
                        interaction: HANDOVER.into(),
                    },
                    "staff".into(),
                    crate::joint::JointMember {
                        agent: BAKER,
                        mode: ExecutionMode::Npc,
                        joined_at: now,
                    },
                    now,
                );
            }),
        ),
    ];
    let mut seen = BTreeMap::new();
    for (name, change) in &changes {
        let (mut sim, baker) = base();
        change(&mut sim, baker);
        let hash = sim.state_hash();
        assert_ne!(hash, reference, "{name}");
        if let Some(other) = seen.insert(hash, *name) {
            panic!("{name} und {other} ergeben denselben Hash");
        }
    }
}

/// Zu Abnahme 6 (a): Nicht nur das Vorhandensein, auch der Inhalt von
/// `Inbox` und `Interrupted` geht in den Hash. Ausgang ist eine Welt mit
/// einem Ereignis in der `Inbox` und einer Marke; jede Änderung des Inhalts
/// ändert den Hash, und alle Hashes sind verschieden.
#[test]
fn inbox_and_marker_contents_change_the_hash() {
    let reg = test_registry();
    let event = |sim: &SimWorld, priority: u8, object: ObjectId| SimEvent {
        kind: EventKind::CustomerWaiting,
        priority,
        raised_at: sim.now(),
        object,
        interaction: HANDOVER.into(),
        slot: "staff".into(),
    };
    let marker = |task: &str, object: ObjectId| Interrupted {
        event: key(),
        resume_task: task.into(),
        resume_bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Object(object))]),
    };
    let base = || {
        let mut sim = setup(&reg, 2);
        let baker = spawn_baker(&mut sim, BAKER, "bakery_floor");
        off_duty(&mut sim, baker);
        let e = event(&sim, customer_waiting(), COUNTER);
        sim.world_mut()
            .entity_mut(baker)
            .insert((Inbox(vec![e]), marker(BAKE, OVEN)));
        (sim, baker)
    };
    let reference = base().0.state_hash();
    assert_eq!(base().0.state_hash(), reference, "gleiche Welten");

    type Change<'a> = (&'a str, Box<dyn Fn(&mut SimWorld, Entity) + 'a>);
    let changes: Vec<Change> = vec![
        (
            "andere Priorität",
            Box::new(|sim, baker| {
                let e = event(sim, 70, COUNTER);
                sim.world_mut().entity_mut(baker).insert(Inbox(vec![e]));
            }),
        ),
        (
            "anderes Objekt",
            Box::new(|sim, baker| {
                let e = event(sim, customer_waiting(), FLOOR_SPOT);
                sim.world_mut().entity_mut(baker).insert(Inbox(vec![e]));
            }),
        ),
        (
            "zweites Ereignis",
            Box::new(|sim, baker| {
                let mut inbox = Inbox(vec![event(sim, customer_waiting(), COUNTER)]);
                inbox.insert(event(sim, 30, FLOOR_SPOT));
                sim.world_mut().entity_mut(baker).insert(inbox);
            }),
        ),
        (
            "anderer resume_task",
            Box::new(move |sim, baker| {
                sim.world_mut()
                    .entity_mut(baker)
                    .insert(marker(SERVE, OVEN));
            }),
        ),
        (
            "andere resume_bindings",
            Box::new(move |sim, baker| {
                sim.world_mut()
                    .entity_mut(baker)
                    .insert(marker(BAKE, BOARD));
            }),
        ),
    ];
    let mut seen = BTreeMap::new();
    for (name, change) in &changes {
        let (mut sim, baker) = base();
        change(&mut sim, baker);
        let hash = sim.state_hash();
        assert_ne!(hash, reference, "{name}");
        if let Some(other) = seen.insert(hash, *name) {
            panic!("{name} und {other} ergeben denselben Hash");
        }
    }
}

/// `interrupts`: `Priority(n)` nur bei Priorität echt über `n` (Issue: „nur
/// wenn seine Priorität über der Unterbrechbarkeit liegt“), `Never` nie,
/// `Always` immer.
#[test]
fn interrupts_only_above_the_threshold() {
    let p40 = Interruptibility::Priority(40);
    assert!(!interrupts(p40, 39));
    assert!(!interrupts(p40, 40));
    assert!(interrupts(p40, 41));
    for priority in [0, 40, u8::MAX] {
        assert!(!interrupts(Interruptibility::Never, priority));
        assert!(interrupts(Interruptibility::Always, priority));
    }
}

/// Eingriff im Szenario von Abnahme 6 (b), Index in die Kundinnen.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// Der Bäcker beginnt zu backen.
    Bake,
    /// Kundin stellt sich an.
    Queue(usize),
    /// Kundin geht direkt an die Theke (ohne Schlange, ohne Personal).
    Direct(usize),
    /// Kundin verschwindet.
    Despawn(usize),
}

/// Ein Spieltag ab Montag 07:30: Unterbrechung und Joint am Morgen, nach
/// der Schicht eine Kundin, die den Mitakteur verpasst, drei Kundinnen ohne
/// Personal (Ungeduld) und ein `despawn_agent` mitten in der Schlange.
/// Liefert die Hashes zu jeder vollen Stunde, alle Ereignisse und die Zahl
/// der Schedule-Läufe.
fn day_run(reg: &Registry, fast_path: bool) -> (Vec<u64>, Vec<TaskEvent>, u64) {
    let mut sim = setup(reg, 12);
    let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
    let customers: Vec<(AgentId, Entity)> = (1..=5)
        .map(|i| (AgentId(i), spawn_customer(&mut sim, AgentId(i))))
        .collect();
    let acts = [
        (SimTime::at(0, 8, 0), Act::Bake),
        (SimTime::at(0, 8, 5), Act::Queue(0)),
        (SimTime::at(0, 14, 0), Act::Direct(1)),
        (SimTime::at(0, 14, 30), Act::Queue(2)),
        (SimTime::at(0, 14, 30), Act::Queue(3)),
        (SimTime::at(0, 14, 30), Act::Queue(4)),
        (SimTime::at(0, 14, 32), Act::Despawn(3)),
    ];
    let hours: Vec<SimTime> = (8..=31)
        .map(|h| SimTime::at(0, 0, 0) + h * SimTime::TICKS_PER_HOUR)
        .collect();
    let mut checkpoints: Vec<SimTime> = hours.to_vec();
    checkpoints.extend(acts.iter().map(|&(t, _)| t));
    checkpoints.sort();
    checkpoints.dedup();

    let mut hashes = Vec::new();
    let mut events = Vec::new();
    for t in checkpoints {
        sim.run_until(t, fast_path);
        if hours.contains(&t) {
            hashes.push(sim.state_hash());
        }
        for &(_, act) in acts.iter().filter(|&&(at, _)| at == t) {
            match act {
                Act::Bake => {
                    begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE);
                }
                Act::Queue(i) => {
                    let (id, entity) = customers[i];
                    begin_queue(&mut sim, id, entity);
                    settle_queues(sim.world_mut());
                }
                Act::Direct(i) => {
                    let (id, entity) = customers[i];
                    begin_implicit(&mut sim, id, entity, COUNTER, HANDOVER);
                }
                Act::Despawn(i) => {
                    assert!(sim.despawn_agent(customers[i].0));
                }
            }
        }
        events.extend(sim.drain_task_events());
    }
    (hashes, events, sim.schedule_runs())
}

/// Abnahme 6 (b): Lauf mit und ohne Ereignissprung über einen Tag mit
/// Schlange, Ruf, Unterbrechung, Joint, verpasstem Mitakteur, Ungeduld und
/// `despawn_agent`: gleiche Hashes zu jeder vollen Stunde, gleiche
/// Ereignisse; der Sprung greift.
#[test]
fn fast_path_matches_full_run_with_queues() {
    let reg = test_registry();
    let (fast_hashes, fast_events, fast_runs) = day_run(&reg, true);
    // Das Szenario deckt ab, was es soll.
    assert_eq!(
        interrupted_by(&fast_events, BAKER).len(),
        1,
        "{fast_events:?}"
    );
    assert!(served(&fast_events, AgentId(1)), "{fast_events:?}");
    assert!(
        aborts(&fast_events, AgentId(2)).contains(&(
            SimTime::at(0, 14, 0) + partner_wait(&reg),
            AbortReason::PartnerMissing
        )),
        "{fast_events:?}"
    );
    assert!(
        aborts(&fast_events, AgentId(3))
            .iter()
            .any(|&(_, r)| r == AbortReason::Impatience),
        "{fast_events:?}"
    );
    assert!(
        of(&fast_events, AgentId(4))
            .iter()
            .any(|(_, k)| matches!(k, TaskEventKind::QueueJoined { position: 1, .. }))
    );

    let (full_hashes, full_events, full_runs) = day_run(&reg, false);
    assert_eq!(fast_hashes.len(), 24);
    for (hour, (fast, full)) in fast_hashes.iter().zip(&full_hashes).enumerate() {
        assert_eq!(fast, full, "Stunde {}", hour + 8);
    }
    assert_eq!(fast_events, full_events);
    // Ohne Sprung läuft jeder Tick (07:30 bis 07:00), mit Sprung weniger.
    assert!(full_runs > 23 * SimTime::TICKS_PER_HOUR, "{full_runs}");
    assert!(fast_runs < full_runs, "{fast_runs} gegen {full_runs}");
}

fn partner_wait(reg: &Registry) -> u64 {
    crate::joint::QueueRules::from_registry(reg).partner_wait_ticks()
}

/// Ein Lauf von [`calls_serve_whole_queue`]: Reihenfolge der Bedienten,
/// Abbrüche der Kundinnen, Ereignisse und Hash am Ende.
fn whole_queue_run(
    reg: &Registry,
    baking: bool,
    fast_path: bool,
) -> (Vec<AgentId>, Vec<TaskEvent>, u64) {
    let mut sim = setup(reg, 13);
    let at = if baking { "bakehouse" } else { "bakery_floor" };
    let baker = spawn_baker(&mut sim, BAKER, at);
    if baking {
        begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE);
    }
    let customers: Vec<(AgentId, Entity)> = [3, 2, 1]
        .into_iter()
        .map(|i| (AgentId(i), spawn_customer(&mut sim, AgentId(i))))
        .collect();
    let mut events = Vec::new();
    // Kundinnen 3 und 2 im selben Tick (Reihenfolge nach AgentId), Kundin 1
    // zwei Ticks später; danach keine Ankunft mehr.
    for &(id, entity) in &customers[..2] {
        begin_queue(&mut sim, id, entity);
    }
    settle_queues(sim.world_mut());
    sim.run_until(sim.now() + 2, fast_path);
    events.extend(sim.drain_task_events());
    let (id, entity) = customers[2];
    begin_queue(&mut sim, id, entity);
    settle_queues(sim.world_mut());
    let end = sim.now() + 30 * MINUTE;
    sim.run_until(end, fast_path);
    events.extend(sim.drain_task_events());
    assert!(sim.world().resource::<Calls>().is_empty(), "{events:?}");
    assert!(inbox(&sim, baker).is_empty());
    assert!(sim.world().resource::<Queues>().is_empty());
    let order = events
        .iter()
        .filter(|e| {
            e.kind
                == TaskEventKind::QueueLeft {
                    queue: QUEUE,
                    served: true,
                }
        })
        .map(|e| e.agent)
        .collect();
    (order, events, sim.state_hash())
}

/// Zu Abnahme 8 mit echten Rufen: Drei Kundinnen stehen an, ein Bäcker im
/// Dienst (untätig im Laden oder backend im Backraum), danach keine
/// Ankunft mehr. Nach jeder Übergabe entsteht der Ruf für die Nächste neu;
/// alle drei werden in Einreihe-Reihenfolge bedient, ohne Abbruch, mit und
/// ohne Ereignissprung gleich.
#[test]
fn calls_serve_whole_queue() {
    let reg = test_registry();
    for baking in [false, true] {
        let (order, events, hash) = whole_queue_run(&reg, baking, true);
        assert_eq!(
            order,
            vec![AgentId(2), AgentId(3), AgentId(1)],
            "backend: {baking}, {events:?}"
        );
        for id in [1, 2, 3] {
            assert!(aborts(&events, AgentId(id)).is_empty(), "{events:?}");
        }
        assert_eq!(interrupted_by(&events, BAKER).len(), usize::from(baking));
        let (_, full_events, full_hash) = whole_queue_run(&reg, baking, false);
        assert_eq!(events, full_events, "backend: {baking}");
        assert_eq!(hash, full_hash, "backend: {baking}");
    }
}

/// Marke nach einer Unterbrechung (Issue #49, Entwurf 4.1): Sie trägt nur
/// die Bindings des Starts, wie die Kandidaten der Aktionswahl. Was ein
/// Schritt per `bind` gesetzt hat (Objekt, Warenposten), fehlt; beim
/// impliziten Task bleibt das Objekt.
#[test]
fn resume_bindings_hold_only_start_bindings() {
    use crate::tasks::{Binding, TaskFrame};
    use city_core::ItemId;
    let mut reg = crate::test_support::registry();
    reg.load_tasks_str(
        r#"
#![enable(implicit_some)]
TasksFile(tasks: [Task(
    id: "test.resume",
    bind_at_start: { "shop": BestPlaceOfType("bakery") },
    advertises: { "hunger": 50 },
    allowed_in: ["eat"],
    steps: [Interact(id: "test.breakfast", at: "$shop", bind: "counter")],
    max_duration: Hours(1),
)])
"#,
    )
    .unwrap();
    let sim = SimWorld::new(1, &reg);
    let shop = Binding::Place(PlaceId(7));
    let counter = Binding::Object(COUNTER);
    let goods = Binding::Item(ItemId(1));
    let task = |task_id: &str, bindings: &[(&str, Binding)]| CurrentTask {
        task_id: task_id.to_owned(),
        target: None,
        place: PlaceId(7),
        step: 1,
        phase: TaskPhase::Interacting {
            ends_at: SimTime::ZERO,
        },
        started_at: SimTime::ZERO,
        expected_end: SimTime::ZERO,
        planned_route_ticks: 0,
        is_staff: false,
        avoided: BTreeSet::new(),
        frames: vec![TaskFrame::new(
            task_id,
            bindings
                .iter()
                .map(|(n, b)| ((*n).to_owned(), *b))
                .collect(),
        )],
        compensations: Vec::new(),
        deadline: None,
    };
    let composite = task(
        "test.resume",
        &[("shop", shop), ("counter", counter), ("goods", goods)],
    );
    assert_eq!(
        start_bindings(sim.world(), &composite),
        BTreeMap::from([("shop".to_owned(), shop)])
    );
    let implicit = task(
        "test.breakfast",
        &[(OBJECT_BINDING, counter), ("goods", goods)],
    );
    assert_eq!(
        start_bindings(sim.world(), &implicit),
        BTreeMap::from([(OBJECT_BINDING.to_owned(), counter)])
    );
}

// ---------------------------------------------------------------------------
// Umkehr nach einem erledigten Ruf (Issue #99, Notiz 0052)
// ---------------------------------------------------------------------------

/// Zwei Theken, eine Schlange: `BAKER` bedient `CUSTOMER` an der ersten,
/// `BAKER_2` backt. Dann stellt sich `CUSTOMER_2` an, `BAKER_2` wird an die
/// zweite Theke gerufen und ist unterwegs. Mit `in_shop` steht er stattdessen
/// untätig im Laden und wartet gleich am Slot.
fn called_to_second_counter(in_shop: bool) -> (SimWorld, Entity) {
    let reg = test_registry();
    let mut sim = setup(&reg, 3);
    let floor = place(&sim, "bakery_floor");
    sim.spawn_object(COUNTER_2, "bakery_counter", floor)
        .unwrap();
    spawn_baker(&mut sim, BAKER, "bakery_floor");
    let at = if in_shop { "bakery_floor" } else { "bakehouse" };
    let second = spawn_baker(&mut sim, BAKER_2, at);
    let customer = spawn_customer(&mut sim, CUSTOMER);
    let customer_2 = spawn_customer(&mut sim, CUSTOMER_2);
    if !in_shop {
        begin_implicit(&mut sim, BAKER_2, second, OVEN, BAKE);
    }
    begin_queue(&mut sim, CUSTOMER, customer);
    settle_queues(sim.world_mut());
    let serving = |sim: &SimWorld, agent: AgentId, object: ObjectId| {
        sim.world()
            .resource::<Joints>()
            .of_agent(agent)
            .is_some_and(|(k, j)| k.object == object && j.ends_at.is_some())
    };
    while !serving(&sim, CUSTOMER, COUNTER) {
        assert!(sim.now() < SimTime::at(0, 7, 40), "Übergabe bleibt aus");
        sim.step();
    }
    assert!(serving(&sim, BAKER, COUNTER));
    sim.drain_task_events();
    begin_queue(&mut sim, CUSTOMER_2, customer_2);
    settle_queues(sim.world_mut());
    while !on_call(&sim, second) {
        assert!(sim.now() < SimTime::at(0, 7, 45), "Ruf bleibt aus");
        sim.step();
    }
    assert_eq!(chosen(&sim, second).unwrap().is_travelling(), !in_shop);
    let events = sim.drain_task_events();
    assert_eq!(
        interrupted_by(&events, BAKER_2).len(),
        usize::from(!in_shop),
        "{events:?}"
    );
    (sim, second)
}

/// Unterwegs zur zweiten Theke oder allein dort.
fn on_call(sim: &SimWorld, entity: Entity) -> bool {
    chosen(sim, entity).is_some_and(|t| {
        t.object_id() == Some(COUNTER_2)
            && t.slot() == Some("staff")
            && matches!(
                t.phase,
                TaskPhase::Travelling { .. } | TaskPhase::AwaitingPartners { .. }
            )
    })
}

/// Prüft die Umkehr von `BAKER_2` im Tick `at`: genau ein Abbruch „Ruf
/// erledigt“, kein Malus, nichts bleibt belegt, reserviert oder gerufen.
fn assert_recalled(sim: &SimWorld, second: Entity, events: &[TaskEvent], at: SimTime) {
    assert_eq!(
        aborts(events, BAKER_2),
        vec![(at, AbortReason::CallWithdrawn)],
        "{events:?}"
    );
    assert!(!penalized(sim, second, HANDOVER));
    assert!(chosen(sim, second).is_none());
    let world = sim.world();
    assert!(!world.resource::<Joints>().contains(BAKER_2));
    assert!(world.resource::<Reservations>().of(BAKER_2).is_none());
    let counter = world.resource::<ObjectIndex>().0[&COUNTER_2];
    let state = world.get::<ObjectState>(counter).unwrap();
    assert!(state.occupied_slots.is_empty(), "{state:?}");
    assert!(world.resource::<Calls>().is_empty());
}

/// Bricht der Spieler das Warten ab, während das gerufene Personal unterwegs ist,
/// kehrt es im selben Tick und ohne Malus um (Notiz 0050).
#[test]
fn player_abort_recalls_staff_on_the_way() {
    use city_core::Intent;
    let mut reg = test_registry();
    let handover = reg.interactions.get_mut(HANDOVER).unwrap();
    handover.modes.push(city_content::ExecutionMode::PlayerAuto);
    let mut sim = setup(&reg, 3);
    let floor = place(&sim, "bakery_floor");
    sim.spawn_object(COUNTER_2, "bakery_counter", floor)
        .unwrap();
    // Er steht in der Schlange; frei ist nur die zweite Theke.
    assert!(sim.set_object_flag(COUNTER, "broken", true));
    let baker = spawn_baker(&mut sim, BAKER_2, "bakehouse");
    begin_implicit(&mut sim, BAKER_2, baker, OVEN, BAKE);
    let player = spawn_customer(&mut sim, CUSTOMER);
    sim.world_mut()
        .entity_mut(player)
        .insert(crate::components::PlayerControlled);
    let choose = Intent::ChooseInteraction {
        object: COUNTER_2,
        interaction: HANDOVER.into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
    while !on_call(&sim, baker) {
        assert!(sim.now() < SimTime::at(0, 7, 45), "Ruf bleibt aus");
        sim.step();
    }
    assert!(chosen(&sim, baker).unwrap().is_travelling());
    sim.drain_task_events();
    let at = sim.now();
    sim.push_intent(at, Intent::AbortInteraction).unwrap();
    sim.step();
    let events = sim.drain_task_events();
    assert_eq!(
        aborts(&events, CUSTOMER),
        vec![(at, AbortReason::PlayerAborted)]
    );
    assert_recalled(&sim, baker, &events, at);
}

/// Der Weg über die Schlange (#99): Die Wartende geht, während der Gerufene
/// noch unterwegs ist. Er kehrt im selben Tick um.
#[test]
fn called_baker_turns_back_when_the_queue_empties_on_his_way() {
    let (mut sim, second) = called_to_second_counter(false);
    let at = sim.now();
    let customer = sim.world().resource::<AgentIndex>().0[&CUSTOMER_2];
    let task = chosen(&sim, customer).unwrap();
    abort_task(
        sim.world_mut(),
        CUSTOMER_2,
        customer,
        &task,
        AbortReason::Impatience,
    );
    settle_queues(sim.world_mut());
    let events = sim.drain_task_events();
    assert_recalled(&sim, second, &events, at);
}

/// Dasselbe am Slot: Der Gerufene steht schon allein an der Theke, als die
/// letzte Wartende geht. Er wartet nicht bis `partner_wait`.
#[test]
fn called_baker_leaves_the_counter_when_the_queue_empties() {
    let (mut sim, second) = called_to_second_counter(true);
    assert!(matches!(
        chosen(&sim, second).unwrap().phase,
        TaskPhase::AwaitingPartners { .. }
    ));
    let at = sim.now();
    let customer = sim.world().resource::<AgentIndex>().0[&CUSTOMER_2];
    let task = chosen(&sim, customer).unwrap();
    assert!(matches!(task.phase, TaskPhase::Queued { .. }));
    abort_task(
        sim.world_mut(),
        CUSTOMER_2,
        customer,
        &task,
        AbortReason::Impatience,
    );
    settle_queues(sim.world_mut());
    let events = sim.drain_task_events();
    assert_recalled(&sim, second, &events, at);
}

/// Gegenprobe: Steht noch jemand an, geht der Gerufene weiter. Bedient wird
/// die Nächste an einer der beiden Theken; vergeblich wartet keiner.
#[test]
fn called_baker_goes_on_while_someone_still_queues() {
    let (mut sim, second) = called_to_second_counter(false);
    let third_id = AgentId(3);
    let third = spawn_customer(&mut sim, third_id);
    begin_queue(&mut sim, third_id, third);
    settle_queues(sim.world_mut());
    let customer = sim.world().resource::<AgentIndex>().0[&CUSTOMER_2];
    let task = chosen(&sim, customer).unwrap();
    abort_task(
        sim.world_mut(),
        CUSTOMER_2,
        customer,
        &task,
        AbortReason::Impatience,
    );
    settle_queues(sim.world_mut());
    assert!(on_call(&sim, second), "geht weiter");
    let until = sim.now() + 10 * MINUTE;
    let events = run(&mut sim, until);
    assert!(served(&events, third_id), "{events:?}");
    assert!(aborts(&events, third_id).is_empty(), "{events:?}");
    assert!(
        !aborts(&events, BAKER_2)
            .iter()
            .any(|&(_, r)| r == AbortReason::PartnerMissing),
        "{events:?}"
    );
}

/// Der Ablauf aus #99: Der Gerufene ist noch unterwegs (der Weg ist hier von
/// Hand verlängert), als die Wartende an der ersten Theke drankommt. Der erste
/// Bäcker nimmt sie dort, der zweite kehrt in dem Tick um, in dem sie die
/// Schlange verlässt. „Mitakteur fehlt“ kommt nicht vor; mit und ohne
/// Ereignissprung gleich.
#[test]
fn customer_served_elsewhere_recalls_the_second_baker() {
    let go = |fast: bool| {
        let (mut sim, second) = called_to_second_counter(false);
        let detour = 5 * MINUTE;
        let (leg, eta) = {
            let mut task = sim.world_mut().get_mut::<CurrentTask>(second).unwrap();
            let TaskPhase::Travelling { leg_arrival, .. } = &mut task.phase else {
                panic!("unterwegs");
            };
            *leg_arrival = *leg_arrival + detour;
            let leg = *leg_arrival;
            task.expected_end = task.expected_end + detour;
            (leg, task.expected_end)
        };
        sim.world_mut()
            .resource_mut::<Reservations>()
            .renew(BAKER_2, eta);
        schedule_wake(sim.world_mut(), BAKER_2, second, leg);
        sim.run_until(sim.now() + 20 * MINUTE, fast);
        (sim.drain_task_events(), sim.state_hash())
    };
    let (events, hash) = go(false);
    assert!(served(&events, CUSTOMER_2), "{events:?}");
    let left = of(&events, CUSTOMER_2)
        .iter()
        .find(|(_, k)| matches!(k, TaskEventKind::QueueLeft { served: true, .. }))
        .map(|&(t, _)| t)
        .expect("aus der Schlange bedient");
    assert_eq!(
        aborts(&events, BAKER_2),
        vec![(left, AbortReason::CallWithdrawn)],
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::PartnerMissing)),
        "{events:?}"
    );
    assert_eq!((events, hash), go(true));
}

/// Die Umkehr gilt nur für den abgearbeiteten Ort (Review #185): Wird ein
/// anderer Ort markiert, an dem niemand ansteht, geht der Gerufene weiter.
#[test]
fn settling_another_place_does_not_recall_the_baker() {
    let (mut sim, second) = called_to_second_counter(false);
    let other = place(&sim, "bakehouse");
    sim.world_mut().resource_mut::<Queues>().mark(other);
    settle_queues(sim.world_mut());
    assert!(on_call(&sim, second));
    assert!(aborts(&sim.drain_task_events(), BAKER_2).is_empty());
}

/// Ohne Schlange (Review #185): Eine Kundin wartet allein im Joint an der
/// Theke. Der Bäcker wird vom Ofen gerufen, kehrt nicht um und bedient sie.
#[test]
fn baker_called_by_a_waiting_partner_is_not_recalled() {
    let reg = test_registry();
    let mut sim = setup(&reg, 3);
    let baker = spawn_baker(&mut sim, BAKER, "bakehouse");
    let customer = spawn_customer(&mut sim, CUSTOMER);
    begin_implicit(&mut sim, BAKER, baker, OVEN, BAKE);
    begin_implicit(&mut sim, CUSTOMER, customer, COUNTER, HANDOVER);
    let until = sim.now() + 12 * MINUTE;
    let events = run(&mut sim, until);
    assert_eq!(interrupted_by(&events, BAKER).len(), 1, "{events:?}");
    assert!(
        !aborts(&events, BAKER)
            .iter()
            .any(|&(_, r)| r == AbortReason::CallWithdrawn),
        "{events:?}"
    );
    assert!(
        of(&events, CUSTOMER)
            .iter()
            .any(|(_, k)| *k == TaskEventKind::Finished),
        "{events:?}"
    );
}

/// Feierabend nach der Freigabe (#100, Review #185) kürzt keine laufende
/// Übergabe: Sie endet für beide gemeinsam.
#[test]
fn end_of_duty_does_not_cut_a_running_handover() {
    let (mut sim, _) = called_to_second_counter(false);
    let baker = sim.world().resource::<AgentIndex>().0[&BAKER];
    let end = |sim: &SimWorld| {
        let active = sim.world().get::<ActiveInteraction>(baker).unwrap();
        (active.interaction_id.clone(), active.ends_at)
    };
    let before = end(&sim);
    assert_eq!(before.0, HANDOVER);
    assert!(before.1 > sim.now() + 1);
    let now = sim.now();
    crate::objects::end_duty_at_block_end(sim.world_mut(), baker, now);
    assert_eq!(end(&sim), before);
}
