//! Ruf bei Schichtbeginn, Ladenschluss, Weg hinaus und Halten des Personals
//! (Issue #51, Entwurf 6.3, 6.4, 7) im Testviertel mit Bäckerei und Kiosk.

use super::*;
use crate::ai::{KnownPlaces, agent_access};
use crate::events::Calls;
use crate::execution::{
    BeginOutcome, TaskChoice, TaskEvent, TaskEventKind, begin_task, schedule_wake,
};
use crate::population::{Household, HouseholdMember, Households};
use crate::tasks::Binding;
use crate::test_support::{DISTRICT, place, set_needs, spawn_role_agent};
use crate::world::SimWorld;
use city_core::{HouseholdId, ObjectId};
use std::path::Path;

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
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let district = DISTRICT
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
        );
    reg.load_district_str(&district).unwrap();
    reg.balance.goods.restock_on_demand = false;
    reg
}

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
            home,
            members: vec![CUSTOMER],
        },
    );
    quiet(sim, CUSTOMER);
    entity
}

/// Beginnt `task_id` für die Kundin mit `shop` (und `home`) als Bindings,
/// ohne Bewertung, und schließt die Schlangen ab.
fn begin_customer_task(sim: &mut SimWorld, task_id: &str, shop: PlaceId) -> BeginOutcome {
    let customer = entity(sim, CUSTOMER);
    let bindings = BTreeMap::from([
        ("shop".to_owned(), Binding::Place(shop)),
        (
            "home".to_owned(),
            Binding::Place(place(sim, "apt_1_living")),
        ),
    ]);
    let access = agent_access(sim.world(), customer);
    let choice = TaskChoice {
        task_id: task_id.to_owned(),
        bindings,
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), CUSTOMER, customer, choice, &access);
    crate::queues::settle_queues(sim.world_mut());
    outcome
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
