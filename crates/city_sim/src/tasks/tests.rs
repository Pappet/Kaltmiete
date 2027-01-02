//! Tests der Task-Schicht (Umsetzungsplan M2, Aufgabe 2.1; Notiz 0021).

use super::*;
use crate::ai::{
    DecisionOutcome, Location, PlaceIndex, agent_access, begin_candidate_for_test,
    candidates_for_test,
};
use crate::climate::{PlaceClimate, RoomClimate};
use crate::components::Needs;
use crate::economy::{AccountId, Ledger};
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, TaskChoice, TaskEvent, TaskEventKind, TaskPhase,
    abort_task, begin_task,
};
use crate::needs::{ModifierSource, NeedModifiers, NeedRates};
use crate::objects::{ActiveInteraction, InteractionContext, InteractionError, ObjectIndex};
use crate::population::HouseholdMember;
use crate::test_support::*;
use crate::world::SimWorld;
use city_content::{DecisionBalance, DurationSpec, GameDuration};
use city_core::{HouseholdId, Money};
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
                Interact(id: "test.breakfast", at: "$shop", discharges: ["$tap"]),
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
                    id: "test.breakfast",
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
                Interact(id: "test.breakfast", at: "$shop"),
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
                    Interact(id: "test.snack", at: "$shop"),
                    Interact(id: "test.breakfast", at: "$shop"),
                ]),
                SubTask(task: "hygiene.wash_hands_at", pass: { "place": "$home" }),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.relax",
            name: "Kurz aufs Sofa",
            bind_at_start: { "home": Home },
            advertises: { "comfort": 15, "fun": 10 },
            allowed_in: ["leisure"],
            steps: [
                Interact(id: "sofa.relax", at: "$home"),
            ],
            max_duration: Minutes(10),
        ),
    ],
)
"#;

const AGENT: AgentId = AgentId(1);
const TAP: ObjectId = ObjectId(1);
const COUNTER: ObjectId = ObjectId(2);

/// `FirstOf` mit einem Untertask, der nur bei niedrigem Komfort gilt (Notiz
/// 0023: Komfort sinkt im kalten Raum schneller).
const TASKS_COLD: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.cold_sub",
            name: "Trinken, nur bei niedrigem Komfort",
            inputs: ["place"],
            conditions: [NeedBelow("comfort", 60.0)],
            advertises: { "thirst": 10 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$place"),
            ],
            max_duration: Minutes(30),
        ),
        Task(
            id: "test.cold_first_of",
            name: "Untertask bei niedrigem Komfort, sonst Hände waschen",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                FirstOf([
                    SubTask(task: "test.cold_sub", pass: { "place": "$home" }),
                    Interact(id: "faucet.wash_hands", at: "$home"),
                ]),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

/// Tasks für `FirstOf`, deren erste Alternative nicht geht: kurz vor
/// Ladenschluss (Weg zur Bäckerei beim Start offen, nach dem Trinken nicht
/// mehr) und ein Untertask ohne passendes Objekt.
const TASKS_CLOSING: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.first_of_closing",
            name: "Trinken, dann Bäckerei oder nach Hause",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home"),
                FirstOf([GoTo("$shop"), GoTo("$home")]),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.drink_then_shop",
            name: "Trinken, dann Bäckerei",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home"),
                GoTo("$shop"),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.drink_then_breakfast",
            name: "Trinken, dann Frühstück",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home"),
                Interact(id: "test.breakfast", at: "$shop"),
            ],
            max_duration: Hours(2),
        ),
        Task(
            id: "test.first_of_subtask",
            name: "Trinken, dann Hände waschen in der Bäckerei oder zu Hause",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home"),
                FirstOf([
                    SubTask(task: "hygiene.wash_hands_at", pass: { "place": "$shop" }),
                    Interact(id: "faucet.wash_hands", at: "$home"),
                ]),
            ],
            max_duration: Hours(2),
        ),
    ],
)
"#;

/// Wählbarer Task, dessen erster Schritt ein `GoTo` ist: Er konkurriert um
/// keinen Slot.
const TASKS_DECIDE: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.walk_and_drink",
            name: "Zur Bäckerei und zurück, dann trinken",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                GoTo("$shop"),
                GoTo("$home"),
                Interact(id: "faucet.drink", at: "$home"),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

/// Repository-Content plus Testviertel und Testaufgaben; mit `fixed` dauern
/// die beteiligten Interaktionen fest (für den Vergleich von Schätzung und
/// Ausführung).
fn task_registry(fixed: bool) -> Registry {
    task_registry_with(fixed, &[])
}

/// Wie [`task_registry`], dazu weitere Task-Dateien.
fn task_registry_with(fixed: bool, extra: &[&str]) -> Registry {
    let mut reg = registry();
    reg.load_tasks_str(TASKS).unwrap();
    for tasks in extra {
        reg.load_tasks_str(tasks).unwrap();
    }
    if fixed {
        for (id, minutes) in [
            ("faucet.drink", 2),
            ("test.breakfast", 10),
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
    world_at(reg, seed, SimTime::at(0, 7, 30))
}

/// Wie [`world`], aber zum Zeitpunkt `at`.
fn world_at(reg: &Registry, seed: u64, at: SimTime) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(seed, reg);
    sim.set_decision_logging(true);
    sim.run_until(at, true);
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

/// Kühlt den Wohnraum fest auf 10 °C (kein Wärmeverlust) und setzt den
/// Komfort-Modifikator des Agenten; liefert den zusätzlichen Abbau pro Stunde.
fn cold_living(sim: &mut SimWorld, agent: Entity) -> f32 {
    let living = place(sim, "apt_1_living");
    sim.world_mut()
        .resource_mut::<RoomClimate>()
        .set_temperature(
            living,
            PlaceClimate {
                indoor: true,
                heat_loss_per_hour: 0.0,
                temp: 10.0,
            },
        );
    crate::climate::refresh_agent(sim.world_mut(), agent);
    let extra =
        sim.world().get::<NeedModifiers>(agent).unwrap().0[&ModifierSource::RoomClimate]["comfort"]
            .extra_per_hour;
    assert!(extra > 0.0, "Kälte-Modifikator gesetzt");
    extra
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
        Some(SlotKey::new(COUNTER, "customer").into())
    );
    assert_eq!(reservations.iter().count(), 1);

    // Ein zweiter Wasserhahn im selben Raum wie `$tap` mit kleinerer
    // `ObjectId` gewönne jede Neusuche, auch eine in der Einheit des
    // gebundenen Objekts (`select_object`: gleicher Weg, dann `ObjectId`).
    // Erst nach dem Start von Schritt 1 aufgestellt, sonst bände ihn schon
    // Schritt 0.
    sim.spawn_object(ObjectId(0), "faucet", living).unwrap();
    run_until_event(&mut sim, &mut events, step_started(2));
    assert!(chosen(&sim, agent).unwrap().compensations[0].discharged);
    events.extend(run_task(&mut sim, agent, 2));

    assert_eq!(
        started_steps(&events),
        vec![
            (0, Some("faucet.drink".to_owned()), Some(TAP)),
            (1, Some("test.breakfast".to_owned()), Some(COUNTER)),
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
        sim.world().get::<TaskPenalties>(agent).unwrap().0["test.breakfast"],
        aborted_at + abort_cooldown()
    );
    sim.set_place_locked(bakery, false);

    // Erreichbar und offen, aber mit Malus: Kandidat ohne Chance.
    let candidate = candidates_for_test(sim.world(), AGENT)
        .into_iter()
        .find(|c| c.task_id == "test.breakfast")
        .expect("Bäckerei ist wieder Kandidat");
    assert_eq!(candidate.abort_penalty, ABORT_PENALTY);
    assert!(candidate.total < 0.0, "{candidate:?}");

    let started = |events: &[TaskEvent]| {
        events
            .iter()
            .find(|e| {
                e.task_id == "test.breakfast" && matches!(e.kind, TaskEventKind::Started { .. })
            })
            .map(|e| e.at)
    };
    sim.run_until(aborted_at + abort_cooldown(), true);
    let during = sim.drain_task_events();
    assert_eq!(started(&during), None, "{during:?}");
    sim.run_until(aborted_at + 3 * SimTime::TICKS_PER_HOUR, true);
    let after = sim.drain_task_events();
    let again = started(&after).expect("nach dem Malus wieder gewählt");
    assert!(again >= aborted_at + abort_cooldown());
}

/// Abnahme #47 über die echte Aktionswahl (`decide_actions`) mit einem
/// zusammengesetzten Task: Ohne Slot im ersten Schritt gewinnt er ohne
/// Konkurrenz; nach einem Abbruch trägt er zwei Stunden lang den Malus und wird
/// nicht gewählt, danach wieder.
#[test]
fn composite_task_through_decide_with_abort_penalty() {
    let reg = task_registry_with(false, &[TASKS_DECIDE]);
    let mut sim = SimWorld::new(6, &reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    // Keine Theke: Nur der zusammengesetzte Task hat einen Anlass.
    sim.spawn_object(TAP, "faucet", living).unwrap();
    let agent = sim.spawn_agent(AGENT);
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("hunger", 15.0)]);
    const TASK: &str = "test.walk_and_drink";

    let candidates = candidates_for_test(sim.world(), AGENT);
    let ids: Vec<_> = candidates.iter().map(|c| c.task_id.as_str()).collect();
    assert_eq!(ids, vec![TASK]);
    assert_eq!(candidates[0].claim_route_ticks, None);
    assert_eq!(candidates[0].abort_penalty, 0.0);

    decide_now(&mut sim, agent);
    let task = chosen(&sim, agent).expect("Task gewählt");
    assert_eq!(task.task_id, TASK);
    let TaskPhase::Travelling { leg_arrival, .. } = task.phase else {
        panic!("Agent muss unterwegs sein: {:?}", task.phase);
    };
    sim.run_until(leg_arrival + 1, true);
    sim.set_place_locked(bakery, true);
    let events = run_task(&mut sim, agent, 1);
    let (aborted_at, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::Unreachable);
    assert_eq!(
        sim.world().get::<TaskPenalties>(agent).unwrap().0[TASK],
        aborted_at + abort_cooldown()
    );
    sim.set_place_locked(bakery, false);

    // Wieder erreichbar, aber mit Malus: Kandidat ohne Chance.
    let candidate = candidates_for_test(sim.world(), AGENT)
        .into_iter()
        .find(|c| c.task_id == TASK)
        .expect("Task ist wieder Kandidat");
    assert_eq!(candidate.abort_penalty, ABORT_PENALTY);
    assert!(candidate.total < 0.0, "{candidate:?}");

    let started = |events: &[TaskEvent]| {
        events
            .iter()
            .find(|e| e.task_id == TASK && matches!(e.kind, TaskEventKind::Started { .. }))
            .map(|e| e.at)
    };
    sim.run_until(aborted_at + abort_cooldown(), true);
    let during = sim.drain_task_events();
    assert_eq!(started(&during), None, "{during:?}");
    sim.run_until(aborted_at + 3 * SimTime::TICKS_PER_HOUR, true);
    let after = sim.drain_task_events();
    let again = started(&after).expect("nach dem Malus wieder gewählt");
    assert!(again >= aborted_at + abort_cooldown());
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
    assert_eq!(next.interaction_id.as_deref(), Some("test.breakfast"));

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
            (0, Some("test.breakfast".to_owned()), Some(COUNTER)),
            (1, Some("faucet.wash_hands".to_owned()), Some(TAP)),
        ]
    );
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
}

/// Kurz vor Ladenschluss: Start eine Minute, bevor der Weg zur Bäckerei zu
/// spät käme; nach zwei Minuten Trinken ist sie bei Ankunft zu.
fn closing_world(reg: &Registry, seed: u64) -> (SimWorld, Entity) {
    let (probe, agent) = world(reg, seed);
    let access = agent_access(probe.world(), agent);
    let route = probe
        .world()
        .resource::<PlaceIndex>()
        .route_ticks(
            place(&probe, "apt_1_living"),
            place(&probe, "bakery_floor"),
            &access,
        )
        .unwrap();
    assert!(route > 0);
    let close = SimTime::at(0, 18, 0);
    let start = SimTime::from_ticks(close.ticks() - route - SimTime::TICKS_PER_MINUTE);
    world_at(reg, seed, start)
}

/// `FirstOf` wählt in Bewertung und Ausführung nach derselben Regel: Ist das
/// Ziel der ersten Alternative bei Ankunft geschlossen, nehmen beide die
/// zweite. Ein Task ohne solche Ausweichmöglichkeit ist kein Kandidat.
#[test]
fn first_of_checks_access_at_arrival_like_the_estimate() {
    let reg = task_registry_with(true, &[TASKS_CLOSING]);
    let (mut sim, agent) = closing_world(&reg, 17);
    let living = place(&sim, "apt_1_living");
    let candidates = candidates_for_test(sim.world(), AGENT);
    assert!(
        candidates
            .iter()
            .all(|c| c.task_id != "test.drink_then_shop"),
        "Bäckerei bei geschätzter Ankunft zu: {candidates:?}"
    );
    let start = sim.now();
    let (candidate, _) = begin_candidate_for_test(sim.world_mut(), AGENT, "test.first_of_closing")
        .expect("Task ist Kandidat");
    // Schätzung: zweite Alternative, also kein Weg.
    assert_eq!(candidate.route_ticks, 0);
    let events = run_task(&mut sim, agent, 2);
    assert_eq!(aborted(&events), None, "{events:?}");
    let finished = events.last().unwrap();
    assert_eq!(finished.kind, TaskEventKind::Finished);
    assert_eq!(finished.at, start + candidate.duration_ticks);
    assert_eq!(sim.world().get::<Location>(agent).unwrap().place, living);
}

/// Issue #190: Die Ausführung geht nicht zu einem Objekt los, das nur bald frei
/// wird: Ist die Theke beim Beginn des zweiten Schritts belegt, bricht der Task
/// ab, statt den Weg umsonst zu machen.
#[test]
fn step_does_not_begin_at_an_object_that_is_only_free_later() {
    let reg = task_registry_with(true, &[TASKS_CLOSING]);
    for busy in [false, true] {
        let (mut sim, agent) = world(&reg, 19);
        begin_candidate_for_test(sim.world_mut(), AGENT, "test.drink_then_breakfast")
            .expect("Task ist Kandidat");
        if busy {
            let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
            let bakery = place(&sim, "bakery_floor");
            let guest = sim.spawn_agent(AgentId(2));
            sim.place_agent(guest, bakery, crate::KnownPlaces::default());
            crate::objects::start_interaction_in_world(
                sim.world_mut(),
                guest,
                counter,
                "test.breakfast",
                None,
                InteractionContext::npc(true, false),
                Some(SimTime::TICKS_PER_HOUR),
            )
            .unwrap();
        }
        let events = run_task(&mut sim, agent, 2);
        let steps = started_steps(&events);
        if busy {
            let (_, reason) = aborted(&events).expect("Abbruch");
            assert_eq!(reason, AbortReason::ContractFailed);
            assert_eq!(steps.len(), 1, "{steps:?}");
        } else {
            assert_eq!(aborted(&events), None, "{events:?}");
            assert_eq!(steps[1].2, Some(COUNTER));
        }
    }
}

/// F26 (#61): Bricht die Höchstdauer eine laufende Interaktion ab, gelten
/// ihre Effekte über die Zeit anteilig bis zum Abbruch, ihre Abschlusseffekte
/// nicht (`objects::cancel_interaction`).
#[test]
fn abort_applies_over_time_effects_pro_rata_without_completion_effects() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 18);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(5), "sofa", living).unwrap();
    // Weit genug unter 100, damit weder der anteilige Gewinn noch der
    // Abschlusseffekt (Spaß +10) abgeschnitten würde.
    set_needs(
        &mut sim,
        agent,
        &[("hunger", 15.0), ("comfort", 40.0), ("fun", 40.0)],
    );
    let choice = TaskChoice {
        task_id: "test.relax".to_owned(),
        bindings: BTreeMap::from([("home".to_owned(), Binding::Place(living))]),
        first_target: None,
    };
    let access = agent_access(sim.world(), agent);
    begin_task(sim.world_mut(), AGENT, agent, choice, &access);
    let events = run_task(&mut sim, agent, 1);

    let arrived = events
        .iter()
        .find(|e| matches!(e.kind, TaskEventKind::Arrived { .. }))
        .expect("Interaktion begonnen");
    assert_eq!(arrived.interaction_id.as_deref(), Some("sofa.relax"));
    let TaskEventKind::Arrived { ends_at } = arrived.kind else {
        unreachable!()
    };
    let (at, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::TimeLimit);
    assert_eq!(at, arrived.at + 10 * SimTime::TICKS_PER_MINUTE);
    assert!(at < ends_at, "Abbruch mitten in der Interaktion");

    let rates = &sim.world().resource::<NeedRates>().0;
    let needs = sim.world().get::<Needs>(agent).unwrap();
    // Bis zum Abbruch fortgeschrieben, nicht bis zum geplanten Ende.
    assert_eq!(needs.updated_at, at);
    let hours = (at - arrived.at) as f32 / SimTime::TICKS_PER_HOUR as f32;
    let expected = |need: &str, start: f32, gain: f32| start + (gain - rates[need]) * hours;
    // Komfort: +20/h anteilig.
    let comfort = needs.values["comfort"];
    assert!(
        (comfort - expected("comfort", 40.0, 20.0)).abs() < 1e-3,
        "Komfort {comfort}"
    );
    assert!(comfort > 40.0);
    // Spaß: nur Abbau, der Abschlusseffekt (+10) fehlt.
    let fun = needs.values["fun"];
    assert!(
        (fun - expected("fun", 40.0, 0.0)).abs() < 1e-3,
        "Spaß {fun}"
    );
    assert!(holds_nothing(&sim, agent));
}

/// Raumklima (#53): Der Abbruch schreibt die Bedürfnisse mit den Raten des
/// Agenten fort, im kalten Raum also mit dem zusätzlichen Komfort-Abbau, wie
/// der reguläre Abschluss (`objects::cancel_interaction`).
#[test]
fn abort_in_a_cold_room_uses_the_agents_rates() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 18);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(5), "sofa", living).unwrap();
    set_needs(
        &mut sim,
        agent,
        &[("hunger", 15.0), ("comfort", 40.0), ("fun", 40.0)],
    );
    let cold = cold_living(&mut sim, agent);
    let choice = TaskChoice {
        task_id: "test.relax".to_owned(),
        bindings: BTreeMap::from([("home".to_owned(), Binding::Place(living))]),
        first_target: None,
    };
    let access = agent_access(sim.world(), agent);
    begin_task(sim.world_mut(), AGENT, agent, choice, &access);
    let events = run_task(&mut sim, agent, 1);

    let arrived = events
        .iter()
        .find(|e| matches!(e.kind, TaskEventKind::Arrived { .. }))
        .expect("Interaktion begonnen");
    let (at, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::TimeLimit);
    let needs = sim.world().get::<Needs>(agent).unwrap();
    assert_eq!(needs.updated_at, at);
    let hours = (at - arrived.at) as f32 / SimTime::TICKS_PER_HOUR as f32;
    let base = sim.world().resource::<NeedRates>().0["comfort"];
    let expected = 40.0 + (20.0 - base - cold) * hours;
    let comfort = needs.values["comfort"];
    assert!(
        (comfort - expected).abs() < 1e-3,
        "Komfort {comfort}, erwartet {expected}"
    );
}

/// Raumklima (#53): Bedingungen eines Untertasks prüft die Ausführung mit den
/// Raten des Agenten wie die Schätzung. Im kalten Raum ist der Komfort unter
/// die Schwelle gefallen (mit den Grundraten nicht), also nehmen beide den
/// Untertask.
#[test]
fn subtask_conditions_use_the_agents_rates_like_the_estimate() {
    let reg = task_registry_with(true, &[TASKS_COLD]);
    let (mut sim, agent) = world(&reg, 20);
    cold_living(&mut sim, agent);
    let now = sim.now();
    set_needs(&mut sim, agent, &[("hunger", 40.0), ("comfort", 70.0)]);
    sim.world_mut().get_mut::<Needs>(agent).unwrap().updated_at =
        SimTime::from_ticks(now.ticks() - 2 * SimTime::TICKS_PER_HOUR);
    let comfort = sim.needs_now(agent).unwrap().values["comfort"];
    assert!(comfort < 60.0, "Komfort mit Agentenraten {comfort}");

    let (candidate, _) = begin_candidate_for_test(sim.world_mut(), AGENT, "test.cold_first_of")
        .expect("Task ist Kandidat");
    // Schätzung: Untertask (Trinken, 2 min), nicht Händewaschen (1 min).
    assert_eq!(candidate.duration_ticks, 2 * SimTime::TICKS_PER_MINUTE);
    let events = run_task(&mut sim, agent, 1);
    assert_eq!(aborted(&events), None, "{events:?}");
    let interactions: Vec<_> = started_steps(&events)
        .into_iter()
        .map(|(_, interaction, object)| (interaction, object))
        .collect();
    assert_eq!(
        interactions,
        vec![(Some("faucet.drink".to_owned()), Some(TAP))]
    );
}

/// Ein Untertask als Alternative von `FirstOf` gilt in der Ausführung nur,
/// wenn sein erster Schritt geht: Die Bäckerei hat keinen Wasserhahn, also
/// nehmen Schätzung und Ausführung die zweite Alternative.
#[test]
fn first_of_skips_subtask_whose_first_step_fails() {
    let reg = task_registry_with(false, &[TASKS_CLOSING]);
    let (mut sim, agent) = world(&reg, 19);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.first_of_subtask")
        .expect("Task ist Kandidat");
    let events = run_task(&mut sim, agent, 2);
    assert_eq!(aborted(&events), None, "{events:?}");
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert_eq!(
        started_steps(&events),
        vec![
            (0, Some("faucet.drink".to_owned()), Some(TAP)),
            (1, Some("faucet.wash_hands".to_owned()), Some(TAP)),
        ]
    );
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
    penalties.penalize("test.three_steps", sim.now(), abort_cooldown());
    sim.world_mut().entity_mut(agent).insert(penalties.clone());
    let penalty_hash = sim.state_hash();
    assert_ne!(penalty_hash, base, "Malus fehlt im Hash");
    // Auch der Inhalt zählt, nicht nur, ob es den Malus gibt.
    let until = penalties.0["test.three_steps"];
    let contents: Vec<(&str, TaskPenalties)> = vec![
        (
            "Task-ID",
            TaskPenalties(BTreeMap::from([("test.wait".to_owned(), until)])),
        ),
        (
            "Ende",
            TaskPenalties(BTreeMap::from([("test.three_steps".to_owned(), until + 1)])),
        ),
        (
            "abgelaufener Eintrag",
            TaskPenalties(BTreeMap::from([
                ("test.three_steps".to_owned(), until),
                ("test.wait".to_owned(), sim.now()),
            ])),
        ),
    ];
    for (name, other) in contents {
        sim.world_mut().entity_mut(agent).insert(other);
        assert_ne!(
            sim.state_hash(),
            penalty_hash,
            "Malus: {name} fehlt im Hash"
        );
    }
    sim.world_mut().entity_mut(agent).insert(penalties);
    assert_eq!(sim.state_hash(), penalty_hash);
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

/// Tasks mit bepreisten Schritten (Notiz 0019): zweimal bezahlt trinken, und
/// bezahlt trinken, dann eine Interaktion mit `MoneyAtLeast`.
const TASKS_MONEY: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.paid_twice",
            name: "Zweimal bezahlt trinken",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "test.drink_paid", at: "$home", bind: "tap"),
                Interact(id: "test.drink_paid", at: "$tap"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.paid_then_rich",
            name: "Bezahlt trinken, dann nur mit Geld",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "test.drink_paid", at: "$home", bind: "tap"),
                Interact(id: "test.drink_rich", at: "$tap"),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

const DRINK_PRICE: Money = Money::from_euros(3);
const RICH_MIN: Money = Money::from_euros(5);

/// Content mit [`TASKS_MONEY`]: Am Wasserhahn gibt es `test.drink_paid`
/// (kostet [`DRINK_PRICE`] aus der Haushaltskasse) und `test.drink_rich`
/// (verlangt `MoneyAtLeast(RICH_MIN)`).
fn money_registry() -> Registry {
    use city_core::FlowCategory;
    use city_core::rules::{Condition, Effect, MoneyParty};
    let mut reg = registry();
    let drink = reg.interactions["faucet.drink"].clone();
    let mut paid = drink.clone();
    paid.id = "test.drink_paid".into();
    paid.duration = DurationSpec::Fixed(GameDuration::Minutes(2));
    paid.effects.push(Effect::TransferMoney {
        from: MoneyParty::ActorHousehold,
        to: MoneyParty::OutsideWorld(FlowCategory::Wholesale),
        amount: DRINK_PRICE,
    });
    let mut rich = drink;
    rich.id = "test.drink_rich".into();
    rich.duration = DurationSpec::Fixed(GameDuration::Minutes(2));
    rich.conditions.push(Condition::MoneyAtLeast(RICH_MIN));
    for interaction in [paid, rich] {
        reg.objects
            .get_mut("faucet")
            .unwrap()
            .interactions
            .push(interaction.id.clone());
        reg.insert_interaction(interaction).unwrap();
    }
    reg.load_tasks_str(TASKS_MONEY).unwrap();
    reg.validate().unwrap();
    reg
}

/// Wie [`world`], dazu eine Haushaltskasse mit `balance` und Durst (Anlass
/// für die Trink-Interaktionen als Ein-Schritt-Tasks).
fn money_world(reg: &Registry, balance: Money) -> (SimWorld, Entity, AccountId) {
    money_world_at(reg, balance, SimTime::at(0, 7, 30))
}

/// Wie [`money_world`], aber zum Zeitpunkt `at`.
fn money_world_at(reg: &Registry, balance: Money, at: SimTime) -> (SimWorld, Entity, AccountId) {
    let (mut sim, agent) = world_at(reg, 3, at);
    set_needs(&mut sim, agent, &[("hunger", 15.0), ("thirst", 20.0)]);
    let household = HouseholdId(1);
    let account = AccountId::Household(household);
    sim.world_mut()
        .entity_mut(agent)
        .insert(HouseholdMember(household));
    sim.world_mut()
        .resource_mut::<Ledger>()
        .open_account(account.clone(), balance, false)
        .unwrap();
    (sim, agent, account)
}

/// Notiz 0019 für zusammengesetzte Tasks: Der Geldkosten-Term ist der der
/// Preissumme aller `Interact`-Schritte, und `MoneyAtLeast` eines späteren
/// Schritts gilt gegen die Kasse nach den Preisen der früheren. Bewertung
/// und Ausführung nutzen dieselbe Prüfung (`check_interaction_conditions`
/// über `select_object`/`target_startable`).
#[test]
fn money_cost_and_money_condition_in_composite_tasks() {
    use crate::economy::money_cost;
    let reg = money_registry();
    let task = |candidates: &[crate::ai::CandidateScore], id: &str| {
        candidates.iter().find(|c| c.task_id == id).cloned()
    };

    // 7 € reichen für den Einzelschritt mit `MoneyAtLeast(5 €)`, nach dem
    // ersten bezahlten Schritt (3 €) aber nicht mehr.
    let (sim, agent, _) = money_world(&reg, Money::from_euros(7));
    let thrift = sim
        .world()
        .get::<crate::ai::Personality>(agent)
        .copied()
        .unwrap_or_default()
        .thrift;
    let candidates = candidates_for_test(sim.world(), AGENT);
    let twice = task(&candidates, "test.paid_twice").expect("Kandidat");
    assert_eq!(
        twice.money_cost,
        money_cost(
            DRINK_PRICE + DRINK_PRICE,
            Some(Money::from_euros(7)),
            thrift,
            &DecisionBalance::default()
        )
    );
    assert!(twice.money_cost > 0.0);
    assert!(
        candidates
            .iter()
            .any(|c| c.task_id == "test.drink_rich" && c.money_cost == 0.0),
        "Einzelschritt mit genug Geld ist Kandidat"
    );
    assert!(task(&candidates, "test.paid_then_rich").is_none());

    // Mit 9 € bleiben nach dem ersten Schritt 6 €: Kandidat.
    let (sim, _, _) = money_world(&reg, Money::from_euros(9));
    let candidates = candidates_for_test(sim.world(), AGENT);
    let rich = task(&candidates, "test.paid_then_rich").expect("Kandidat");
    assert_eq!(
        rich.money_cost,
        money_cost(
            DRINK_PRICE,
            Some(Money::from_euros(9)),
            thrift,
            &DecisionBalance::default()
        )
    );
}

/// Issue #58: Geldabzug und Dringlichkeit des Haushalts kommen aus `balance.ron`,
/// für Interaktionen am Objekt wie für Tasks mit mehreren Schritten.
#[test]
fn candidates_take_money_cost_and_base_urgency_from_the_balance() {
    use crate::needs::HOUSEHOLD_PRESSURE;
    let (single, task) = ("test.drink_paid", "test.paid_twice");
    let candidates = |points: f32, base: f32| {
        let mut reg = money_registry();
        reg.balance.decision.money_cost_points = points;
        reg.balance.household.base_urgency = base;
        let advertised = [
            &mut reg.interactions.get_mut(single).unwrap().advertises,
            &mut reg.tasks.get_mut(task).unwrap().advertises,
        ];
        for advertises in advertised {
            advertises.insert(HOUSEHOLD_PRESSURE.to_owned(), 15);
        }
        let (sim, ..) = money_world(&reg, Money::from_euros(7));
        let all = candidates_for_test(sim.world(), AGENT);
        [single, task].map(|id| {
            let found = all.iter().find(|c| c.task_id == id).expect(id);
            let mut terms = found.need_terms.iter();
            let household = terms.find(|t| t.need == HOUSEHOLD_PRESSURE);
            (found.money_cost, household.expect(id).urgency)
        })
    };
    let [shipped, changed] = [(40.0, 0.5), (80.0, 0.75)].map(|(p, b)| candidates(p, b));
    for ((cost, urgency), (changed_cost, changed_urgency)) in shipped.into_iter().zip(changed) {
        assert!(cost > 0.0);
        assert!(
            (changed_cost - 2.0 * cost).abs() < 1e-4,
            "{cost} {changed_cost}"
        );
        assert_eq!((urgency, changed_urgency), (0.5, 0.75));
    }
}

/// Ausführung: Jeder abgeschlossene Schritt bucht seine `TransferMoney`-
/// Effekte, und ein späterer Schritt mit `MoneyAtLeast` scheitert an der
/// Kasse nach den früheren Buchungen wie in der Schätzung, mit dem Grund
/// „Geld reicht nicht“.
#[test]
fn composite_task_books_money_per_step_and_checks_money_at_start() {
    let reg = money_registry();

    let (mut sim, agent, account) = money_world(&reg, Money::from_euros(7));
    let access = agent_access(sim.world(), agent);
    let task = choice(&sim, "test.paid_twice");
    begin_task(sim.world_mut(), AGENT, agent, task, &access);
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    let balance = |sim: &SimWorld| sim.world().resource::<Ledger>().balance(&account);
    assert_eq!(balance(&sim), Some(Money::from_euros(4)));
    events.extend(run_task(&mut sim, agent, 1));
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert_eq!(balance(&sim), Some(Money::from_euros(1)));
    let ledger = sim.world().resource::<Ledger>();
    assert_eq!(
        ledger.outflow(city_core::FlowCategory::Wholesale),
        DRINK_PRICE + DRINK_PRICE
    );
    assert_eq!(ledger.conservation_gap(), Money::ZERO);

    let (mut sim, agent, account) = money_world(&reg, Money::from_euros(7));
    let access = agent_access(sim.world(), agent);
    let task = choice(&sim, "test.paid_then_rich");
    begin_task(sim.world_mut(), AGENT, agent, task, &access);
    let events = run_task(&mut sim, agent, 1);
    let (_, reason) = aborted(&events).expect("Abbruch im zweiten Schritt");
    // Am gebundenen Objekt fehlt das Geld: „Geld reicht nicht“ (Issue #49,
    // Entwurf 4.3; vorher „Bedingung nicht erfüllt“).
    assert_eq!(reason, AbortReason::InsufficientFunds);
    assert_eq!(
        sim.world().resource::<Ledger>().balance(&account),
        Some(Money::from_euros(4))
    );
    assert!(holds_nothing(&sim, agent));
}

/// Tasks mit der Schrittart `Queue` (Issue #48, Entwurf Commit 1).
const TASKS_QUEUE: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.queue_first",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Queue(at: "$shop", serves: "test.breakfast", bind: "counter"),
                Interact(id: "test.breakfast", at: "$counter"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.queue_later",
            bind_at_start: { "home": Home, "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$home"),
                Queue(at: "$shop", serves: "test.breakfast"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.queue_alternative",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [
                FirstOf([
                    Queue(at: "$shop", serves: "test.breakfast"),
                    Interact(id: "test.breakfast", at: "$shop"),
                ]),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

/// Ohne Warteschlange im Laden lehnen Schätzung und Ausführung `Queue` ab:
/// kein Kandidat, als erster Schritt nicht begonnen, später Abbruch
/// „Bedingung nicht erfüllt“; in `FirstOf` gilt die nächste Alternative.
#[test]
fn queue_step_is_rejected_without_queue() {
    let reg = task_registry_with(false, &[TASKS_QUEUE]);
    let (mut sim, agent) = world(&reg, 23);
    let candidates = candidates_for_test(sim.world(), AGENT);
    for id in ["test.queue_first", "test.queue_later"] {
        assert!(
            candidates.iter().all(|c| c.task_id != id),
            "{id} darf kein Kandidat sein"
        );
    }
    assert!(
        candidates
            .iter()
            .any(|c| c.task_id == "test.queue_alternative"),
        "FirstOf nimmt die zweite Alternative"
    );

    // Als erster Schritt: nicht begonnen, kein Ereignis, kein Malus.
    let access = agent_access(sim.world(), agent);
    sim.drain_task_events();
    let task = choice(&sim, "test.queue_first");
    let outcome = begin_task(sim.world_mut(), AGENT, agent, task, &access);
    assert!(matches!(outcome, BeginOutcome::SlotTaken));
    assert!(sim.drain_task_events().is_empty());
    assert!(chosen(&sim, agent).is_none());
    assert!(
        sim.world()
            .get::<TaskPenalties>(agent)
            .is_none_or(|p| p.0.is_empty())
    );

    // Nach einem ersten Schritt: Abbruch mit Grund „Bedingung nicht erfüllt“.
    let access = agent_access(sim.world(), agent);
    let task = choice(&sim, "test.queue_later");
    begin_task(sim.world_mut(), AGENT, agent, task, &access);
    let events = run_task(&mut sim, agent, 1);
    let (_, reason) = aborted(&events).expect("Abbruch");
    assert_eq!(reason, AbortReason::ContractFailed);
    assert!(holds_nothing(&sim, agent));

    // In `FirstOf` gilt die Alternative danach.
    let (mut sim, agent) = world(&reg, 23);
    let access = agent_access(sim.world(), agent);
    let task = choice(&sim, "test.queue_alternative");
    begin_task(sim.world_mut(), AGENT, agent, task, &access);
    let events = run_task(&mut sim, agent, 2);
    assert_eq!(aborted(&events), None, "{events:?}");
    assert_eq!(
        started_steps(&events),
        vec![(0, Some("test.breakfast".to_owned()), Some(COUNTER))]
    );
}

/// Mit Warteschlange im Laden sind Tasks mit `Queue` Kandidaten (ohne
/// Anspruch auf einen Slot), und die Ausführung führt `Queue` aus (Issue
/// #48): Weg zur Bäckerei ohne Reservierung, einreihen auf Platz 0, vorne mit
/// freiem Kunden-Slot bedient (das Frühstück braucht kein Personal), `bind`
/// auf die Theke, Frühstück dort, fertig; danach hält der Agent nichts mehr.
#[test]
fn queue_step_runs_with_queue() {
    const QUEUE: ObjectId = ObjectId(3);
    let reg = task_registry_with(false, &[TASKS_QUEUE]);
    let (mut sim, agent) = world(&reg, 23);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(QUEUE, "queue", bakery).unwrap();
    // Jetzt Kandidaten; wer mit `Queue` beginnt, ohne Anspruch auf einen
    // Slot, mit der Theke hinter der Schlange als Ziel.
    let candidates = candidates_for_test(sim.world(), AGENT);
    for id in ["test.queue_first", "test.queue_later"] {
        assert!(
            candidates.iter().any(|c| c.task_id == id),
            "{id} ist Kandidat"
        );
    }
    let first = candidates
        .iter()
        .find(|c| c.task_id == "test.queue_first")
        .unwrap();
    assert_eq!(first.claim_route_ticks, None);
    assert_eq!(first.object_id, COUNTER);
    let access = agent_access(sim.world(), agent);
    sim.drain_task_events();
    let task = choice(&sim, "test.queue_first");
    let outcome = begin_task(sim.world_mut(), AGENT, agent, task, &access);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    assert!(sim.world().resource::<Reservations>().of(AGENT).is_none());
    crate::queues::settle_queues(sim.world_mut());
    let events = run_task(&mut sim, agent, 2);
    assert_eq!(aborted(&events), None, "{events:?}");
    let queue_events: Vec<TaskEventKind> = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                TaskEventKind::QueueJoined { .. } | TaskEventKind::QueueLeft { .. }
            )
        })
        .map(|e| e.kind.clone())
        .collect();
    assert_eq!(
        queue_events,
        vec![
            TaskEventKind::QueueJoined {
                queue: QUEUE,
                position: 0,
                expected_wait_ticks: 0,
            },
            TaskEventKind::QueueLeft {
                queue: QUEUE,
                served: true,
            },
        ]
    );
    assert_eq!(
        started_steps(&events),
        vec![
            (0, None, None),
            (1, Some("test.breakfast".to_owned()), Some(COUNTER))
        ]
    );
    assert!(holds_nothing(&sim, agent));
    assert!(sim.world().resource::<crate::queues::Queues>().is_empty());
}

/// Malus-Regel in `abort_task` (Entwurf #48, Abschnitt 4.4): Eine
/// Unterbrechung und der Abbruch durch einen Mitakteur hinterlassen keinen
/// Malus, eine abgelaufene eigene Wartefrist und die bisherigen Gründe schon.
/// Ohne Malus entsteht auch keine (leere) Komponente `TaskPenalties`.
#[test]
fn abort_task_penalizes_only_where_the_reason_demands_it() {
    let reg = task_registry(false);
    let cases = [
        (AbortReason::Interrupted, false, false),
        (AbortReason::PartnerMissing, false, false),
        (AbortReason::PartnerMissing, true, true),
        (AbortReason::Impatience, false, true),
        (AbortReason::ContractFailed, false, true),
    ];
    for (reason, awaiting, penalized) in cases {
        let (mut sim, agent) = world(&reg, 29);
        let access = agent_access(sim.world(), agent);
        let task = choice(&sim, "test.three_steps");
        begin_task(sim.world_mut(), AGENT, agent, task, &access);
        let mut task = chosen(&sim, agent).expect("Task läuft");
        if awaiting {
            task.phase = TaskPhase::AwaitingPartners {
                until: sim.now() + 1,
            };
        }
        let compensations_before = sim.drain_task_events();
        assert!(compensations_ran(&compensations_before).is_empty());
        let now = sim.now();
        abort_task(sim.world_mut(), AGENT, agent, &task, reason);
        let events = sim.drain_task_events();
        assert_eq!(aborted(&events), Some((now, reason)));
        assert!(holds_nothing(&sim, agent), "{reason:?}");
        let penalties = sim.world().get::<TaskPenalties>(agent);
        assert_eq!(
            penalties.is_some_and(|p| p.active("test.three_steps", now)),
            penalized,
            "{reason:?}, wartend: {awaiting}"
        );
        if !penalized {
            assert!(penalties.is_none(), "{reason:?}: keine leere Komponente");
        }
    }
}

/// Wer am Slot auf Mitakteure wartet (`AwaitingPartners`), bricht genau bei
/// seiner Frist mit „Mitakteur fehlt“ ab, mit Malus. Die Phase entsteht erst
/// mit den Mehrpersonen-Interaktionen; hier wird sie in einen wartenden Task
/// eingesetzt.
#[test]
fn awaiting_partners_aborts_at_its_deadline_with_penalty() {
    let reg = task_registry(false);
    let (mut sim, agent) = world(&reg, 21);
    begin_candidate_for_test(sim.world_mut(), AGENT, "test.wait").unwrap();
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    let until = sim.now() + 5 * SimTime::TICKS_PER_MINUTE + 3;
    {
        let mut task = sim.world_mut().get_mut::<CurrentTask>(agent).unwrap();
        task.phase = TaskPhase::AwaitingPartners { until };
        task.expected_end = until;
    }
    let events = run_task(&mut sim, agent, 1);
    assert_eq!(aborted(&events), Some((until, AbortReason::PartnerMissing)));
    assert_eq!(
        sim.world().get::<TaskPenalties>(agent).unwrap().0["test.wait"],
        until + abort_cooldown()
    );
    assert!(holds_nothing(&sim, agent));
}

/// Alle Seiten eines Akteurs (Issue #48).
const SIDES: [ActorSide; 4] = [
    ActorSide::Customer,
    ActorSide::Staff,
    ActorSide::Auto { is_staff: true },
    ActorSide::Auto { is_staff: false },
];

/// `actor_slot` ändert nichts für Ein-Akteur-Interaktionen (Entwurf #48,
/// Commit 3): Für jede solche Interaktion des Contents, jeden Objekttyp, der
/// sie anbietet, und jede Seite ist es der Slot des einzigen Akteurs.
#[test]
fn actor_slot_is_the_single_actor_for_all_content() {
    let reg = registry();
    let mut checked = 0;
    for def in reg.objects.values() {
        for id in &def.interactions {
            let interaction = &reg.interactions[id];
            if interaction.actors.len() != 1 {
                continue;
            }
            let expected = def.slot(&interaction.actors[0].slot);
            assert!(expected.is_some(), "{} / {id}", def.id);
            for side in SIDES {
                assert_eq!(
                    actor_slot(def, interaction, side),
                    expected,
                    "{} / {id} / {side:?}",
                    def.id
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 4 * 10, "nur {checked} Fälle geprüft");
}

/// Repository-Content plus eine Test-Interaktion mit zwei Akteuren an der
/// Bäckerei-Theke (Kundin zuerst, dann Personal).
fn two_actor_registry() -> Registry {
    let mut reg = registry();
    let mut handover = reg.interactions["counter.serve"].clone();
    handover.id = "test.handover".into();
    handover.actors = ["customer", "staff"]
        .map(|slot| Actor {
            slot: slot.into(),
            or_slots: Vec::new(),
            animation: String::new(),
        })
        .to_vec();
    reg.interactions.insert(handover.id.clone(), handover);
    reg.objects
        .get_mut("bakery_counter")
        .unwrap()
        .interactions
        .push("test.handover".into());
    reg
}

/// Bei mehreren Akteuren entscheidet die Seite: Kundschaft den ersten Slot,
/// der nicht `Staff` ist, Personal den ersten `Staff`-Slot, unabhängig von
/// der Reihenfolge der Akteure.
#[test]
fn actor_slot_follows_the_side_for_several_actors() {
    let reg = two_actor_registry();
    let counter = &reg.objects["bakery_counter"];
    let mut handover = reg.interactions["test.handover"].clone();
    let slot_of = |interaction: &Interaction, side| {
        actor_slot(counter, interaction, side).map(|s| s.id.as_str())
    };
    for _ in 0..2 {
        assert_eq!(slot_of(&handover, ActorSide::Customer), Some("customer"));
        assert_eq!(slot_of(&handover, ActorSide::Staff), Some("staff"));
        assert_eq!(
            slot_of(&handover, ActorSide::Auto { is_staff: true }),
            Some("staff")
        );
        assert_eq!(
            slot_of(&handover, ActorSide::Auto { is_staff: false }),
            Some("customer")
        );
        handover.actors.reverse();
    }

    // Ohne `Staff`-Slot: Personal nimmt den ersten Slot, auf ausdrücklichem
    // Personal-Weg gibt es keinen.
    let mut open = counter.clone();
    for slot in &mut open.slots {
        slot.binding = SlotBinding::Any;
    }
    let first = |side| actor_slot(&open, &handover, side).map(|s| s.id.as_str());
    assert_eq!(first(ActorSide::Staff), None);
    let leading = handover.actors[0].slot.as_str();
    for side in [
        ActorSide::Customer,
        ActorSide::Auto { is_staff: true },
        ActorSide::Auto { is_staff: false },
    ] {
        assert_eq!(first(side), Some(leading), "{side:?}");
    }
}

/// `target_at_object` nimmt den Slot der übergebenen Seite; bei einem Akteur
/// bleibt es dessen Slot.
#[test]
fn target_at_object_uses_the_slot_of_the_side() {
    let reg = two_actor_registry();
    let mut sim = SimWorld::new(3, &reg);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(COUNTER, "bakery_counter", bakery).unwrap();
    let target = |id: &str, side| {
        target_at_object(sim.world(), COUNTER, InteractionMatch::Id(id), side)
            .map(|(t, p)| (t.slot, p))
    };
    for (side, slot) in [
        (ActorSide::Customer, "customer"),
        (ActorSide::Staff, "staff"),
        (ActorSide::Auto { is_staff: true }, "staff"),
        (ActorSide::Auto { is_staff: false }, "customer"),
    ] {
        assert_eq!(
            target("test.handover", side),
            Some((slot.to_owned(), bakery)),
            "{side:?}"
        );
        assert_eq!(
            target("counter.serve", side),
            Some(("staff".to_owned(), bakery)),
            "{side:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Abschluss mit Waren (Issue #49, Entwurf 3.3)
// ---------------------------------------------------------------------------

const BREAD_PRICE: Money = Money::from_cents(350);

/// Content mit dem Warentyp `bread` und an der Bäckerei-Theke (Kunden-Slot)
/// `test.take_bread` (`TakeGoods`) und `test.pay_bread` (`PayForGoods`, ein
/// Akteur, damit der Test ohne Personal auskommt).
fn goods_registry() -> Registry {
    goods_registry_priced(BREAD_PRICE)
}

/// Wie [`goods_registry`], mit Brotpreis `price`.
fn goods_registry_priced(price: Money) -> Registry {
    use city_content::{ExecutionMode, GoodsDef, Interaction, Interruptibility};
    use city_core::rules::{Condition, Effect};
    let mut reg = registry();
    // Der Content führt `bread` schon; der Test legt Preis und Gewinn fest.
    reg.goods.insert(
        "bread".into(),
        GoodsDef {
            id: "bread".into(),
            name: "Brot".into(),
            tags: vec!["food".into(), "bread".into()],
            price,
            purchase_price: Money::from_cents(120),
            gains: BTreeMap::from([("hunger".to_owned(), 35)]),
            size: None,
            remains: None,
            model: None,
            deposit: Money::ZERO,
            alcohol: 0,
        },
    );
    let base = Interaction {
        id: String::new(),
        name: "Ware".into(),
        tags: Vec::new(),
        actors: vec![city_content::Actor {
            slot: "customer".into(),
            or_slots: Vec::new(),
            animation: "counter_buy".into(),
        }],
        conditions: vec![Condition::NotObjectFlag("broken".into())],
        duration: DurationSpec::Fixed(GameDuration::Minutes(1)),
        modes: vec![ExecutionMode::Npc],
        interruptible: Interruptibility::Always,
        effects: Vec::new(),
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    };
    let take = Interaction {
        id: "test.take_bread".into(),
        effects: vec![Effect::TakeGoods("bread".into())],
        ..base.clone()
    };
    let pay = Interaction {
        id: "test.pay_bread".into(),
        conditions: vec![
            Condition::InventoryHasTag(city_content::UNPAID_GOODS_TAG.into()),
            Condition::MoneyCoversGoods,
        ],
        effects: vec![Effect::PayForGoods],
        ..base
    };
    for interaction in [take, pay] {
        reg.objects
            .get_mut("bakery_counter")
            .unwrap()
            .interactions
            .push(interaction.id.clone());
        reg.insert_interaction(interaction).unwrap();
    }
    reg.load_tasks_str(TASKS_GOODS).unwrap();
    reg
}

/// Startbestand Brot in der Theke (Issue #51) und sein Posten.
const STOCK: u32 = 50;
const STOCK_ITEM: ItemId = ItemId(1);
/// Das genommene Brot: vom Bestand abgeteilt, eigener Posten in der Tasche.
const TAKEN: ItemId = ItemId(2);

/// Wie [`money_world`], dazu ein Betriebskonto für die Bäckerei mit
/// [`STOCK`] Brot in der Theke.
fn goods_world(reg: &Registry, balance: Money) -> (SimWorld, Entity, AccountId, AccountId) {
    goods_world_at(reg, balance, SimTime::at(0, 7, 30))
}

/// Wie [`goods_world`], aber zum Zeitpunkt `at`.
fn goods_world_at(
    reg: &Registry,
    balance: Money,
    at: SimTime,
) -> (SimWorld, Entity, AccountId, AccountId) {
    let (mut sim, agent, household) = money_world_at(reg, balance, at);
    let business = AccountId::business("ai_test", "shop_bakery");
    let bakery = place(&sim, "bakery_floor");
    let world = sim.world_mut();
    world
        .resource_mut::<crate::economy::AccountDirectory>()
        .business_by_place
        .insert(bakery, business.clone());
    world
        .resource_mut::<Ledger>()
        .open_account(business.clone(), Money::ZERO, false)
        .unwrap();
    // Bestand statt Nachfüllen (Issue #51).
    assert_eq!(stock(&mut sim, COUNTER, "bread", STOCK), STOCK_ITEM);
    (sim, agent, household, business)
}

/// Erfolgreiche `Purchase`-Buchungen im Protokoll.
fn purchases(sim: &SimWorld) -> usize {
    sim.world()
        .resource::<crate::economy::Bookings>()
        .iter()
        .filter(|b| {
            b.result.is_ok() && matches!(b.purpose, crate::economy::BookingPurpose::Purchase { .. })
        })
        .count()
}

/// Einkaufs-Tasks für die Tests (ohne `validate`: `test.pay_bread` steht ohne
/// Schlange an der Theke, damit kein Personal nötig ist).
///
/// - `test.buy_bread`: nehmen (`bind`, `ReturnGoods`), bezahlen ohne
///   `discharges` (der bezahlte Posten entlastet selbst), heim.
/// - `test.take_only`: nur nehmen; endet regulär mit unbezahlter Ware
///   (Content-Fehler, Sicherheitsnetz).
/// - `test.take_and_leave`: nehmen, dann heim, ohne zu bezahlen.
/// - `test.buy_queued`: nehmen, an der Schlange für die Kasse anstehen,
///   bezahlen.
const TASKS_GOODS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_bread",
            name: "Brot kaufen",
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$counter", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Interact(id: "test.pay_bread", at: "$counter"),
                GoTo("$home"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.take_only",
            name: "Nur nehmen",
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$counter", bind: "goods",
                         compensate: ReturnGoods("$goods")),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.take_and_leave",
            name: "Nehmen und gehen",
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$counter", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                GoTo("$home"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.buy_queued",
            name: "Brot kaufen mit Schlange",
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$counter", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Queue(at: "$shop", serves: "test.pay_bread", bind: "till"),
                Interact(id: "test.pay_bread", at: "$till", discharges: ["$goods"]),
            ],
            max_duration: Hours(2),
        ),
    ],
)
"#;

/// Beginnt den Einkaufs-Task `task_id` mit Theke, Wohnung und Bäckerei als
/// Bindings, ohne Bewertung.
fn begin_purchase(sim: &mut SimWorld, agent: Entity, task_id: &str) {
    let access = agent_access(sim.world(), agent);
    let mut task = choice(sim, task_id);
    task.bindings
        .insert("counter".to_owned(), Binding::Object(COUNTER));
    begin_task(sim.world_mut(), AGENT, agent, task, &access);
}

/// Trägt den Haushalt des Agenten (Kasse aus [`money_world`]) mit ihm als
/// einzigem Mitglied in `Households` ein (Wegzug, `funds_changed`).
fn register_household(sim: &mut SimWorld) {
    use crate::population::{Household, Households};
    let home = place(sim, "apt_1_living");
    sim.world_mut().resource_mut::<Households>().0.insert(
        HouseholdId(1),
        Household {
            id: HouseholdId(1),
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(home),
            members: vec![AGENT],
        },
    );
}

/// Nach jeder Rückgabe: nichts mehr in der Tasche, das Brot liegt wieder
/// im Bestand des Betriebs in der Theke (ein Posten, voller Startbestand),
/// Erhaltung exakt.
fn assert_returned_to_counter(sim: &SimWorld, business: &AccountId) {
    use crate::goods::{ItemStatus, Items};
    let items = sim.world().resource::<Items>();
    assert_eq!(items.carried_by(AGENT).count(), 0, "nichts in der Tasche");
    let stock: Vec<_> = items.in_object(COUNTER).collect();
    assert_eq!(stock.len(), 1);
    let (id, item) = stock[0];
    assert_eq!(
        (
            id,
            item.good.as_str(),
            item.qty,
            item.owner.as_ref(),
            item.status
        ),
        (
            STOCK_ITEM,
            "bread",
            STOCK,
            Some(business),
            ItemStatus::Owned
        )
    );
    assert_eq!(items.conservation_gap("bread"), 0);
}

/// Einkauf als Task (Entwurf 3.3, 4.1): Nehmen teilt ein Stück vom Bestand
/// der Theke ab und legt es unbezahlt in die Tasche (`GoodsTaken`), `bind` bindet den
/// Posten (`Binding::Item`) und `ReturnGoods` zeigt auf ihn. Bezahlen bucht
/// den Preis in **einer** Buchung an den Betrieb, macht die Ware zu eigener
/// Ware mit derselben ID, zählt Verkauf und Umsatz, meldet `GoodsPaid` und
/// entlastet die Rückgabe ohne `discharges`. Nach dem Heimweg ist nichts
/// zurückgegangen.
#[test]
fn completion_takes_goods_and_pays_in_one_booking() {
    use crate::goods::{CreateReason, ItemStatus, Items};
    let reg = goods_registry();
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));

    begin_purchase(&mut sim, agent, "test.buy_bread");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, |e| {
        matches!(e.kind, TaskEventKind::GoodsTaken { .. })
    });
    let taken: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            TaskEventKind::GoodsTaken { item, good } => Some((*item, good.clone())),
            _ => None,
        })
        .collect();
    let id = TAKEN;
    assert_eq!(taken, vec![(id, "bread".to_owned())]);
    let task = chosen(&sim, agent).expect("Task läuft weiter");
    assert_eq!(task.frames[0].bindings["goods"], Binding::Item(id));
    assert_eq!(task.compensations.len(), 1);
    assert_eq!(task.compensations[0].kind, CompensationKind::ReturnGoods);
    assert_eq!(task.compensations[0].target, Binding::Item(id));
    assert!(!task.compensations[0].discharged);
    let items = sim.world().resource::<Items>();
    let item = items.get(id).expect("Brot in der Tasche");
    assert_eq!(item.owner, Some(business.clone()));
    assert!(matches!(item.status, ItemStatus::Unpaid { display } if display == COUNTER));
    // Kein `Create`: Der Posten ist vom Bestand abgeteilt (Issue #51).
    assert_eq!(
        items.counters().created,
        BTreeMap::from([(("bread".into(), CreateReason::Initial), u64::from(STOCK))])
    );
    assert_eq!(items.get(STOCK_ITEM).map(|i| i.qty), Some(STOCK - 1));
    assert_eq!(purchases(&sim), 0, "Nehmen bucht nichts");

    run_until_event(&mut sim, &mut events, |e| {
        matches!(e.kind, TaskEventKind::GoodsPaid { .. })
    });
    let task = chosen(&sim, agent).expect("Heimweg");
    assert!(task.compensations[0].discharged, "bezahlt entlastet");
    events.extend(run_task(&mut sim, agent, 1));
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert!(events.iter().any(|e| e.kind
        == TaskEventKind::GoodsPaid {
            business: business.clone(),
            goods: vec![("bread".into(), 1)],
            amount: BREAD_PRICE,
        }));
    assert!(returns(&events).is_empty(), "nichts zurückgegeben");
    let ledger = sim.world().resource::<Ledger>();
    assert_eq!(
        ledger.balance(&household),
        Some(Money::from_euros(10) - BREAD_PRICE)
    );
    assert_eq!(ledger.balance(&business), Some(BREAD_PRICE));
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
    assert_eq!(purchases(&sim), 1);
    let items = sim.world().resource::<Items>();
    let paid = items.get(id).expect("gleiche ID nach dem Bezahlen");
    assert_eq!(paid.owner, Some(household));
    assert_eq!(paid.status, ItemStatus::Owned);
    assert_eq!(
        items.counters().sold[&(business.clone(), "bread".into())],
        1
    );
    assert_eq!(items.counters().revenue[&business], BREAD_PRICE);
    assert!(items.counters().returned.is_empty());
    assert_eq!(items.conservation_gap("bread"), 0);
}

/// Preis 0 (Entwurf 3.3): Bezahlen macht die Ware zur eigenen, bucht aber
/// nichts; Kontostände bleiben, das Protokoll hat keine `Purchase`.
#[test]
fn free_goods_change_owner_without_booking() {
    use crate::goods::{ItemStatus, Items};
    let reg = goods_registry_priced(Money::ZERO);
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.buy_bread");
    let events = run_task(&mut sim, agent, 1);
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert_eq!(purchases(&sim), 0, "Preis 0 wird nicht gebucht");
    let bookings = sim.world().resource::<crate::economy::Bookings>();
    assert!(
        !bookings
            .iter()
            .any(|b| matches!(b.purpose, crate::economy::BookingPurpose::Purchase { .. })),
        "auch keine abgelehnte Purchase-Buchung"
    );
    let ledger = sim.world().resource::<Ledger>();
    assert_eq!(ledger.balance(&household), Some(Money::from_euros(10)));
    assert_eq!(ledger.balance(&business), Some(Money::ZERO));
    let items = sim.world().resource::<Items>();
    let (_, item) = items.carried_by(AGENT).next().expect("Brot in der Tasche");
    assert_eq!(item.owner, Some(household));
    assert_eq!(item.status, ItemStatus::Owned);
    assert!(returns(&events).is_empty());
}

/// Sinkt die Kasse während des Bezahlens unter den Preis, scheitert der
/// Abschluss mit „Geld reicht nicht“: keine erfolgreiche Buchung, beide
/// Kontostände unverändert, die Ware wechselt nicht den Besitzer, sondern
/// geht über `ReturnGoods` genau einmal zurück in die Theke; Slot und
/// Interaktion sind frei, der Task bekommt den Malus (Gate 4b, Entwurf 4.4).
#[test]
fn failed_payment_aborts_with_insufficient_funds() {
    use crate::goods::{Items, ReturnCause};
    let reg = goods_registry();
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.buy_bread");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, |e| {
        e.step == 1 && matches!(e.kind, TaskEventKind::Arrived { .. })
    });
    // Kasse bis auf 1 € leeren.
    debit(&mut sim, &household, Money::from_euros(9));
    events.extend(run_task(&mut sim, agent, 1));
    let (_, reason) = aborted(&events).expect("Abbruch beim Abschluss");
    assert_eq!(reason, AbortReason::InsufficientFunds);
    assert_eq!(reason.as_str(), "Geld reicht nicht");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
    );
    assert_eq!(
        returns(&events),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::InsufficientFunds))]
    );
    // Rückgabe vor `CompensationRan`.
    let order: Vec<_> = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                TaskEventKind::GoodsReturned { .. } | TaskEventKind::CompensationRan { .. }
            )
        })
        .map(|e| matches!(e.kind, TaskEventKind::GoodsReturned { .. }))
        .collect();
    assert_eq!(order, vec![true, false]);
    assert_eq!(purchases(&sim), 0);
    let ledger = sim.world().resource::<Ledger>();
    assert_eq!(ledger.balance(&household), Some(Money::from_euros(1)));
    assert_eq!(ledger.balance(&business), Some(Money::ZERO));
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
    assert_returned_to_counter(&sim, &business);
    let counters = sim.world().resource::<Items>().counters().clone();
    assert_eq!(counters.sold.len(), 0);
    assert_eq!(
        counters.returned,
        BTreeMap::from([(
            (
                "bread".to_owned(),
                ReturnCause::Aborted(AbortReason::InsufficientFunds)
            ),
            1
        )])
    );
    assert!(holds_nothing(&sim, agent));
    assert!(
        sim.world()
            .get::<TaskPenalties>(agent)
            .is_some_and(|p| p.active("test.buy_bread", sim.now()))
    );
}

/// Spieler-Pfad ohne Task: unbezahltes Brot in der Tasche (direkt aus dem
/// Bestand genommen; ohne Task kann es im Spiel nicht entstehen), die Zahlung an der Theke
/// läuft, danach ist das Konto leer. Liefert Welt, Agent, Betriebskonto und
/// das Ende der Zahlung.
fn failing_payment_without_task(reg: &Registry) -> (SimWorld, Entity, AccountId, SimTime) {
    use crate::goods::{CarrySlot, ItemChange, ItemLocation, ItemStatus, Items};
    use crate::objects::InteractionContext;
    let (mut sim, agent, household, business) = goods_world(reg, Money::from_euros(10));
    // Unbezahlte Ware ohne Task: Die Prüfung am Tickende schlüge an.
    sim.world_mut()
        .insert_resource(crate::goods::CraftedGoodsForTest);
    let applied = sim
        .world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Move {
            item: STOCK_ITEM,
            qty: 1,
            to: ItemLocation::Carried {
                agent: AGENT,
                slot: CarrySlot::Bag,
            },
            owner: Some(business.clone()),
            status: ItemStatus::Unpaid { display: COUNTER },
        }])
        .unwrap();
    assert_eq!(applied.ids, vec![TAKEN]);
    let bakery = place(&sim, "bakery_floor");
    let known = sim.world().get::<crate::ai::KnownPlaces>(agent).cloned();
    sim.place_agent(agent, bakery, known.unwrap());
    let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
    let ends_at = sim
        .start_interaction(
            agent,
            counter,
            "test.pay_bread",
            InteractionContext::npc(true, false),
        )
        .unwrap();
    debit(&mut sim, &household, Money::from_euros(10));
    (sim, agent, business, ends_at)
}

/// Ohne Task (Spieler-Pfad) endet eine gescheiterte Zahlung nur mit dem Ende
/// der Interaktion: nichts gebucht, Slot frei, kein Task-Ereignis. Die
/// unbezahlte Ware fängt das Sicherheitsnetz in `drop_task`.
#[test]
fn failed_payment_without_task_frees_the_slot() {
    let reg = goods_registry();
    let (mut sim, agent, business, ends_at) = failing_payment_without_task(&reg);
    sim.drain_task_events();
    sim.run_until(ends_at + 1, true);
    assert_eq!(purchases(&sim), 0);
    assert!(holds_nothing(&sim, agent));
    assert!(
        sim.drain_task_events()
            .iter()
            .all(|e| !matches!(e.kind, TaskEventKind::Aborted(_)))
    );
    assert_returned_to_counter(&sim, &business);
}

/// Ereignissprung beim Weckruf `now + 1` in `fail_interaction` ohne Task
/// (Review #49): Der Agent entscheidet im Folgetick neu, und schneller Pfad
/// und voller Lauf ergeben denselben Zustand am Ende der Zahlung, in den zwei
/// Ticks danach und Stunden später. Ohne den Weckruf wartete der Agent bis
/// zu seiner alten Weckzeit, in beiden Pfaden gleich.
#[test]
fn failed_payment_without_task_fast_path_matches_full_run() {
    let reg = goods_registry();
    let [fast, full] = [true, false].map(|fast_path| {
        let (mut sim, agent, _, ends_at) = failing_payment_without_task(&reg);
        [
            ends_at,
            ends_at + 1,
            ends_at + 2,
            ends_at + SimTime::TICKS_PER_MINUTE,
            ends_at + SimTime::TICKS_PER_HOUR,
            ends_at + 6 * SimTime::TICKS_PER_HOUR,
        ]
        .map(|target| {
            sim.run_until(target, fast_path);
            if target == ends_at + 2 {
                let decision = sim
                    .world()
                    .get::<crate::ai::DecisionLog>(agent)
                    .and_then(|log| log.latest())
                    .map(|d| (d.at, d.trigger));
                assert_eq!(
                    decision,
                    Some((ends_at + 1, crate::ai::DecisionTrigger::TaskAborted)),
                    "schneller Pfad: {fast_path}"
                );
            }
            sim.state_hash()
        })
    });
    assert_eq!(fast, full);
}

/// Sicherheitsnetz (Entwurf 4.3, 10.2): Ein Task, der mit unbezahlter Ware
/// regulär endet (hier im selben Tick wie das Nehmen, die Kompensation steht
/// nur in der lokalen Kopie), gibt sie in `drop_task` zurück: Grund
/// `TaskEnded`, gezählt, mit `GoodsReturned`. Bricht der Task vorher ab,
/// läuft die Rückgabe in `abort_task`, und das Netz zählt nichts dazu.
#[test]
fn safety_net_returns_unpaid_goods_when_a_task_ends() {
    use crate::goods::{Items, ReturnCause};
    let reg = goods_registry();
    let (mut sim, agent, _, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.take_only");
    let events = run_task(&mut sim, agent, 1);
    assert!(events.iter().any(|e| e.kind == TaskEventKind::Finished));
    assert!(aborted(&events).is_none());
    assert_eq!(returns(&events), vec![(TAKEN, ReturnCause::TaskEnded)]);
    assert_returned_to_counter(&sim, &business);
    let returned = &sim.world().resource::<Items>().counters().returned;
    assert_eq!(
        returned,
        &BTreeMap::from([(("bread".to_owned(), ReturnCause::TaskEnded), 1)])
    );

    // Abbruch unterwegs nach dem Nehmen: Rückgabe über `ReturnGoods`.
    let (mut sim, agent, _, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.take_and_leave");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    crate::execution::abort_for_test(sim.world_mut(), agent, AbortReason::Interrupted);
    events.extend(sim.drain_task_events());
    assert_eq!(
        returns(&events),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::Interrupted))]
    );
    assert_returned_to_counter(&sim, &business);
    let returned = &sim.world().resource::<Items>().counters().returned;
    assert!(!returned.keys().any(|(_, c)| *c == ReturnCause::TaskEnded));
    assert_eq!(returned.values().sum::<u64>(), 1);
    assert!(holds_nothing(&sim, agent));
}

/// Genau einmal bei Doppelpfad (Entwurf 4.2, 10.1): Abbruch, dann Wegzug im
/// selben Tick gibt das Brot einmal zurück. Ohne vorherigen Abbruch gibt der
/// Wegzug es selbst zurück (`AgentRemoved`), ohne Task-Ereignis.
#[test]
fn abort_then_despawn_returns_once() {
    use crate::goods::{Items, ReturnCause};
    let reg = goods_registry();
    let (mut sim, agent, _, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.take_and_leave");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    crate::execution::abort_for_test(sim.world_mut(), agent, AbortReason::Interrupted);
    assert!(sim.despawn_agent(AGENT));
    events.extend(sim.drain_task_events());
    assert_eq!(returns(&events).len(), 1);
    let items = sim.world().resource::<Items>();
    assert_eq!(items.counters().returned.values().sum::<u64>(), 1);
    assert!(items.counters().departed.is_empty());
    assert_returned_to_counter(&sim, &business);

    // Wegzug mitten im Task: Rückgabe als `AgentRemoved`.
    let (mut sim, agent, _, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.take_and_leave");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, step_started(1));
    assert!(sim.despawn_agent(AGENT));
    assert!(returns(&sim.drain_task_events()).is_empty());
    assert_returned_to_counter(&sim, &business);
    assert_eq!(
        sim.world().resource::<Items>().counters().returned,
        BTreeMap::from([(("bread".to_owned(), ReturnCause::AgentRemoved), 1)])
    );
}

/// Wegzug (Entwurf 4.5): Getragene eigene Ware geht mit
/// (`Depart(MovingAway)`); zieht der Haushalt ganz weg, auch seine Ware in
/// Objekten. Die Erhaltung bleibt exakt, kein Posten bleibt bei einem
/// Agenten, den es nicht gibt.
#[test]
fn moving_away_takes_own_goods() {
    use crate::goods::{CreateReason, DepartReason, ItemChange, ItemLocation, ItemStatus, Items};
    let reg = goods_registry();
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));
    register_household(&mut sim);
    begin_purchase(&mut sim, agent, "test.buy_bread");
    let events = run_task(&mut sim, agent, 1);
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    // Vorrat des Haushalts im Wasserhahn (steht für den Kühlschrank) und
    // fremde Ware dort, die bleibt.
    let stored = |owner: &AccountId| ItemChange::Create {
        good: "bread".into(),
        qty: 2,
        owner: Some(owner.clone()),
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: TAP },
        reason: CreateReason::Initial,
    };
    let other = AccountId::Household(HouseholdId(2));
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[stored(&household), stored(&other)])
        .unwrap();
    assert!(sim.despawn_agent(AGENT));
    let items = sim.world().resource::<Items>();
    assert_eq!(
        items.counters().departed,
        BTreeMap::from([(("bread".to_owned(), DepartReason::MovingAway), 3)])
    );
    let left: Vec<_> = items.iter().map(|(_, i)| i.owner.clone()).collect();
    // Der Bestand des Betriebs bleibt, ebenso die fremde Ware.
    assert_eq!(left, vec![Some(business), Some(other)]);
    assert_eq!(items.carried_by(AGENT).count(), 0);
    assert_eq!(items.conservation_gap("bread"), 0);
    assert!(items.counters().returned.is_empty());
}

/// Start an der Kasse ohne Deckung (Entwurf 4.3, 6.3): Sinkt die Kasse
/// während des Nehmens, scheitert der Start von `test.pay_bread` am
/// gebundenen Objekt mit „Geld reicht nicht“ (nicht „Bedingung nicht
/// erfüllt“), und das Brot geht zurück.
#[test]
fn money_drops_before_checkout_start() {
    use crate::goods::ReturnCause;
    let reg = goods_registry();
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));
    begin_purchase(&mut sim, agent, "test.buy_bread");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, |e| {
        e.step == 0 && matches!(e.kind, TaskEventKind::Arrived { .. })
    });
    debit(&mut sim, &household, Money::from_euros(8));
    events.extend(run_task(&mut sim, agent, 1));
    assert_eq!(
        aborted(&events).map(|(_, r)| r),
        Some(AbortReason::InsufficientFunds)
    );
    assert_eq!(
        returns(&events),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::InsufficientFunds))]
    );
    assert_returned_to_counter(&sim, &business);
    assert!(holds_nothing(&sim, agent));
}

/// Geld sinkt, während die Kundin vorn in der Schlange steht (Entwurf 6.3):
/// `funds_changed` markiert ihre Schlange, `settle_queues` weckt sie im
/// Folgetick, und `advance_queued` bricht mit „Geld reicht nicht“ ab; das
/// Brot geht zurück, die Schlange ist leer und abgeschlossen.
#[test]
fn money_drops_at_queue_front() {
    use crate::goods::ReturnCause;
    use crate::queues::Queues;
    const QUEUE: ObjectId = ObjectId(3);
    let reg = goods_registry();
    let (mut sim, agent, household, business) = goods_world(&reg, Money::from_euros(10));
    register_household(&mut sim);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(QUEUE, "queue", bakery).unwrap();
    begin_purchase(&mut sim, agent, "test.buy_queued");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, |e| {
        matches!(e.kind, TaskEventKind::QueueJoined { .. })
    });
    // Die Kasse ist besetzt: Die Kundin bleibt vorn stehen.
    let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
    sim.world_mut()
        .get_mut::<ObjectState>(counter)
        .unwrap()
        .occupied_slots
        .insert("customer".into(), AgentId(99));
    sim.step();
    events.extend(sim.drain_task_events());
    assert!(aborted(&events).is_none(), "{events:?}");
    assert_eq!(
        sim.world().resource::<Queues>().front(QUEUE),
        Some(AGENT),
        "vorn"
    );
    drain_household(&mut sim, &household);
    assert!(sim.world().resource::<Queues>().is_settled());
    // Außerhalb des Zeitplans gebucht, also wie in Tick `now`: geweckt wird
    // zum Folgetick.
    let drained_at = sim.now();
    sim.step();
    sim.step();
    events.extend(sim.drain_task_events());
    let (at, reason) = aborted(&events).expect("Abbruch im Folgetick");
    assert_eq!(
        (at, reason),
        (drained_at + 1, AbortReason::InsufficientFunds)
    );
    assert_eq!(
        returns(&events),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::InsufficientFunds))]
    );
    sim.world_mut()
        .get_mut::<ObjectState>(counter)
        .unwrap()
        .occupied_slots
        .remove("customer");
    assert_returned_to_counter(&sim, &business);
    let queues = sim.world().resource::<Queues>();
    assert!(queues.is_empty() && queues.is_settled());
}

/// Nur ein Fehlbetrag heißt „Geld reicht nicht“; jede andere abgelehnte
/// Warenbuchung hätte der Vertrag verhindern müssen.
#[test]
fn only_missing_money_is_insufficient_funds() {
    use crate::economy::{BookingError, purchase_abort_reason};
    let account = AccountId::Household(HouseholdId(1));
    assert_eq!(
        purchase_abort_reason(&BookingError::InsufficientFunds {
            account: account.clone(),
            balance: Money::ZERO,
            amount: BREAD_PRICE,
        }),
        AbortReason::InsufficientFunds
    );
    for err in [
        BookingError::UnknownAccount(account),
        BookingError::NonPositiveAmount(Money::ZERO),
        BookingError::Overflow(BREAD_PRICE),
    ] {
        assert_eq!(purchase_abort_reason(&err), AbortReason::ContractFailed);
    }
}

/// Neue Abbruchgründe (Issue #49): feste Hash-Kennung hinter den
/// bisherigen, Text, Malus nur für „Geld reicht nicht“.
#[test]
fn goods_abort_reasons() {
    let phase = TaskPhase::Interacting {
        ends_at: SimTime::ZERO,
    };
    assert_eq!(AbortReason::PartnerMissing.hash_tag(), 8);
    assert_eq!(AbortReason::InsufficientFunds.hash_tag(), 9);
    assert_eq!(AbortReason::ShopClosing.hash_tag(), 10);
    assert_eq!(AbortReason::ShopClosing.as_str(), "Laden schließt");
    assert!(AbortReason::InsufficientFunds.penalizes(&phase));
    assert!(!AbortReason::ShopClosing.penalizes(&phase));
    // Issue #54: Storno des Auftrags bestraft den Handwerker nicht.
    assert_eq!(AbortReason::OrderCancelled.hash_tag(), 11);
    assert_eq!(AbortReason::OrderCancelled.as_str(), "Auftrag storniert");
    assert!(!AbortReason::OrderCancelled.penalizes(&phase));
    assert_eq!(AbortReason::PlayerAborted.hash_tag(), 13);
    assert!(!AbortReason::PlayerAborted.penalizes(&phase));
    assert_eq!(AbortReason::PlayerIdle.hash_tag(), 14);
    assert_eq!(AbortReason::PlayerIdle.as_str(), "Zu lange untätig");
    assert!(!AbortReason::PlayerIdle.penalizes(&phase));
    assert_eq!(AbortReason::MovedOut.hash_tag(), 15);
    assert!(!AbortReason::MovedOut.penalizes(&phase));
    // Issue #79
    assert_eq!(AbortReason::ItemGone.hash_tag(), 16);
    assert_eq!(AbortReason::ItemGone.as_str(), "Gegenstand nicht mehr da");
    assert!(!AbortReason::ItemGone.penalizes(&phase));
}

/// `Binding::Item` (Issue #49, Entwurf 4.1, 7): Hash-Kennung 2 mit der
/// `ItemId`; als Ort der Ort des Postens (Objekt oder Träger), der erwartete
/// Posten der Schätzung hat keinen.
#[test]
fn item_binding_hash_and_place() {
    use crate::determinism::StateHasher;
    use crate::goods::{CarrySlot, CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
    let hash = |b: Binding| {
        let mut h = StateHasher::default();
        b.hash_into(&mut h);
        h.finish()
    };
    let item = Binding::Item(ItemId(1));
    assert_ne!(hash(item), hash(Binding::Object(ObjectId(1))));
    assert_ne!(hash(item), hash(Binding::Place(PlaceId(1))));
    assert_ne!(hash(item), hash(Binding::Item(ItemId(2))));

    let reg = goods_registry();
    let (mut sim, _, household, _) = goods_world(&reg, Money::from_euros(10));
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    let create = |at| ItemChange::Create {
        good: "bread".into(),
        qty: 1,
        owner: Some(household.clone()),
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Initial,
    };
    let ids = sim
        .world_mut()
        .resource_mut::<Items>()
        .apply(&[
            create(ItemLocation::Carried {
                agent: AGENT,
                slot: CarrySlot::Bag,
            }),
            create(ItemLocation::InObject { object: COUNTER }),
        ])
        .unwrap()
        .ids;
    let world = sim.world();
    assert_eq!(binding_place(world, Binding::Item(ids[0])), Some(living));
    assert_eq!(binding_place(world, Binding::Item(ids[1])), Some(bakery));
    assert_eq!(binding_place(world, Binding::Item(ItemId::ESTIMATED)), None);
    assert_eq!(binding_place(world, Binding::Item(ItemId(99))), None);
}

/// Implizite Kandidaten mit Waren (Entwurf 3.4): Nehmen und Bezahlen sind
/// nie implizit. Verzehr (`ConsumeTag`) ist Kandidat nur mit eigener Ware
/// und wirbt mit ihrem Gewinn, in der Bewertung und im Anlass: Bei Hunger 95
/// ist er kein Kandidat, obwohl die Interaktion selbst nichts bewirbt.
#[test]
fn implicit_goods_candidates() {
    use crate::goods::{CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
    use city_core::rules::Effect;
    let mut reg = goods_registry();
    let mut eat = reg.interactions["faucet.drink"].clone();
    eat.id = "test.eat_bread".into();
    eat.effects = vec![Effect::ConsumeTag("food".into())];
    eat.advertises = BTreeMap::new();
    eat.conditions = Vec::new();
    reg.objects
        .get_mut("faucet")
        .unwrap()
        .interactions
        .push(eat.id.clone());
    reg.insert_interaction(eat).unwrap();
    let (mut sim, agent, household, _) = goods_world(&reg, Money::from_euros(10));
    let ids = |sim: &SimWorld| -> Vec<String> {
        candidates_for_test(sim.world(), AGENT)
            .into_iter()
            .map(|c| c.task_id)
            .collect()
    };
    // Ohne Ware: kein Verzehr; Nehmen und Bezahlen nie.
    let without = ids(&sim);
    for id in ["test.eat_bread", "test.take_bread", "test.pay_bread"] {
        assert!(!without.iter().any(|c| c == id), "{id}: {without:?}");
    }
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "bread".into(),
            qty: 1,
            owner: Some(household),
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object: TAP },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    let eat = candidates_for_test(sim.world(), AGENT)
        .into_iter()
        .find(|c| c.task_id == "test.eat_bread")
        .expect("Verzehr mit eigenem Brot ist Kandidat");
    let hunger = eat
        .need_terms
        .iter()
        .find(|t| t.need == "hunger")
        .expect("wirbt mit dem Gewinn des Brots");
    assert_eq!(hunger.gain, 35.0);
    assert!(!ids(&sim).iter().any(|c| c == "test.take_bread"));
    set_needs(&mut sim, agent, &[("hunger", 95.0)]);
    assert!(
        !ids(&sim).iter().any(|c| c == "test.eat_bread"),
        "kein Anlass bei Hunger 95"
    );
}

/// Wochentakt (Entwurf 6.3, K1-4): Bucht ein Dauerauftrag die Kasse einer
/// Wartenden leer, markiert `weekly_payments` ihre Schlange und schließt die
/// Schlangen selbst ab (es läuft nach `settle_queues`); am Tickende ist
/// nichts markiert, und im Folgetick bricht sie mit „Geld reicht nicht“ ab.
#[test]
fn weekly_debit_reaches_the_queue() {
    use crate::economy::{Party, StandingOrder, StandingOrders};
    debit_on_payday_reaches_the_queue(|sim, household, amount| {
        sim.world_mut().resource_mut::<StandingOrders>().0.insert(
            "test.rent".into(),
            StandingOrder {
                from: household.clone(),
                to: Party::OutsideWorld(city_core::FlowCategory::Utilities),
                amount,
            },
        );
    });
}

/// Dasselbe für die Miete (Issue #55): `rent_tick` läuft nach dem Wochentakt
/// und schließt die Schlangen der belasteten Kassen selbst ab.
#[test]
fn rent_debit_reaches_the_queue() {
    use crate::rent::{ContractTerms, RentRules, open_contract};
    debit_on_payday_reaches_the_queue(|sim, household, amount| {
        sim.world_mut()
            .resource_mut::<RentRules>()
            .rent
            .keep_per_member = Money::ZERO;
        let AccountId::Household(tenant) = household else {
            unreachable!()
        };
        let landlord = AccountId::owner("ai_test", "landlord");
        sim.world_mut()
            .resource_mut::<Ledger>()
            .open_account(landlord.clone(), Money::ZERO, false)
            .unwrap();
        let terms = ContractTerms {
            id: city_core::ContractId(1),
            unit: crate::maintenance::UnitKey("test/home".into()),
            landlord,
            cold_rent: amount,
            utilities: Money::ZERO,
            deposit: Money::ZERO,
        };
        let now = sim.now();
        open_contract(sim.world_mut(), terms, *tenant, false, now).unwrap();
    });
}

/// Ablauf der beiden Tests darüber. `book` richtet die Belastung am Zahltag
/// ein: Haushaltskasse und ganzer Kassenstand nach den Zuflüssen.
fn debit_on_payday_reaches_the_queue(book: impl FnOnce(&mut SimWorld, &AccountId, Money)) {
    use crate::economy::MoneyRules;
    use crate::goods::ReturnCause;
    use crate::queues::Queues;
    const QUEUE: ObjectId = ObjectId(3);
    let reg = goods_registry();
    let balance = Money::from_euros(10);
    let (mut sim, agent, household, business) =
        goods_world_at(&reg, balance, SimTime::at(7, 7, 52));
    register_household(&mut sim);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(QUEUE, "queue", bakery).unwrap();
    // Der Wochentakt zahlt dem Haushalt ohne Einkommen zuerst die
    // Sozialleistung; die Belastung nimmt danach alles.
    let top_up = sim
        .world()
        .resource::<MoneyRules>()
        .0
        .social_benefit
        .basic_need_per_member;
    book(&mut sim, &household, balance + top_up);
    begin_purchase(&mut sim, agent, "test.buy_queued");
    let mut events = sim.drain_task_events();
    run_until_event(&mut sim, &mut events, |e| {
        matches!(e.kind, TaskEventKind::QueueJoined { .. })
    });
    let counter = sim.world().resource::<ObjectIndex>().0[&COUNTER];
    sim.world_mut()
        .get_mut::<ObjectState>(counter)
        .unwrap()
        .occupied_slots
        .insert("customer".into(), AgentId(99));
    let payday = SimTime::at(7, 8, 0);
    assert!(sim.now() < payday, "vor dem Zahltag eingereiht");
    sim.run_until(payday + 1, false);
    assert!(sim.world().resource::<Queues>().is_settled());
    assert_eq!(
        sim.world().resource::<Ledger>().balance(&household),
        Some(Money::ZERO)
    );
    events.extend(sim.drain_task_events());
    assert!(aborted(&events).is_none(), "{events:?}");
    sim.step();
    events.extend(sim.drain_task_events());
    assert_eq!(
        aborted(&events),
        Some((payday + 1, AbortReason::InsufficientFunds))
    );
    assert_eq!(
        returns(&events),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::InsufficientFunds))]
    );
    sim.world_mut()
        .get_mut::<ObjectState>(counter)
        .unwrap()
        .occupied_slots
        .remove("customer");
    assert_returned_to_counter(&sim, &business);
}

// ---------------------------------------------------------------------------
// Schätzung: virtuelle Tasche, Öffnung und Personal (Issue #49, Entwurf 6)
// ---------------------------------------------------------------------------

/// Einkaufs-Tasks über die Bindung `$shop` (Kandidaten der Bewertung):
/// `test.buy_at_shop` ohne, `test.buy_open` mit Öffnung und Personal.
const TASKS_SHOP: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_at_shop",
            name: "Brot kaufen (Laden)",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Interact(id: "test.pay_bread", at: "$shop"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.buy_open",
            name: "Brot kaufen (offen, mit Personal)",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            conditions: [AdmissionOpenOnArrival("$shop"), StaffOnDuty("$shop")],
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Interact(id: "test.pay_bread", at: "$shop"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.buy_queued_at_shop",
            name: "Brot kaufen (Laden, Schlange)",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 35 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "test.take_bread", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Queue(at: "$shop", serves: "test.pay_bread", bind: "till"),
                Interact(id: "test.pay_bread", at: "$till", discharges: ["$goods"]),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

fn shop_registry() -> Registry {
    let mut reg = goods_registry();
    reg.load_tasks_str(TASKS_SHOP).unwrap();
    reg
}

/// Ist `task` ein Kandidat von `agent`?
fn has_candidate(sim: &SimWorld, agent: AgentId, task: &str) -> bool {
    candidates_for_test(sim.world(), agent)
        .iter()
        .any(|c| c.task_id == task)
}

/// Bäcker `id` mit Arbeitsplatz Bäckerei, dort aufgestellt; mit `money`
/// eigener Haushaltskasse (Haushalt `id`), damit er selbst kaufen kann.
fn spawn_baker(sim: &mut SimWorld, id: u32, money: Option<Money>) -> Entity {
    let bakery = place(sim, "bakery_floor");
    let baker = spawn_role_agent(sim, id, "baker", Some(bakery), bakery);
    set_needs(sim, baker, &[("hunger", 15.0)]);
    if let Some(money) = money {
        let household = HouseholdId(id);
        sim.world_mut()
            .entity_mut(baker)
            .insert(HouseholdMember(household));
        sim.world_mut()
            .resource_mut::<Ledger>()
            .open_account(AccountId::Household(household), money, false)
            .unwrap();
    }
    baker
}

/// Entwurf 6.1–6.3: Erst die virtuelle Tasche macht den Kauf zum Kandidaten
/// (`test.pay_bread` braucht unbezahlte Ware, die erst `test.take_bread`
/// erwarten lässt); der Geldkosten-Term enthält den Warenpreis, und ohne
/// Deckung des Preises gibt es keinen Kandidaten.
#[test]
fn virtual_bag_makes_the_purchase_a_candidate() {
    use crate::economy::money_cost;
    let reg = shop_registry();
    let (sim, agent, _, _) = goods_world(&reg, Money::from_euros(50));
    let candidates = candidates_for_test(sim.world(), AGENT);
    let buy = candidates
        .iter()
        .find(|c| c.task_id == "test.buy_at_shop")
        .expect("Einkauf ist Kandidat");
    let thrift = sim
        .world()
        .get::<crate::ai::Personality>(agent)
        .copied()
        .unwrap_or_default()
        .thrift;
    assert_eq!(
        buy.money_cost,
        money_cost(
            BREAD_PRICE,
            Some(Money::from_euros(50)),
            thrift,
            &DecisionBalance::default()
        )
    );
    assert!(buy.money_cost > 0.0);
    // Die Bewertung ändert keine Ware: nur der Startbestand.
    let items: Vec<_> = sim
        .world()
        .resource::<Items>()
        .iter()
        .map(|(id, i)| (id, i.qty))
        .collect();
    assert_eq!(items, vec![(STOCK_ITEM, STOCK)]);

    let (sim, _, _, _) = goods_world(&reg, Money::from_euros(2));
    assert!(!has_candidate(&sim, AGENT, "test.buy_at_shop"));
}

/// Entwurf 6.1: Auch der `Queue`-Arm prüft die Kasse gegen die erwartete
/// Tasche (`InventoryHasTag("unpaid_goods")`, `MoneyCoversGoods`); sonst
/// würde ein Einkauf mit Schlange nie Kandidat.
#[test]
fn virtual_bag_reaches_the_queue() {
    let reg = shop_registry();
    let with_queue = |money: Money| {
        let (mut sim, _, _, _) = goods_world(&reg, money);
        let bakery = place(&sim, "bakery_floor");
        sim.spawn_object(ObjectId(3), "queue", bakery).unwrap();
        sim
    };
    assert!(has_candidate(
        &with_queue(Money::from_euros(50)),
        AGENT,
        "test.buy_queued_at_shop"
    ));
    assert!(!has_candidate(
        &with_queue(Money::from_euros(2)),
        AGENT,
        "test.buy_queued_at_shop"
    ));
}

/// Entwurf 6.4: Öffnung bei Ankunft und Personal im Dienst (Kundin).
#[test]
fn admission_and_staff_on_duty_gate_the_candidate() {
    let reg = shop_registry();
    // 07:30, Bäcker im Dienst (05–13): Kandidat.
    let (mut sim, _, _, _) = goods_world(&reg, Money::from_euros(50));
    spawn_baker(&mut sim, 2, None);
    assert!(has_candidate(&sim, AGENT, "test.buy_open"));

    // Ohne Personal: offen, aber niemand im Dienst.
    let (sim, _, _, _) = goods_world(&reg, Money::from_euros(50));
    assert!(has_candidate(&sim, AGENT, "test.buy_at_shop"));
    assert!(!has_candidate(&sim, AGENT, "test.buy_open"));

    // 14:00: offen bis 18 Uhr, die Schicht endete um 13 Uhr.
    let (mut sim, _, _, _) = goods_world_at(&reg, Money::from_euros(50), SimTime::at(0, 14, 0));
    spawn_baker(&mut sim, 2, None);
    assert!(has_candidate(&sim, AGENT, "test.buy_at_shop"));
    assert!(!has_candidate(&sim, AGENT, "test.buy_open"));
}

/// Entwurf 6.4: Die Öffnung gilt aus Kundensicht (Personalrechte zählen
/// nicht), und die Käuferin selbst zählt nicht als Personal. Seit #65 ist
/// die Auslage für den Bäcker vor der Öffnung schon als Kunden-Slot gesperrt;
/// die Öffnungsbedingung allein prüft
/// `staff_admission_uses_customer_view_without_customer_slot`.
#[test]
fn staff_buyer_sees_opening_hours_and_does_not_count_as_staff() {
    let reg = shop_registry();
    let buyer = AgentId(2);
    let world_with_bakers = |at: SimTime, colleague: bool| {
        let (mut sim, _, _, _) = goods_world_at(&reg, Money::from_euros(50), at);
        spawn_baker(&mut sim, 2, Some(Money::from_euros(50)));
        if colleague {
            spawn_baker(&mut sim, 3, None);
        }
        sim
    };
    // 07:30, einziger Bäcker im Dienst kauft selbst: kein Personal für ihn.
    let sim = world_with_bakers(SimTime::at(0, 7, 30), false);
    assert!(has_candidate(&sim, buyer, "test.buy_at_shop"));
    assert!(!has_candidate(&sim, buyer, "test.buy_open"));
    // Mit Kollege im Dienst: Kandidat.
    let sim = world_with_bakers(SimTime::at(0, 7, 30), true);
    assert!(has_candidate(&sim, buyer, "test.buy_open"));
    // 06:00: Der Bäcker darf hinein, Kundschaft noch nicht. Seit #65 nimmt
    // er auch ohne Ladenbedingung nichts aus der Auslage (Kunden-Slot).
    let sim = world_with_bakers(SimTime::at(0, 6, 0), true);
    assert!(!has_candidate(&sim, buyer, "test.buy_at_shop"));
    assert!(!has_candidate(&sim, buyer, "test.buy_open"));
    // Sonntag: geschlossen, auch wenn der Kollege Sonntagsschicht hat.
    let sunday = SimTime::at(6, 8, 0);
    assert_eq!(sunday.weekday(), city_core::Weekday::Sunday);
    let sim = world_with_bakers(sunday, true);
    assert!(!has_candidate(&sim, buyer, "test.buy_at_shop"));
    assert!(!has_candidate(&sim, buyer, "test.buy_open"));
}

/// Testaufgaben für die Kundensicht von `AdmissionOpenOnArrival` ohne
/// Kunden-Slot: Wasser am Hahn der Bäckerei (Slot `Any`), einmal ohne und
/// einmal mit Öffnungsbedingung.
const TASKS_DRINK_AT_SHOP: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.drink_at_shop",
            name: "Wasser im Laden",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "thirst": 55 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "faucet.drink", at: "$shop"),
            ],
            max_duration: Minutes(30),
        ),
        Task(
            id: "test.drink_open",
            name: "Wasser im Laden (offen)",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            conditions: [AdmissionOpenOnArrival("$shop")],
            advertises: { "thirst": 55 },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "faucet.drink", at: "$shop"),
            ],
            max_duration: Minutes(30),
        ),
    ],
)
"#;

/// Entwurf 6.4, Issue #65: `AdmissionOpenOnArrival` gilt für Personal aus
/// Kundensicht, auch ohne Kunden-Slot im Task (die Sperre aus Notiz 0030
/// greift hier nicht, der Hahn hat einen `Any`-Slot). Bäcker in der
/// Bäckerei: um 06:00 (er darf hinein, Kundschaft noch nicht) und sonntags
/// ist `test.drink_open` kein Kandidat, `test.drink_at_shop` ohne Bedingung
/// schon; um 07:30 sind es beide.
#[test]
fn staff_admission_uses_customer_view_without_customer_slot() {
    let mut reg = shop_registry();
    reg.load_tasks_str(TASKS_DRINK_AT_SHOP).unwrap();
    let baker = AgentId(2);
    let world_at = |at: SimTime| {
        let (mut sim, _, _, _) = goods_world_at(&reg, Money::from_euros(50), at);
        let bakery = place(&sim, "bakery_floor");
        sim.spawn_object(ObjectId(90), "faucet", bakery).unwrap();
        let entity = spawn_baker(&mut sim, baker.raw(), None);
        set_needs(&mut sim, entity, &[("thirst", 20.0)]);
        sim
    };
    let sunday = SimTime::at(6, 8, 0);
    assert_eq!(sunday.weekday(), city_core::Weekday::Sunday);
    for (at, open) in [
        (SimTime::at(0, 6, 0), false),
        (sunday, false),
        (SimTime::at(0, 7, 30), true),
    ] {
        let sim = world_at(at);
        assert!(has_candidate(&sim, baker, "test.drink_at_shop"), "{at}");
        assert_eq!(has_candidate(&sim, baker, "test.drink_open"), open, "{at}");
    }
}

/// Issue #65 (Notiz 0030): `select_object` wählt für Personal einen
/// Kunden-Slot nur, wenn die Kundensicht bei Ankunft ihn zulässt. Bewertung
/// (`Interact`-Schritte an `$shop`) und Ausführung nutzen dieselbe Funktion.
/// Bäcker in der Bäckerei: um 05:00 kein Ziel am Kunden-Slot der Theke, um
/// 08:00 schon. Der Staff-Slot (`oven.bake`) bleibt um 05:00 wählbar;
/// Kundschaft findet um 08:00 dasselbe Ziel wie der Bäcker.
#[test]
fn select_object_skips_customer_slot_for_staff_outside_customer_hours() {
    let reg = registry();
    let select = |role: &str, at: SimTime, interaction: &str| {
        let mut sim = SimWorld::new(4, &reg);
        sim.run_until(at, true);
        let bakery = place(&sim, "bakery_floor");
        sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
            .unwrap();
        sim.spawn_object(ObjectId(2), "bakery_oven", bakery)
            .unwrap();
        let workplace = (role == "baker").then_some(bakery);
        let agent = spawn_role_agent(&mut sim, 1, role, workplace, bakery);
        let world = sim.world();
        let access = agent_access(world, agent);
        let actor = crate::goods::ActorInWorld::of(world, agent, &[]).unwrap();
        let staff = |p: PlaceId| crate::ai::agent_is_staff_at(world, agent, p);
        select_object(
            world,
            AgentId(1),
            bakery,
            sim.now(),
            bakery,
            InteractionMatch::Id(interaction),
            &crate::ai::Routes::direct(world.resource::<PlaceIndex>(), &access),
            &staff,
            &actor.view(),
        )
        .map(|s| (s.target.object_id, s.target.slot))
    };
    let (early, open) = (SimTime::at(0, 5, 0), SimTime::at(0, 8, 0));
    let counter = Some((ObjectId(1), "customer".to_owned()));
    assert_eq!(select("baker", early, TEST_BREAKFAST), None);
    assert_eq!(select("baker", open, TEST_BREAKFAST), counter);
    assert_eq!(select("unemployed", open, TEST_BREAKFAST), counter);
    assert_eq!(
        select("baker", early, "oven.bake"),
        Some((ObjectId(2), "bake".to_owned()))
    );
}

/// Ausführung (Untertasks): Öffnung und Personal jetzt (`visit = (now, now)`).
#[test]
fn shop_conditions_in_world_use_now() {
    use city_content::TaskCondition;
    let reg = shop_registry();
    let conditions = [
        TaskCondition::AdmissionOpenOnArrival("$shop".into()),
        TaskCondition::StaffOnDuty("$shop".into()),
    ];
    let hold = |at: SimTime, baker: bool, conditions: &[TaskCondition]| {
        let (mut sim, agent, _, _) = goods_world_at(&reg, Money::from_euros(50), at);
        if baker {
            spawn_baker(&mut sim, 2, None);
        }
        let bindings = choice(&sim, "test.buy_open").bindings;
        let access = agent_access(sim.world(), agent);
        crate::ai::shop_conditions_hold_in_world(sim.world(), agent, conditions, &bindings, &access)
    };
    assert!(hold(SimTime::at(0, 7, 30), true, &conditions));
    assert!(!hold(SimTime::at(0, 7, 30), false, &conditions));
    assert!(!hold(SimTime::at(0, 6, 30), true, &conditions));
    assert!(!hold(SimTime::at(0, 14, 0), true, &conditions));
    assert!(hold(SimTime::at(0, 14, 0), true, &conditions[..1]));
    // Ohne Laden-Binding gilt keine der beiden.
    assert!(hold(SimTime::at(0, 7, 30), true, &[]));
    let unbound = [TaskCondition::StaffOnDuty("$nowhere".into())];
    assert!(!hold(SimTime::at(0, 7, 30), true, &unbound));
}

/// `BusinessStaff` nach Spawn und Wegzug gleich dem Neuaufbau (Entwurf 6.4).
#[test]
fn business_staff_matches_rebuild() {
    use crate::goods::BusinessStaff;
    let reg = shop_registry();
    let (mut sim, _, _, _) = goods_world(&reg, Money::from_euros(50));
    spawn_baker(&mut sim, 2, None);
    spawn_baker(&mut sim, 3, None);
    let bakery = place(&sim, "bakery_floor");
    let staff = |sim: &SimWorld| {
        sim.world()
            .resource::<BusinessStaff>()
            .at(bakery)
            .collect::<Vec<_>>()
    };
    assert_eq!(staff(&sim), vec![AgentId(2), AgentId(3)]);
    assert_eq!(
        *sim.world().resource::<BusinessStaff>(),
        BusinessStaff::rebuild(sim.world())
    );
    assert!(sim.despawn_agent(AgentId(2)));
    assert!(sim.despawn_agent(AGENT));
    assert_eq!(staff(&sim), vec![AgentId(3)]);
    assert_eq!(
        *sim.world().resource::<BusinessStaff>(),
        BusinessStaff::rebuild(sim.world())
    );
    assert!(sim.despawn_agent(AgentId(3)));
    assert_eq!(
        *sim.world().resource::<BusinessStaff>(),
        BusinessStaff::default()
    );
}

// ---------------------------------------------------------------------------
// Ausweich-Slots (Issue #79)
// ---------------------------------------------------------------------------

const BENCH: ObjectId = ObjectId(90);
const SIT: &str = "test.sit";

/// Bank mit den Slots `a` und `b`: Ein Akteur nimmt einen von beiden.
fn bench_registry(or_slots: &[&str]) -> Registry {
    let mut reg = registry();
    let mut sit = reg.interactions["trash_bin.search"].clone();
    sit.id = SIT.into();
    sit.tags.clear();
    sit.conditions.clear();
    sit.effects.clear();
    sit.per_item = None;
    sit.duration = DurationSpec::Fixed(GameDuration::Minutes(20));
    sit.actors[0].slot = "a".into();
    sit.actors[0].or_slots = or_slots.iter().map(|s| (*s).to_owned()).collect();
    let mut bench = reg.objects["trash_bin"].clone();
    bench.id = "test_bench".into();
    bench.container = None;
    bench.interactions = vec![SIT.into()];
    let mut b = bench.slots[0].clone();
    bench.slots[0].id = "a".into();
    b.id = "b".into();
    b.offset.0 += 1.0;
    bench.slots.push(b);
    reg.interactions.insert(sit.id.clone(), sit);
    reg.objects.insert(bench.id.clone(), bench);
    reg.load_tasks_str(
        r#"
        #![enable(implicit_some)]
        TasksFile(tasks: [ Task(
            id: "test.go_sit",
            inputs: ["at"],
            steps: [ Interact(id: "test.sit", at: "$at") ],
            max_duration: Hours(1),
        ) ])"#,
    )
    .unwrap();
    reg
}

/// Eine Bank auf dem Gehweg, Agent 1 zu Hause, 2 bis 4 an der Bank.
fn bench_world(reg: &Registry) -> (SimWorld, Vec<Entity>) {
    let mut sim = SimWorld::new(3, reg);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let (home, street) = (place(&sim, "apt_1_living"), place(&sim, "street_main"));
    sim.spawn_object(BENCH, "test_bench", street).unwrap();
    let agents = (1..=4)
        .map(|id| {
            let agent = sim.spawn_agent(AgentId(id));
            let at = if id == 1 { home } else { street };
            sim.place_agent(agent, at, crate::KnownPlaces::default());
            agent
        })
        .collect();
    (sim, agents)
}

fn sit_at(sim: &mut SimWorld, agent: Entity, minutes: u64) -> Result<SimTime, InteractionError> {
    let bench = sim.world().resource::<ObjectIndex>().0[&BENCH];
    let ctx = InteractionContext::npc(true, false);
    let ticks = Some(minutes * SimTime::TICKS_PER_MINUTE);
    sim.start_interaction_with_duration(agent, bench, SIT, ctx, ticks)
}

fn go_sit(sim: &mut SimWorld, agent: Entity) -> BeginOutcome {
    let id = sim
        .world()
        .get::<crate::components::Agent>(agent)
        .unwrap()
        .id;
    let access = agent_access(sim.world(), agent);
    let choice = TaskChoice {
        task_id: "test.go_sit".into(),
        bindings: BTreeMap::from([("at".into(), Binding::Place(place(sim, "street_main")))]),
        first_target: None,
    };
    begin_task(sim.world_mut(), id, agent, choice, &access)
}

fn sits_on(sim: &SimWorld, agent: Entity) -> Option<String> {
    let active = sim.world().get::<ActiveInteraction>(agent)?;
    let target = sim.world().get::<CurrentTask>(agent);
    if let Some(target) = target.and_then(|t| t.target.as_ref()) {
        assert_eq!(target.slot, active.slot, "Ziel und Belegung");
    }
    Some(active.slot.clone())
}

/// Wer unterwegs `b` reserviert hat, belegt `b`, auch wenn `a` inzwischen frei
/// ist oder ein anderer es reserviert hat.
#[test]
fn reserved_alternative_slot_is_the_one_taken() {
    let reg = bench_registry(&["b"]);
    for a_is_reserved in [false, true] {
        let (mut sim, agents) = bench_world(&reg);
        sit_at(&mut sim, agents[1], 60).unwrap();
        assert_eq!(sits_on(&sim, agents[1]).as_deref(), Some("a"));
        let begun = go_sit(&mut sim, agents[0]);
        assert!(
            matches!(begun, BeginOutcome::Travelling { .. }),
            "{begun:?}"
        );
        let held = |sim: &SimWorld, slot: &str| {
            let key = SlotKey::new(BENCH, slot).into();
            sim.world().resource::<Reservations>().holder(&key)
        };
        assert_eq!(held(&sim, "b"), Some(AgentId(1)));

        crate::objects::cancel_interaction(sim.world_mut(), AgentId(2), agents[1]);
        if a_is_reserved {
            let far = sim.now() + SimTime::TICKS_PER_HOUR;
            let mut reservations = sim.world_mut().resource_mut::<Reservations>();
            let a = SlotKey::new(BENCH, "a");
            reservations.reserve(AgentId(3), a, far).unwrap();
        }
        let limit = sim.now() + SimTime::TICKS_PER_HOUR;
        while sits_on(&sim, agents[0]).is_none() {
            assert!(sim.now() < limit, "kommt nicht an");
            sim.step();
        }
        assert_eq!(sits_on(&sim, agents[0]).as_deref(), Some("b"));
        assert_eq!(
            held(&sim, "b"),
            None,
            "Reservierung ging in die Belegung über"
        );
        assert_eq!(held(&sim, "a").is_some(), a_is_reserved);
    }
}

/// Der Reihe nach `a`, dann `b`, dann keiner; ein von anderen reservierter Slot
/// zählt als belegt. Ohne `or_slots` bleibt es bei `a`.
#[test]
fn alternative_slots_fill_in_order() {
    let reg = bench_registry(&["b"]);
    let (mut sim, agents) = bench_world(&reg);
    sit_at(&mut sim, agents[1], 30).unwrap();
    assert!(matches!(
        go_sit(&mut sim, agents[2]),
        BeginOutcome::Interacting { .. }
    ));
    let slots = [1, 2].map(|i| sits_on(&sim, agents[i]).unwrap());
    assert_eq!(slots, ["a", "b"]);
    let refused = sit_at(&mut sim, agents[3], 10);
    let taken = InteractionError::SlotOccupied {
        slot: "a".into(),
        by: AgentId(2),
    };
    assert_eq!(refused, Err(taken));

    // Beide belegt: Zum Warten zählt der Slot, der zuerst frei wird.
    let choose = |sim: &SimWorld| {
        let world = sim.world();
        let access = agent_access(world, agents[3]);
        let actor = crate::goods::ActorInWorld::of(world, agents[3], &[]).unwrap();
        let street = place(sim, "street_main");
        let chosen = select_object(
            world,
            AgentId(4),
            street,
            sim.now(),
            street,
            InteractionMatch::Id(SIT),
            &crate::ai::Routes::direct(world.resource::<PlaceIndex>(), &access),
            &|_| false,
            &actor.view(),
        );
        chosen.map(|s| (s.target.slot, s.free_at))
    };
    let ends = |i: usize| {
        sim.world()
            .get::<ActiveInteraction>(agents[i])
            .unwrap()
            .ends_at
    };
    assert!(ends(2) < ends(1));
    assert_eq!(choose(&sim), Some(("b".into(), Some(ends(2) + 1))));

    let (mut sim, agents) = bench_world(&reg);
    let far = sim.now() + SimTime::TICKS_PER_HOUR;
    let mut reservations = sim.world_mut().resource_mut::<Reservations>();
    let a = SlotKey::new(BENCH, "a");
    reservations.reserve(AgentId(4), a, far).unwrap();
    sit_at(&mut sim, agents[1], 10).unwrap();
    assert_eq!(sits_on(&sim, agents[1]).as_deref(), Some("b"));

    let (mut sim, agents) = bench_world(&bench_registry(&[]));
    sit_at(&mut sim, agents[1], 10).unwrap();
    assert!(sit_at(&mut sim, agents[2], 10).is_err());
    assert_eq!(go_sit(&mut sim, agents[2]), BeginOutcome::SlotTaken);
}
