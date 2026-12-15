//! Tests der Task-Schicht (Umsetzungsplan M2, Aufgabe 2.1; Notiz 0021).

use super::*;
use crate::ai::{
    DecisionOutcome, Location, PlaceIndex, agent_access, begin_candidate_for_test,
    candidates_for_test,
};
use crate::execution::{
    AbortReason, CurrentTask, TaskChoice, TaskEvent, TaskEventKind, TaskPhase, begin_task,
};
use crate::objects::ActiveInteraction;
use crate::test_support::*;
use crate::world::SimWorld;
use city_content::{DurationSpec, GameDuration};
use proptest::prelude::*;

/// Testaufgaben im Format von `content/tasks.ron`.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.three_steps",
            name: "Trinken, Frühstück, Hände waschen",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home", bind: "tap", compensate: Test("$tap")),
                Interact(id: "bakery.breakfast", at: "$shop", discharges: ["$tap"]),
                Interact(id: "faucet.wash_hands", at: "$tap"),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.compensations",
            name: "Kompensationen",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home", bind: "tap", compensate: Test("$tap")),
                Interact(
                    id: "bakery.breakfast",
                    at: "$shop",
                    bind: "counter",
                    compensate: Test("$counter"),
                ),
                Interact(id: "faucet.wash_hands", at: "$tap", discharges: ["$tap"]),
                GoTo("$shop"),
                Interact(tag: "thirst", at: "$tap"),
            ],
            max_duration: Hours(3),
        ),
        Task(
            id: "test.wait",
            name: "Warten auf den Wasserhahn",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home", bind: "tap"),
                Wait(until: ObjectFlag("$tap", "broken", true), timeout: Minutes(20)),
                Interact(id: "bakery.breakfast", at: "$shop"),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.first_of_sub",
            name: "Erste Alternative und Untertask",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 70 },
            allowed_in: ["eat"],
            steps: [
                FirstOf([
                    Interact(id: "kiosk.snack", at: "$shop"),
                    Interact(id: "bakery.breakfast", at: "$shop"),
                ]),
                SubTask(task: "hygiene.wash_hands_at", pass: { "place": "$home" }),
            ],
            max_duration: Hours(2),
        ),
    ],
)
"#;

const AGENT: AgentId = AgentId(1);
const TAP: ObjectId = ObjectId(1);
const COUNTER: ObjectId = ObjectId(2);

/// Repository-Content plus Testviertel und Testaufgaben; mit `fixed` dauern
/// die beteiligten Interaktionen fest (für den Vergleich von Schätzung und
/// Ausführung).
fn task_registry(fixed: bool) -> Registry {
    let mut reg = registry();
    reg.load_tasks_str(TASKS).unwrap();
    if fixed {
        for (id, minutes) in [
            ("faucet.drink", 2),
            ("bakery.breakfast", 10),
            ("faucet.wash_hands", 1),
        ] {
            reg.interactions.get_mut(id).unwrap().duration =
                DurationSpec::Fixed(GameDuration::Minutes(minutes));
        }
    }
    reg.validate().unwrap();
    reg
}

/// Hungriger Agent ohne Tagesplan in der Wohnung mit Wasserhahn; die
/// Bäckerei (Theke) ist bekannt. Montag 07:30, Bäckerei offen.
fn world(reg: &Registry, seed: u64) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(seed, reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(TAP, "faucet", living).unwrap();
    sim.spawn_object(COUNTER, "bakery_counter", bakery).unwrap();
    let agent = sim.spawn_agent(AGENT);
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("hunger", 15.0)]);
    (sim, agent)
}

/// Läuft Tick für Tick, bis der Task des Agenten endet (Abschluss oder
/// Abbruch), und liefert die Ereignisse. Der Agent wählt frühestens im
/// Folgetick neu, der Zustand ist also der direkt nach dem Ende.
fn run_task(sim: &mut SimWorld, agent: Entity, hours: u64) -> Vec<TaskEvent> {
    let limit = sim.now() + hours * SimTime::TICKS_PER_HOUR;
    let mut events = sim.drain_task_events();
    while sim.world().get::<CurrentTask>(agent).is_some() {
        assert!(sim.now() < limit, "Task endet nicht: {events:?}");
        sim.step();
        events.extend(sim.drain_task_events());
    }
    events
}

/// Läuft Tick für Tick, bis ein Ereignis `pred` erfüllt.
fn run_until_event(
    sim: &mut SimWorld,
    events: &mut Vec<TaskEvent>,
    pred: impl Fn(&TaskEvent) -> bool,
) -> TaskEvent {
    let limit = sim.now() + 4 * SimTime::TICKS_PER_HOUR;
    loop {
        if let Some(e) = events.iter().find(|e| pred(e)) {
            return e.clone();
        }
        assert!(sim.now() < limit, "Ereignis bleibt aus: {events:?}");
        sim.step();
        events.extend(sim.drain_task_events());
    }
}

fn step_started(step: u16) -> impl Fn(&TaskEvent) -> bool {
    move |e| e.step == step && matches!(e.kind, TaskEventKind::StepStarted { .. })
}

/// `(Schritt, Interaktion, Objekt)` aller begonnenen Schritte.
fn started_steps(events: &[TaskEvent]) -> Vec<(u16, Option<String>, Option<ObjectId>)> {
    events
        .iter()
        .filter(|e| matches!(e.kind, TaskEventKind::StepStarted { .. }))
        .map(|e| (e.step, e.interaction_id.clone(), e.object_id))
        .collect()
}

fn compensations_ran(events: &[TaskEvent]) -> Vec<(Binding, u16)> {
    events
        .iter()
        .filter_map(|e| match e.kind {
            TaskEventKind::CompensationRan {
                target,
                registered_at,
                ..
            } => Some((target, registered_at)),
            _ => None,
        })
        .collect()
}

fn aborted(events: &[TaskEvent]) -> Option<(SimTime, AbortReason)> {
    events.iter().find_map(|e| match e.kind {
        TaskEventKind::Aborted(reason) => Some((e.at, reason)),
        _ => None,
    })
}

/// Keine Reservierung, keine laufende Interaktion, kein belegter Slot.
fn holds_nothing(sim: &SimWorld, agent: Entity) -> bool {
    let world = sim.world();
    world.resource::<Reservations>().of(AGENT).is_none()
        && world.get::<ActiveInteraction>(agent).is_none()
        && world.resource::<ObjectIndex>().0.values().all(|&e| {
            world
                .get::<ObjectState>(e)
                .is_none_or(|s| s.occupied_slots.values().all(|&a| a != AGENT))
        })
}

fn break_tap(sim: &mut SimWorld) {
    let tap = sim.world().resource::<ObjectIndex>().0[&TAP];
    sim.world_mut()
        .get_mut::<ObjectState>(tap)
        .unwrap()
        .set_flag("broken", true);
}

fn choice(sim: &SimWorld, task_id: &str) -> TaskChoice {
    TaskChoice {
        task_id: task_id.to_owned(),
        bindings: BTreeMap::from([
            (
                "home".to_owned(),
                Binding::Place(place(sim, "apt_1_living")),
            ),
            (
                "shop".to_owned(),
                Binding::Place(place(sim, "bakery_floor")),
            ),
        ]),
        first_target: None,
    }
}

/// Abnahme #47: Drei Schritte über zwei Orte laufen in Reihenfolge, das
/// Binding aus Schritt 1 erreicht Schritt 3, und das gebundene Ziel wird nicht
/// neu gesucht, auch wenn inzwischen ein näheres passt.
#[test]
fn three_step_task_runs_in_order_and_keeps_bound_targets() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 11);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    let (candidate, outcome) = begin_candidate_for_test(sim.world_mut(), AGENT, "test.three_steps")
        .expect("Task ist Kandidat");
    assert!(
        matches!(outcome, DecisionOutcome::Started { .. }),
        "{outcome:?}"
    );
    assert_eq!(candidate.bindings["home"], Binding::Place(living));
    assert_eq!(candidate.bindings["shop"], Binding::Place(bakery));
    // Erster Schritt im aktuellen Raum: Er konkurriert um den Slot.
    assert_eq!(candidate.claim_route_ticks, Some(0));
    assert_eq!(candidate.object_id, TAP);

    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    let task = chosen(&sim, agent).unwrap();
    assert_eq!(task.step, 1);
    assert_eq!(task.bindings().unwrap()["tap"], Binding::Object(TAP));
    assert_eq!(task.compensations.len(), 1);
    assert!(task.is_travelling());
    // Vor dem Aufbruch reserviert: genau der Slot des nächsten Schritts.
    let reservations = sim.world().resource::<Reservations>();
    assert_eq!(
        reservations.of(AGENT).map(|r| r.key.clone()),
        Some(SlotKey::new(COUNTER, "customer"))
    );
    assert_eq!(reservations.iter().count(), 1);

    // Ein Wasserhahn direkt in der Bäckerei wäre für Schritt 3 näher.
    sim.spawn_object(ObjectId(3), "faucet", bakery).unwrap();
    run_until_event(&mut sim, &mut events, step_started(2));
    assert!(chosen(&sim, agent).unwrap().compensations[0].discharged);
    events.extend(run_task(&mut sim, agent, 2));

    assert_eq!(
        started_steps(&events),
        vec![
            (0, Some("faucet.drink".to_owned()), Some(TAP)),
            (1, Some("bakery.breakfast".to_owned()), Some(COUNTER)),
            (2, Some("faucet.wash_hands".to_owned()), Some(TAP)),
        ]
    );
    // Jeder Schritt endet, bevor der nächste beginnt.
    let order: Vec<_> = events
        .iter()
        .filter_map(|e| match e.kind {
            TaskEventKind::StepStarted { .. } => Some((e.step, "start")),
            TaskEventKind::StepFinished => Some((e.step, "ende")),
            _ => None,
        })
        .collect();
    assert_eq!(
        order,
        vec![
            (0, "start"),
            (0, "ende"),
            (1, "start"),
            (1, "ende"),
            (2, "start"),
            (2, "ende"),
        ]
    );
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert!(compensations_ran(&events).is_empty());
    assert_eq!(sim.world().get::<Location>(agent).unwrap().place, living);
    assert!(holds_nothing(&sim, agent));
}

/// Abnahme #47: Die geschätzte Ankunft am Ort des letzten Schritts ist die
/// echte (feste Dauern, Bewertung und Ausführung mit derselben Wegfunktion).
#[test]
fn estimated_arrival_at_last_step_matches_real_arrival() {
    let reg = task_registry(true);
    let (mut sim, agent) = world(&reg, 12);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    let start = sim.now();
    let (candidate, _) =
        begin_candidate_for_test(sim.world_mut(), AGENT, "test.three_steps").unwrap();
    let events = run_task(&mut sim, agent, 2);

    let arrivals: Vec<_> = events
        .iter()
        .filter(|e| matches!(e.kind, TaskEventKind::Arrived { .. }))
        .map(|e| (e.step, e.at))
        .collect();
    assert_eq!(arrivals.len(), 3, "{events:?}");
    assert_eq!(arrivals[2].0, 2);
    assert_eq!(candidate.last_arrival, arrivals[2].1);
    let finished = events.last().unwrap();
    assert_eq!(finished.kind, TaskEventKind::Finished);
    assert_eq!(start + candidate.duration_ticks, finished.at);

    // Wegkosten: Summe der Wege über alle Schrittorte.
    let access = agent_access(sim.world(), agent);
    let places = sim.world().resource::<PlaceIndex>();
    let there = places.route_ticks(living, bakery, &access).unwrap();
    let back = places.route_ticks(bakery, living, &access).unwrap();
    assert!(there > 0);
    assert_eq!(candidate.route_ticks, there + back);
}

/// Führt `test.compensations` mit der Höchstdauer `max_ticks` aus. Liefert
/// Beginn, Ereignisse und ob der Agent danach nichts mehr hält.
fn run_compensation_task(
    reg: &Registry,
    seed: u64,
    max_ticks: u64,
) -> (SimTime, Vec<TaskEvent>, bool) {
    let (mut sim, agent) = world(reg, seed);
    {
        let mut catalog = sim.world_mut().resource_mut::<TaskCatalog>();
        let spec = catalog.tasks["test.compensations"].as_ref().clone();
        catalog.tasks.insert(
            spec.def.id.clone(),
            Arc::new(TaskSpec {
                max_ticks: Some(max_ticks),
                ..spec
            }),
        );
    }
    let start = sim.now();
    let choice = choice(&sim, "test.compensations");
    let access = agent_access(sim.world(), agent);
    begin_task(sim.world_mut(), AGENT, agent, choice, &access);
    let events = run_task(&mut sim, agent, 4);
    let clean = holds_nothing(&sim, agent);
    (start, events, clean)
}

/// Offene Kompensationen nach den beendeten Schritten von
/// `test.compensations`, in Reihenfolge der Registrierung.
fn open_compensations(events: &[TaskEvent]) -> Vec<(Binding, u16)> {
    let mut open = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.kind == TaskEventKind::StepFinished)
    {
        match e.step {
            0 => open.push((Binding::Object(TAP), 0)),
            1 => open.push((Binding::Object(COUNTER), 1)),
            2 => open.retain(|&(b, _)| b != Binding::Object(TAP)),
            _ => {}
        }
    }
    open
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Abnahme #47 „Kompensation genau einmal“: Bei einem Abbruch zu einem
    /// zufälligen Tick läuft jede offene Kompensation genau einmal, in
    /// umgekehrter Reihenfolge ihrer Registrierung; erledigte laufen nie; danach
    /// hält der Agent keine Reservierung und keinen Slot. Der Bereich deckt die
    /// Laufzeit des Tasks ab (etwa 14 bis 24 Minuten).
    #[test]
    fn compensation_runs_exactly_once(
        seed in 0u64..1000,
        abort_after in 1u64..(25 * SimTime::TICKS_PER_MINUTE),
    ) {
        let reg = task_registry(false);
        let (start, events, clean) = run_compensation_task(&reg, seed, abort_after);
        let open = open_compensations(&events);
        let expected: Vec<_> = match aborted(&events) {
            Some((at, reason)) => {
                prop_assert_eq!(reason, AbortReason::TimeLimit);
                prop_assert_eq!(at, start + abort_after);
                open.into_iter().rev().collect()
            }
            None => {
                prop_assert_eq!(&events.last().unwrap().kind, &TaskEventKind::Finished);
                Vec::new()
            }
        };
        prop_assert_eq!(compensations_ran(&events), expected);
        prop_assert!(clean);
    }
}

/// Gegenstück zum Proptest mit festen Dauern: Abbruch in jedem Abschnitt des
/// Tasks, und ein Task, der genau zur Höchstdauer fertig wird, ist fertig und
/// nicht abgebrochen.
#[test]
fn compensations_at_fixed_abort_points() {
    let reg = task_registry(true);
    // Zeitplan ohne Abbruch.
    let (start, events, _) = run_compensation_task(&reg, 31, 3 * SimTime::TICKS_PER_HOUR);
    let finished = |step: u16| {
        events
            .iter()
            .find(|e| e.step == step && e.kind == TaskEventKind::StepFinished)
            .map(|e| e.at - start)
            .unwrap()
    };
    let (drunk, breakfast, washed) = (finished(0), finished(1), finished(2));
    let end = events.last().unwrap();
    assert_eq!(end.kind, TaskEventKind::Finished);
    let length = end.at - start;

    let tap = (Binding::Object(TAP), 0);
    let counter = (Binding::Object(COUNTER), 1);
    for (abort_after, expected) in [
        (drunk / 2, vec![]),
        ((drunk + breakfast) / 2, vec![tap]),
        ((breakfast + washed) / 2, vec![counter, tap]),
        (washed + 10, vec![counter]),
    ] {
        let (start, events, clean) = run_compensation_task(&reg, 31, abort_after);
        assert_eq!(
            aborted(&events),
            Some((start + abort_after, AbortReason::TimeLimit)),
            "Abbruch nach {abort_after} Ticks"
        );
        assert_eq!(
            compensations_ran(&events),
            expected,
            "Abbruch nach {abort_after} Ticks"
        );
        assert!(clean);
    }

    // Letzter Schritt endet genau zur Höchstdauer: fertig, keine Kompensation.
    let (_, events, clean) = run_compensation_task(&reg, 31, length);
    assert_eq!(aborted(&events), None, "{events:?}");
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert!(compensations_ran(&events).is_empty());
    assert!(clean);
    // Einen Tick kürzer: Abbruch mitten im letzten Schritt.
    let (_, events, _) = run_compensation_task(&reg, 31, length - 1);
    assert_eq!(
        aborted(&events).map(|(_, r)| r),
        Some(AbortReason::TimeLimit)
    );
}

/// Abnahme #47: Nach einem Abbruch wird derselbe Task zwei Spielstunden lang
/// nicht gewählt; der Malus ist sichtbar und läuft danach ab.
#[test]
fn aborted_task_is_not_chosen_for_two_hours() {
    let reg = registry();
    let mut sim = SimWorld::new(5, &reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(COUNTER, "bakery_counter", bakery).unwrap();
    let agent = sim.spawn_agent(AGENT);
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("hunger", 15.0)]);

    decide_now(&mut sim, agent);
    let TaskPhase::Travelling { leg_arrival, .. } = chosen(&sim, agent).unwrap().phase else {
        panic!("Agent muss unterwegs sein");
    };
    sim.run_until(leg_arrival + 1, true);
    sim.set_place_locked(bakery, true);
    let events = run_task(&mut sim, agent, 1);
    let (aborted_at, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::Unreachable);
    assert_eq!(
        sim.world().get::<TaskPenalties>(agent).unwrap().0["bakery.breakfast"],
        aborted_at + ABORT_PENALTY_TICKS
    );
    sim.set_place_locked(bakery, false);

    // Erreichbar und offen, aber mit Malus: Kandidat ohne Chance.
    let candidate = candidates_for_test(sim.world(), AGENT)
        .into_iter()
        .find(|c| c.task_id == "bakery.breakfast")
        .expect("Bäckerei ist wieder Kandidat");
    assert_eq!(candidate.abort_penalty, ABORT_PENALTY);
    assert!(candidate.total < 0.0, "{candidate:?}");

    let started = |events: &[TaskEvent]| {
        events
            .iter()
            .find(|e| {
                e.task_id == "bakery.breakfast" && matches!(e.kind, TaskEventKind::Started { .. })
            })
            .map(|e| e.at)
    };
    sim.run_until(aborted_at + ABORT_PENALTY_TICKS, true);
    let during = sim.drain_task_events();
    assert_eq!(started(&during), None, "{during:?}");
    sim.run_until(aborted_at + 3 * SimTime::TICKS_PER_HOUR, true);
    let after = sim.drain_task_events();
    let again = started(&after).expect("nach dem Malus wieder gewählt");
    assert!(again >= aborted_at + ABORT_PENALTY_TICKS);
}

/// `Wait` prüft im Minutentakt und geht weiter, sobald die Bedingung gilt;
/// ohne sie bricht der Task beim Zeitlimit ab.
#[test]
fn wait_step_continues_on_condition_and_times_out_otherwise() {
    let reg = task_registry(false);

    // a) Der Wasserhahn geht nach 10 Minuten kaputt: weiter zur Bäckerei.
    let (mut sim, agent) = world(&reg, 21);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.wait").unwrap();
    let mut events = sim.drain_task_events();
    let wait = run_until_event(&mut sim, &mut events, step_started(1));
    let TaskPhase::Waiting { until } = chosen(&sim, agent).unwrap().phase else {
        panic!("Agent muss warten");
    };
    assert_eq!(until, wait.at + 20 * SimTime::TICKS_PER_MINUTE);
    sim.run_until(wait.at + 10 * SimTime::TICKS_PER_MINUTE + 7, true);
    let set_at = sim.now();
    break_tap(&mut sim);
    let done = run_until_event(&mut sim, &mut events, |e| {
        e.step == 1 && e.kind == TaskEventKind::StepFinished
    });
    assert!(done.at >= set_at && done.at <= set_at + WAIT_POLL_TICKS);
    assert_eq!(done.at.ticks() % WAIT_POLL_TICKS, 0);
    let next = run_until_event(&mut sim, &mut events, step_started(2));
    assert_eq!(next.at, done.at);
    assert_eq!(next.interaction_id.as_deref(), Some("bakery.breakfast"));

    // b) Ohne Bedingung: Abbruch genau beim Zeitlimit des Schritts.
    let (mut sim, agent) = world(&reg, 21);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.wait").unwrap();
    let events = run_task(&mut sim, agent, 2);
    let wait = events.iter().find(|e| step_started(1)(e)).unwrap();
    assert_eq!(
        aborted(&events),
        Some((
            wait.at + 20 * SimTime::TICKS_PER_MINUTE,
            AbortReason::TimeLimit
        ))
    );
    assert!(holds_nothing(&sim, agent));
}

/// Ein Objekt, das während des Tasks kaputtgeht, bricht den Schritt bei
/// Ankunft mit „Objekt defekt geworden“ ab.
#[test]
fn broken_bound_object_aborts_on_arrival() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 13);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.three_steps").unwrap();
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    break_tap(&mut sim);
    events.extend(run_task(&mut sim, agent, 2));
    let (_, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::ObjectBroken);
    assert_eq!(AbortReason::ObjectBroken.as_str(), "Objekt defekt geworden");
    // Die Kompensation für den Wasserhahn war schon erledigt.
    assert!(compensations_ran(&events).is_empty());
    assert!(holds_nothing(&sim, agent));
}

/// `FirstOf` nimmt die erste ausführbare Alternative (kein Kiosk, also die
/// Bäckerei); `SubTask` übergibt das Binding explizit und läuft in einem
/// eigenen Rahmen.
#[test]
fn first_of_and_subtask() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 14);
    let living = place(&sim, "apt_1_living");
    let (candidate, _) =
        begin_candidate_for_test(sim.world_mut(), AGENT, "test.first_of_sub").unwrap();
    // Erster Schritt ist kein `Interact` auf oberster Ebene: kein Slot-Anspruch.
    assert_eq!(candidate.claim_route_ticks, None);
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    let task = chosen(&sim, agent).unwrap();
    assert_eq!(task.frames.len(), 2);
    assert_eq!(task.frames[1].task_id, "hygiene.wash_hands_at");
    assert_eq!(task.frames[1].bindings["place"], Binding::Place(living));
    events.extend(run_task(&mut sim, agent, 2));
    assert_eq!(
        started_steps(&events),
        vec![
            (0, Some("bakery.breakfast".to_owned()), Some(COUNTER)),
            (1, Some("faucet.wash_hands".to_owned()), Some(TAP)),
        ]
    );
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
}

/// Änderung am laufenden Task für den Hash-Test.
type Change = Box<dyn Fn(&mut CurrentTask)>;

/// Abnahme #47: Bindings, Schritt, Kompensationen und Malus gehen in den Hash.
#[test]
fn task_state_changes_the_hash() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 15);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.three_steps").unwrap();
    let task = chosen(&sim, agent).unwrap();
    let base = sim.state_hash();
    let compensation = RegisteredCompensation {
        kind: CompensationKind::Test,
        target: Binding::Object(TAP),
        step: 0,
        discharged: false,
    };
    let variants: Vec<(&str, Change)> = vec![
        (
            "Binding",
            Box::new(|t| {
                t.frames[0]
                    .bindings
                    .insert("tap".into(), Binding::Object(TAP));
            }),
        ),
        ("Schritt", Box::new(|t| t.step += 1)),
        ("Schrittindex", Box::new(|t| t.frames[0].index += 1)),
        (
            "Kompensation",
            Box::new(move |t| t.compensations.push(compensation.clone())),
        ),
        ("Höchstdauer", Box::new(|t| t.deadline = None)),
        ("Task-ID", Box::new(|t| t.task_id.push('x'))),
    ];
    for (name, change) in variants {
        let mut changed = task.clone();
        change(&mut changed);
        sim.world_mut().entity_mut(agent).insert(changed);
        assert_ne!(sim.state_hash(), base, "{name} fehlt im Hash");
        sim.world_mut().entity_mut(agent).insert(task.clone());
        assert_eq!(sim.state_hash(), base);
    }
    // Erledigt oder offen macht einen Unterschied.
    let mut open = task.clone();
    open.compensations.push(RegisteredCompensation {
        kind: CompensationKind::Test,
        target: Binding::Object(TAP),
        step: 0,
        discharged: false,
    });
    let mut done = open.clone();
    done.compensations[0].discharged = true;
    sim.world_mut().entity_mut(agent).insert(open);
    let open_hash = sim.state_hash();
    sim.world_mut().entity_mut(agent).insert(done);
    assert_ne!(sim.state_hash(), open_hash);
    sim.world_mut().entity_mut(agent).insert(task);

    let mut penalties = TaskPenalties::default();
    penalties.penalize("test.three_steps", sim.now());
    sim.world_mut().entity_mut(agent).insert(penalties);
    assert_ne!(sim.state_hash(), base, "Malus fehlt im Hash");
}

/// Abnahme #47: Auch mit mehrschrittigen Tasks (Reise, Warten mit Zeitlimit,
/// Abbruch, Malus, Neuwahl) ergibt der Ereignissprung denselben Zustand und
/// dieselben Ereignisse wie der Lauf Tick für Tick.
#[test]
fn multi_step_task_with_fast_path_matches_full_run() {
    let reg = task_registry(false);
    let run = |fast: bool| {
        let (mut sim, _) = world(&reg, 16);
        begin_candidate_for_test(sim.world_mut(), AGENT, "test.wait").unwrap();
        let target = sim.now() + 3 * SimTime::TICKS_PER_HOUR;
        sim.run_until(target, fast);
        let events = sim.drain_task_events();
        (sim, events)
    };
    let (mut full, full_events) = run(false);
    let (mut fast, fast_events) = run(true);
    assert!(
        full_events
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::TimeLimit)),
        "{full_events:?}"
    );
    // Neuwahl nach dem Abbruch: ein anderer Task läuft bis zum Ende.
    assert!(
        full_events
            .iter()
            .any(|e| e.task_id != "test.wait" && e.kind == TaskEventKind::Finished),
        "Neuwahl nach dem Abbruch fehlt: {full_events:?}"
    );
    assert_eq!(full_events, fast_events);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert!(fast.schedule_runs() * 10 < full.schedule_runs());
}
