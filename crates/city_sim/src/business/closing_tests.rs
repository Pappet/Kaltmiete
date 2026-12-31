//! Ruf bei Schichtbeginn, Ladenschluss, Weg hinaus und Halten des Personals
//! (Issue #51, Entwurf 6.3, 6.4, 7) im Testviertel mit Bäckerei und Kiosk.

use super::*;
use crate::ai::{KnownPlaces, agent_access};
use crate::events::Calls;
use crate::execution::{
    BeginOutcome, TaskChoice, TaskEvent, TaskEventKind, begin_task, schedule_wake,
};
use crate::goods::ItemStatus;
use crate::population::{Household, HouseholdMember, Households};
use crate::tasks::Binding;
use crate::test_support::{DISTRICT, place, set_needs, spawn_role_agent, without_cold};
use crate::world::SimWorld;
use city_content::DecisionBalance;
use city_core::{HouseholdId, ObjectId};
use std::path::Path;

mod sick;

const BAKER: AgentId = AgentId(1);
const SHOPKEEPER: AgentId = AgentId(4);
const CUSTOMER: AgentId = AgentId(7);
const BAKERY_DISPLAY: ObjectId = ObjectId(11);
const BAKERY_COUNTER: ObjectId = ObjectId(14);
const BAKERY_QUEUE: ObjectId = ObjectId(15);
const BAKERY_TABLE: ObjectId = ObjectId(16);
const KIOSK_DISPLAY: ObjectId = ObjectId(21);
const KIOSK_COUNTER: ObjectId = ObjectId(23);
const KIOSK_QUEUE: ObjectId = ObjectId(24);

/// Kiosk als zweite Ladeneinheit des Testviertels (Mo–Sa 08:00–18:00).
const KIOSK_UNIT: &str = r#"
                UnitDef(
                    id: "shop_kiosk",
                    kind: Shop,
                    name: "Kiosk",
                    business: Some("kiosk"),
                    rooms: [
                        RoomDef(
                            id: "kiosk_floor",
                            kind: "kiosk",
                            floor: 0,
                            rect: GridRect(x: 12, y: 14, w: 8, h: 6),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 480,
                                close_minute: 1080,
                            )),
                            capacity: 6,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: ["#;

/// Testviertel mit der Bäckerei als Betrieb `bakery` und dem Kiosk als
/// Betrieb `kiosk`; kein Nachfüllen beim Nehmen.
fn closing_registry() -> Registry {
    registry_with(&closing_district())
}

/// Inhalt mit dem gegebenen Viertel und den Testaufgaben.
fn registry_with(district: &str) -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    reg.load_district_str(district).unwrap();
    without_cold(&mut reg);
    reg.load_tasks_str(TEST_TASKS).unwrap();
    reg
}

/// RON des Testviertels mit Bäckerei und Kiosk als Betrieben.
fn closing_district() -> String {
    DISTRICT
        .replacen(
            "name: \"Bäckerei\",",
            "name: \"Bäckerei\",\n                    business: Some(\"bakery\"),",
            1,
        )
        .replacen("            ],\n        ),\n    ],\n    outdoor: [", KIOSK_UNIT, 1)
        .replacen(
            "    ],\n)",
            "        PortalDef(a: \"kiosk_floor\", b: \"street_main\", kind: Door(lockable: true), position: Some((4.0, 0.0))),\n    ],\n)",
            1,
        )
}

/// Testaufgaben:
/// - `test.two_takes`: Brot und Frühstück nehmen, anstehen, bezahlen (der
///   Ladenschluss fällt in die zweite Entnahme, Entwurf 13.1, I4);
/// - `test.breakfast_at_table`: Frühstück kaufen und am gebundenen
///   Stehtisch essen (`Binding::Object`, Vorabbruch W2);
/// - `test.go_home`: nach Hause gehen (Heimweg ohne Rückgabe, M4).
const TEST_TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.two_takes",
            name: "Brot und Frühstück kaufen",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "goods.take_bread", at: "$shop", bind: "bread",
                         compensate: ReturnGoods("$bread")),
                Interact(id: "goods.take_breakfast", at: "$shop", bind: "breakfast",
                         compensate: ReturnGoods("$breakfast")),
                Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
                Interact(id: "checkout.pay", at: "$counter", discharges: ["$bread", "$breakfast"]),
            ],
            max_duration: Minutes(60),
        ),
        Task(
            id: "test.breakfast_at_table",
            name: "Frühstück am Stehtisch",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            inputs: ["table"],
            allowed_in: ["eat"],
            steps: [
                Interact(id: "goods.take_breakfast", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
                Interact(id: "checkout.pay", at: "$counter", discharges: ["$goods"]),
                Interact(id: "food.eat_out", at: "$table"),
            ],
            max_duration: Minutes(60),
        ),
        Task(
            id: "test.go_home",
            name: "Nach Hause",
            bind_at_start: { "home": Home },
            allowed_in: ["shop"],
            steps: [
                GoTo("$home"),
            ],
            max_duration: Minutes(30),
        ),
    ],
)
"#;

/// Kein eigener Entscheid bis zum Abend.
fn quiet(sim: &mut SimWorld, id: AgentId) {
    let entity = entity(sim, id);
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(6, 23, 0));
}

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

/// Welt ab `start` (Montag): Bäckerei mit Auslage, Theke, Schlange und
/// Stehtisch, Kiosk mit Auslage, Theke und Schlange; Bäcker (Agent 1) und
/// Verkäufer (Agent 4) stehen schon in ihrem Laden und wählen nicht selbst.
/// Danach `populate_district` (Konten, Betriebe, Startbestand).
fn closing_world(reg: &Registry, seed: u64, start: SimTime) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    sim.run_until(start, true);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    let kiosk = place(&sim, "kiosk_floor");
    for (id, ty, at) in [
        (ObjectId(1), "bed", living),
        (ObjectId(3), "faucet", living),
        (ObjectId(4), "toilet", bath),
        (BAKERY_DISPLAY, "bakery_display", bakery),
        (BAKERY_COUNTER, "bakery_counter", bakery),
        (BAKERY_QUEUE, "queue", bakery),
        (BAKERY_TABLE, "standing_table", bakery),
        (KIOSK_DISPLAY, "kiosk_display", kiosk),
        (KIOSK_COUNTER, "kiosk_counter", kiosk),
        (KIOSK_QUEUE, "queue", kiosk),
    ] {
        sim.spawn_object(id, ty, at).unwrap();
    }
    let baker = spawn_role_agent(&mut sim, BAKER.raw(), "baker", Some(bakery), bakery);
    set_needs(&mut sim, baker, &[]);
    let shopkeeper = spawn_role_agent(&mut sim, SHOPKEEPER.raw(), "shopkeeper", Some(kiosk), kiosk);
    set_needs(&mut sim, shopkeeper, &[]);
    sim.populate_district(reg, "ai_test").unwrap();
    quiet(&mut sim, BAKER);
    quiet(&mut sim, SHOPKEEPER);
    sim
}

/// Kundin (Agent 7) mit Haushaltskasse 50 € am Ort `at`; wählt nicht selbst.
fn add_customer(sim: &mut SimWorld, at: PlaceId) -> Entity {
    let entity = sim.spawn_agent(CUSTOMER);
    let known = KnownPlaces {
        home: Some(place(sim, "apt_1_living")),
        recent: Vec::new(),
        permanent: Vec::new(),
    };
    sim.place_agent(entity, at, known);
    set_needs(sim, entity, &[("hunger", 30.0)]);
    let home = place(sim, "apt_1_living");
    let id = HouseholdId(1);
    let account = AccountId::Household(id);
    let world = sim.world_mut();
    world.entity_mut(entity).insert(HouseholdMember(id));
    world
        .resource_mut::<Ledger>()
        .open_account(account, Money::from_euros(50), false)
        .unwrap();
    world.resource_mut::<Households>().0.insert(
        id,
        Household {
            id,
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(home),
            members: vec![CUSTOMER],
        },
    );
    quiet(sim, CUSTOMER);
    entity
}

/// Beginnt `task_id` für die Kundin mit `shop` (und `home`) als Bindings,
/// ohne Bewertung, und schließt die Schlangen ab.
fn begin_customer_task(sim: &mut SimWorld, task_id: &str, shop: PlaceId) -> BeginOutcome {
    begin_task_with(sim, CUSTOMER, task_id, shop, &[])
}

/// Wie [`begin_customer_task`] für `agent`, mit weiteren Bindings.
fn begin_task_with(
    sim: &mut SimWorld,
    agent: AgentId,
    task_id: &str,
    shop: PlaceId,
    extra: &[(&str, Binding)],
) -> BeginOutcome {
    let customer = entity(sim, agent);
    let mut bindings = BTreeMap::from([
        ("shop".to_owned(), Binding::Place(shop)),
        (
            "home".to_owned(),
            Binding::Place(place(sim, "apt_1_living")),
        ),
    ]);
    for (k, b) in extra {
        bindings.insert((*k).to_owned(), *b);
    }
    let access = agent_access(sim.world(), customer);
    let choice = TaskChoice {
        task_id: task_id.to_owned(),
        bindings,
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), agent, customer, choice, &access);
    crate::queues::settle_queues(sim.world_mut());
    outcome
}

fn bakery() -> AccountId {
    AccountId::business("ai_test", "shop_bakery")
}

fn kiosk() -> AccountId {
    AccountId::business("ai_test", "shop_kiosk")
}

/// Dienstbeginn des Verkäufers heute laut `BusinessDay::duty`.
fn shopkeeper_start(sim: &SimWorld) -> SimTime {
    sim.world().resource::<Businesses>().by_account[&kiosk()].days[&sim.now().day()].duty
        [&SHOPKEEPER][0]
        .0
}

fn calls_to(sim: &SimWorld, agent: AgentId) -> bool {
    sim.world()
        .resource::<Calls>()
        .iter()
        .any(|(_, call)| call.recipient == Some(agent))
}

fn run_collect(sim: &mut SimWorld, until: SimTime, fast_path: bool) -> Vec<TaskEvent> {
    sim.run_until(until, fast_path);
    sim.drain_task_events()
}

/// Kiosk um 08:00 mit einer Kundin, die `kiosk.snack` beginnt, und einem
/// Seed, dessen Dienstbeginn des Verkäufers in (08:00, 08:15) außerhalb des
/// 5-Minuten-Rasters liegt (Fenster ab 08:00 über die Toleranz).
fn queued_before_shift() -> (SimWorld, SimTime) {
    let reg = closing_registry();
    let start = SimTime::at(0, 8, 0);
    let (mut sim, shift) = (1..200)
        .find_map(|seed| {
            let sim = closing_world(&reg, seed, start);
            let shift = shopkeeper_start(&sim);
            (shift > start
                && shift < SimTime::at(0, 8, 15)
                && !shift.is_aligned(SimTime::NEEDS_PERIOD))
            .then_some((sim, shift))
        })
        .expect("Seed mit passendem Dienstbeginn");
    let kiosk_floor = place(&sim, "kiosk_floor");
    add_customer(&mut sim, kiosk_floor);
    assert!(matches!(
        begin_customer_task(&mut sim, "kiosk.snack", kiosk_floor),
        BeginOutcome::Interacting { .. }
    ));
    (sim, shift)
}

/// Ruf bei Schichtbeginn (Entwurf 6.4, Lücke aus Notiz 0024): Die Kundin
/// steht vor Dienstbeginn in der Schlange des Kiosks (Fenster ab 08:00 über
/// die Toleranz), der Verkäufer ist schon im Laden und wählt nicht selbst.
/// Genau zu seinem Dienstbeginn, der nicht im 5-Minuten-Raster liegt, kommt
/// der Ruf ohne Ortswechsel; die Kundin wird bedient.
#[test]
fn shift_start_calls_staff_already_in_shop() {
    let (mut sim, shift) = queued_before_shift();
    let kiosk_floor = place(&sim, "kiosk_floor");
    let mut events = sim.drain_task_events();
    // Bis Dienstbeginn (ohne den Tick selbst): in der Schlange, aber kein Ruf.
    events.extend(run_collect(&mut sim, shift, false));
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::QueueJoined { .. })),
        "{events:#?}"
    );
    assert!(!calls_to(&sim, SHOPKEEPER));
    sim.step();
    assert_eq!(sim.now(), shift + 1);
    assert!(calls_to(&sim, SHOPKEEPER), "Ruf zum Dienstbeginn {shift}");
    let shopkeeper = entity(&sim, SHOPKEEPER);
    // Bedient ohne Ortswechsel des Verkäufers.
    events.extend(run_collect(
        &mut sim,
        shift + SimTime::TICKS_PER_HOUR / 4,
        false,
    ));
    assert!(
        events
            .iter()
            .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::GoodsPaid { .. })),
        "{events:#?}"
    );
    assert_eq!(
        sim.world().get::<Location>(shopkeeper).map(|l| l.place),
        Some(kiosk_floor)
    );
}

/// Ein Schichtbeginn außerhalb des Rasters ist ein Haltepunkt des
/// Ereignissprungs (W5: nur Fristen `>= now`).
#[test]
fn shift_start_is_a_schedule_term() {
    let reg = closing_registry();
    let sim = closing_world(&reg, 1, SimTime::at(0, 0, 10));
    let businesses = sim.world().resource::<Businesses>();
    let starts: BTreeSet<SimTime> = businesses
        .by_account
        .values()
        .flat_map(|s| s.days.values())
        .flat_map(|d| d.duty.values().flatten())
        .map(|&(from, _)| from)
        .collect();
    let first = *starts.iter().next().unwrap();
    assert_eq!(
        businesses.next_event_tick(SimTime::from_ticks(first.ticks() - 1)),
        Some(first)
    );
    assert_eq!(businesses.next_event_tick(first), Some(first));
    assert!(businesses.next_event_tick(first + 1).unwrap() > first);
}

/// Der Ruf bei Schichtbeginn ist mit Ereignissprung derselbe wie im vollen
/// Lauf: gleiche Ereignisse mit Zeit, gleicher Hash.
#[test]
fn shift_start_call_matches_fast_path() {
    let run = |fast: bool| {
        let (mut sim, shift) = queued_before_shift();
        let mut events = sim.drain_task_events();
        events.extend(run_collect(
            &mut sim,
            shift + SimTime::TICKS_PER_HOUR / 2,
            fast,
        ));
        assert!(
            events
                .iter()
                .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
        );
        (sim.state_hash(), events)
    };
    let (full_hash, full_events) = run(false);
    let (fast_hash, fast_events) = run(true);
    assert_eq!(full_events, fast_events);
    assert_eq!(full_hash, fast_hash);
}

// ---------------------------------------------------------------------------
// Ladenschluss und Weg hinaus (Commit 5b)
// ---------------------------------------------------------------------------

/// Testhilfe: legt den Ladenschluss der offenen Fenster des Betriebs heute
/// auf `at` (letzter Einlass höchstens `at`) und baut die abgeleiteten
/// Sichten neu. Entkoppelt die Tests vom Schichtende.
fn close_at(sim: &mut SimWorld, account: &AccountId, at: SimTime) {
    let today = sim.now().day();
    {
        let world = sim.world_mut();
        let mut businesses = world.resource_mut::<Businesses>();
        let plan = businesses
            .by_account
            .get_mut(account)
            .unwrap()
            .days
            .get_mut(&today)
            .unwrap();
        for w in plan.windows.values_mut().flatten() {
            if w.phase == WindowPhase::Open {
                w.window.closes = at;
                w.window.last_entry = w.window.last_entry.min(at);
                w.window.opens = w.window.opens.min(w.window.last_entry);
            }
        }
    }
    let now = sim.now();
    refresh_derived(sim.world_mut(), now);
}

fn step_collect(sim: &mut SimWorld, events: &mut Vec<TaskEvent>) {
    sim.step();
    events.extend(sim.drain_task_events());
}

fn of(events: &[TaskEvent], agent: AgentId) -> Vec<&TaskEvent> {
    events.iter().filter(|e| e.agent == agent).collect()
}

fn location(sim: &SimWorld, agent: AgentId) -> Option<PlaceId> {
    sim.world()
        .get::<Location>(entity(sim, agent))
        .map(|l| l.place)
}

fn doing(sim: &SimWorld, agent: AgentId, interaction: &str) -> bool {
    sim.world()
        .get::<crate::objects::ActiveInteraction>(entity(sim, agent))
        .is_some_and(|a| a.interaction_id == interaction)
}

fn penalized(sim: &SimWorld, agent: AgentId, task: &str) -> bool {
    sim.world()
        .get::<crate::tasks::TaskPenalties>(entity(sim, agent))
        .is_some_and(|p| p.active(task, sim.now()))
}

/// Läuft Tick für Tick, bis `pred` gilt (höchstens eine Stunde).
fn run_until_pred(
    sim: &mut SimWorld,
    events: &mut Vec<TaskEvent>,
    what: &str,
    pred: impl Fn(&SimWorld, &[TaskEvent]) -> bool,
) {
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    while !pred(sim, events) {
        assert!(sim.now() < limit, "{what} bleibt aus: {events:#?}");
        step_collect(sim, events);
    }
}

fn started(events: &[TaskEvent], agent: AgentId, task: &str) -> bool {
    events.iter().any(|e| {
        e.agent == agent && e.task_id == task && matches!(e.kind, TaskEventKind::Started { .. })
    })
}

/// Erhaltung von Ware und Geld, Welt-Invarianten.
fn assert_conserved(sim: &SimWorld) {
    let world = sim.world();
    let items = world.resource::<Items>();
    for good in world.resource::<GoodsCatalog>().goods.keys() {
        assert_eq!(items.conservation_gap(good), 0, "{good}");
    }
    assert!(items.check_invariants());
    assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    assert_eq!(
        crate::goods::world_invariant_violations(world),
        Vec::<String>::new()
    );
}

/// Ladenschluss mit unbezahlter Ware (Entwurf 13.1, I4): Der Schluss fällt
/// in die zweite Entnahme. Die Kundin bekommt „Laden schließt“ (Priorität
/// 100) und `Aborted(ShopClosing)`, das Brot geht genau einmal zurück in
/// die Auslage, ohne Malus. Im Folgetick beginnt `shop.leave`, danach steht
/// sie auf der Straße.
#[test]
fn closing_returns_goods_once_and_customer_leaves() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 1, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    add_customer(&mut sim, bakery_floor);
    let bread_before = display_stock(
        sim.world().resource::<Items>(),
        BAKERY_DISPLAY,
        &bakery(),
        "bread",
    );
    begin_customer_task(&mut sim, "test.two_takes", bakery_floor);
    let mut events = sim.drain_task_events();
    run_until_pred(&mut sim, &mut events, "zweite Entnahme", |sim, _| {
        doing(sim, CUSTOMER, "goods.take_breakfast")
    });
    let close = sim.now() + 1;
    close_at(&mut sim, &bakery(), close);
    while sim.now() <= close {
        step_collect(&mut sim, &mut events);
    }
    let own = of(&events, CUSTOMER);
    assert!(own.iter().any(|e| e.at == close
        && e.kind
            == TaskEventKind::InterruptedBy {
                kind: EventKind::ShopClosing,
                priority: SHOP_CLOSING_PRIORITY,
            }));
    assert!(
        own.iter()
            .any(|e| e.at == close && e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing))
    );
    let returns: Vec<_> = own
        .iter()
        .filter_map(|e| match &e.kind {
            TaskEventKind::GoodsReturned { good, cause, .. } => Some((good.clone(), *cause)),
            _ => None,
        })
        .collect();
    assert_eq!(
        returns,
        vec![(
            "bread".to_owned(),
            crate::goods::ReturnCause::Aborted(AbortReason::ShopClosing)
        )]
    );
    assert_eq!(
        display_stock(
            sim.world().resource::<Items>(),
            BAKERY_DISPLAY,
            &bakery(),
            "bread"
        ),
        bread_before
    );
    assert_eq!(
        sim.world().resource::<Items>().carried_by(CUSTOMER).count(),
        0
    );
    assert!(!penalized(&sim, CUSTOMER, "test.two_takes"));
    assert_eq!(state(&sim).counters.swept, 1);
    assert_eq!(state(&sim).counters.closings, 1);
    // Im Folgetick `shop.leave`, dann auf der Straße.
    step_collect(&mut sim, &mut events);
    assert!(started(&events, CUSTOMER, SHOP_LEAVE_TASK), "{events:#?}");
    run_until_pred(&mut sim, &mut events, "Gehweg", |sim, _| {
        location(sim, CUSTOMER) == Some(street)
    });
    assert!(
        of(&events, CUSTOMER)
            .iter()
            .any(|e| e.task_id == SHOP_LEAVE_TASK && e.kind == TaskEventKind::Finished)
    );
    // Niemand zu bedienen: das Fenster ist erledigt.
    let plan = &state(&sim).days[&0];
    assert!(
        plan.windows[&bakery_floor]
            .iter()
            .all(|w| w.phase == WindowPhase::Done)
    );
    assert!(sim.world().resource::<crate::queues::Queues>().is_settled());
    assert_conserved(&sim);
}

fn state(sim: &SimWorld) -> &BusinessState {
    &sim.world().resource::<Businesses>().by_account[&bakery()]
}

/// Untätig im Laden nach dem Schluss (Entwurf 13.1): Die nächste Wahl ist
/// `shop.leave`, die Kundin steht nach dem Weg auf der Straße. Mit
/// `PlaceLocks` auf dem Laden ebenso: Gesperrt ist nur das Betreten.
#[test]
fn agent_inside_after_close_leaves_even_when_locked() {
    for locked in [false, true] {
        let reg = closing_registry();
        let mut sim = closing_world(&reg, 2, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        let street = place(&sim, "street_main");
        add_customer(&mut sim, bakery_floor);
        if locked {
            sim.set_place_locked(bakery_floor, true);
        }
        let close = sim.now() + 2;
        close_at(&mut sim, &bakery(), close);
        let mut events = Vec::new();
        while sim.now() <= close + 1 {
            step_collect(&mut sim, &mut events);
        }
        assert!(started(&events, CUSTOMER, SHOP_LEAVE_TASK), "{events:#?}");
        let route = sim
            .world()
            .resource::<PlaceIndex>()
            .route_ticks(
                bakery_floor,
                street,
                &agent_access(sim.world(), entity(&sim, CUSTOMER)),
            )
            .unwrap();
        let limit = close + 1 + route + 1;
        run_until_pred(&mut sim, &mut events, "Gehweg", |sim, _| {
            location(sim, CUSTOMER) == Some(street)
        });
        assert!(sim.now() <= limit + 1, "{} > {limit}", sim.now());
        assert!(
            !of(&events, CUSTOMER)
                .iter()
                .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
            "{events:#?}"
        );
        assert_eq!(state(&sim).counters.swept, 1);
    }
}

/// Personal zieht mitten im Tag weg (Entwurf 13.1): Das Fenster endet im
/// Folgetick, der Ladenschluss läuft ohne Personal und trifft auch die
/// Kundin in der Schlange; genau eine Rückgabe, danach `shop.leave`. Kein
/// Fahrplan-Term liegt vor `now` (W5).
#[test]
fn staff_despawn_closes_next_tick_including_queue() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 3, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    add_customer(&mut sim, bakery_floor);
    begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
    let mut events = sim.drain_task_events();
    run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
        events
            .iter()
            .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
    });
    assert!(sim.despawn_agent(BAKER));
    let now = sim.now();
    let w = state(&sim).days[&0].windows[&bakery_floor]
        .iter()
        .find(|w| w.phase == WindowPhase::Open)
        .copied()
        .unwrap();
    assert_eq!(w.window.closes, now + 1);
    assert!(
        sim.world()
            .resource::<Businesses>()
            .next_event_tick(now)
            .is_some_and(|t| t >= now)
    );
    step_collect(&mut sim, &mut events);
    step_collect(&mut sim, &mut events);
    let own = of(&events, CUSTOMER);
    assert!(
        own.iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
        "{events:#?}"
    );
    assert_eq!(
        own.iter()
            .filter(|e| matches!(e.kind, TaskEventKind::GoodsReturned { .. }))
            .count(),
        1
    );
    assert!(
        sim.world()
            .resource::<crate::queues::Queues>()
            .queue_of(CUSTOMER)
            .is_none()
    );
    run_until_pred(&mut sim, &mut events, "shop.leave", |_, events| {
        started(events, CUSTOMER, SHOP_LEAVE_TASK)
    });
    assert_conserved(&sim);
}

/// Bediente Kundin mit Schritt im Laden (Entwurf 13.1, W2, M5):
/// `checkout.pay` endet genau im Tick des Ladenschlusses (Execute vor
/// Periodic) bzw. nach dem Schluss (Kasse lief, Personal da); der Schritt
/// zum Stehtisch bricht vorab mit „Laden schließt“ ab, ohne Malus und ohne
/// Essen. Das Frühstück ist bezahlt in der Tasche. Einmal über
/// `Binding::Place` (`bakery.breakfast`), einmal über `Binding::Object`.
#[test]
fn served_after_close_next_step_in_shop_aborts_without_malus() {
    for (task, at_end) in [
        ("bakery.breakfast", true),
        ("bakery.breakfast", false),
        ("test.breakfast_at_table", true),
    ] {
        let reg = closing_registry();
        let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        add_customer(&mut sim, bakery_floor);
        begin_task_with(
            &mut sim,
            CUSTOMER,
            task,
            bakery_floor,
            &[("table", Binding::Object(BAKERY_TABLE))],
        );
        let mut events = sim.drain_task_events();
        run_until_pred(&mut sim, &mut events, "Kasse", |sim, _| {
            doing(sim, CUSTOMER, "checkout.pay")
        });
        let ends_at = sim
            .world()
            .get::<crate::objects::ActiveInteraction>(entity(&sim, CUSTOMER))
            .unwrap()
            .ends_at;
        let close = if at_end { ends_at } else { sim.now() + 1 };
        close_at(&mut sim, &bakery(), close);
        while sim.now() <= ends_at {
            step_collect(&mut sim, &mut events);
        }
        let own = of(&events, CUSTOMER);
        assert!(
            own.iter()
                .any(|e| matches!(e.kind, TaskEventKind::GoodsPaid { .. })),
            "{task} {at_end}: {events:#?}"
        );
        assert!(
            own.iter()
                .any(|e| e.at == ends_at
                    && e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
            "{task} {at_end}: {events:#?}"
        );
        assert!(
            !own.iter()
                .any(|e| e.interaction_id.as_deref() == Some("food.eat_out"))
        );
        assert!(!penalized(&sim, CUSTOMER, task));
        let bag: Vec<_> = sim
            .world()
            .resource::<Items>()
            .carried_by(CUSTOMER)
            .map(|(_, i)| (i.good.clone(), i.status))
            .collect();
        assert_eq!(bag, vec![("breakfast".to_owned(), ItemStatus::Owned)]);
        run_until_pred(&mut sim, &mut events, "shop.leave", |_, events| {
            started(events, CUSTOMER, SHOP_LEAVE_TASK)
        });
        assert_conserved(&sim);
    }
}

/// Zweiter Bäcker (Agent 2) mit eigener Haushaltskasse 50 € in der
/// Bäckerei, als Käufer im eigenen Betrieb (Issue #65); wählt nicht selbst.
const STAFF_BUYER: AgentId = AgentId(2);

fn add_staff_buyer(sim: &mut SimWorld) -> Entity {
    let bakery_floor = place(sim, "bakery_floor");
    let entity = spawn_role_agent(
        sim,
        STAFF_BUYER.raw(),
        "baker",
        Some(bakery_floor),
        bakery_floor,
    );
    set_needs(sim, entity, &[("hunger", 30.0)]);
    let id = HouseholdId(2);
    let home = place(sim, "apt_1_living");
    let world = sim.world_mut();
    world.entity_mut(entity).insert(HouseholdMember(id));
    world
        .resource_mut::<Ledger>()
        .open_account(AccountId::Household(id), Money::from_euros(50), false)
        .unwrap();
    world.resource_mut::<Households>().0.insert(
        id,
        Household {
            id,
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(home),
            members: vec![STAFF_BUYER],
        },
    );
    quiet(sim, STAFF_BUYER);
    entity
}

/// Vorabbruch für Personal auf Kundenbesuch (Issue #65, Notiz 0030): Ein
/// Bäcker kauft im eigenen Laden `bakery.breakfast` (Kollege im Dienst).
/// Fällt der Ladenschluss zwischen Bezahlen und Essen, bricht der Task wie
/// bei Kundschaft mit „Laden schließt“ ohne Malus ab, die bezahlte Ware
/// bleibt in der Tasche. Fällt er in die Entnahme, geht die unbezahlte Ware
/// vor der Schlange zurück in die Auslage. Ohne den Vorabbruch fände die
/// Zielwahl am Kunden-Slot des Stehtischs nichts (Abbruch mit Malus).
/// Gegenprobe: `staff.meal` am Personaltisch derselben Einheit beginnt nach
/// dem Schluss ohne Abbruch.
#[test]
fn staff_customer_visit_after_close_aborts_without_malus() {
    for close_in in ["checkout.pay", "checkout.pay+1", "goods.take_breakfast"] {
        let reg = closing_registry();
        let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        add_staff_buyer(&mut sim);
        assert!(crate::ai::agent_is_staff_at(
            sim.world(),
            entity(&sim, STAFF_BUYER),
            bakery_floor
        ));
        let breakfast_before = display_stock(
            sim.world().resource::<Items>(),
            BAKERY_DISPLAY,
            &bakery(),
            "breakfast",
        );
        begin_task_with(&mut sim, STAFF_BUYER, "bakery.breakfast", bakery_floor, &[]);
        let mut events = sim.drain_task_events();
        let interaction = close_in.trim_end_matches("+1");
        run_until_pred(&mut sim, &mut events, interaction, |sim, _| {
            doing(sim, STAFF_BUYER, interaction)
        });
        let ends_at = sim
            .world()
            .get::<crate::objects::ActiveInteraction>(entity(&sim, STAFF_BUYER))
            .unwrap()
            .ends_at;
        let close = if close_in == "checkout.pay+1" {
            sim.now() + 1
        } else {
            ends_at
        };
        close_at(&mut sim, &bakery(), close);
        while sim.now() <= ends_at {
            step_collect(&mut sim, &mut events);
        }
        let own = of(&events, STAFF_BUYER);
        assert!(
            own.iter()
                .any(|e| e.at == ends_at
                    && e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
            "{close_in}: {events:#?}"
        );
        assert!(
            !own.iter()
                .any(|e| e.interaction_id.as_deref() == Some("food.eat_out")),
            "{close_in}"
        );
        assert!(
            !penalized(&sim, STAFF_BUYER, "bakery.breakfast"),
            "{close_in}"
        );
        let bag: Vec<_> = sim
            .world()
            .resource::<Items>()
            .carried_by(STAFF_BUYER)
            .map(|(_, i)| (i.good.clone(), i.status))
            .collect();
        if interaction == "checkout.pay" {
            assert_eq!(
                bag,
                vec![("breakfast".to_owned(), ItemStatus::Owned)],
                "{close_in}"
            );
        } else {
            assert!(bag.is_empty(), "{close_in}: {bag:?}");
            assert_eq!(
                display_stock(
                    sim.world().resource::<Items>(),
                    BAKERY_DISPLAY,
                    &bakery(),
                    "breakfast"
                ),
                breakfast_before
            );
        }
        assert_conserved(&sim);
    }

    // Gegenprobe: Pausenessen des Personals in derselben Einheit nach dem
    // Schluss (kein Kundenbesuch) beginnt und bricht nicht ab.
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let table = ObjectId(17);
    sim.spawn_object(table, "staff_table", bakery_floor)
        .unwrap();
    add_staff_buyer(&mut sim);
    let close = sim.now();
    close_at(&mut sim, &bakery(), close);
    sim.step();
    let mut events = sim.drain_task_events();
    let outcome = begin_task_with(
        &mut sim,
        STAFF_BUYER,
        "staff.meal",
        bakery_floor,
        &[("object", Binding::Object(table))],
    );
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    step_collect(&mut sim, &mut events);
    assert!(doing(&sim, STAFF_BUYER, "staff.meal"));
    assert!(
        !of(&events, STAFF_BUYER)
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:#?}"
    );
}

/// Kunden-Slot-Sperre (Issue #65, Notiz 0030): Sie rechnet mit der
/// Kundensicht **bei Ankunft** und **vom Ausgangsort aus**, in der
/// Kandidatenwahl (`score_agent`) wie in der Zielwahl (`select_object`).
/// Bäcker (Agent 2) mit eigener Ware in der Tasche, `food.eat_out` am
/// Stehtisch (Kunden-Slot) der eigenen Bäckerei, Zeiten aus dem heutigen
/// Kundenfenster:
/// - zu Hause einen Tick vor der Öffnung: Bei Abfahrt ist zu, bei Ankunft
///   offen, also Kandidat und Ziel;
/// - im Laden zwischen letztem Einlass und Ladenschluss: Drin gilt das
///   Fenster bis zum Schluss, also Kandidat und Ziel;
/// - zu Hause zur selben Zeit: von außen nach dem letzten Einlass, also
///   weder Kandidat noch Ziel.
#[test]
fn staff_customer_slot_uses_customer_view_at_arrival_from_origin() {
    use crate::ai::{PlaceIndex, Routes, candidates_for_test};
    use crate::goods::{ActorInWorld, CarrySlot, CreateReason, ItemChange, ItemLocation};
    use crate::tasks::{InteractionMatch, select_object};
    use city_content::AccessPurpose;
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 4, SimTime::at(0, 5, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let home = place(&sim, "apt_1_living");
    add_staff_buyer(&mut sim);
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "breakfast".into(),
            qty: 1,
            owner: Some(AccountId::Household(HouseholdId(2))),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: STAFF_BUYER,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    let window = bakery_window(&sim);
    assert!(sim.now() < window.opens && window.last_entry < window.closes);
    // (Kandidat, Ziel, Weg) für `food.eat_out` vom Ort `at` aus, jetzt.
    let probe = |sim: &mut SimWorld, at: PlaceId| {
        move_agent(sim, STAFF_BUYER, at);
        let agent = entity(sim, STAFF_BUYER);
        set_needs(sim, agent, &[("hunger", 30.0)]);
        let world = sim.world();
        assert!(crate::ai::agent_is_staff_at(world, agent, bakery_floor));
        let candidate = candidates_for_test(world, STAFF_BUYER)
            .iter()
            .any(|c| c.task_id == "food.eat_out");
        let access = agent_access(world, agent);
        let actor = ActorInWorld::of(world, agent, &[]).unwrap();
        let staff = |p: PlaceId| crate::ai::agent_is_staff_at(world, agent, p);
        let target = select_object(
            world,
            STAFF_BUYER,
            at,
            sim.now(),
            bakery_floor,
            InteractionMatch::Id("food.eat_out"),
            &Routes::direct(world.resource::<PlaceIndex>(), &access),
            &staff,
            &actor.view(),
        )
        .map(|s| (s.target.object_id, s.route_ticks));
        (candidate, target)
    };
    let customer_view = |sim: &SimWorld, at: SimTime, from: PlaceId| {
        sim.world().resource::<CustomerHoursView>().0.admits(
            bakery_floor,
            at,
            Some(from),
            AccessPurpose::Activity,
        )
    };

    // Ankunft statt Abfahrt: einen Tick vor der Öffnung von zu Hause.
    sim.run_until(back(window.opens, 1), true);
    let (candidate, target) = probe(&mut sim, home);
    let (table, route) = target.expect("Ziel bei Ankunft nach der Öffnung");
    assert_eq!(table, BAKERY_TABLE);
    assert!(route >= 1, "{route}");
    assert_eq!(customer_view(&sim, sim.now(), home), Some(false));
    assert_eq!(customer_view(&sim, sim.now() + route, home), Some(true));
    assert!(candidate, "Kandidat bei Ankunft nach der Öffnung");

    // Drin bis Ladenschluss, von außen nur bis zum letzten Einlass.
    let late = SimTime::from_ticks(
        window.last_entry.ticks() + (window.closes.ticks() - window.last_entry.ticks()) / 2,
    );
    sim.run_until(late, true);
    assert_eq!(bakery_window(&sim), window);
    assert_eq!(customer_view(&sim, sim.now(), bakery_floor), Some(true));
    assert_eq!(customer_view(&sim, sim.now(), home), Some(false));
    let (candidate, target) = probe(&mut sim, bakery_floor);
    assert!(candidate, "drin nach dem letzten Einlass");
    assert_eq!(target.map(|(t, _)| t), Some(BAKERY_TABLE));
    let (candidate, target) = probe(&mut sim, home);
    assert!(!candidate, "von außen nach dem letzten Einlass");
    assert_eq!(target, None);
}

/// Schlange ohne Uhr an Betriebsorten (Entwurf 1.3, F1, K6): Wer bei
/// Schluss mit Personal im Dienst ansteht, bleibt zulässig und wird nach dem
/// Schluss bedient.
#[test]
fn queue_admits_after_close() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 5, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    add_customer(&mut sim, bakery_floor);
    begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
    let mut events = sim.drain_task_events();
    run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
        events
            .iter()
            .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
    });
    let close = sim.now() + 1;
    close_at(&mut sim, &bakery(), close);
    while sim.now() <= close {
        step_collect(&mut sim, &mut events);
    }
    assert!(
        !of(&events, CUSTOMER)
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:#?}"
    );
    if sim
        .world()
        .resource::<crate::queues::Queues>()
        .queue_of(CUSTOMER)
        .is_some()
    {
        assert!(!crate::queues::admissible_objects(sim.world(), BAKERY_QUEUE, CUSTOMER).is_empty());
    }
    run_until_pred(&mut sim, &mut events, "bezahlt", |_, events| {
        events
            .iter()
            .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
    });
    let paid = of(&events, CUSTOMER)
        .into_iter()
        .find(|e| matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
        .unwrap()
        .at;
    assert!(paid >= close);
    assert_eq!(state(&sim).counters.swept, 0);
    assert_conserved(&sim);
}

/// Ausnahmen beim Ladenschluss (Entwurf 7.2, K3, M4): Wer schon
/// `shop.leave` ausführt, wer auf dem Heimweg ist und nichts zurückzugeben
/// hat, und Spieler werden nicht abgebrochen und nicht gezählt.
#[test]
fn closing_spares_leavers_travellers_and_players() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 6, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    add_customer(&mut sim, bakery_floor);
    let known = KnownPlaces {
        home: Some(place(&sim, "apt_1_living")),
        recent: Vec::new(),
        permanent: Vec::new(),
    };
    let leaver = sim.spawn_agent(AgentId(8));
    sim.place_agent(leaver, bakery_floor, known.clone());
    let player = sim.spawn_agent(AgentId(9));
    sim.place_agent(player, bakery_floor, known);
    sim.world_mut()
        .entity_mut(player)
        .insert(crate::components::PlayerControlled);
    quiet(&mut sim, AgentId(8));
    quiet(&mut sim, AgentId(9));
    assert!(matches!(
        begin_customer_task(&mut sim, "test.go_home", bakery_floor),
        BeginOutcome::Travelling { .. }
    ));
    assert!(matches!(
        begin_task_with(
            &mut sim,
            AgentId(8),
            SHOP_LEAVE_TASK,
            bakery_floor,
            &[("exit", Binding::Place(street))]
        ),
        BeginOutcome::Travelling { .. }
    ));
    let close = sim.now() + 1;
    close_at(&mut sim, &bakery(), close);
    let mut events = sim.drain_task_events();
    while sim.now() <= close {
        step_collect(&mut sim, &mut events);
    }
    assert_eq!(location(&sim, CUSTOMER), Some(bakery_floor));
    assert!(
        !events.iter().any(|e| matches!(
            e.kind,
            TaskEventKind::Aborted(_) | TaskEventKind::InterruptedBy { .. }
        )),
        "{events:#?}"
    );
    assert_eq!(state(&sim).counters.swept, 0);
}

/// `swept` geht in den Zustands-Hash.
#[test]
fn state_hash_covers_swept() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 7, SimTime::at(0, 10, 0));
    let base = sim.state_hash();
    sim.world_mut()
        .resource_mut::<Businesses>()
        .by_account
        .get_mut(&bakery())
        .unwrap()
        .counters
        .swept += 1;
    assert_ne!(sim.state_hash(), base);
}

/// Einheit mit zwei Verkaufsräumen hintereinander (Entwurf 13.1, W7): Der
/// Ausgang zur Straße liegt hinter `bakery_back`. Nach dem Schluss geht die
/// Kundin aus `bakery_floor` durch den zweiten Raum hinaus, ohne
/// „Ziel unerreichbar“.
#[test]
fn two_sales_rooms_do_not_trap() {
    let district = closing_district()
        .replacen(
            r#"                            capacity: 10,
                        ),
                    ],"#,
            r#"                            capacity: 10,
                        ),
                        RoomDef(
                            id: "bakery_back",
                            kind: "bakery",
                            floor: 0,
                            rect: GridRect(x: 20, y: 0, w: 4, h: 8),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 420,
                                close_minute: 1080,
                            )),
                            capacity: 10,
                        ),
                    ],"#,
            1,
        )
        .replacen(
            r#"PortalDef(a: "bakery_floor", b: "street_main", kind: Door(lockable: true), position: Some((8.0, 4.0))),"#,
            r#"PortalDef(a: "bakery_floor", b: "bakery_back", kind: Passage, position: Some((8.0, 4.0))),
        PortalDef(a: "bakery_back", b: "street_main", kind: Door(lockable: true), position: Some((2.0, 8.0))),"#,
            1,
        )
        .replacen("rect: GridRect(x: 0, y: 8, w: 20, h: 6)", "rect: GridRect(x: 0, y: 8, w: 24, h: 6)", 1);
    assert!(district.contains("bakery_back\", b: \"street_main"));
    let reg = registry_with(&district);
    let mut sim = closing_world(&reg, 8, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let back = place(&sim, "bakery_back");
    let street = place(&sim, "street_main");
    assert_eq!(
        sim.world()
            .resource::<PlaceIndex>()
            .unit_exits(bakery_floor),
        vec![street]
    );
    add_customer(&mut sim, bakery_floor);
    let close = sim.now() + 2;
    close_at(&mut sim, &bakery(), close);
    let mut events = Vec::new();
    run_until_pred(&mut sim, &mut events, "Gehweg", |sim, _| {
        location(sim, CUSTOMER) == Some(street)
    });
    assert!(started(&events, CUSTOMER, SHOP_LEAVE_TASK));
    assert!(
        !of(&events, CUSTOMER)
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:#?}"
    );
    // Beide Verkaufsräume schlossen im selben Tick.
    let plan = &state(&sim).days[&0];
    for room in [bakery_floor, back] {
        assert!(
            plan.windows[&room]
                .iter()
                .all(|w| w.phase == WindowPhase::Done)
        );
    }
}

// ---------------------------------------------------------------------------
// Halten des Personals bis zur leeren Schlange (Commit 5c)
// ---------------------------------------------------------------------------

/// Zweites Mitglied (`id`) im Haushalt der Kundin, am Ort `at`; wählt nicht
/// selbst.
fn add_second_customer(sim: &mut SimWorld, id: AgentId, at: PlaceId) -> Entity {
    let entity = sim.spawn_agent(id);
    let known = KnownPlaces {
        home: Some(place(sim, "apt_1_living")),
        recent: Vec::new(),
        permanent: Vec::new(),
    };
    sim.place_agent(entity, at, known);
    set_needs(sim, entity, &[("hunger", 30.0)]);
    let household = HouseholdId(1);
    let world = sim.world_mut();
    world.entity_mut(entity).insert(HouseholdMember(household));
    world
        .resource_mut::<Households>()
        .0
        .get_mut(&household)
        .unwrap()
        .members
        .push(id);
    quiet(sim, id);
    entity
}

/// Setzt den Agenten an `at` (Testhilfe für „auf der Toilette“ und zurück).
fn move_agent(sim: &mut SimWorld, id: AgentId, at: PlaceId) {
    let e = entity(sim, id);
    let known = sim.world().get::<KnownPlaces>(e).cloned().unwrap();
    sim.place_agent(e, at, known);
    crate::queues::touch_unit(sim.world_mut(), at);
    crate::queues::settle_queues(sim.world_mut());
}

/// Das heutige (erste) Kundenfenster der Bäckerei.
fn bakery_window(sim: &SimWorld) -> CustomerWindow {
    let floor = place(sim, "bakery_floor");
    state(sim).days[&sim.now().day()].windows[&floor][0].window
}

/// `t` minus `ticks`.
fn back(t: SimTime, ticks: u64) -> SimTime {
    SimTime::from_ticks(t.ticks() - ticks)
}

/// Minute des Tages von `t`.
fn minute_of(t: SimTime) -> u16 {
    u16::try_from(t.tick_of_day() / SimTime::TICKS_PER_MINUTE).unwrap()
}

/// Ende des harten Arbeitsblocks des Bäckers im lebenden Plan, der die
/// Minute `at` enthält.
fn live_work_end(sim: &SimWorld, at: u16) -> u16 {
    let plans = sim.world().get::<DayPlans>(entity(sim, BAKER)).unwrap();
    let plan = plans.for_day(sim.now().day()).unwrap();
    let block = plan
        .blocks
        .iter()
        .find(|b| at >= b.start_minute && at < b.end_minute)
        .unwrap();
    assert_eq!(block.kind, BlockKind::Work);
    block.end_minute
}

/// Erzeugter (unverlängerter) Plan des Bäckers für heute.
fn generated_baker_plan(sim: &SimWorld) -> crate::day_plan::DayPlan {
    let world = sim.world();
    let def = world.resource::<RoleCatalog>().roles["baker"].clone();
    generate_day_plan(
        world.resource::<WorldSeed>().0,
        BAKER,
        sim.now().day(),
        &def,
    )
}

fn paid_at(events: &[TaskEvent], agent: AgentId) -> Option<SimTime> {
    events
        .iter()
        .find(|e| e.agent == agent && matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
        .map(|e| e.at)
}

/// Halten bis zur leeren Schlange (Entwurf 6.3, 13.1): Zwei Kundinnen sind
/// vor dem letzten Einlass im Laden und reihen sich in den zwei Minuten vor
/// dem Schluss ein; das Fenster endet mit dem Planende des Bäckers. Der Bäcker
/// ist ab dem letzten Einlass auf der Toilette (außerhalb der Einheit, I2)
/// und kommt erst 30 Sekunden nach dem Schluss zurück. Er wird trotzdem
/// gehalten (Planende verschoben, `held`), beide bezahlen nach dem Schluss,
/// keine `checkout.pay` wird vorab abgebrochen. Die Freigabe kommt im Tick
/// der letzten Zahlung: Planende auf `max(Schluss, minute_ceil(jetzt))`,
/// Folgeblöcke wie im erzeugten Plan, Weckruf im Folgetick,
/// `extension_minutes > 0`. Danach verlassen beide den Laden.
#[test]
fn queue_customer_served_after_close_staff_held() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let bath = place(&sim, "apt_1_bath");
    let w = bakery_window(&sim);
    let close_minute = minute_of(w.closes);
    assert_eq!(
        live_work_end(&sim, close_minute - 1),
        close_minute,
        "Fenster endet mit dem Planende des Bäckers"
    );
    let second = AgentId(8);
    let mut events = run_collect(
        &mut sim,
        back(w.last_entry, SimTime::TICKS_PER_MINUTE),
        true,
    );
    add_customer(&mut sim, bakery_floor);
    add_second_customer(&mut sim, second, bakery_floor);
    move_agent(&mut sim, BAKER, bath);
    events.extend(run_collect(
        &mut sim,
        back(w.closes, 2 * SimTime::TICKS_PER_MINUTE),
        true,
    ));
    // Gehalten seit einem 5-Minuten-Takt vor dem Schluss, ohne Ortsbedingung.
    assert_eq!(
        state(&sim).held.get(&BAKER),
        Some(&Hold {
            day: 0,
            original_end_minute: close_minute
        })
    );
    assert!(live_work_end(&sim, close_minute - 1) > close_minute);
    assert_eq!(location(&sim, BAKER), Some(bath));
    // Nacheinander an die Auslage (ein Kundenplatz), dann in die Schlange.
    for agent in [CUSTOMER, second] {
        assert!(matches!(
            begin_task_with(&mut sim, agent, "shop.buy_bread", bakery_floor, &[]),
            BeginOutcome::Interacting { .. }
        ));
        events.extend(sim.drain_task_events());
        run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
            events
                .iter()
                .any(|e| e.agent == agent && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
        });
    }
    assert!(sim.now() < w.closes);
    while sim.now() < w.closes + SimTime::TICKS_PER_MINUTE / 2 {
        step_collect(&mut sim, &mut events);
    }
    // Beide stehen beim Schluss an; niemand wurde gekehrt.
    assert_eq!(state(&sim).counters.swept, 0);
    assert_eq!(state(&sim).counters.closings, 1);
    move_agent(&mut sim, BAKER, bakery_floor);
    events.extend(sim.drain_task_events());
    // Bis zur Freigabe Tick für Tick; der Bäcker bleibt in der Einheit.
    run_until_pred(&mut sim, &mut events, "Freigabe", |sim, _| {
        state(sim).days[&0].windows[&bakery_floor][0].phase == WindowPhase::Done
    });
    let released = back(sim.now(), 1);
    assert_eq!(location(&sim, BAKER), Some(bakery_floor));
    let paid: Vec<SimTime> = [CUSTOMER, second]
        .iter()
        .map(|&a| paid_at(&events, a).expect("bezahlt"))
        .collect();
    assert!(paid.iter().all(|&t| t >= w.closes), "{paid:?}");
    assert_eq!(Some(released), paid.iter().copied().max());
    for agent in [CUSTOMER, second] {
        assert!(
            !of(&events, agent)
                .iter()
                .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
            "{events:#?}"
        );
    }
    // Freigabe: Planende, Folgeblöcke, Kennzahl, Weckruf.
    let st = state(&sim);
    assert!(st.held.is_empty());
    let end = close_minute.max(minute_ceil(released));
    assert_eq!(live_work_end(&sim, close_minute - 1), end);
    assert!(end > close_minute);
    assert_eq!(st.counters.extension_minutes, u64::from(end - close_minute));
    let lod = sim
        .world()
        .get::<crate::scheduler::SimLod>(entity(&sim, BAKER))
        .unwrap();
    assert_eq!(lod.next_wake, released + 1);
    let generated = generated_baker_plan(&sim);
    let live = sim.world().get::<DayPlans>(entity(&sim, BAKER)).unwrap();
    let live = live.for_day(0).unwrap();
    let after = |p: &crate::day_plan::DayPlan| -> Vec<(BlockKind, u16, u16)> {
        p.blocks
            .iter()
            .filter(|b| b.end_minute > end)
            .map(|b| (b.kind, b.start_minute.max(end), b.end_minute))
            .collect()
    };
    assert_eq!(after(live), after(&generated));
    // Beide gehen danach hinaus.
    run_until_pred(&mut sim, &mut events, "beide draußen", |sim, _| {
        [CUSTOMER, second].iter().all(|&a| {
            location(sim, a).is_some_and(|p| !same_business_unit(sim.world(), p, bakery_floor))
        })
    });
    assert_conserved(&sim);
}

/// Variante mit dem Bäcker im Laden (Entwurf 6.3): gehalten ab einem
/// 5-Minuten-Takt vor dem Schluss, beim Schluss gilt die Einheit als besetzt
/// (niemand in der Schlange wird gekehrt), er verlässt die Einheit vor der
/// Freigabe nicht, und die Freigabe setzt das Planende auf
/// `max(Schluss, minute_ceil(Freigabe))` zurück.
#[test]
fn staff_inside_is_held_and_released() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 12, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let w = bakery_window(&sim);
    let close_minute = minute_of(w.closes);
    let second = AgentId(8);
    let mut events = run_collect(
        &mut sim,
        back(w.last_entry, SimTime::TICKS_PER_MINUTE),
        true,
    );
    add_customer(&mut sim, bakery_floor);
    add_second_customer(&mut sim, second, bakery_floor);
    events.extend(run_collect(
        &mut sim,
        back(w.closes, 2 * SimTime::TICKS_PER_MINUTE),
        true,
    ));
    assert!(state(&sim).held.contains_key(&BAKER));
    for agent in [CUSTOMER, second] {
        assert!(matches!(
            begin_task_with(&mut sim, agent, "shop.buy_bread", bakery_floor, &[]),
            BeginOutcome::Interacting { .. }
        ));
        events.extend(sim.drain_task_events());
        run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
            events
                .iter()
                .any(|e| e.agent == agent && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
        });
    }
    run_until_pred(&mut sim, &mut events, "Freigabe", |sim, _| {
        assert_eq!(location(sim, BAKER), Some(bakery_floor));
        sim.now() > w.closes
            && state(sim).days[&0].windows[&bakery_floor][0].phase == WindowPhase::Done
    });
    let released = back(sim.now(), 1);
    assert_eq!(state(&sim).counters.swept, 0);
    assert!(state(&sim).held.is_empty());
    let end = close_minute.max(minute_ceil(released));
    assert_eq!(live_work_end(&sim, close_minute - 1), end);
    assert_eq!(
        state(&sim).counters.extension_minutes,
        u64::from(end - close_minute)
    );
    for agent in [CUSTOMER, second] {
        assert!(paid_at(&events, agent).is_some(), "{events:#?}");
    }
    assert_conserved(&sim);
}

/// Gegenprobe (Entwurf 13.1): Ohne Kundschaft ab dem letzten Einlass wird
/// niemand gehalten; der Schluss gibt im selben Tick frei, das Planende des
/// Bäckers bleibt, `extension_minutes == 0`.
#[test]
fn no_customers_no_hold() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let w = bakery_window(&sim);
    let close_minute = minute_of(w.closes);
    sim.run_until(back(w.closes, SimTime::TICKS_PER_MINUTE), true);
    assert!(state(&sim).held.is_empty());
    assert_eq!(live_work_end(&sim, close_minute - 1), close_minute);
    sim.run_until(w.closes + 1, false);
    let st = state(&sim);
    assert!(st.held.is_empty());
    assert_eq!(st.counters.extension_minutes, 0);
    assert!(
        st.days[&0]
            .windows
            .values()
            .flatten()
            .all(|w| w.phase == WindowPhase::Done)
    );
}

/// Wegzug eines gehaltenen Bäckers entfernt den `held`-Eintrag (K4).
#[test]
fn despawn_forgets_held_staff() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let w = bakery_window(&sim);
    sim.run_until(back(w.last_entry, SimTime::TICKS_PER_MINUTE), true);
    add_customer(&mut sim, bakery_floor);
    sim.run_until(back(w.closes, SimTime::TICKS_PER_MINUTE), true);
    assert!(state(&sim).held.contains_key(&BAKER));
    assert!(sim.despawn_agent(BAKER));
    assert!(state(&sim).held.is_empty());
}

/// Keine Rückkopplung (Entwurf 13.1): Ein bis 18:00 verlängerter lebender
/// Plan ändert weder den gespeicherten `BusinessDay` noch einen Neubau, der
/// aus `generate_day_plan` liest.
#[test]
fn holding_does_not_feed_back_into_windows() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let w = bakery_window(&sim);
    let before = state(&sim).days.clone();
    let baker = entity(&sim, BAKER);
    let old = sim
        .world_mut()
        .get_mut::<DayPlans>(baker)
        .unwrap()
        .for_day_mut(0)
        .unwrap()
        .set_work_end(minute_of(w.closes) - 1, 18 * 60);
    assert_eq!(old, Some(minute_of(w.closes)));
    for day in [0, 1] {
        let rebuilt = plan_business_day(sim.world(), &bakery(), day);
        assert_eq!(rebuilt.windows, before[&day].windows, "Tag {day}");
        assert_eq!(rebuilt.duty, before[&day].duty, "Tag {day}");
    }
    // Neubau (wie nach einem Wegzug): das Fenster wächst nicht mit.
    crate::business::staff_changed(sim.world_mut(), BAKER);
    assert_eq!(state(&sim).days[&0].windows, before[&0].windows);
}

/// `held` und `extension_minutes` gehen in den Zustands-Hash.
#[test]
fn state_hash_covers_held_and_extension() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 7, SimTime::at(0, 10, 0));
    let base = sim.state_hash();
    let mutate = |sim: &mut SimWorld, f: &dyn Fn(&mut BusinessState)| {
        let mut copy = sim.world().resource::<Businesses>().clone();
        f(copy.by_account.get_mut(&bakery()).unwrap());
        let old = std::mem::replace(&mut *sim.world_mut().resource_mut::<Businesses>(), copy);
        let hash = sim.state_hash();
        *sim.world_mut().resource_mut::<Businesses>() = old;
        hash
    };
    let hold = Hold {
        day: 0,
        original_end_minute: 780,
    };
    let held = mutate(&mut sim, &|s| {
        s.held.insert(BAKER, hold);
    });
    assert_ne!(held, base);
    let other_day = mutate(&mut sim, &|s| {
        s.held.insert(BAKER, Hold { day: 1, ..hold });
    });
    assert_ne!(other_day, held);
    let other_end = mutate(&mut sim, &|s| {
        s.held.insert(
            BAKER,
            Hold {
                original_end_minute: 781,
                ..hold
            },
        );
    });
    assert_ne!(other_end, held);
    let extension = mutate(&mut sim, &|s| s.counters.extension_minutes += 1);
    assert_ne!(extension, base);
    assert_eq!(sim.state_hash(), base);
}

/// Ereignissprung gleich vollem Lauf (Entwurf 13.1) mit allen neuen
/// Ereignisarten: Ruf bei Schichtbeginn am Kiosk, Halten ab dem letzten
/// Einlass mit dem Bäcker auf der Toilette, Ladenschluss mit Kehraus und
/// `shop.leave`, Bedienung nach dem Schluss mit Freigabe und Weckruf, Wegzug
/// des Verkäufers mit Neubau und Schluss samt Schlange, Bau von morgen.
/// Gleich sind alle Task-Ereignisse mit Zeit und der Hash an jedem
/// Haltepunkt des Skripts.
#[test]
fn hold_and_closing_match_fast_path() {
    let run = |fast: bool| {
        let (mut sim, _shift) = queued_before_shift();
        let bakery_floor = place(&sim, "bakery_floor");
        let bath = place(&sim, "apt_1_bath");
        let w = bakery_window(&sim);
        let mut events = sim.drain_task_events();
        let mut hashes = Vec::new();
        let mut segment = |sim: &mut SimWorld, until: SimTime, events: &mut Vec<TaskEvent>| {
            events.extend(run_collect(sim, until, fast));
            hashes.push((until, sim.state_hash()));
        };
        segment(
            &mut sim,
            back(w.last_entry, SimTime::TICKS_PER_MINUTE),
            &mut events,
        );
        add_second_customer(&mut sim, AgentId(8), bakery_floor);
        let idle = sim.spawn_agent(AgentId(9));
        let known = sim
            .world()
            .get::<KnownPlaces>(entity(&sim, AgentId(8)))
            .cloned()
            .unwrap();
        sim.place_agent(idle, bakery_floor, known);
        quiet(&mut sim, AgentId(9));
        move_agent(&mut sim, BAKER, bath);
        segment(
            &mut sim,
            back(w.closes, 2 * SimTime::TICKS_PER_MINUTE),
            &mut events,
        );
        assert!(state(&sim).held.contains_key(&BAKER));
        assert!(matches!(
            begin_task_with(&mut sim, AgentId(8), "shop.buy_bread", bakery_floor, &[]),
            BeginOutcome::Interacting { .. }
        ));
        events.extend(sim.drain_task_events());
        segment(
            &mut sim,
            w.closes + SimTime::TICKS_PER_MINUTE / 2,
            &mut events,
        );
        move_agent(&mut sim, BAKER, bakery_floor);
        events.extend(sim.drain_task_events());
        segment(&mut sim, w.closes + SimTime::TICKS_PER_HOUR, &mut events);
        // Kehraus, Weg hinaus, Bedienung nach dem Schluss, Freigabe.
        assert!(started(&events, AgentId(9), SHOP_LEAVE_TASK), "{events:#?}");
        assert!(paid_at(&events, AgentId(8)).is_some_and(|t| t >= w.closes));
        let st = state(&sim);
        assert!(st.held.is_empty());
        assert!(st.counters.extension_minutes > 0);
        assert!(st.counters.swept >= 1);
        // Niemand bleibt eingesperrt: eine Stunde nach dem Schluss ist keine
        // Kundschaft mehr in der Einheit.
        let spec = sim.world().resource::<BusinessCatalog>().0[&bakery()].clone();
        assert!(unit_customers(sim.world(), &spec).is_empty());
        // Wegzug des Verkäufers: Neubau, der Kiosk schließt.
        assert!(sim.despawn_agent(SHOPKEEPER));
        events.extend(sim.drain_task_events());
        segment(&mut sim, SimTime::at(1, 5, 0), &mut events);
        assert!(
            sim.world().resource::<Businesses>().by_account[&kiosk()]
                .counters
                .closings
                >= 1
        );
        (hashes, events)
    };
    let (full_hashes, full_events) = run(false);
    let (fast_hashes, fast_events) = run(true);
    assert_eq!(full_events.len(), fast_events.len());
    for (a, b) in full_events.iter().zip(&fast_events) {
        assert_eq!(a, b);
    }
    assert_eq!(full_hashes, fast_hashes);
}

/// Freigabe eines untätigen gehaltenen Bäckers (Entwurf 6.3, K4): Eine
/// Kundin ohne Task steht ab vor dem letzten Einlass im Laden, also wird der
/// Bäcker gehalten. Das Halten hat hier (von Hand nachgestellt) die Freizeit
/// verschluckt. Beim Schluss wird sie gekehrt, niemand ist mehr zu
/// bedienen: Freigabe im selben Tick, Planende zurück auf den Schluss, der
/// Plan gleich dem erzeugten (verschluckte Blöcke zurück), Weckruf im
/// Folgetick, keine Verlängerung.
#[test]
fn release_wakes_idle_staff_and_restores_plan() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let w = bakery_window(&sim);
    let close_minute = minute_of(w.closes);
    sim.run_until(back(w.last_entry, SimTime::TICKS_PER_MINUTE), true);
    add_customer(&mut sim, bakery_floor);
    sim.run_until(back(w.closes, 2 * SimTime::TICKS_PER_MINUTE), true);
    assert!(state(&sim).held.contains_key(&BAKER));
    let generated = generated_baker_plan(&sim);
    let baker = entity(&sim, BAKER);
    let mut plans = sim.world_mut().get_mut::<DayPlans>(baker).unwrap();
    let plan = plans.for_day_mut(0).unwrap();
    plan.set_work_end(close_minute - 1, 22 * 60);
    assert_ne!(*plan, generated);
    sim.run_until(w.closes + 1, false);
    let st = state(&sim);
    assert_eq!(st.counters.swept, 1);
    assert!(st.held.is_empty());
    assert_eq!(st.counters.extension_minutes, 0);
    assert!(
        st.days[&0].windows[&bakery_floor]
            .iter()
            .all(|w| w.phase == WindowPhase::Done)
    );
    let plans = sim.world().get::<DayPlans>(baker).unwrap();
    assert_eq!(plans.for_day(0), Some(&generated));
    let lod = sim.world().get::<crate::scheduler::SimLod>(baker).unwrap();
    assert_eq!(lod.next_wake, w.closes + 1);
}

/// Kauf-Task der Kandidaten-Tests (Abnahme #51): Brot kaufen ohne Heimweg,
/// mit den Laden-Bedingungen der Content-Tasks. Nur in [`buy_registry`],
/// damit die übrigen Tests dieselben Kandidaten sehen wie bisher.
const BUY_TASK: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_bread",
            name: "Brot kaufen (ohne Heimweg)",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            conditions: [ AdmissionOpenOnArrival("$shop"), StaffOnDuty("$shop") ],
            advertises: { "hunger": 35 },
            allowed_in: ["shop", "eat"],
            steps: [
                Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
                Interact(id: "checkout.pay", at: "$counter", discharges: ["$goods"]),
            ],
            max_duration: Minutes(30),
        ),
    ],
)
"#;

/// [`closing_registry`] mit [`BUY_TASK`].
fn buy_registry() -> Registry {
    let mut reg = closing_registry();
    reg.load_tasks_str(BUY_TASK).unwrap();
    reg
}

const BUY: &str = "test.buy_bread";

/// Kundin auf `at`, die die Bäckerei kennt.
fn add_customer_knowing_bakery(sim: &mut SimWorld, at: PlaceId) -> Entity {
    let customer = add_customer(sim, at);
    let bakery_floor = place(sim, "bakery_floor");
    sim.world_mut()
        .get_mut::<KnownPlaces>(customer)
        .unwrap()
        .remember(bakery_floor);
    customer
}

/// Ist `task` ein Kandidat der Kundin?
fn customer_candidate(sim: &SimWorld, task: &str) -> bool {
    crate::ai::candidates_for_test(sim.world(), CUSTOMER)
        .iter()
        .any(|c| c.task_id == task)
}

/// Abnahme #51 (Entwurf 13.1): Eine Kundin auf der Straße hat den Kauf als
/// Kandidaten, solange ihre geschätzte Ankunft vor dem letzten Einlass liegt,
/// bei Ankunft genau zum letzten Einlass nicht mehr. Die Grenze folgt aus dem
/// Weg von der Straße in den Laden; das Ende des Besuchs liegt an beiden
/// Zeitpunkten vor dem Ladenschluss.
#[test]
fn no_candidate_after_last_entry() {
    let reg = buy_registry();
    let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
    let street = place(&sim, "street_main");
    let bakery_floor = place(&sim, "bakery_floor");
    let customer = add_customer_knowing_bakery(&mut sim, street);
    let w = bakery_window(&sim);
    let route = sim
        .world()
        .resource::<PlaceIndex>()
        .route_ticks(street, bakery_floor, &agent_access(sim.world(), customer))
        .unwrap();
    assert!(route > 0);
    assert!(customer_candidate(&sim, BUY), "10:00");
    sim.run_until(back(w.last_entry, route + 1), true);
    assert!(
        customer_candidate(&sim, BUY),
        "Ankunft einen Tick vor dem letzten Einlass"
    );
    sim.run_until(back(w.last_entry, route), true);
    assert!(
        !customer_candidate(&sim, BUY),
        "Ankunft genau zum letzten Einlass"
    );
    assert_eq!(location(&sim, CUSTOMER), Some(street));
}

/// Abnahme #51 (Entwurf 13.1): Ohne Personal im Dienst ist der Laden für
/// Kundschaft geschlossen. Nach dem Wegzug des einzigen Bäckers sind weder
/// der Kauf noch `bakery.breakfast` Kandidaten, und von der Straße kommt
/// niemand hinein; vorher war der Kauf Kandidat.
#[test]
fn no_candidate_without_staff() {
    let reg = buy_registry();
    let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
    let street = place(&sim, "street_main");
    let bakery_floor = place(&sim, "bakery_floor");
    add_customer_knowing_bakery(&mut sim, street);
    assert!(customer_candidate(&sim, BUY));
    assert!(customer_candidate(&sim, "bakery.breakfast"));
    assert!(sim.despawn_agent(BAKER));
    sim.run_until(sim.now() + 2, true);
    assert!(!customer_candidate(&sim, BUY));
    assert!(!customer_candidate(&sim, "bakery.breakfast"));
    let view = sim.world().resource::<CustomerHoursView>().0.clone();
    assert_eq!(
        view.admits(bakery_floor, sim.now(), Some(street), AccessPurpose::Move),
        Some(false)
    );
    assert!(
        state(&sim).days[&0].windows[&bakery_floor]
            .iter()
            .all(|w| w.phase != WindowPhase::Open)
    );
}

/// Zwei Kundinnen stehen beim Schluss in der Schlange der Bäckerei, der
/// gehaltene Bäcker ist auf der Toilette: 30 Sekunden nach dem Schluss gilt
/// Phase `Closing`, `held` enthält den Bäcker.
fn closing_with_queue() -> (SimWorld, CustomerWindow) {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    let bath = place(&sim, "apt_1_bath");
    let w = bakery_window(&sim);
    let second = AgentId(8);
    let mut events = run_collect(
        &mut sim,
        back(w.last_entry, SimTime::TICKS_PER_MINUTE),
        true,
    );
    add_customer(&mut sim, bakery_floor);
    add_second_customer(&mut sim, second, bakery_floor);
    move_agent(&mut sim, BAKER, bath);
    events.extend(run_collect(
        &mut sim,
        back(w.closes, 2 * SimTime::TICKS_PER_MINUTE),
        true,
    ));
    for agent in [CUSTOMER, second] {
        assert!(matches!(
            begin_task_with(&mut sim, agent, "shop.buy_bread", bakery_floor, &[]),
            BeginOutcome::Interacting { .. }
        ));
        events.extend(sim.drain_task_events());
        run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
            events
                .iter()
                .any(|e| e.agent == agent && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
        });
    }
    while sim.now() < w.closes + SimTime::TICKS_PER_MINUTE / 2 {
        step_collect(&mut sim, &mut events);
    }
    (sim, w)
}

fn bakery_phase(sim: &SimWorld) -> WindowPhase {
    let floor = place(sim, "bakery_floor");
    state(sim).days[&0].windows[&floor][0].phase
}

/// Solange ein Fenster in Phase `Closing` steht, prüft `business_tick` die
/// Freigabe jeden Tick; der Fahrplan nennt dann `now` als nächsten Tick, so
/// springt der Ereignissprung nicht über eine Freigabe hinweg.
#[test]
fn closing_phase_is_a_schedule_term() {
    let (sim, _w) = closing_with_queue();
    assert_eq!(bakery_phase(&sim), WindowPhase::Closing);
    let now = sim.now();
    assert_eq!(
        sim.world().resource::<Businesses>().next_event_tick(now),
        Some(now)
    );
    assert_eq!(sim.next_event_tick(now), now);
}

/// Eingriff außerhalb des Zeitplans während `Closing` (Review #51): Beide
/// Wartenden ziehen auf einem Tick weg, an dem sonst nichts geschieht.
/// Voller Lauf und Ereignissprung geben gleich frei (gleiches Planende,
/// gleiche `extension_minutes`, gleicher Hash).
#[test]
fn despawn_during_closing_matches_fast_path() {
    let run = |fast: bool| {
        let (mut sim, w) = closing_with_queue();
        assert_eq!(bakery_phase(&sim), WindowPhase::Closing);
        assert!(state(&sim).held.contains_key(&BAKER));
        let at = sim.now() + 7;
        sim.run_until(at, fast);
        assert_eq!(sim.now(), at);
        assert_eq!(bakery_phase(&sim), WindowPhase::Closing);
        assert!(state(&sim).held.contains_key(&BAKER));
        let before = sim.state_hash();
        assert!(sim.despawn_agent(CUSTOMER));
        assert!(sim.despawn_agent(AgentId(8)));
        sim.run_until(at + 30 * SimTime::TICKS_PER_MINUTE, fast);
        let st = state(&sim);
        assert!(st.held.is_empty());
        assert_eq!(bakery_phase(&sim), WindowPhase::Done);
        let close_minute = minute_of(w.closes);
        (
            before,
            st.counters.extension_minutes,
            live_work_end(&sim, close_minute - 1),
            sim.state_hash(),
        )
    };
    let full = run(false);
    let fast = run(true);
    assert_eq!(full.0, fast.0, "gleicher Stand vor dem Eingriff");
    assert_eq!(full, fast);
    // Freigabe im Tick des Eingriffs: Planende auf die laufende Minute.
    assert!(full.1 > 0);
}

/// Echter Ladenschluss-Abbruch ohne `close_at` (Review #51, Entwurf 13.0):
/// Die Kundin steht mit unbezahltem Brot in der Schlange, der Bäcker zieht
/// weg, der Schluss kommt über den Fahrplan im Folgetick. Voller Lauf und
/// Ereignissprung geben dieselben Task-Ereignisse (darunter
/// `Aborted(ShopClosing)`, genau eine Rückgabe, `shop.leave`) und denselben
/// Hash.
#[test]
fn shop_closing_abort_matches_fast_path() {
    let run = |fast: bool| {
        let reg = closing_registry();
        let mut sim = closing_world(&reg, 3, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        add_customer(&mut sim, bakery_floor);
        begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
        let mut events = sim.drain_task_events();
        run_until_pred(&mut sim, &mut events, "Schlange", |_, events| {
            events
                .iter()
                .any(|e| e.agent == CUSTOMER && matches!(e.kind, TaskEventKind::QueueJoined { .. }))
        });
        let before = sim.state_hash();
        assert!(sim.despawn_agent(BAKER));
        let until = sim.now() + SimTime::TICKS_PER_HOUR;
        events.extend(run_collect(&mut sim, until, fast));
        assert_conserved(&sim);
        (before, events, sim.state_hash())
    };
    let (full_before, full_events, full_hash) = run(false);
    let (fast_before, fast_events, fast_hash) = run(true);
    assert_eq!(full_before, fast_before);
    let own = of(&full_events, CUSTOMER);
    assert!(
        own.iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
        "{full_events:#?}"
    );
    assert_eq!(
        own.iter()
            .filter(|e| matches!(e.kind, TaskEventKind::GoodsReturned { .. }))
            .count(),
        1
    );
    assert!(started(&full_events, CUSTOMER, SHOP_LEAVE_TASK));
    assert_eq!(full_events, fast_events);
    assert_eq!(full_hash, fast_hash);
}

// ---------------------------------------------------------------------------
// Handwerker im Laden (Issue #54, Entwurf 7.3, Commit 5b)
// ---------------------------------------------------------------------------

/// Heizkörper im Verkaufsraum der Bäckerei, Werkbank in der Werkstatt.
const SHOP_RADIATOR: ObjectId = ObjectId(30);
const CRAFT_BENCH: ObjectId = ObjectId(31);

/// Wie [`closing_registry`], dazu die Werkstatt `craft_shop` in der
/// Außenwelt (Tram 15 min ab der Straße) und ein Handwerker in `apt_1`.
fn craft_closing_registry() -> Registry {
    let district = closing_district()
        .replacen(
            "name: \"Wohnung 1\",",
            "name: \"Wohnung 1\",\n                    occupancy: Some(Household(members: [\"craftsman\"])),",
            1,
        )
        .replacen(
            "    portals: [",
            "    outside_world: [\n        AbstractPlaceDef(id: \"craft_shop\", name: \"Werkstatt\", kind: \"craft_shop\"),\n    ],\n    portals: [\n        PortalDef(a: \"street_main\", b: \"craft_shop\", kind: Tram(minutes: 15), position: None),",
            1,
        );
    registry_with(&district)
}

/// [`closing_world`] mit Heizkörper in der Bäckerei und Werkbank; der
/// Handwerker entsteht über die Belegung von `apt_1`.
fn craft_closing_world(seed: u64, start: SimTime) -> (SimWorld, AgentId) {
    let reg = craft_closing_registry();
    let mut sim = SimWorld::new(seed, &reg);
    sim.run_until(start, true);
    let bakery = place(&sim, "bakery_floor");
    let kiosk = place(&sim, "kiosk_floor");
    for (id, ty, at) in [
        (BAKERY_DISPLAY, "bakery_display", bakery),
        (BAKERY_COUNTER, "bakery_counter", bakery),
        (BAKERY_QUEUE, "queue", bakery),
        (SHOP_RADIATOR, "radiator", bakery),
        (KIOSK_DISPLAY, "kiosk_display", kiosk),
        (KIOSK_COUNTER, "kiosk_counter", kiosk),
        (KIOSK_QUEUE, "queue", kiosk),
        (CRAFT_BENCH, "craft_bench", place(&sim, "craft_shop")),
    ] {
        sim.spawn_object(id, ty, at).unwrap();
    }
    let baker = spawn_role_agent(&mut sim, BAKER.raw(), "baker", Some(bakery), bakery);
    set_needs(&mut sim, baker, &[]);
    let shopkeeper = spawn_role_agent(&mut sim, SHOPKEEPER.raw(), "shopkeeper", Some(kiosk), kiosk);
    set_needs(&mut sim, shopkeeper, &[]);
    sim.populate_district(&reg, "ai_test").unwrap();
    quiet(&mut sim, BAKER);
    quiet(&mut sim, SHOPKEEPER);
    let craftsman = sim
        .world()
        .resource::<crate::craft::CraftCatalog>()
        .staff_of("ai_test")[0];
    (sim, craftsman)
}

/// Heizkörper der Bäckerei kaputt, Auftrag vom Eigentümer; läuft, bis der
/// Handwerker am Heizkörper repariert.
fn repairing_in_bakery(seed: u64) -> (SimWorld, AgentId, Vec<TaskEvent>) {
    let (mut sim, craftsman) = craft_closing_world(seed, SimTime::at(0, 9, 0));
    assert!(sim.fail_object_for_test(SHOP_RADIATOR));
    let now = sim.now();
    crate::craft::place_order(
        sim.world_mut(),
        crate::craft::OrderRequest {
            object: SHOP_RADIATOR,
            payer: AccountId::owner("ai_test", "landlord_a"),
            origin: crate::craft::JobOrigin::OwnerPolicy,
            defect: None,
        },
        now,
    )
    .unwrap();
    let mut events = Vec::new();
    run_until_pred(&mut sim, &mut events, "Reparatur", |sim, _| {
        doing(sim, craftsman, "repair.radiator")
    });
    (sim, craftsman, events)
}

/// 13.2 `repair_in_shop_survives_closing` (7.3, Kritik 1 I7, Kritik 2 W2):
/// Schließt die Bäckerei während der Reparatur, ist der Handwerker keine
/// Kundschaft: kein Vorabbruch und kein Hinauskehren, `must_leave` greift
/// nicht, das Personal wird seinetwegen nicht gehalten, und der Auftrag wird
/// fertig.
#[test]
fn repair_in_shop_survives_closing() {
    let (mut sim, craftsman, mut events) = repairing_in_bakery(4);
    let close = sim.now() + 2;
    close_at(&mut sim, &bakery(), close);
    while sim.now() <= close + 1 {
        step_collect(&mut sim, &mut events);
    }
    assert!(doing(&sim, craftsman, "repair.radiator"));
    let entity = entity(&sim, craftsman);
    assert_eq!(
        crate::business::must_leave(sim.world(), craftsman, entity),
        None
    );
    assert!(customers_in(sim.world(), &bakery()).is_empty());
    run_until_pred(&mut sim, &mut events, "Reparatur fertig", |sim, _| {
        sim.craft_jobs().active.is_empty()
    });
    assert_eq!(sim.craft_jobs().counters.done, 1);
    assert!(
        !of(&events, craftsman)
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:#?}"
    );
    assert_eq!(state(&sim).counters.swept, 0);
    assert!(state(&sim).held.is_empty());
    assert_eq!(state(&sim).counters.extension_minutes, 0);
}

/// 13.2 `household_only_move_with_shop_leave` (1.9, Kritik 2 K11): Endet der
/// Auftrag nach Ladenschluss, während der Handwerker im Laden steht (hier:
/// anders heil, Storno ohne Kosten), ist er Kundschaft im geschlossenen
/// Laden: `shop.leave` führt ihn hinaus, er sitzt nicht fest.
#[test]
fn household_only_move_with_shop_leave() {
    let (mut sim, craftsman, mut events) = repairing_in_bakery(4);
    let close = sim.now() + 2;
    close_at(&mut sim, &bakery(), close);
    while sim.now() <= close + 1 {
        step_collect(&mut sim, &mut events);
    }
    assert!(sim.set_object_flag(SHOP_RADIATOR, "broken", false));
    assert!(sim.craft_jobs().active.is_empty());
    assert_eq!(sim.craft_jobs().counters.stale_cancelled, 1);
    events.extend(sim.drain_task_events());
    assert!(
        of(&events, craftsman)
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::OrderCancelled)),
        "{events:#?}"
    );
    let street = place(&sim, "street_main");
    run_until_pred(&mut sim, &mut events, "Weg hinaus", |sim, _| {
        location(sim, craftsman) == Some(street)
    });
    assert!(started(&events, craftsman, SHOP_LEAVE_TASK), "{events:#?}");
    assert!(!penalized(&sim, craftsman, crate::craft::CRAFT_JOB_TASK));
}

// ---------------------------------------------------------------------------
// Nacharbeiten zu den Betrieben (Issue #100, Notiz 0052)
// ---------------------------------------------------------------------------

const BAKERY_OVEN: ObjectId = ObjectId(17);
const BAKE: &str = "oven.bake";

fn minutes(n: u64) -> u64 {
    n * SimTime::TICKS_PER_MINUTE
}

/// Entnimmt der Auslage `object` alles von `good` (Verbrauch, die Erhaltung
/// bleibt gewahrt).
fn sell_out(sim: &mut SimWorld, object: ObjectId, good: &str) {
    let stock: Vec<_> = sim
        .world()
        .resource::<Items>()
        .in_object(object)
        .filter(|(_, i)| i.good == good)
        .map(|(item, i)| ItemChange::Consume { item, qty: i.qty })
        .collect();
    assert!(!stock.is_empty(), "{good}");
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&stock)
        .unwrap();
}

/// Beginnt die Interaktion `id` am Objekt `object` als Ein-Schritt-Task.
fn begin_single(sim: &mut SimWorld, agent: AgentId, id: &str, object: ObjectId) -> BeginOutcome {
    let e = entity(sim, agent);
    let access = agent_access(sim.world(), e);
    let choice = TaskChoice {
        task_id: id.to_owned(),
        bindings: BTreeMap::from([(
            crate::tasks::OBJECT_BINDING.to_owned(),
            Binding::Object(object),
        )]),
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), agent, e, choice, &access);
    crate::queues::settle_queues(sim.world_mut());
    outcome
}

/// Bäckerei mit Ofen und leerer Brotauslage; eine Kundin ohne Task hält den
/// Bäcker, zwei Minuten vor dem Schluss.
fn held_baker_world(seed: u64, fast: bool) -> (SimWorld, CustomerWindow) {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, seed, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    sim.spawn_object(BAKERY_OVEN, "bakery_oven", bakery_floor)
        .unwrap();
    sell_out(&mut sim, BAKERY_DISPLAY, "bread");
    let w = bakery_window(&sim);
    sim.run_until(back(w.last_entry, minutes(1)), fast);
    add_customer(&mut sim, bakery_floor);
    sim.run_until(back(w.closes, minutes(2)), fast);
    assert!(state(&sim).held.contains_key(&BAKER));
    (sim, w)
}

fn interaction_end(sim: &SimWorld, agent: AgentId) -> Option<SimTime> {
    sim.world()
        .get::<crate::objects::ActiveInteraction>(entity(sim, agent))
        .map(|a| a.ends_at)
}

/// #100, Punkt 1: Ein gehaltener Bäcker beginnt zu backen, geklemmt auf das
/// gehaltene Blockende. Mit der Freigabe zum Schluss endet das Backen mit dem
/// neuen Planende, regulär und mit Ware; danach ist Feierabend. Voller Lauf
/// und Ereignissprung gleich.
#[test]
fn release_ends_running_duty_at_the_new_block_end() {
    let run = |fast: bool| {
        let (mut sim, w) = held_baker_world(11, fast);
        let close_minute = minute_of(w.closes);
        let BeginOutcome::Interacting { ends_at } =
            begin_single(&mut sim, BAKER, BAKE, BAKERY_OVEN)
        else {
            panic!("Backen beginnt nicht");
        };
        // Geklemmt auf das gehaltene Ende, nach dem Schluss.
        assert!(ends_at > w.closes + minutes(1), "{ends_at:?} {w:?}");
        let mut events = run_collect(&mut sim, w.closes + 1, fast);
        assert!(state(&sim).held.is_empty(), "freigegeben");
        assert_eq!(live_work_end(&sim, close_minute - 1), close_minute);
        // Planende ist der Schluss-Tick selbst: Ende im nächsten Tick.
        assert_eq!(interaction_end(&sim, BAKER), Some(w.closes + 1));
        events.extend(run_collect(&mut sim, w.closes + minutes(30), fast));
        let ended: Vec<SimTime> = of(&events, BAKER)
            .iter()
            .filter(|e| e.task_id == BAKE && e.kind == TaskEventKind::Finished)
            .map(|e| e.at)
            .collect();
        assert_eq!(ended.len(), 1, "{events:#?}");
        assert!(ended[0] <= w.closes + 2, "{ended:?}");
        assert!(state(&sim).counters.produced["bread"] > 0);
        assert_eq!(state(&sim).counters.extension_minutes, 0);
        assert_conserved(&sim);
        (events, sim.state_hash())
    };
    assert_eq!(run(false), run(true));
}

/// #100, Punkt 1, Freigabe mitten in der Minute nach dem Schluss: Die Pflicht
/// endet zur aufgerundeten Minute, und genau die zählt als Verlängerung.
#[test]
fn release_after_closing_ends_duty_at_the_rounded_minute() {
    let (mut sim, w) = closing_with_queue();
    let close_minute = minute_of(w.closes);
    let bakery_floor = place(&sim, "bakery_floor");
    sim.spawn_object(BAKERY_OVEN, "bakery_oven", bakery_floor)
        .unwrap();
    sell_out(&mut sim, BAKERY_DISPLAY, "bread");
    // Die Wartenden ziehen weg; im selben Tick beginnt er zu backen.
    let e = entity(&sim, BAKER);
    let known = sim.world().get::<KnownPlaces>(e).cloned().unwrap();
    sim.place_agent(e, bakery_floor, known);
    assert!(sim.despawn_agent(CUSTOMER));
    assert!(sim.despawn_agent(AgentId(8)));
    let BeginOutcome::Interacting { ends_at } = begin_single(&mut sim, BAKER, BAKE, BAKERY_OVEN)
    else {
        panic!("Backen beginnt nicht");
    };
    let released = sim.now();
    sim.step();
    assert_eq!(bakery_phase(&sim), WindowPhase::Done);
    let end = live_work_end(&sim, close_minute - 1);
    assert_eq!(end, minute_ceil(released));
    let end_tick = at_minute(0, end);
    assert!(
        end_tick < ends_at,
        "gekürzt: {end_tick:?} gegen {ends_at:?}"
    );
    assert_eq!(interaction_end(&sim, BAKER), Some(end_tick));
    let task = sim.world().get::<CurrentTask>(e).unwrap();
    assert_eq!(task.expected_end, end_tick);
    assert_eq!(
        state(&sim).counters.extension_minutes,
        u64::from(end - close_minute)
    );
}

/// #100, Punkt 3 (Bäcker auf der Toilette während des Haltens), mit echter
/// Interaktion: Er wird gehalten, und die Freigabe kürzt nur Pflichten. Die
/// Toilette endet, wann sie enden sollte.
#[test]
fn held_baker_on_the_toilet_is_not_cut_short() {
    let (mut sim, w) = held_baker_world(11, true);
    let bath = place(&sim, "apt_1_bath");
    move_agent(&mut sim, BAKER, bath);
    sim.run_until(back(w.closes, minutes(1) / 2), true);
    let BeginOutcome::Interacting { ends_at } =
        begin_single(&mut sim, BAKER, "toilet.use", ObjectId(4))
    else {
        panic!("Toilette beginnt nicht");
    };
    assert!(ends_at > w.closes + 1, "{ends_at:?}");
    assert!(state(&sim).held.contains_key(&BAKER));
    let mut events = run_collect(&mut sim, w.closes + 1, false);
    assert!(state(&sim).held.is_empty(), "freigegeben");
    assert_eq!(interaction_end(&sim, BAKER), Some(ends_at));
    events.extend(run_collect(&mut sim, ends_at + 2, false));
    assert!(
        of(&events, BAKER)
            .iter()
            .any(|e| e.task_id == "toilet.use" && e.kind == TaskEventKind::Finished),
        "{events:#?}"
    );
}

/// #100, Punkt 3: Ein echter Ruf bricht das Backen ab. Es entsteht keine Ware
/// und keine Zutatenbuchung; der Bäcker kassiert, das Brot der Kundin ist
/// bezahlt.
#[test]
fn real_call_aborts_baking_without_goods() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 5, SimTime::at(0, 10, 0));
    let bakery_floor = place(&sim, "bakery_floor");
    sim.spawn_object(BAKERY_OVEN, "bakery_oven", bakery_floor)
        .unwrap();
    sell_out(&mut sim, BAKERY_DISPLAY, "breakfast");
    let ingredients = |sim: &SimWorld| {
        sim.bookings()
            .iter()
            .filter(|b| matches!(b.purpose, BookingPurpose::Ingredients { .. }))
            .count()
    };
    let (booked, produced) = (ingredients(&sim), state(&sim).counters.produced.clone());
    assert!(matches!(
        begin_single(&mut sim, BAKER, BAKE, BAKERY_OVEN),
        BeginOutcome::Interacting { .. }
    ));
    add_customer(&mut sim, bakery_floor);
    begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
    let mut events = sim.drain_task_events();
    run_until_pred(&mut sim, &mut events, "Zahlung", |_, events| {
        paid_at(events, CUSTOMER).is_some()
    });
    let baker: Vec<_> = of(&events, BAKER)
        .into_iter()
        .filter(|e| e.task_id == BAKE)
        .map(|e| e.kind.clone())
        .collect();
    let interrupted = baker
        .iter()
        .position(|k| {
            *k == TaskEventKind::InterruptedBy {
                kind: EventKind::CustomerWaiting,
                priority: DecisionBalance::default().customer_waiting_priority,
            }
        })
        .expect("unterbrochen");
    assert_eq!(
        baker[interrupted + 1],
        TaskEventKind::Aborted(AbortReason::Interrupted)
    );
    assert!(!penalized(&sim, BAKER, BAKE));
    assert_eq!(ingredients(&sim), booked, "keine Zutaten");
    assert_eq!(state(&sim).counters.produced, produced, "keine Ware");
    assert_conserved(&sim);
}

/// #100, Punkt 3: Der andere Bäcker zieht weg, während beide gehalten werden
/// (vor dem Schluss und in Phase `Closing`). Der Neubau lässt den
/// verbliebenen `held`-Eintrag stehen, und er wird später freigegeben, mit
/// dem Planende aus dem erzeugten Plan plus Verlängerung.
#[test]
fn hold_survives_a_rebuild_and_is_released() {
    let colleague = AgentId(2);
    for during_closing in [false, true] {
        let reg = closing_registry();
        let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        let bath = place(&sim, "apt_1_bath");
        spawn_role_agent(
            &mut sim,
            colleague.raw(),
            "baker",
            Some(bakery_floor),
            bakery_floor,
        );
        quiet(&mut sim, colleague);
        let w = bakery_window(&sim);
        sim.run_until(back(w.last_entry, minutes(1)), true);
        add_customer(&mut sim, bakery_floor);
        for b in [BAKER, colleague] {
            move_agent(&mut sim, b, bath);
        }
        sim.run_until(back(w.closes, minutes(3)), true);
        let held = state(&sim).held.clone();
        assert!(held.contains_key(&BAKER), "{held:?}");
        begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
        if during_closing {
            sim.run_until(w.closes + minutes(1), true);
            assert_eq!(bakery_phase(&sim), WindowPhase::Closing);
        } else {
            sim.run_until(back(w.closes, minutes(2)), true);
            assert_eq!(bakery_phase(&sim), WindowPhase::Open);
        }
        assert!(sim.despawn_agent(colleague));
        assert_eq!(
            state(&sim).held.get(&BAKER),
            held.get(&BAKER),
            "Eintrag bleibt (Closing: {during_closing})"
        );
        assert!(!state(&sim).held.contains_key(&colleague));
        sim.run_until(w.closes + minutes(60), true);
        let st = state(&sim);
        assert!(st.held.is_empty(), "freigegeben ({during_closing})");
        assert_eq!(bakery_phase(&sim), WindowPhase::Done);
        let own_end = held[&BAKER].original_end_minute;
        let end = live_work_end(&sim, own_end - 1);
        assert_eq!(
            u64::from(end - own_end),
            st.counters.extension_minutes,
            "Verlängerung am Planende ({during_closing})"
        );
        assert_conserved(&sim);
    }
}

/// #100, Punkt 3: Natürlicher Ladenschluss (über den Fahrplan, ohne
/// `close_at`) mit einer Kundin, die unbezahltes Brot trägt und weder ansteht
/// noch an der Kasse ist: „Laden schließt“ genau zum Schluss, genau eine
/// Rückgabe, kein Malus, danach hinaus. Mit und ohne Ereignissprung gleich.
#[test]
fn natural_closing_returns_goods_carried_outside_the_queue() {
    let reg = closing_registry();
    let attempt = |lead: u64, fast: bool| {
        let mut sim = closing_world(&reg, 1, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        let w = bakery_window(&sim);
        sim.run_until(back(w.last_entry, minutes(1)), fast);
        add_customer(&mut sim, bakery_floor);
        sim.run_until(back(w.closes, lead), fast);
        begin_customer_task(&mut sim, "test.two_takes", bakery_floor);
        let mut events = run_collect(&mut sim, w.closes, fast);
        let carries = sim
            .world()
            .resource::<Items>()
            .carried_by(CUSTOMER)
            .any(|(_, i)| matches!(i.status, ItemStatus::Unpaid { .. }));
        if !(carries && doing(&sim, CUSTOMER, "goods.take_breakfast")) {
            return None;
        }
        assert!(
            sim.world()
                .resource::<crate::queues::Queues>()
                .queue_of(CUSTOMER)
                .is_none()
        );
        events.extend(run_collect(&mut sim, w.closes + minutes(20), fast));
        let floor = location(&sim, CUSTOMER);
        assert_ne!(floor, Some(bakery_floor), "draußen");
        assert!(!penalized(&sim, CUSTOMER, "test.two_takes"));
        assert_conserved(&sim);
        Some((events, w.closes, sim.state_hash()))
    };
    let (lead, full) = (2..minutes(1))
        .step_by(2)
        .find_map(|lead| attempt(lead, false).map(|run| (lead, run)))
        .expect("Schluss in der zweiten Entnahme");
    let (events, closes, _) = &full;
    let own = of(events, CUSTOMER);
    assert!(
        own.iter()
            .any(|e| e.at == *closes && e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
        "{own:#?}"
    );
    let returned = own
        .iter()
        .filter(|e| matches!(e.kind, TaskEventKind::GoodsReturned { .. }))
        .count();
    assert_eq!(returned, 1);
    assert!(started(events, CUSTOMER, SHOP_LEAVE_TASK));
    assert_eq!(attempt(lead, true).as_ref(), Some(&full));
}

/// #100, Punkt 3: Tageswechsel in Phase `Closing`. Der Laden schließt (von
/// Hand gelegt) um 23:25, eine Kundin steht an, der Bäcker kommt nicht. Um
/// Mitternacht steht das Fenster weiter in `Closing`, der Bäcker ist gehalten;
/// nach ihrer Ungeduld ist es `Done`, der Bäcker frei, und der Bau von morgen
/// läuft normal. Mit und ohne Ereignissprung gleich.
///
/// Mit dem heutigen Content kommt das nicht vor: Arbeitsblöcke enden
/// spätestens um 23:30 (`MAX_WORK_END_MINUTE`), die Geduld reicht höchstens
/// 20 Minuten. Der Test setzt sie auf eine Stunde.
#[test]
fn day_change_during_closing_still_releases() {
    let run =
        |fast: bool| {
            let mut reg = closing_registry();
            // Sonst räumt die Laufkundschaft um 23:00 die Brotauslage leer.
            reg.balance.businesses.walk_in.clear();
            let queues = &mut reg.balance.queues;
            queues.patience_base_minutes = 60;
            queues.patience_min_minutes = 60;
            queues.patience_max_minutes = 60;
            let mut sim = closing_world(&reg, 11, SimTime::at(0, 10, 0));
            let bakery_floor = place(&sim, "bakery_floor");
            let bath = place(&sim, "apt_1_bath");
            let closes = SimTime::at(0, 23, 25);
            let own_end = live_work_end(&sim, minute_of(sim.now()));
            // Spätschicht bis 23:28 im lebenden Plan, Fenster bis 23:25.
            let baker = entity(&sim, BAKER);
            sim.world_mut()
                .get_mut::<DayPlans>(baker)
                .unwrap()
                .for_day_mut(0)
                .unwrap()
                .set_work_end(own_end - 1, 23 * 60 + 28);
            close_at(&mut sim, &bakery(), closes);
            for id in [BAKER, SHOPKEEPER] {
                let e = entity(&sim, id);
                schedule_wake(sim.world_mut(), id, e, SimTime::at(1, 2, 0));
            }
            move_agent(&mut sim, BAKER, bath);
            sim.run_until(back(closes, minutes(2)), fast);
            let customer = add_customer(&mut sim, bakery_floor);
            schedule_wake(sim.world_mut(), CUSTOMER, customer, SimTime::at(1, 2, 0));
            let began = begin_customer_task(&mut sim, "shop.buy_bread", bakery_floor);
            assert!(matches!(began, BeginOutcome::Interacting { .. }));
            let midnight = SimTime::at(1, 0, 0);
            sim.run_until(midnight + 1, fast);
            assert_eq!(bakery_phase(&sim), WindowPhase::Closing, "über Mitternacht");
            let held = state(&sim).held.get(&BAKER).copied();
            assert_eq!(held.map(|h| h.day), Some(0), "{held:?}");
            let mut events = run_collect(&mut sim, midnight + minutes(60), fast);
            assert_eq!(bakery_phase(&sim), WindowPhase::Done);
            assert!(state(&sim).held.is_empty());
            assert!(
                of(&events, CUSTOMER).iter().any(|e| e.at > midnight
                    && e.kind == TaskEventKind::Aborted(AbortReason::Impatience)),
                "{events:#?}"
            );
            assert_ne!(location(&sim, CUSTOMER), Some(bakery_floor), "draußen");
            events.extend(run_collect(&mut sim, SimTime::at(1, 5, 0), fast));
            assert_eq!(state(&sim).days.keys().copied().collect::<Vec<_>>(), [1, 2]);
            assert_conserved(&sim);
            (events, sim.state_hash())
        };
    assert_eq!(run(false), run(true));
}

/// #100, Punkt 3: Der gehaltene Bäcker zieht in Phase `Closing` weg, während
/// zwei Kundinnen anstehen. Niemand bedient sie mehr: Beide gehen aus
/// Ungeduld, geben ihr Brot genau einmal zurück und verlassen den Laden; das
/// Fenster wird `Done`, ohne neues Fenster. Mit und ohne Ereignissprung
/// gleich.
#[test]
fn held_baker_leaves_town_during_closing() {
    let run = |fast: bool| {
        let (mut sim, _) = closing_with_queue();
        let bakery_floor = place(&sim, "bakery_floor");
        assert_eq!(bakery_phase(&sim), WindowPhase::Closing);
        assert!(state(&sim).held.contains_key(&BAKER));
        assert!(sim.despawn_agent(BAKER));
        assert!(state(&sim).held.is_empty());
        assert_eq!(bakery_phase(&sim), WindowPhase::Closing, "bleibt");
        let until = sim.now() + minutes(45);
        let events = run_collect(&mut sim, until, fast);
        for agent in [CUSTOMER, AgentId(8)] {
            let own = of(&events, agent);
            let returned = own
                .iter()
                .filter(|e| matches!(e.kind, TaskEventKind::GoodsReturned { .. }))
                .count();
            assert_eq!(returned, 1, "{agent}: {own:#?}");
            assert!(paid_at(&events, agent).is_none());
            assert_ne!(location(&sim, agent), Some(bakery_floor), "{agent}");
        }
        let windows = &state(&sim).days[&0].windows[&bakery_floor];
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].phase, WindowPhase::Done);
        assert_eq!(state(&sim).counters.extension_minutes, 0);
        assert_conserved(&sim);
        (events, sim.state_hash())
    };
    assert_eq!(run(false), run(true));
}

/// #100, Punkt 3 (Lieferausfall I8): Ist der Imbiss ausverkauft und fällt die
/// Lieferung aus, ist `kiosk.snack` kein Kandidat. Kommt wieder Ware, ist er
/// es wieder.
#[test]
fn sold_out_kiosk_offers_no_snack() {
    let reg = closing_registry();
    let mut sim = closing_world(&reg, 4, SimTime::at(0, 10, 0));
    let street = place(&sim, "street_main");
    let kiosk_floor = place(&sim, "kiosk_floor");
    // Der Imbiss braucht einen Stehtisch im Kiosk.
    sim.spawn_object(ObjectId(25), "standing_table", kiosk_floor)
        .unwrap();
    let customer = add_customer(&mut sim, street);
    sim.world_mut()
        .get_mut::<KnownPlaces>(customer)
        .unwrap()
        .remember(kiosk_floor);
    let suspend = |sim: &mut SimWorld, on: bool| {
        sim.world_mut()
            .resource_mut::<Businesses>()
            .suspend_deliveries_for_test(&kiosk(), "snack", on);
    };
    assert!(customer_candidate(&sim, "kiosk.snack"), "mit Bestand");
    suspend(&mut sim, true);
    sell_out(&mut sim, KIOSK_DISPLAY, "snack");
    assert!(!customer_candidate(&sim, "kiosk.snack"), "ausverkauft");
    // Auch nach vollen Stunden kommt nichts.
    sim.run_until(SimTime::at(0, 13, 1), true);
    assert!(!customer_candidate(&sim, "kiosk.snack"), "Lieferausfall");
    suspend(&mut sim, false);
    sim.run_until(SimTime::at(0, 16, 30), true);
    assert!(customer_candidate(&sim, "kiosk.snack"), "wieder beliefert");
    assert_conserved(&sim);
}

/// #100, Punkt 3 (B1): `ProduceGoods` ändert die Werbung von `oven.bake`
/// nicht. Sie bleibt `duty: 45`, und der Pflicht-Term hängt nicht daran, wie
/// viel fehlt.
#[test]
fn baking_advertises_the_same_for_any_shortfall() {
    let reg = closing_registry();
    assert_eq!(
        reg.interactions[BAKE].advertises,
        BTreeMap::from([("duty".to_owned(), 45)])
    );
    let duty_with = |sold_out: bool| {
        let mut sim = closing_world(&reg, 5, SimTime::at(0, 10, 0));
        let bakery_floor = place(&sim, "bakery_floor");
        sim.spawn_object(BAKERY_OVEN, "bakery_oven", bakery_floor)
            .unwrap();
        if sold_out {
            sell_out(&mut sim, BAKERY_DISPLAY, "bread");
            sell_out(&mut sim, BAKERY_DISPLAY, "breakfast");
        } else {
            let (item, _) = sim
                .world()
                .resource::<Items>()
                .in_object(BAKERY_DISPLAY)
                .find(|(_, i)| i.good == "bread")
                .unwrap();
            sim.world_mut()
                .resource_mut::<Items>()
                .apply(&[ItemChange::Consume { item, qty: 1 }])
                .unwrap();
        }
        let bake = crate::ai::candidates_for_test(sim.world(), BAKER)
            .into_iter()
            .find(|c| c.task_id == BAKE)
            .expect("Backen ist Kandidat");
        assert!(bake.duty > 0.0);
        (bake.duty, bake.need_terms.len())
    };
    assert_eq!(duty_with(false), duty_with(true));
}
