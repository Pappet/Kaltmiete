//! Aufgaben an Gegenständen in der laufenden Simulation (Issue #79): Ziel,
//! Reservierung, Abschluss, Abbruch und Aktionswahl.

use super::*;
use crate::ai::{
    CandidateScore, DecisionOutcome, KnownPlaces, agent_access, begin_candidate_for_test,
    candidates_for_test,
};
use crate::execution::{
    BeginOutcome, CurrentTask, TaskChoice, TaskEvent, TaskEventKind, abort_for_test, begin_task,
    schedule_wake,
};
use crate::goods::ReturnCause;
use crate::maintenance::{WearCatalog, WearSpec};
use crate::objects::ObjectState;
use crate::reservations::RESERVATION_TOLERANCE;
use crate::reservations::tests::{check_invariants, check_reservations, run_checked_by};
use crate::tasks::{Binding, CompensationKind, RegisteredCompensation, TaskPenalties};
use crate::test_support::{aborted, set_needs, spawn_role_agent};
use std::path::Path;

impl Town {
    /// Alle satt und zufrieden, damit niemand etwas anderes tut.
    fn calm() -> Self {
        let mut town = Town::new();
        for (id, _) in AGENTS {
            let entity = town.entities[&id];
            set_needs(&mut town.sim, entity, &[]);
        }
        town
    }

    /// Bäcker `id` (mit Rollen-Ausrüstung) in Haushalt 1, satt und zufrieden.
    fn hire(&mut self, id: u32, at: usize) -> Entity {
        let shop = self.places[SHOP];
        let entity = spawn_role_agent(&mut self.sim, id, "baker", Some(shop), self.places[at]);
        set_needs(&mut self.sim, entity, &[]);
        let world = self.sim.world_mut();
        world
            .entity_mut(entity)
            .insert(HouseholdMember(HouseholdId(1)));
        let mut households = world.resource_mut::<Households>();
        let home = households.0.get_mut(&HouseholdId(1)).unwrap();
        home.members.push(AgentId(id));
        self.entities.insert(id, entity);
        entity
    }

    /// Stellt die Uhr auf `now`; `agent` ist dann satt und zufrieden.
    fn at(&mut self, now: SimTime, agent: u32) {
        self.sim.world_mut().resource_mut::<Clock>().now = now;
        set_needs(&mut self.sim, self.entities[&agent], &[]);
    }

    fn go_to(&mut self, agent: u32, key: &str) {
        let place = place(&self.sim, key);
        let mut world = self.sim.world_mut().entity_mut(self.entities[&agent]);
        world.get_mut::<Location>().unwrap().place = place;
    }

    /// Beginnt `task` ohne Bewertung.
    fn begin(&mut self, agent: u32, task: &str, bindings: &[(&str, Binding)]) -> BeginOutcome {
        let entity = self.entities[&agent];
        let access = agent_access(self.sim.world(), entity);
        let choice = TaskChoice {
            task_id: task.to_owned(),
            bindings: bindings.iter().map(|(n, b)| ((*n).into(), *b)).collect(),
            first_target: None,
        };
        begin_task(
            self.sim.world_mut(),
            AgentId(agent),
            entity,
            choice,
            &access,
        )
    }

    /// Der Ein-Schritt-Task `item.pick_up` für `item`.
    fn pick_up(&mut self, agent: u32, item: ItemId) -> BeginOutcome {
        self.begin(agent, PICK_UP, &[("object", Binding::Item(item))])
    }

    fn task(&self, agent: u32) -> Option<&CurrentTask> {
        self.sim.world().get(self.entities[&agent])
    }

    fn active(&self, agent: u32) -> Option<&ActiveInteraction> {
        self.sim.world().get(self.entities[&agent])
    }

    fn reserved_by(&self, item: ItemId) -> Option<u32> {
        locked_by(self.sim.world(), item).map(|a| a.raw())
    }

    fn penalized(&self, agent: u32) -> bool {
        let penalties = self.sim.world().get::<TaskPenalties>(self.entities[&agent]);
        penalties.is_some_and(|p| !p.0.is_empty())
    }

    /// Ein Tick, danach gelten alle Invarianten.
    fn step(&mut self) -> Vec<TaskEvent> {
        self.sim.step();
        check_invariants(&mut self.sim).unwrap();
        self.assert_sound();
        self.sim.drain_task_events()
    }

    /// Bis `done`, höchstens eine Stunde.
    fn run(&mut self, done: impl Fn(&Town) -> bool) -> Vec<TaskEvent> {
        let limit = self.sim.now() + SimTime::TICKS_PER_HOUR;
        let mut events = self.sim.drain_task_events();
        while !done(self) {
            assert!(self.sim.now() < limit, "endet nicht: {events:?}");
            events.extend(self.step());
        }
        events
    }

    fn finish(&mut self, agent: u32) -> Vec<TaskEvent> {
        let events = self.run(|town| town.task(agent).is_none());
        let own = |e: &TaskEvent| e.agent == AgentId(agent);
        events.into_iter().filter(own).collect()
    }

    fn wake(&mut self, agents: &[u32]) {
        let now = self.sim.now();
        for id in agents {
            let entity = self.entities[id];
            schedule_wake(self.sim.world_mut(), AgentId(*id), entity, now);
        }
    }

    fn pick_up_candidates(&self, agent: u32) -> Vec<CandidateScore> {
        let all = candidates_for_test(self.sim.world(), AgentId(agent));
        all.into_iter().filter(|c| c.task_id == PICK_UP).collect()
    }

    fn last_outcome(&self, agent: u32) -> DecisionOutcome {
        let log = self.sim.decision_log(self.entities[&agent]).unwrap();
        log.entries.back().unwrap().outcome.clone()
    }
}

fn started(events: &[TaskEvent]) -> Vec<(&str, Option<ObjectId>)> {
    events
        .iter()
        .filter(|e| matches!(e.kind, TaskEventKind::StepStarted { .. }))
        .map(|e| (e.interaction_id.as_deref().unwrap(), e.object_id))
        .collect()
}

fn hunger(town: &Town, agent: u32) -> f32 {
    let needs = town
        .sim
        .world()
        .get::<crate::components::Needs>(town.entities[&agent]);
    needs.unwrap().values["hunger"]
}

// ---------------------------------------------------------------------------
// Ablauf
// ---------------------------------------------------------------------------

/// Eine Aufgabe über alle sechs Interaktionen: Dose auf der Straße aufheben,
/// umlagern, austrinken, die leere ablegen und wieder aufheben, etwas anderes
/// wegwerfen, die leere zu Hause in die Kiste legen.
#[test]
fn task_with_all_six_steps() {
    for into in ["test.all_steps", "test.all_steps_home"] {
        let mut town = Town::calm();
        town.go(1, LIVING);
        let can = town.drop("can", Some(household(1)), STREET);
        let apples = town.give(1, "apple", 2, Bag);
        let home = Binding::Place(town.places[LIVING]);
        let before = hunger(&town, 1);
        let bindings = [
            ("can", Binding::Item(can)),
            ("apple", Binding::Item(apples)),
            ("box", Binding::Object(BOX)),
            ("home", home),
        ];
        let outcome = town.begin(1, into, &bindings);
        assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
        assert_eq!(town.reserved_by(can), Some(1));
        let events = town.finish(1);
        assert_eq!(
            started(&events),
            [
                (PICK_UP, None),
                (STOW, None),
                (CONSUME, None),
                (PUT_DOWN, None),
                (PICK_UP, None),
                (DISCARD, None),
                (PUT_INTO, Some(BOX)),
            ]
        );
        assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
        let taken = |e: &TaskEvent| matches!(e.kind, TaskEventKind::GoodsTaken { .. });
        assert!(!events.iter().any(taken));

        assert!(town.items().get(can).is_none());
        let boxed: Vec<_> = town.items().in_object(BOX).map(|(_, i)| i).collect();
        assert_eq!(boxed.len(), 1);
        assert_eq!((boxed[0].good.as_str(), boxed[0].qty), ("empty", 1));
        assert_eq!(boxed[0].owner, Some(household(1)));
        assert_eq!(town.item(apples).qty, 1);
        let street = town.places[STREET];
        let dropped: Vec<_> = town.items().loose_in(street).map(|(_, i)| i).collect();
        assert_eq!(dropped.len(), 1);
        assert_eq!(
            (dropped[0].good.as_str(), &dropped[0].owner),
            ("apple", &None)
        );
        // Die Dose bringt 7, der Abbau in den Minuten danach liegt darunter.
        assert!(hunger(&town, 1) > before + 6.0);
        assert!(town.sim.world().resource::<Reservations>().is_empty());
    }
}

/// Die Schätzung geht dieselben Schritte wie die Ausführung: aus dem
/// Kühlschrank nehmen, umlagern, verzehren, den Rest in einen Behälter der
/// Wohnung legen.
#[test]
fn estimate_follows_the_item() {
    let mut town = Town::calm();
    town.go(1, LIVING);
    let entity = town.entities[&1];
    set_needs(&mut town.sim, entity, &[("hunger", 10.0)]);
    // Ohne Vorrat kein Kandidat.
    let task = "test.eat_from_fridge";
    let world = town.sim.world_mut();
    assert!(begin_candidate_for_test(world, AgentId(1), task).is_none());
    town.create("can", 2, Some(household(1)), in_object(FRIDGE));
    let world = town.sim.world_mut();
    let (c, outcome) = begin_candidate_for_test(world, AgentId(1), task).unwrap();
    assert!(matches!(outcome, DecisionOutcome::Started { .. }));
    assert_eq!((c.object(), c.item), (Some(FRIDGE), None));
    let events = town.finish(1);
    assert_eq!(
        started(&events),
        [
            ("test.take_can", Some(FRIDGE)),
            (STOW, None),
            (CONSUME, None),
            (PUT_INTO, Some(BOX)),
        ]
    );
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert_eq!(town.items().in_object(BOX).count(), 1);

    // Ist die Kiste voll, geht der letzte Schritt nicht: kein Kandidat.
    town.create("empty", 2, Some(household(1)), in_object(BOX));
    set_needs(&mut town.sim, entity, &[("hunger", 10.0)]);
    let all = candidates_for_test(town.sim.world(), AgentId(1));
    assert!(all.iter().all(|c| c.task_id != task));
    let world = town.sim.world_mut();
    let consumed = world.resource::<Items>().in_object(BOX).next().unwrap().0;
    let consume = ItemChange::Consume {
        item: consumed,
        qty: 1,
    };
    world.resource_mut::<Items>().apply(&[consume]).unwrap();
    let all = candidates_for_test(town.sim.world(), AgentId(1));
    assert!(all.iter().any(|c| c.task_id == task));
}

/// Ein Behälter ist kein Slot: Einlegen und Herausnehmen nutzen ihn nicht ab
/// und lösen keinen Ausfall aus.
#[test]
fn container_use_does_not_wear() {
    let mut town = Town::calm();
    let spec = WearSpec {
        per_use_milli: 1_000,
        per_day_milli: 0,
        failure_below_milli: u32::MAX,
        failure_scale: 1,
    };
    let mut wear = town.sim.world_mut().resource_mut::<WearCatalog>();
    wear.0.insert("test_bin".into(), spec);
    let entity = town.sim.world().resource::<ObjectIndex>().0[&BIN];
    let state = |town: &Town| {
        let state = town.sim.world().get::<ObjectState>(entity).unwrap();
        (state.condition_milli, state.flag("broken"))
    };
    let before = state(&town);
    let empty = town.give(1, "empty", 1, Bag);
    let bin = Binding::Object(BIN);
    let bindings = [("item", Binding::Item(empty)), ("bin", bin)];
    town.begin(1, "test.into_bin", &bindings);
    assert_eq!(town.active(1).unwrap().object_id, BIN);
    let events = town.finish(1);
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    let inside = town.items().in_object(BIN).next().unwrap().0;
    assert_eq!(town.item(inside).owner, None);
    town.pick_up(3, inside);
    assert_eq!(town.reserved_by(inside), Some(3));
    assert_eq!(town.active(3).unwrap().object_id, BIN);
    town.finish(3);
    assert_eq!(town.item(inside).owner, Some(household(2)));
    assert_eq!(state(&town), before);
}

// ---------------------------------------------------------------------------
// Konkurrenz
// ---------------------------------------------------------------------------

/// Abnahme #79: Zwei desselben Haushalts wollen im selben Tick denselben
/// Gegenstand heimholen. Die frühere Ankunft gewinnt, bei Gleichstand die
/// kleinere `AgentId`. Wer verliert oder später dazukommt, sieht ihn nicht
/// mehr und bekommt keinen Malus.
#[test]
fn one_loose_item_two_takers() {
    for (first, winner) in [("apt_1_living", 1), ("apt_1_bath", 2)] {
        let loser = 3 - winner;
        let mut town = Town::calm();
        town.sim.set_decision_logging(true);
        town.go_to(1, first);
        town.go_to(2, "apt_1_living");
        let item = town.drop("empty", Some(household(1)), STREET);
        // Zu Hause liegt er nicht auf dem Weg: Beide kennen die Straße.
        let street = town.places[STREET];
        for id in [1, 2] {
            let entity = town.entities[&id];
            let mut known = town.sim.world_mut().get_mut::<KnownPlaces>(entity).unwrap();
            known.remember(street);
            assert_eq!(town.pick_up_candidates(id).len(), 1);
        }
        town.wake(&[1, 2]);
        town.step();
        assert_eq!(town.reserved_by(item), Some(winner));
        assert!(town.task(winner).unwrap().is_travelling());
        assert_eq!(town.last_outcome(loser), DecisionOutcome::SlotTaken);
        assert!(town.task(loser).is_none());
        assert!(town.pick_up_candidates(loser).is_empty());

        // Auch während des Aufhebens bleibt er vergeben.
        town.run(|town| town.active(winner).is_some());
        let ends_at = town.active(winner).unwrap().ends_at;
        let reservations = town.sim.world().resource::<Reservations>();
        let held_until = reservations.of(AgentId(winner)).unwrap().expires_at;
        assert_eq!(held_until, ends_at + RESERVATION_TOLERANCE);
        town.go(loser, STREET);
        assert!(town.pick_up_candidates(loser).is_empty());
        assert_eq!(town.pick_up(loser, item), BeginOutcome::SlotTaken);

        town.finish(winner);
        assert_eq!(town.item(item).location, held(winner, Bag));
        assert_eq!(town.reserved_by(item), None);
        assert!(!town.penalized(1) && !town.penalized(2));
        // Mit dem Aufheben allein ist er noch nicht wieder ein Kandidat.
        assert!(town.pick_up_candidates(loser).is_empty());
    }
}

/// Wer verschiedene Gegenstände holt, steht sich nicht im Weg: Im selben Tick
/// gehen beide los.
#[test]
fn two_loose_items_two_takers() {
    let mut town = Town::calm();
    town.sim.set_decision_logging(true);
    let street = town.places[STREET];
    // Zwei Haushalte, damit jeder nur seinen eigenen wählen kann.
    let items = [(1, 1), (3, 2)].map(|(agent, home)| {
        town.go(agent, LIVING);
        let entity = town.entities[&agent];
        let mut known = town.sim.world_mut().get_mut::<KnownPlaces>(entity).unwrap();
        known.remember(street);
        (agent, town.drop("empty", Some(household(home)), STREET))
    });
    town.wake(&[1, 3]);
    town.step();
    for (agent, item) in items {
        let outcome = town.last_outcome(agent);
        assert!(
            matches!(outcome, DecisionOutcome::Travelling { .. }),
            "{agent}: {outcome:?}"
        );
        assert_eq!(town.reserved_by(item), Some(agent));
    }
    for (agent, item) in items {
        town.run(|town| town.task(agent).is_none());
        assert_eq!(town.item(item).location, held(agent, Bag));
    }
}

/// Herrenloses gehört dem, der zuerst losgeht, auch wenn ein anderer
/// Haushalt früher da wäre. Der Zweite scheitert mit „Gegenstand nicht mehr
/// da“, ohne Malus und ohne dass der Erste etwas merkt; ein Dritter während
/// des Aufhebens ebenso.
#[test]
fn ownerless_item_goes_to_the_first_to_leave() {
    let mut town = Town::calm();
    town.go_to(1, "apt_1_bath");
    town.go(3, LIVING);
    let item = town.drop("empty", None, STREET);
    let first = town.pick_up(1, item);
    assert!(matches!(first, BeginOutcome::Travelling { .. }));

    // Als erster Schritt: Der Task gilt als nicht begonnen.
    assert_eq!(town.pick_up(3, item), BeginOutcome::SlotTaken);
    assert!(town.task(3).is_none());
    // Als späterer Schritt: Abbruch mit dem Grund.
    let home = Binding::Place(town.places[LIVING]);
    let later = [("place", home), ("item", Binding::Item(item))];
    let gone = AbortReason::ItemGone;
    assert_eq!(
        town.begin(3, "test.go_then_pick", &later),
        BeginOutcome::Aborted(gone)
    );
    let events = town.sim.drain_task_events();
    assert_eq!(aborted(&events).unwrap().1, gone);
    assert!(!town.penalized(3));

    town.run(|town| town.active(1).is_some());
    let street = Binding::Place(town.places[STREET]);
    town.go(2, STREET);
    let third = [("place", street), ("item", Binding::Item(item))];
    assert_eq!(
        town.begin(2, "test.go_then_pick", &third),
        BeginOutcome::Aborted(gone)
    );
    assert!(!town.penalized(2));

    let events = town.finish(1);
    assert_eq!(events.last().unwrap().kind, TaskEventKind::Finished);
    assert_eq!(town.item(item).owner, Some(household(1)));
    // Danach trägt ihn jemand: Hinterherlaufen gibt es nicht.
    assert_eq!(
        town.begin(3, "test.go_then_pick", &later),
        BeginOutcome::Aborted(gone)
    );
}

/// Verschwindet der Gegenstand auf dem Weg dorthin oder liegt er inzwischen
/// woanders, bricht das Aufheben bei der Ankunft ab, ohne Malus.
#[test]
fn item_gone_on_arrival_has_no_penalty() {
    for moved in [false, true] {
        let mut town = Town::calm();
        town.go(1, LIVING);
        let item = town.drop("empty", None, STREET);
        town.pick_up(1, item);
        let shop = town.places[SHOP];
        let change = if moved {
            let since = town.sim.now();
            let to = town.drop("empty", None, SHOP);
            let ItemLocation::Loose { pose, .. } = town.item(to).location else {
                unreachable!()
            };
            ItemChange::Move {
                item,
                qty: 1,
                to: ItemLocation::Loose {
                    room: shop,
                    pose,
                    since,
                },
                owner: None,
                status: ItemStatus::Owned,
            }
        } else {
            ItemChange::Consume { item, qty: 1 }
        };
        let mut items = town.sim.world_mut().resource_mut::<Items>();
        items.apply(&[change]).unwrap();
        let events = town.finish(1);
        assert_eq!(aborted(&events).unwrap().1, AbortReason::ItemGone);
        assert!(!town.penalized(1));
        assert!(town.sim.world().resource::<Reservations>().is_empty());
    }
}

/// Dasselbe, wenn er während des Aufhebens verschwindet, etwa mit dem Behälter,
/// in dem er liegt.
#[test]
fn item_gone_while_picking_up_has_no_penalty() {
    let mut town = Town::calm();
    let item = town.create("empty", 1, None, in_object(BIN));
    town.pick_up(1, item);
    assert_eq!(town.reserved_by(item), Some(1));
    let change = ItemChange::Consume { item, qty: 1 };
    let mut items = town.sim.world_mut().resource_mut::<Items>();
    items.apply(&[change]).unwrap();
    let events = town.finish(1);
    assert_eq!(aborted(&events).unwrap().1, AbortReason::ItemGone);
    assert!(!town.penalized(1));
    assert!(town.sim.world().resource::<Reservations>().is_empty());
    assert_eq!(town.items().carried_by(AgentId(1)).count(), 0);
}

/// Ein voller Behälter beim Abschluss: Der Zweite im selben Tick bricht ab
/// und behält seinen Gegenstand. Das hat, anders als `ItemGone`, Malus.
#[test]
fn second_into_a_full_container_keeps_the_item() {
    let mut town = Town::calm();
    town.create("empty", 2, None, in_object(BIN));
    let bin = Binding::Object(BIN);
    let mut items = Vec::new();
    for id in [1, 2] {
        let item = town.give(id, "empty", 1, Bag);
        town.begin(
            id,
            "test.into_bin",
            &[("item", Binding::Item(item)), ("bin", bin)],
        );
        items.push(item);
    }
    let end = town.active(1).unwrap().ends_at;
    let entity = town.entities[&2];
    let mut second = town
        .sim
        .world_mut()
        .get_mut::<ActiveInteraction>(entity)
        .unwrap();
    second.ends_at = end;
    let events = town.run(|town| town.task(1).is_none() && town.task(2).is_none());
    let (_, reason) = aborted(&events).unwrap();
    assert_eq!(reason, AbortReason::ContractFailed);
    assert!(town.penalized(2) && !town.penalized(1));
    assert_eq!(town.item(items[1]).location, held(2, Bag));
    let inside: u32 = town.items().in_object(BIN).map(|(_, i)| i.qty).sum();
    assert_eq!(inside, 3);
}

/// Abnahme #79: Fremdes und Herrenloses ist kein Kandidat, Eigenes schon,
/// außer in der eigenen Wohnung.
#[test]
fn foreign_item_not_takeable_and_no_candidate() {
    let mut town = Town::calm();
    town.drop("empty", Some(household(2)), STREET);
    town.drop("empty", None, STREET);
    town.drop("empty", Some(household(1)), LIVING);
    let theirs = town.items().loose_in(town.places[STREET]).next().unwrap().0;
    for id in [1, 2, 4] {
        assert!(town.pick_up_candidates(id).is_empty(), "{id}");
    }
    assert_eq!(town.pick_up(1, theirs), BeginOutcome::SlotTaken);
    let own = town.pick_up_candidates(3);
    assert_eq!(own.len(), 1);
    assert_eq!((own[0].item, own[0].object()), (Some(theirs), None));
    assert_eq!(own[0].bindings["object"], Binding::Item(theirs));
    assert!(own[0].total > 0.0);

    // Gleich gute Kandidaten stehen nach der ID des Gegenstands.
    let second = town.drop("empty", Some(household(2)), STREET);
    let ids: Vec<_> = town.pick_up_candidates(3).iter().map(|c| c.item).collect();
    assert_eq!(ids, [Some(theirs), Some(second)]);

    // Als Task gestartet, landet er bei Agent 3.
    let world = town.sim.world_mut();
    begin_candidate_for_test(world, AgentId(3), PICK_UP).unwrap();
    town.finish(3);
    assert_eq!(town.item(theirs).location, held(3, Bag));
}

/// Issue #58: Aufheben zählt ohne Aufgabe des Haushalts mit
/// `household.base_urgency` aus `balance.ron`.
#[test]
fn picking_up_counts_with_the_base_urgency() {
    let mut town = Town::calm();
    town.go(1, STREET);
    town.drop("can", Some(household(1)), STREET);
    for base in [0.5, 0.75] {
        let world = town.sim.world_mut();
        let mut rules = world.resource_mut::<crate::household::ChoreRules>();
        rules.balance.base_urgency = base;
        let candidates = town.pick_up_candidates(1);
        let terms = &candidates[0].need_terms;
        let urgencies: Vec<f32> = terms.iter().map(|t| t.urgency).collect();
        assert_eq!(urgencies, [base]);
    }
}

/// Heimholen verlangt Zugang bei der Ankunft: Im geschlossenen Laden bleibt
/// Eigenes liegen, auch für den, der noch darin steht.
#[test]
fn no_candidate_in_a_closed_shop() {
    let mut town = Town::calm();
    town.go(1, SHOP);
    let item = town.drop("empty", Some(household(1)), SHOP);
    // Die Bäckerei hat Mo–Sa von 07:00 bis 18:00 geöffnet.
    for (hour, open) in [(12, true), (20, false)] {
        town.at(SimTime::at(0, hour, 0), 1);
        let found: Vec<_> = town.pick_up_candidates(1).iter().map(|c| c.item).collect();
        let expected = if open { vec![Some(item)] } else { Vec::new() };
        assert_eq!(found, expected, "{hour} Uhr");
    }
}

/// Vor der Schicht holt niemand etwas, das ihn über den Aufbruch hinaus
/// aufhielte: Weg und längstes Aufheben müssen vorher enden.
#[test]
fn no_candidate_shortly_before_the_shift() {
    let mut town = Town::calm();
    let baker = town.hire(5, STREET);
    let world = town.sim.world();
    let plans = world.get::<crate::day_plan::DayPlans>(baker).unwrap();
    let shift = plans.next_shift_start(town.sim.now()).unwrap();
    let route = world
        .resource::<PlaceIndex>()
        .route_ticks(
            town.places[STREET],
            town.places[SHOP],
            &agent_access(world, baker),
        )
        .unwrap();
    let departure = shift.ticks() - route - crate::ai::DUTY_LEAD_TICKS;
    let longest = test_registry().interactions[PICK_UP].duration.max_ticks();
    town.drop("empty", Some(household(1)), STREET);
    for (now, n) in [(departure - longest, 1), (departure - longest + 1, 0)] {
        town.at(SimTime(now), 5);
        assert_eq!(town.pick_up_candidates(5).len(), n, "{now}");
    }
}

/// Die Bewertung rechnet mit der Tasche der Rolle: Mit Ausrüstung passt noch
/// etwas hinein, wenn eine gewöhnliche Tasche voll ist.
#[test]
fn candidates_use_the_bag_of_the_role() {
    let mut town = Town::calm();
    town.hire(5, STREET);
    town.drop("empty", Some(household(1)), STREET);
    for (agent, candidates) in [(1, 0), (5, 1)] {
        for (good, qty, slot) in [
            ("can", 3, Bag),
            ("spare", 1, LeftHand),
            ("spare", 1, RightHand),
        ] {
            town.create(good, qty, Some(household(1)), held(agent, slot));
        }
        assert_eq!(town.pick_up_candidates(agent).len(), candidates, "{agent}");
    }
    town.assert_sound();
}

// ---------------------------------------------------------------------------
// Abbruch
// ---------------------------------------------------------------------------

/// Ein Abbruch lässt nichts fallen und gibt den Gegenstand frei, den der
/// Agent gerade aufhob.
#[test]
fn abort_keeps_carried_items() {
    let mut town = Town::calm();
    let item = town.drop("empty", None, STREET);
    let apple = town.give(1, "apple", 1, Bag);
    town.pick_up(1, item);
    assert_eq!(town.reserved_by(item), Some(1));
    let before = town.items().clone();
    let entity = town.entities[&1];
    let reason = AbortReason::TimeLimit;
    abort_for_test(town.sim.world_mut(), entity, reason);
    assert_eq!(*town.items(), before);
    assert_eq!(town.reserved_by(item), None);
    assert!(town.active(1).is_none());
    // Der Nächste bekommt ihn sofort.
    assert!(matches!(
        town.pick_up(3, item),
        BeginOutcome::Interacting { .. }
    ));
    town.finish(3);

    town.begin(1, PUT_DOWN, &[("object", Binding::Item(apple))]);
    assert_eq!(town.active(1).unwrap().item, Some(apple));
    abort_for_test(town.sim.world_mut(), entity, reason);
    assert_eq!(town.item(apple).location, held(1, Bag));
    town.assert_sound();

    // Wer beim Aufheben verschwindet, sperrt nichts.
    let item = town.drop("empty", None, STREET);
    town.pick_up(2, item);
    assert!(town.sim.despawn_agent(AgentId(2)));
    assert_eq!(town.reserved_by(item), None);
}

/// Umgelagerte unbezahlte Ware geht beim Abbruch genau einmal zurück, aus
/// Tasche und Hand. Aus einem Posten mit mehreren Stück nimmt das Umlagern
/// eines heraus; die Rückgabe gilt dann für beide Teile.
#[test]
fn abort_returns_unpaid_once() {
    // (Stück in der Tasche, Stück in der Hand, umgelagert wird aus der Hand)
    for (bag, hand, from_hand) in [(1, 0, false), (3, 0, false), (2, 1, true)] {
        let mut town = Town::calm();
        let bagged = unpaid(&mut town, 1, "can", bag, Bag);
        let stock = |town: &Town| -> Vec<(ItemId, u32)> {
            let own = town.items().carried_by(AgentId(1));
            own.map(|(id, i)| (id, i.qty)).collect()
        };
        if hand == 1 {
            unpaid(&mut town, 1, "can", 1, RightHand);
        }
        let taken = stock(&town);
        let stowed = if from_hand { taken[1].0 } else { bagged };
        let mut ids = vec![stowed];
        ids.extend(taken.iter().map(|t| t.0).filter(|id| *id != stowed));
        town.begin(1, "test.stow_twice", &[("item", Binding::Item(stowed))]);
        let entity = town.entities[&1];
        let mut task = town.sim.world_mut().get_mut::<CurrentTask>(entity).unwrap();
        let compensation = |id: &ItemId| RegisteredCompensation {
            kind: CompensationKind::ReturnGoods,
            target: Binding::Item(*id),
            step: 0,
            discharged: false,
        };
        task.compensations = ids.iter().map(compensation).collect();
        town.run(|town| town.task(1).unwrap().step == 1);
        let bound = town.task(1).unwrap().bindings().unwrap()["item"];
        let Binding::Item(bound) = bound else {
            panic!("{bound:?}")
        };
        assert_eq!(bound, stowed);
        assert_eq!(
            town.item(bound).qty,
            if from_hand { 1 } else { bag.max(2) - 1 }
        );
        assert_eq!(stock(&town).len(), 1 + usize::from(bag > 1));

        abort_for_test(town.sim.world_mut(), entity, AbortReason::TimeLimit);
        let events = town.sim.drain_task_events();
        let returned: u32 = events
            .iter()
            .map(|e| match &e.kind {
                TaskEventKind::GoodsReturned { qty, cause, .. } => {
                    assert_eq!(*cause, ReturnCause::Aborted(AbortReason::TimeLimit));
                    *qty
                }
                _ => 0,
            })
            .sum();
        assert_eq!(returned, bag + hand);
        assert!(stock(&town).is_empty());
        let inside: u32 = town.items().in_object(FRIDGE).map(|(_, i)| i.qty).sum();
        assert_eq!(inside, bag + hand);
        town.assert_sound();
    }
}

/// Beim Einlegen zu gleicher Ware bleibt die kleinere ID: Binding und offene
/// Rückgabe folgen dem Gegenstand dorthin.
#[test]
fn bindings_follow_a_merged_item() {
    let mut town = Town::calm();
    town.go(1, LIVING);
    let boxed = town.create("empty", 1, Some(household(1)), in_object(BOX));
    let item = town.give(1, "empty", 1, RightHand);
    let apple = town.give(1, "apple", 1, Bag);
    let bindings = [
        ("item", Binding::Item(item)),
        ("box", Binding::Object(BOX)),
        ("other", Binding::Item(apple)),
    ];
    town.begin(1, "test.into_box_then_stow", &bindings);
    let entity = town.entities[&1];
    let mut task = town.sim.world_mut().get_mut::<CurrentTask>(entity).unwrap();
    task.compensations = vec![RegisteredCompensation {
        kind: CompensationKind::ReturnGoods,
        target: Binding::Item(item),
        step: 0,
        discharged: false,
    }];
    town.run(|town| town.task(1).unwrap().step == 1);
    assert!(town.items().get(item).is_none());
    assert_eq!(town.item(boxed).qty, 2);
    let task = town.task(1).unwrap();
    let merged = Binding::Item(boxed);
    assert_eq!(task.bindings().unwrap()["item"], merged);
    assert_eq!(task.bindings().unwrap()["other"], Binding::Item(apple));
    assert_eq!(task.compensations[0].target, merged);
}

// ---------------------------------------------------------------------------
// Determinismus
// ---------------------------------------------------------------------------

/// Reservierung und Aufheben eines Gegenstands gehen in den Hash, je nach
/// Gegenstand verschieden.
#[test]
fn item_reservation_in_hash() {
    let run = |chosen: Option<usize>, from: usize| {
        let mut town = Town::calm();
        town.go(1, from);
        let items = [
            town.drop("empty", None, STREET),
            town.drop("empty", None, STREET),
        ];
        if let Some(i) = chosen {
            town.pick_up(1, items[i]);
            assert_eq!(town.reserved_by(items[i]), Some(1));
        }
        town.sim.state_hash()
    };
    for from in [LIVING, STREET] {
        let hashes = BTreeSet::from([run(None, from), run(Some(0), from), run(Some(1), from)]);
        assert_eq!(hashes.len(), 3);
        assert_eq!(run(Some(1), from), run(Some(1), from));
    }
    // Auch ohne Reservierung zählt, welcher Gegenstand es ist.
    let put_down = |i: usize| {
        let mut town = Town::calm();
        let items = [
            town.give(1, "empty", 1, Bag),
            town.give(1, "apple", 1, RightHand),
        ];
        town.begin(1, PUT_DOWN, &[("object", Binding::Item(items[i]))]);
        assert!(town.sim.world().resource::<Reservations>().is_empty());
        // Nur der Gegenstand unterscheidet die beiden Welten.
        let entity = town.entities[&1];
        let mut world = town.sim.world_mut().entity_mut(entity);
        world.get_mut::<ActiveInteraction>().unwrap().item = Some(items[0]);
        let with_task_only = town.sim.state_hash();
        let mut world = town.sim.world_mut().entity_mut(entity);
        world.get_mut::<ActiveInteraction>().unwrap().item = Some(items[1]);
        (with_task_only, town.sim.state_hash())
    };
    let hashes = [put_down(0), put_down(1)];
    let all: BTreeSet<u64> = hashes.iter().flat_map(|(a, b)| [*a, *b]).collect();
    assert_eq!(all.len(), 4);
    // Nur die Reservierung, ohne Task.
    let mut town = Town::calm();
    let item = town.drop("empty", None, STREET);
    let before = town.sim.state_hash();
    let mut reservations = town.sim.world_mut().resource_mut::<Reservations>();
    reservations.reserve(AgentId(1), item, SimTime(50)).unwrap();
    let reserved = town.sim.state_hash();
    assert_ne!(before, reserved);
    let mut reservations = town.sim.world_mut().resource_mut::<Reservations>();
    reservations.renew(AgentId(1), SimTime(51));
    assert_ne!(reserved, town.sim.state_hash());
}

/// Das ausgelieferte Viertel mit je einem eigenen Gegenstand jedes Haushalts
/// und ebenso vielen herrenlosen an drei Orten, an denen Bewohner
/// vorbeikommen, und an der Haltestelle. Liefert die Zahl der Haushalte.
fn littered_mini() -> (SimWorld, usize) {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(content).unwrap();
    let mut sim = SimWorld::new(9, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let homes = &sim.world().resource::<Households>().0;
    let homes: Vec<HouseholdId> = homes.keys().copied().collect();
    for key in INDOORS.into_iter().chain([TRAM]) {
        let at = place(&sim, key);
        for id in &homes {
            let own = Some(AccountId::Household(*id));
            sim.place_loose_for_test("bread", own, at, SimTime(0));
            sim.place_loose_for_test("snack", None, at, SimTime(0));
        }
    }
    (sim, homes.len())
}

const INDOORS: [&str; 3] = ["kiosk_shop", "bakery_shop", "b_stairs_0"];
const TRAM: &str = "tram_stop";

/// Sechs Tage `mini` mit losen Gegenständen: derselbe Zustand und dieselben
/// Ereignisse mit und ohne Ereignissprung. Eigenes wird heimgeholt, bis die
/// Räumfrist es an Tag 3 herrenlos macht. Die Stadtreinigung räumt nur
/// draußen: an Tag 3 das Herrenlose, an Tag 4 den Rest.
#[test]
fn loose_items_fast_path_matches_full_run() {
    let (mut fast, homes) = littered_mini();
    let (mut full, _) = littered_mini();
    let loose = |sim: &SimWorld, owned: bool, outdoors: bool| {
        let items = sim.world().resource::<Items>();
        let places = if outdoors { &[TRAM][..] } else { &INDOORS };
        let loose = places
            .iter()
            .flat_map(|key| items.loose_in(place(sim, key)))
            // Ohne das Leergut der Laufkundschaft.
            .filter(|(_, i)| ["bread", "snack"].contains(&i.good.as_str()));
        loose.filter(|(_, i)| i.owner.is_some() == owned).count()
    };
    let disposed = |sim: &SimWorld, good: &str| {
        let key = (good.to_owned(), DepartReason::Disposal);
        let departed = &sim.world().resource::<Items>().counters().departed;
        departed.get(&key).copied().unwrap_or(0) as usize
    };
    let mut picked_up = 0;
    // Eigenes, das an Tag 3 herrenlos wurde, draußen.
    let mut given_up_outdoors = 0;
    for day in 1..=6 {
        let target = SimTime::at(day, 0, 0);
        run_checked_by(&mut fast, target, check_reservations).unwrap();
        full.run_until(target, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "bis {target}");
        let events = fast.drain_task_events();
        assert_eq!(events, full.drain_task_events());
        picked_up += events
            .iter()
            .filter(|e| e.task_id == PICK_UP && e.kind == TaskEventKind::Finished)
            .count();
        let count = |owned| [false, true].map(|outdoors| loose(&fast, owned, outdoors));
        let (own, ownerless) = (count(true), count(false));
        // `day` ist Mitternacht vor der Reinigung dieses Tages.
        match day {
            1..=3 => {
                assert_eq!(own[0] + own[1], 4 * homes - picked_up, "bis {target}");
                assert_eq!(ownerless, [3 * homes, homes], "bis {target}");
            }
            4 => {
                given_up_outdoors = ownerless[1];
                assert_eq!(own, [0, 0]);
                assert_eq!(ownerless[0] + ownerless[1], 7 * homes - picked_up);
                assert_eq!(disposed(&fast, "snack"), homes);
                assert_eq!(disposed(&fast, "bread"), 0);
            }
            _ => {
                assert_eq!((own, ownerless[1]), ([0, 0], 0));
                assert_eq!(ownerless[0], 7 * homes - picked_up - given_up_outdoors);
                assert_eq!(disposed(&fast, "snack"), homes);
                assert_eq!(disposed(&fast, "bread"), given_up_outdoors);
            }
        }
    }
    assert!(picked_up > 0);
    assert!(given_up_outdoors > 0);
    assert_eq!(
        world_invariant_violations(fast.world()),
        Vec::<String>::new()
    );
}
