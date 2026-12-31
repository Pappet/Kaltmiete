use super::*;
use crate::ai::DecisionOutcome;
use crate::objects::{ActiveInteraction, ObjectCatalog};
use crate::scheduler::SimLod;
use crate::test_support::*;
use crate::world::SimWorld;
use std::collections::BTreeMap;

/// Hungriger Agent ohne Tagesplan in der Wohnung, die Bäckerei ist bekannt.
/// Montag 07:30, Bäckerei offen: Er macht sich auf den Weg zum Frühstück.
fn hungry_neighbour(seed: u64) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(seed, &registry());
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
        .unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("hunger", 15.0)]);
    (sim, agent)
}

fn location(sim: &SimWorld, agent: Entity) -> PlaceId {
    sim.world().get::<Location>(agent).unwrap().place
}

/// Abnahme #11: Agent geht von der Wohnung zur Bäckerei; die Ankunftszeit
/// entspricht den Kantenkosten.
#[test]
fn walks_from_home_to_bakery_in_edge_cost_time() {
    let (mut sim, agent) = hungry_neighbour(3);
    let living = place(&sim, "apt_1_living");
    let street = place(&sim, "street_main");
    let bakery = place(&sim, "bakery_floor");
    let route = {
        let access = crate::ai::agent_access(sim.world(), agent);
        sim.world()
            .resource::<PlaceIndex>()
            .route(living, bakery, &access)
            .unwrap()
    };
    assert_eq!(route.places, vec![living, street, bakery]);
    let graph_cost = |a, b| {
        let access = crate::ai::agent_access(sim.world(), agent);
        sim.world()
            .resource::<PlaceIndex>()
            .leg_ticks(a, b, &access)
            .unwrap()
    };
    let (leg1, leg2) = (graph_cost(living, street), graph_cost(street, bakery));
    assert_eq!(leg1 + leg2, route.cost_ticks);
    assert!(leg1 > 1 && leg2 > 1);

    let departure = sim.now();
    decide_now(&mut sim, agent);
    let task = sim.world().get::<CurrentTask>(agent).unwrap().clone();
    assert_eq!(task.interaction_id(), Some("test.breakfast"));
    assert_eq!(
        task.phase,
        TaskPhase::Travelling {
            next: street,
            leg_arrival: departure + leg1,
            remaining: vec![bakery],
        }
    );
    assert_eq!(task.expected_end, departure + route.cost_ticks);

    // Kurz vor der ersten Ankunft noch in der Wohnung, danach auf der Straße.
    sim.run_until(departure + leg1, true);
    assert_eq!(location(&sim, agent), living);
    sim.step();
    assert_eq!(location(&sim, agent), street);

    // Ankunft in der Bäckerei genau nach der Summe der Kantenkosten.
    let arrival = departure + route.cost_ticks;
    sim.run_until(arrival, true);
    assert_eq!(location(&sim, agent), street);
    assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
    sim.step();
    assert_eq!(location(&sim, agent), bakery);
    let active = sim.world().get::<ActiveInteraction>(agent).unwrap().clone();
    assert_eq!(active.started_at, arrival);
    assert_eq!(active.interaction_id, "test.breakfast");

    let events: Vec<_> = sim.drain_task_events();
    let kinds: Vec<_> = events.iter().map(|e| (e.at, e.kind.clone())).collect();
    assert_eq!(
        kinds,
        vec![
            (
                departure,
                TaskEventKind::Started {
                    route_ticks: route.cost_ticks
                }
            ),
            // Ein-Schritt-Task: derselbe Weg wie jeder Task (Notiz 0021).
            (
                departure,
                TaskEventKind::StepStarted {
                    route_ticks: route.cost_ticks
                }
            ),
            (
                arrival,
                TaskEventKind::Arrived {
                    ends_at: active.ends_at
                }
            ),
        ]
    );

    // Abschluss: Ereignis, Task weg, Neuwahl im Folgetick.
    let ends_at = active.ends_at;
    sim.run_until(ends_at + 1, true);
    assert!(sim.world().get::<CurrentTask>(agent).is_none());
    let events = sim.drain_task_events();
    assert_eq!(events[0].kind, TaskEventKind::StepFinished);
    assert_eq!(events[1].kind, TaskEventKind::Finished);
    assert_eq!(events[1].at, ends_at);
    let known = sim.world().get::<KnownPlaces>(agent).unwrap();
    assert_eq!(known.recent.last(), Some(&bakery));
}

/// Abnahme #11: Eine verschlossene Tür führt zu Abbruch und Neuwahl statt
/// Steckenbleiben.
#[test]
fn locked_door_aborts_and_redecides() {
    let (mut sim, agent) = hungry_neighbour(5);
    let street = place(&sim, "street_main");
    let bakery = place(&sim, "bakery_floor");
    decide_now(&mut sim, agent);
    let TaskPhase::Travelling { leg_arrival, .. } =
        sim.world().get::<CurrentTask>(agent).unwrap().phase
    else {
        panic!("Agent muss unterwegs sein");
    };
    // Auf der Straße angekommen, dann schließt jemand die Bäckerei ab.
    sim.run_until(leg_arrival + 1, true);
    assert_eq!(location(&sim, agent), street);
    sim.set_place_locked(bakery, true);

    let before = sim.decision_log(agent).unwrap().entries.len();
    sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);

    let events = sim.drain_task_events();
    let aborted = events
        .iter()
        .find(|e| e.kind == TaskEventKind::Aborted(AbortReason::Unreachable))
        .expect("Abbruch „Ziel unerreichbar“");
    assert_eq!(AbortReason::Unreachable.as_str(), "Ziel unerreichbar");
    assert_eq!(aborted.interaction_id.as_deref(), Some("test.breakfast"));
    // Nicht hineingekommen: Der Agent steht weiter auf der Straße …
    assert_eq!(location(&sim, agent), street);
    // … und hat neu gewählt, ohne die gesperrte Bäckerei erneut anzusteuern.
    let log = sim.decision_log(agent).unwrap();
    let after: Vec<_> = log.entries.iter().skip(before).collect();
    assert_eq!(after[0].trigger, DecisionTrigger::TaskAborted);
    assert_eq!(after[0].at, aborted.at + 1);
    assert!(
        after
            .iter()
            .all(|d| d.candidates.iter().all(|c| c.place != bakery)),
        "{after:#?}"
    );
    assert!(
        after.len() <= 7,
        "{} Entscheidungen in einer Stunde",
        after.len()
    );
    assert!(
        sim.world()
            .get::<CurrentTask>(agent)
            .is_none_or(|t| t.place != bakery)
    );
    // Nicht stecken geblieben: Es gibt eine nächste Weckung in der Zukunft.
    assert!(sim.world().get::<SimLod>(agent).unwrap().next_wake >= sim.now());

    // Vor Abfahrt gesperrt: Die Bäckerei ist gar kein Kandidat.
    let (mut sim, agent) = hungry_neighbour(5);
    sim.set_place_locked(bakery, true);
    decide_now(&mut sim, agent);
    let decision = sim.decision_log(agent).unwrap().latest().unwrap();
    assert!(decision.candidates.is_empty());
    assert_eq!(decision.outcome, DecisionOutcome::Idle);
}

/// Abnahme #11 (Szenario-Erwartung): Kein Agent verbringt mehr als eine
/// Spielstunde im selben Task, ohne dass der Task das erlaubt (Weg plus
/// längste Dauer der Interaktion).
#[test]
fn no_task_runs_longer_than_it_allows() {
    let mut sim = busy_world(31, false);
    let catalog = sim.world().resource::<ObjectCatalog>().clone();
    // Ein Gang in der Freizeit (Issue #246) hat nur den Weg.
    let allowed = |interaction: Option<&str>, route_ticks: u64| {
        let max = interaction.map_or(0, |i| catalog.interactions[i].duration.max_ticks());
        (route_ticks + max).max(SimTime::TICKS_PER_HOUR)
    };
    let mut open: BTreeMap<AgentId, (SimTime, u64)> = BTreeMap::new();
    let (mut finished, mut travelled) = (0, 0);
    let end = SimTime::at(1, 12, 0);
    let mut t = sim.now();
    while t < end {
        t = (t + SimTime::TICKS_PER_HOUR).min(end);
        sim.run_until(t, true);
        for e in sim.drain_task_events() {
            match e.kind {
                TaskEventKind::Started { route_ticks } => {
                    if route_ticks > 0 {
                        travelled += 1;
                    }
                    assert!(open.insert(e.agent, (e.at, route_ticks)).is_none(), "{e:?}");
                }
                TaskEventKind::Arrived { .. }
                | TaskEventKind::StepStarted { .. }
                | TaskEventKind::StepFinished
                | TaskEventKind::CompensationRan { .. }
                | TaskEventKind::QueueJoined { .. }
                | TaskEventKind::QueueLeft { .. }
                | TaskEventKind::InterruptedBy { .. }
                | TaskEventKind::AwaitingPartners { .. }
                | TaskEventKind::GoodsTaken { .. }
                | TaskEventKind::GoodsPaid { .. }
                | TaskEventKind::GoodsReturned { .. } => {}
                TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
                    let (start, route) = open.remove(&e.agent).expect("Start fehlt");
                    let took = e.at - start;
                    assert!(
                        took <= allowed(e.interaction_id.as_deref(), route),
                        "{e:?} dauerte {took} Ticks"
                    );
                    finished += 1;
                }
            }
        }
    }
    // Laufende Tasks am Ende ebenfalls im Rahmen.
    let mut q = sim
        .world_mut()
        .query::<(&crate::components::Agent, &CurrentTask)>();
    for (agent, task) in q.iter(sim.world()) {
        assert!(
            sim.now() - task.started_at <= allowed(task.interaction_id(), task.planned_route_ticks),
            "{:?}: {task:?}",
            agent.id
        );
    }
    assert!(
        finished > 20 && travelled > 0,
        "{finished} beendet, {travelled} mit Weg"
    );
}

/// Reisen mit Ereignissprung: Hash und Ereignisfolge identisch zum vollen Lauf,
/// Prüfpunkte direkt nach den Ankünften.
#[test]
fn travel_with_fast_path_matches_full_run() {
    let run = |fast: bool| {
        let (mut sim, agent) = hungry_neighbour(8);
        decide_now(&mut sim, agent);
        let task = sim.world().get::<CurrentTask>(agent).unwrap().clone();
        let TaskPhase::Travelling { leg_arrival, .. } = task.phase else {
            panic!("unterwegs erwartet");
        };
        let checkpoints = [
            leg_arrival + 1,
            task.expected_end + 1,
            task.expected_end + SimTime::TICKS_PER_HOUR,
        ];
        let hashes: Vec<u64> = checkpoints
            .iter()
            .map(|&t| {
                sim.run_until(t, fast);
                sim.state_hash()
            })
            .collect();
        (hashes, sim.drain_task_events())
    };
    let (full_hashes, full_events) = run(false);
    let (fast_hashes, fast_events) = run(true);
    assert_eq!(full_hashes, fast_hashes);
    assert_eq!(full_events, fast_events);
    assert!(full_events.len() >= 3, "{full_events:?}");
}

/// Zwei Wege von der Wohnung zum Laden: über die Vorderstraße oder den Hof.
const TWO_WAYS: &str = r#"
DistrictDef(
    id: "two_ways",
    name: "Zwei Wege",
    buildings: [
        BuildingDef(
            id: "house",
            name: "Haus",
            address: "Weg 1",
            owner: "owner",
            floors: 1,
            units: [
                UnitDef(id: "flat", kind: Apartment, name: "Wohnung", rooms: [
                    RoomDef(id: "flat_room", kind: "living", floor: 0,
                        rect: GridRect(x: 0, y: 0, w: 8, h: 8), access: HouseholdOnly, capacity: 2),
                ]),
                UnitDef(id: "shop", kind: Shop, name: "Laden", rooms: [
                    RoomDef(id: "shop_room", kind: "shop_floor", floor: 0,
                        rect: GridRect(x: 30, y: 0, w: 8, h: 8), access: Public, capacity: 5),
                ]),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(id: "front_street", kind: Street, rect: GridRect(x: 0, y: 8, w: 38, h: 4)),
        OutdoorZoneDef(id: "back_yard", kind: Street, rect: GridRect(x: 0, y: -10, w: 38, h: 10)),
    ],
    portals: [
        PortalDef(a: "flat_room", b: "front_street", kind: Door(lockable: true), position: Some((2.0, 4.0))),
        PortalDef(a: "front_street", b: "shop_room", kind: Door(lockable: true), position: Some((17.0, 4.0))),
        PortalDef(a: "flat_room", b: "back_yard", kind: Door(lockable: true), position: Some((2.0, -3.0))),
        PortalDef(a: "back_yard", b: "shop_room", kind: Door(lockable: true), position: Some((17.0, -3.0))),
    ],
)
"#;

/// Gesperrter Ort auf dem Weg: Der Agent nimmt den Umweg; Ankunft und
/// erwartetes Ende folgen den tatsächlich gegangenen Kanten.
#[test]
fn locked_place_on_the_way_leads_to_detour() {
    let mut reg = registry();
    reg.load_district_str(TWO_WAYS).unwrap();
    let mut sim = SimWorld::new(12, &reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let flat = place(&sim, "flat_room");
    let shop = place(&sim, "shop_room");
    sim.spawn_object(ObjectId(1), "kiosk_counter", shop)
        .unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    sim.place_agent(
        agent,
        flat,
        KnownPlaces {
            home: Some(flat),
            recent: vec![shop],
            permanent: Vec::new(),
        },
    );
    set_needs(&mut sim, agent, &[("hunger", 10.0)]);

    let departure = sim.now();
    decide_now(&mut sim, agent);
    let task = sim.world().get::<CurrentTask>(agent).unwrap().clone();
    let TaskPhase::Travelling {
        next: first,
        leg_arrival,
        ..
    } = task.phase
    else {
        panic!("unterwegs erwartet: {task:?}");
    };
    let access = crate::ai::agent_access(sim.world(), agent);
    let other = [place(&sim, "front_street"), place(&sim, "back_yard")]
        .into_iter()
        .find(|&p| p != first)
        .unwrap();
    let leg = |a, b| {
        sim.world()
            .resource::<PlaceIndex>()
            .leg_ticks(a, b, &access)
            .unwrap()
    };
    let detour_end = leg_arrival + leg(flat, other) + leg(other, shop);

    // Der erste Ort wird gesperrt, bevor der Agent ihn erreicht.
    sim.set_place_locked(first, true);
    sim.run_until(leg_arrival + 1, true);
    assert_eq!(location(&sim, agent), flat, "nicht hineingekommen");
    let task = sim.world().get::<CurrentTask>(agent).unwrap().clone();
    assert!(
        matches!(task.phase, TaskPhase::Travelling { next, .. } if next == other),
        "{task:?}"
    );
    assert_eq!(task.expected_end, detour_end);
    assert_eq!(task.planned_route_ticks, detour_end - departure);
    // Die Reservierung folgt dem Umweg.
    let reservation = sim
        .world()
        .resource::<crate::reservations::Reservations>()
        .of(AgentId(1))
        .unwrap()
        .clone();
    assert_eq!(reservation.eta, detour_end);

    sim.run_until(detour_end + 1, true);
    assert_eq!(location(&sim, agent), shop);
    let active = sim.world().get::<ActiveInteraction>(agent).unwrap();
    assert_eq!(active.started_at, detour_end);
    assert!(
        sim.drain_task_events()
            .iter()
            .all(|e| !matches!(e.kind, TaskEventKind::Aborted(_)))
    );
}

/// Zwei Agenten wählen im selben Tick denselben Slot mit gleicher Ankunft:
/// Die kleinere `AgentId` reserviert ihn, der andere verliert schon bei der
/// Wahl (nicht erst bei Ankunft) und wählt im Folgetick ohne diesen Slot neu.
#[test]
fn same_slot_same_arrival_goes_to_the_smaller_id_at_decision_time() {
    let (mut sim, first) = hungry_neighbour(14);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    let second = sim.spawn_agent(AgentId(2));
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(second, living, known);
    set_needs(&mut sim, second, &[("hunger", 15.0)]);
    let now = sim.now();
    for (id, e) in [(AgentId(1), first), (AgentId(2), second)] {
        sim.world_mut().get_mut::<SimLod>(e).unwrap().next_wake = now;
        sim.world_mut()
            .resource_mut::<crate::scheduler::WakeQueue>()
            .schedule(id, now);
    }
    sim.step();
    let task = sim.world().get::<CurrentTask>(first).unwrap().clone();
    assert!(task.is_travelling());
    let key: crate::reservations::ReservationKey = crate::reservations::SlotKey::new(
        task.object_id().unwrap(),
        task.slot().unwrap().to_owned(),
    )
    .into();
    let reservations = sim.world().resource::<crate::reservations::Reservations>();
    assert_eq!(reservations.holder(&key), Some(AgentId(1)));
    assert!(sim.world().get::<CurrentTask>(second).is_none());
    let lost = sim.decision_log(second).unwrap().latest().unwrap();
    assert_eq!(lost.outcome, DecisionOutcome::SlotTaken);
    assert_eq!(lost.next_wake, now + 1);

    // Im Folgetick ist der reservierte Slot kein Kandidat mehr.
    sim.step();
    let retry = sim.decision_log(second).unwrap().latest().unwrap();
    assert_eq!(retry.at, now + 1);
    assert_eq!(retry.trigger, DecisionTrigger::SlotTaken);
    assert!(
        retry
            .candidates
            .iter()
            .all(|c| Some(c.object_id) != task.object_id() || Some(c.slot.as_str()) != task.slot()),
        "{retry:?}"
    );

    let arrival = task.expected_end;
    sim.run_until(arrival + 2, true);
    assert!(sim.world().get::<ActiveInteraction>(first).is_some());
    let events = sim.drain_task_events();
    assert!(
        events
            .iter()
            .all(|e| !matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:?}"
    );
}

/// Wer im aktuellen Raum eine Interaktion beginnt, merkt sich den Ort genauso
/// wie nach einer Reise.
#[test]
fn starting_in_the_current_room_remembers_the_place() {
    let mut sim = SimWorld::new(21, &registry());
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let bakery = place(&sim, "bakery_floor");
    sim.spawn_object(ObjectId(1), "bakery_counter", bakery)
        .unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    assert!(!known.recent.contains(&bakery));
    sim.place_agent(agent, bakery, known);
    set_needs(&mut sim, agent, &[("hunger", 15.0)]);

    decide_now(&mut sim, agent);
    let task = sim.world().get::<CurrentTask>(agent).unwrap();
    assert!(
        matches!(task.phase, TaskPhase::Interacting { .. }),
        "{task:?}"
    );
    let known = sim.world().get::<KnownPlaces>(agent).unwrap();
    assert_eq!(known.recent.last(), Some(&bakery));
}

/// Beide Durchgangsorte zum Laden sind geschlossen (Öffnungszeiten, keine
/// Sperre). Die Bewertung sieht das nicht (bekannte Einschränkung, ADR 0008);
/// die Reise darf aber nicht zwischen beiden pendeln, sondern bricht nach dem
/// zweiten blockierten Ort mit „Ziel unerreichbar“ ab.
#[test]
fn two_closed_passages_abort_instead_of_ping_pong() {
    let closed = TWO_WAYS.replace(
        "kind: Street, rect",
        "kind: Street, opening_hours: Some(OpeningHours(open_minute: 1200, close_minute: 1260)), rect",
    );
    assert_ne!(closed, TWO_WAYS);
    let mut reg = registry();
    reg.load_district_str(&closed).unwrap();
    let mut sim = SimWorld::new(12, &reg);
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let flat = place(&sim, "flat_room");
    let shop = place(&sim, "shop_room");
    sim.spawn_object(ObjectId(1), "kiosk_counter", shop)
        .unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    sim.place_agent(
        agent,
        flat,
        KnownPlaces {
            home: Some(flat),
            recent: vec![shop],
            permanent: Vec::new(),
        },
    );
    set_needs(&mut sim, agent, &[("hunger", 10.0)]);

    decide_now(&mut sim, agent);
    let task = sim.world().get::<CurrentTask>(agent).unwrap().clone();
    let TaskPhase::Travelling {
        next: first,
        leg_arrival,
        ..
    } = task.phase
    else {
        panic!("unterwegs erwartet: {task:?}");
    };
    let other = [place(&sim, "front_street"), place(&sim, "back_yard")]
        .into_iter()
        .find(|&p| p != first)
        .unwrap();
    let access = crate::ai::agent_access(sim.world(), agent);
    let back_leg = sim
        .world()
        .resource::<PlaceIndex>()
        .leg_ticks(flat, other, &access)
        .unwrap();
    let second_block = leg_arrival + back_leg.max(1);
    sim.drain_task_events();

    sim.run_until(second_block + 1, true);
    assert_eq!(location(&sim, agent), flat, "nie hineingekommen");
    let events = sim.drain_task_events();
    let aborts: Vec<_> = events
        .iter()
        .filter(|e| e.agent == AgentId(1) && matches!(e.kind, TaskEventKind::Aborted(_)))
        .collect();
    assert_eq!(aborts.len(), 1, "{events:?}");
    assert_eq!(aborts[0].at, second_block);
    assert_eq!(
        aborts[0].kind,
        TaskEventKind::Aborted(AbortReason::Unreachable)
    );
}

/// Malus-Regel (Entwurf #48, Abschnitt 4.4): Tabelle aller Abbruchgründe über
/// alle Phasen, mit beiden Fällen von `PartnerMissing`.
#[test]
fn abort_penalty_depends_on_reason_and_phase() {
    let t = SimTime(100);
    let phases = [
        TaskPhase::Travelling {
            next: PlaceId(1),
            leg_arrival: t,
            remaining: Vec::new(),
        },
        TaskPhase::Interacting { ends_at: t },
        TaskPhase::Waiting { until: t },
        TaskPhase::AwaitingPartners { until: t },
        TaskPhase::Queued {
            queue: ObjectId(1),
            until: t,
        },
    ];
    let always = [
        AbortReason::Unreachable,
        AbortReason::SlotTaken,
        AbortReason::ContractFailed,
        AbortReason::ReservationExpired,
        AbortReason::TimeLimit,
        AbortReason::ObjectBroken,
        AbortReason::Impatience,
    ];
    for phase in &phases {
        for reason in always {
            assert!(reason.penalizes(phase), "{reason:?} in {phase:?}");
        }
        // Unterbrechung: nie ein Malus, „Weitermachen“ bleibt wählbar.
        assert!(!AbortReason::Interrupted.penalizes(phase), "{phase:?}");
        // Mitakteur fehlt: Malus nur bei abgelaufener eigener Wartefrist,
        // nicht wenn ein Partner die laufende Interaktion abbricht.
        assert_eq!(
            AbortReason::PartnerMissing.penalizes(phase),
            matches!(phase, TaskPhase::AwaitingPartners { .. }),
            "{phase:?}"
        );
    }
    // Lesbare Gründe für Report und Monitor.
    assert_eq!(AbortReason::Interrupted.as_str(), "Unterbrochen");
    assert_eq!(AbortReason::Impatience.as_str(), "Ungeduld");
    assert_eq!(AbortReason::PartnerMissing.as_str(), "Mitakteur fehlt");
}
