//! Bausteine für das Trinken unterwegs in der laufenden Simulation
//! (Issue #79): `FrontOf`, `CarriedGoods`, `MoneyAtLeast`, `WeightedOf`.

use super::*;
use crate::ai::{
    CandidateScore, KnownPlaces, agent_access, begin_candidate_for_test, candidates_for_test,
};
use crate::events::{CallKey, Interrupted, start_bindings};
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, TaskChoice, TaskEvent, abort_for_test, begin_task,
};
use crate::goods::empties::{Buyer, EmptiesEventKind, EmptiesFate};
use crate::tasks::Binding;
use crate::test_support::{aborted, debit, set_needs};
use city_content::{ChoiceWeight, DEPOSIT_TAG};

const WEIGHTED: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.drink",
            bind_at_start: { "can": CarriedGoods("can"), "front": FrontOf("bakery") },
            conditions: [ MoneyAtLeast(800) ],
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                GoTo("$front"),
                Interact(id: "item.consume", at: "$can", bind: "rest"),
                WeightedOf(rule: "empties", steps: [
                    Interact(id: "item.put_into", at: "$front", item: "$rest"),
                    Interact(id: "item.put_down", at: "$rest"),
                    Interact(id: "item.discard", at: "$rest"),
                    GoTo("$front"),
                ]),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.drink_or_apple",
            bind_at_start: { "home": Home, "apple": CarriedGoods("apple") },
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                GoTo("$home"),
                FirstOf([ SubTask(task: "test.drink"), Interact(id: "item.consume", at: "$apple") ]),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.take_then_drink",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "test.take_can", at: "$home", bind: "taken"),
                SubTask(task: "test.drink"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.no_way",
            inputs: ["bin", "item"],
            steps: [
                WeightedOf(rule: "test.pair", steps: [
                    Interact(id: "item.put_into", at: "$bin", item: "$item"),
                    Interact(id: "item.put_into", at: "$bin", item: "$item"),
                ]),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

/// Reihenfolge der Alternativen von `test.drink`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Left {
    Bin,
    Beside,
    Lying,
    Kept,
}

/// Mit `rows` als Regel `empties`, sonst mit der ausgelieferten.
fn weighted_registry(rows: Option<[ChoiceWeight; 4]>) -> Registry {
    let mut reg = build_registry();
    let empty = reg.goods.get_mut("empty").unwrap();
    empty.tags.push(DEPOSIT_TAG.into());
    empty.deposit = Money::from_cents(25);
    let pair = vec![ChoiceWeight::default(); 2];
    reg.balance.choices.insert("test.pair".into(), pair);
    if let Some(rows) = rows {
        reg.balance.choices.insert("empties".into(), rows.to_vec());
    }
    reg.load_tasks_str(WEIGHTED).unwrap();
    reg
}

/// Agent 1 hungrig auf der Straße vor der offenen Bäckerei.
fn town(seed: u64, rows: Option<[ChoiceWeight; 4]>) -> Town {
    town_with(&weighted_registry(rows), seed)
}

fn town_with(reg: &Registry, seed: u64) -> Town {
    let mut town = Town::with(reg, seed);
    town.sim.world_mut().resource_mut::<Clock>().now = SimTime::at(0, 9, 0);
    let bakery = town.places[SHOP];
    let mut first = town.sim.world_mut().entity_mut(town.entities[&1]);
    first.get_mut::<KnownPlaces>().unwrap().remember(bakery);
    for (id, _) in AGENTS {
        let hunger: &[(&str, f32)] = if id == 1 { &[("hunger", 15.0)] } else { &[] };
        let entity = town.entities[&id];
        set_needs(&mut town.sim, entity, hunger);
    }
    town
}

fn base(base: f32) -> ChoiceWeight {
    ChoiceWeight {
        base,
        ..ChoiceWeight::default()
    }
}

impl Town {
    fn candidate(&self, task: &str) -> Option<CandidateScore> {
        let all = candidates_for_test(self.sim.world(), AgentId(1));
        all.into_iter().find(|c| c.task_id == task)
    }

    fn begin_best(&mut self, task: &str) {
        begin_candidate_for_test(self.sim.world_mut(), AgentId(1), task).unwrap();
    }

    /// Bis zum Ende der Aufgabe von Agent 1; liefert die Ereignisse.
    fn until_done(&mut self) -> Vec<TaskEvent> {
        let entity = self.entities[&1];
        let limit = self.sim.now() + SimTime::TICKS_PER_HOUR;
        while self.sim.world().get::<CurrentTask>(entity).is_some() {
            assert!(self.sim.now() < limit, "endet nicht");
            self.sim.step();
        }
        self.assert_sound();
        self.sim.drain_task_events()
    }

    /// Trinkt eine Dose und liefert, wo das neue Leergut ist. Die Ereignisse für
    /// den Report nennen dasselbe.
    fn drink(&mut self) -> Left {
        self.sim.drain_empties_events();
        self.begin_best("test.drink");
        let events = self.until_done();
        assert_eq!(aborted(&events), None, "{events:?}");
        let empties = self.items().iter().filter(|(_, i)| i.good == "empty");
        let (_, rest) = empties.max_by_key(|(id, _)| *id).unwrap();
        let left = match (rest.location, &rest.owner) {
            (ItemLocation::InObject { object }, _) if object == BIN => Left::Bin,
            (ItemLocation::Loose { .. }, Some(_)) => Left::Beside,
            (ItemLocation::Loose { .. }, None) => Left::Lying,
            (ItemLocation::Carried { .. }, _) => Left::Kept,
            other => panic!("{other:?}"),
        };
        let new = EmptiesEventKind::New {
            good: "empty".into(),
            place: self.places[STREET],
            buyer: Buyer::Resident,
        };
        let fate = match left {
            Left::Bin => EmptiesFate::Bin,
            Left::Beside => EmptiesFate::Beside,
            Left::Lying => EmptiesFate::Left,
            Left::Kept => EmptiesFate::Kept,
        };
        let events = self.sim.drain_empties_events();
        let kinds: Vec<_> = events.into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [new, EmptiesEventKind::Fate(fate)]);
        left
    }
}

/// `CarriedGoods` nimmt den eigenen Posten mit der kleinsten ID, `FrontOf`
/// die Straße vor dem Laden; Schätzung und Ausführung sind gleich.
#[test]
fn front_and_carried_goods_are_bound() {
    let mut town = town(7, None);
    town.create("can", 1, Some(household(2)), held(1, LeftHand));
    assert!(town.candidate("test.drink").is_none(), "fremde Dose");
    let first = town.give(1, "can", 1, Bag);
    let second = town.give(1, "can", 1, RightHand);
    town.go(1, LIVING);
    let c = town.candidate("test.drink").unwrap();
    let expected = [
        ("can", Binding::Item(first)),
        ("front", Binding::Place(town.places[STREET])),
    ];
    let expected = expected.map(|(n, b)| (n.to_owned(), b));
    assert_eq!(c.bindings, BTreeMap::from(expected));
    town.drink();
    assert!(town.items().get(first).is_none(), "getrunken");
    assert!(town.items().get(second).is_some());
}

/// Ohne genug Geld kein Kandidat. Im Untertask entscheiden Schätzung und
/// Ausführung gleich: Unter dem Betrag gilt die zweite Alternative.
#[test]
fn money_at_least_gates_task_and_subtask() {
    for (spent, drinks) in [(200, true), (201, false)] {
        let mut town = town(7, None);
        let can = town.give(1, "can", 1, Bag);
        let apple = town.give(1, "apple", 1, Bag);
        debit(&mut town.sim, &household(1), Money::from_cents(spent));
        assert_eq!(town.candidate("test.drink").is_some(), drinks);
        town.begin_best("test.drink_or_apple");
        let events = town.until_done();
        assert_eq!(aborted(&events), None, "{events:?}");
        assert_eq!(town.items().get(can).is_none(), drinks);
        assert_eq!(town.items().get(apple).is_none(), !drinks);
    }
}

/// `CarriedGoods` im Untertask findet die Ware, die ein früherer Schritt erst
/// nimmt, in der Schätzung wie in der Ausführung.
#[test]
fn subtask_binds_goods_taken_before() {
    let mut town = town(7, None);
    town.create(
        "can",
        1,
        Some(household(1)),
        ItemLocation::InObject { object: FRIDGE },
    );
    town.go(1, LIVING);
    assert!(
        town.candidate("test.drink").is_none(),
        "nichts in der Tasche"
    );
    town.begin_best("test.take_then_drink");
    let events = town.until_done();
    assert_eq!(aborted(&events), None, "{events:?}");
    assert!(town.items().iter().all(|(_, i)| i.good != "can"));
}

/// Gleicher Seed, gleiche Wahl und gleicher Hash; über viele Seeds kommt jede
/// Alternative vor.
#[test]
fn choice_is_deterministic_and_varied() {
    let reg = weighted_registry(None);
    let run = |seed| {
        let mut town = town_with(&reg, seed);
        town.give(1, "can", 1, Bag);
        let left = town.drink();
        (left, town.sim.state_hash())
    };
    let mut seen = BTreeSet::new();
    for seed in 0..40 {
        let (left, hash) = run(seed);
        assert_eq!(run(seed), (left, hash));
        seen.insert(left);
    }
    assert_eq!(seen.len(), 4, "{seen:?}");
}

/// Über der Volumengrenze (das neue Stück zählt mit) hat „behalten“ das
/// Gewicht 0.
#[test]
fn empties_volume_limits_keeping() {
    let keep = ChoiceWeight {
        max_empties_volume: Some(4),
        ..base(40.0)
    };
    let after = |second: ChoiceWeight, carried: u32, owner: u32| {
        let rows = [base(0.0), second, base(0.0), keep];
        let mut town = town(7, Some(rows));
        town.create("empty", carried, Some(household(owner)), held(1, Bag));
        town.give(1, "can", 1, RightHand);
        town.drink()
    };
    // Bis zur Grenze gewinnt „behalten“ fast sicher, darüber nie.
    assert_eq!(after(base(0.001), 3, 1), Left::Kept);
    assert_eq!(after(base(0.001), 4, 1), Left::Beside);
    // Fremdes Leergut zählt nicht; ist alles 0, bleibt die letzte Alternative.
    assert_eq!(after(base(0.001), 4, 2), Left::Kept);
    assert_eq!(after(base(0.0), 4, 1), Left::Kept);
}

/// Der volle Mülleimer ist nicht ausführbar; gewählt wird unter den übrigen,
/// ohne Gewicht die letzte.
#[test]
fn only_startable_alternatives_count() {
    let rows = [base(1.0), base(0.0), base(0.0), base(0.0)];
    for (full, expected) in [(false, Left::Bin), (true, Left::Kept)] {
        let mut town = town(7, Some(rows));
        if full {
            town.create("apple", 3, None, ItemLocation::InObject { object: BIN });
        }
        town.give(1, "can", 1, Bag);
        assert_eq!(town.drink(), expected);
    }
}

/// Ist keine Alternative ausführbar, beginnt der Task nicht.
#[test]
fn no_startable_alternative_fails_the_contract() {
    let mut town = town(7, None);
    let apple = town.give(1, "apple", 1, Bag);
    let begin = |town: &mut Town, bin| {
        let entity = town.entities[&1];
        let access = agent_access(town.sim.world(), entity);
        let choice = TaskChoice {
            task_id: "test.no_way".into(),
            bindings: BTreeMap::from([
                ("bin".into(), Binding::Object(bin)),
                ("item".into(), Binding::Item(apple)),
            ]),
            first_target: None,
        };
        begin_task(town.sim.world_mut(), AgentId(1), entity, choice, &access)
    };
    // Die Kiste nimmt keine Äpfel, der Mülleimer schon.
    let refused = begin(&mut town, BOX);
    assert!(matches!(refused, BeginOutcome::SlotTaken), "{refused:?}");
    let taken = begin(&mut town, BIN);
    assert!(
        matches!(taken, BeginOutcome::Interacting { .. }),
        "{taken:?}"
    );
}

/// Die gezogene Alternative steht im Rahmen: Andere Gewichte ändern sie nicht
/// mehr, und sie übersteht das Laden.
#[test]
fn choice_is_kept_in_the_frame() {
    let reg = weighted_registry(Some([base(0.0), base(1.0), base(0.0), base(0.0)]));
    let mut sim = SimWorld::new(7, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    sim.run_until(SimTime::at(0, 9, 0), true);
    let entity_of = |sim: &SimWorld, id| sim.world().resource::<AgentIndex>().0[&id];
    let world = sim.world_mut();
    // Wer gerade in einem Raum mit Grundriss ist: Draußen vor dem Viertel
    // lässt sich nichts ablegen.
    let places = world.resource::<PlaceIndex>();
    let indoors = |entity: Entity| {
        let here = world.get::<Location>(entity).unwrap().place;
        places.meta(here).unwrap().rect.is_some()
    };
    let agents = &world.resource::<AgentIndex>().0;
    let (&id, &entity) = agents.iter().find(|(_, e)| indoors(**e)).unwrap();
    abort_for_test(world, entity, AbortReason::TimeLimit);
    let can = ItemChange::Create {
        good: "can".into(),
        qty: 1,
        owner: crate::economy::household_account(world, entity),
        status: ItemStatus::Owned,
        at: held(id.raw(), Bag),
        reason: CreateReason::Initial,
    };
    let mut items = world.resource_mut::<Items>();
    let can = items.apply(&[can]).unwrap().ids[0];
    let here = world.get::<Location>(entity).unwrap().place;
    let access = agent_access(world, entity);
    let choice = TaskChoice {
        task_id: "test.drink".into(),
        bindings: BTreeMap::from([
            ("can".into(), Binding::Item(can)),
            ("front".into(), Binding::Place(here)),
        ]),
        first_target: None,
    };
    let begun = begin_task(world, id, entity, choice, &access);
    assert!(
        matches!(begun, BeginOutcome::Interacting { .. }),
        "{begun:?}"
    );
    let chosen = |sim: &SimWorld| {
        let task = sim.world().get::<CurrentTask>(entity_of(sim, id))?;
        let own = task.task_id == "test.drink";
        own.then(|| task.frames[0].alternatives.clone())
    };
    while chosen(&sim).expect("Task läuft").is_empty() {
        sim.step();
    }
    assert_eq!(chosen(&sim), Some(vec![1]));

    let bytes = rmp_serde::to_vec_named(&sim.snapshot()).unwrap();
    let state = rmp_serde::from_slice(&bytes).unwrap();
    let (mut loaded, _) = SimWorld::restore(state, &reg, None).unwrap();
    assert_eq!(loaded.state_hash(), sim.state_hash());
    assert_eq!(chosen(&loaded), Some(vec![1]));
    for sim in [&mut sim, &mut loaded] {
        let mut rules = sim.world_mut().resource_mut::<crate::choice::ChoiceRules>();
        rules.0.insert("empties".into(), vec![base(0.0); 4]);
        sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
        let items = sim.world().resource::<Items>();
        let empty = items.iter().find(|(_, i)| i.good == "empty").unwrap().1;
        assert!(matches!(empty.location, ItemLocation::Loose { .. }));
    }
    assert_eq!(loaded.state_hash(), sim.state_hash());
}

/// Nach einer Unterbrechung gilt ein Task mit `CarriedGoods` als dieselbe
/// Aufgabe, obwohl die Marke keine Posten trägt.
#[test]
fn interrupted_task_with_carried_goods_resumes() {
    let mut town = town(7, None);
    town.give(1, "can", 1, Bag);
    town.give(1, "apple", 1, Bag);
    assert!(town.candidate("test.drink_or_apple").is_some());
    town.begin_best("test.drink");
    let entity = town.entities[&1];
    let world = town.sim.world_mut();
    let task = world.get::<CurrentTask>(entity).unwrap().clone();
    let resume_bindings = start_bindings(world, &task);
    assert_eq!(resume_bindings.keys().collect::<Vec<_>>(), ["front"]);
    abort_for_test(world, entity, AbortReason::Interrupted);
    world.entity_mut(entity).insert(Interrupted {
        event: CallKey {
            object: BIN,
            interaction: "test.call".into(),
        },
        resume_task: task.task_id,
        resume_bindings,
    });
    let all = candidates_for_test(town.sim.world(), AgentId(1));
    assert_eq!(all.len(), 1, "{all:#?}");
    assert_eq!(all[0].task_id, "test.drink");
}
