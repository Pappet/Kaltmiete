use super::*;

/// Die einzige Interaktion, die einen Gegenstand reserviert.
const PICK_UP: &str = "item.pick_up";

fn key(o: u32) -> ReservationKey {
    SlotKey::new(ObjectId(o), "use").into()
}

#[test]
fn reserve_renew_release_keep_indices_in_sync() {
    let mut r = Reservations::default();
    r.reserve(AgentId(1), key(1), SimTime(100)).unwrap();
    assert_eq!(r.reserve(AgentId(2), key(1), SimTime(50)), Err(AgentId(1)));
    assert_eq!(r.holder(&key(1)), Some(AgentId(1)));
    assert_eq!(r.next_expiry(), Some(SimTime(100 + RESERVATION_TOLERANCE)));

    // Neue Reservierung ersetzt die alte desselben Agenten.
    r.reserve(AgentId(1), key(2), SimTime(10)).unwrap();
    assert_eq!(r.holder(&key(1)), None);
    assert_eq!(r.len(), 1);
    assert_eq!(r.next_expiry(), Some(SimTime(10 + RESERVATION_TOLERANCE)));

    r.renew(AgentId(1), SimTime(300));
    assert_eq!(r.of(AgentId(1)).unwrap().eta, SimTime(300));
    assert_eq!(r.next_expiry(), Some(SimTime(300 + RESERVATION_TOLERANCE)));
    assert!(
        r.expired(SimTime(300 + RESERVATION_TOLERANCE - 1))
            .is_empty()
    );
    assert_eq!(
        r.expired(SimTime(300 + RESERVATION_TOLERANCE)),
        vec![AgentId(1)]
    );

    assert!(r.check(&key(2), AgentId(1)).is_ok());
    assert!(matches!(
        r.check(&key(2), AgentId(3)),
        Err(InteractionError::SlotReserved { by: AgentId(1), .. })
    ));

    assert!(r.release(AgentId(1)).is_some());
    assert!(r.is_empty() && r.next_expiry().is_none() && r.holder(&key(2)).is_none());
}

/// Die Suche ohne Schlüssel findet denselben Inhaber wie die mit.
#[test]
fn slot_holder_matches_holder() {
    let mut r = Reservations::default();
    let slots = [(1, "b"), (2, "a"), (2, "c"), (3, "a")];
    for (agent, (object, slot)) in (1..).zip(slots) {
        let key = SlotKey::new(ObjectId(object), slot);
        r.reserve(AgentId(agent), key, SimTime(10)).unwrap();
    }
    r.reserve(AgentId(9), ItemId(2), SimTime(10)).unwrap();
    for object in 0..5 {
        for slot in ["", "a", "b", "c", "d"] {
            let key = SlotKey::new(ObjectId(object), slot).into();
            let found = r.slot_holder(ObjectId(object), slot);
            assert_eq!(found, r.holder(&key), "{object} {slot}");
        }
    }
    assert_eq!(r.slot_holder(ObjectId(2), "c"), Some(AgentId(3)));
}

/// Issue #79: Ein Gegenstand lässt sich wie ein Slot reservieren; je Agent
/// bleibt es bei einer Reservierung.
#[test]
fn items_are_reserved_like_slots() {
    let mut r = Reservations::default();
    let bottle = ReservationKey::from(ItemId(7));
    r.reserve(AgentId(1), ItemId(7), SimTime(100)).unwrap();
    assert_eq!(r.holder(&bottle), Some(AgentId(1)));
    assert_eq!(bottle.object(), None);
    assert_eq!(
        r.reserve(AgentId(2), ItemId(7), SimTime(50)),
        Err(AgentId(1))
    );
    assert_eq!(
        r.check(&bottle, AgentId(2)),
        Err(InteractionError::ItemReserved {
            item: ItemId(7),
            by: AgentId(1)
        })
    );
    assert!(r.check(&bottle, AgentId(1)).is_ok());
    // Gegenstand und Objekt mit derselben Nummer sind verschiedene Schlüssel.
    r.reserve(AgentId(2), key(7), SimTime(50)).unwrap();
    assert_eq!(key(7).object(), Some(ObjectId(7)));
    assert_eq!(r.len(), 2);
    // Ein Slot ersetzt den Gegenstand desselben Agenten.
    r.reserve(AgentId(1), key(1), SimTime(100)).unwrap();
    assert_eq!(r.holder(&bottle), None);
    assert_eq!(r.len(), 2);
}

/// Ein Slot schreibt dieselben Bytes in den Hash wie vor den Gegenständen;
/// ein Gegenstand ist von jedem Slot unterscheidbar.
#[test]
fn reservation_hash_keeps_slot_bytes_and_marks_items() {
    let hash = |key: ReservationKey| {
        let mut r = Reservations::default();
        r.reserve(AgentId(3), key, SimTime(100)).unwrap();
        let mut h = StateHasher::default();
        r.hash_into(&mut h);
        h.finish()
    };
    let mut slot = StateHasher::default();
    for v in [1, 3, 9] {
        slot.write_u64(v);
    }
    slot.write_str("use");
    slot.write_u64(100);
    slot.write_u64(100 + RESERVATION_TOLERANCE);
    assert_eq!(hash(key(9)), slot.finish());
    let mut item = StateHasher::default();
    for v in [1, 3, 1 << 40, 9, 100, 100 + RESERVATION_TOLERANCE] {
        item.write_u64(v);
    }
    assert_eq!(hash(ItemId(9).into()), item.finish());
    assert_ne!(hash(ItemId(9).into()), hash(ItemId(10).into()));
}

// ---------------------------------------------------------------------------
// Reservierungen in der Simulation
// ---------------------------------------------------------------------------

use crate::ai::DecisionOutcome;
use crate::components::PlayerControlled;
use crate::execution::{AbortReason, CurrentTask, TaskEventKind};
use crate::objects::{ActiveInteraction, InteractionContext, InteractionSchedule, ObjectIndex};
use crate::objects::{ObjectState, SmartObject};
use crate::scheduler::{AgentIndex, SimLod, WakeQueue};
use crate::test_support::*;
use crate::world::SimWorld;
use city_content::ExecutionMode;
use proptest::prelude::*;
use std::collections::BTreeMap;

const TOILET: ObjectId = ObjectId(1);

fn toilet_key() -> ReservationKey {
    SlotKey::new(TOILET, "use").into()
}

/// Wohnung mit einer Toilette im Bad, Montag 07:30.
fn bathroom(seed: u64) -> SimWorld {
    let mut sim = SimWorld::new(seed, &registry());
    sim.set_decision_logging(true);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let bath = place(&sim, "apt_1_bath");
    sim.spawn_object(TOILET, "toilet", bath).unwrap();
    sim
}

/// Agent des Haushalts an `at`, alles satt bis auf die Blase.
fn needy(sim: &mut SimWorld, id: u32, at: &str, bladder: f32) -> Entity {
    let at = place(sim, at);
    let agent = sim.spawn_agent(AgentId(id));
    let known = home_known(sim);
    sim.place_agent(agent, at, known);
    set_needs(sim, agent, &[("bladder", bladder)]);
    agent
}

fn entity(sim: &SimWorld, id: u32) -> Entity {
    sim.world().resource::<AgentIndex>().0[&AgentId(id)]
}

/// Weckt die Agenten im aktuellen Tick (ohne den Tick laufen zu lassen).
fn wake_now(sim: &mut SimWorld, ids: &[u32]) {
    let now = sim.now();
    for &id in ids {
        let e = entity(sim, id);
        sim.world_mut().get_mut::<SimLod>(e).unwrap().next_wake = now;
        sim.world_mut()
            .resource_mut::<WakeQueue>()
            .schedule(AgentId(id), now);
    }
}

fn reservations(sim: &SimWorld) -> &Reservations {
    sim.world().resource::<Reservations>()
}

fn toilet_entity(sim: &SimWorld) -> Entity {
    sim.world().resource::<ObjectIndex>().0[&TOILET]
}

fn outcome(sim: &SimWorld, id: u32) -> DecisionOutcome {
    let e = entity(sim, id);
    sim.decision_log(e)
        .unwrap()
        .latest()
        .unwrap()
        .outcome
        .clone()
}

/// Zwei Agenten wollen im selben Tick dieselbe Toilette; `agents` legt die
/// Spawn-Reihenfolge fest.
fn toilet_race(agents: [(u32, &str); 2]) -> SimWorld {
    let mut sim = bathroom(5);
    for (id, at) in agents {
        needy(&mut sim, id, at, 10.0);
    }
    wake_now(&mut sim, &[1, 2]);
    sim.step();
    sim
}

/// Abnahme #12: Wer früher ankommt, bekommt die Toilette, auch mit der
/// größeren `AgentId`; das Ergebnis hängt nicht von der Spawn-Reihenfolge ab.
#[test]
fn nearer_agent_wins_the_toilet_regardless_of_id_and_spawn_order() {
    let mut a = toilet_race([(1, "apt_1_living"), (2, "apt_1_bath")]);
    let mut b = toilet_race([(2, "apt_1_bath"), (1, "apt_1_living")]);
    for sim in [&a, &b] {
        let winner = sim
            .world()
            .get::<ActiveInteraction>(entity(sim, 2))
            .unwrap();
        assert_eq!(winner.object_id, TOILET);
        assert_eq!(outcome(sim, 1), DecisionOutcome::SlotTaken);
        assert!(sim.world().get::<CurrentTask>(entity(sim, 1)).is_none());
        assert!(reservations(sim).is_empty());
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

/// Gleiche Ankunft: die kleinere `AgentId` reserviert, unabhängig von der
/// Spawn-Reihenfolge.
#[test]
fn equal_arrival_goes_to_the_smaller_id_regardless_of_spawn_order() {
    let mut a = toilet_race([(1, "apt_1_living"), (2, "apt_1_living")]);
    let mut b = toilet_race([(2, "apt_1_living"), (1, "apt_1_living")]);
    for sim in [&a, &b] {
        assert_eq!(reservations(sim).holder(&toilet_key()), Some(AgentId(1)));
        assert!(matches!(
            outcome(sim, 1),
            DecisionOutcome::Travelling { .. }
        ));
        assert_eq!(outcome(sim, 2), DecisionOutcome::SlotTaken);
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

/// Die Reservierung hält andere (auch den Spieler) fern und geht bei Ankunft
/// in die Belegung über.
#[test]
fn reservation_blocks_others_and_becomes_occupation_on_arrival() {
    let mut sim = bathroom(8);
    needy(&mut sim, 1, "apt_1_living", 10.0);
    wake_now(&mut sim, &[1]);
    sim.step();
    let task = sim
        .world()
        .get::<CurrentTask>(entity(&sim, 1))
        .unwrap()
        .clone();
    let r = reservations(&sim).of(AgentId(1)).unwrap().clone();
    assert_eq!(r.key, toilet_key());
    assert_eq!(r.eta, task.expected_end);
    assert_eq!(r.expires_at, task.expected_end + RESERVATION_TOLERANCE);

    // Ein Agent, der schon im Bad steht, nimmt die reservierte Toilette nicht.
    needy(&mut sim, 3, "apt_1_bath", 5.0);
    wake_now(&mut sim, &[3]);
    sim.step();
    assert_eq!(outcome(&sim, 3), DecisionOutcome::Idle);
    let log = sim.decision_log(entity(&sim, 3)).unwrap().latest().unwrap();
    assert!(
        log.candidates.iter().all(|c| c.object_id != TOILET),
        "{log:?}"
    );

    // Der Spieler unterliegt demselben Vertrag.
    let player = needy(&mut sim, 4, "apt_1_bath", 5.0);
    sim.world_mut().entity_mut(player).insert(PlayerControlled);
    let toilet = toilet_entity(&sim);
    let ctx = InteractionContext {
        mode: ExecutionMode::PlayerAuto,
        room_accessible: true,
        is_staff: false,
        customer_admitted: true,
        from_queue: false,
    };
    assert_eq!(
        sim.start_interaction(player, toilet, "toilet.use", ctx),
        Err(InteractionError::SlotReserved {
            slot: "use".into(),
            by: AgentId(1),
        })
    );

    sim.run_until(task.expected_end + 1, true);
    assert!(reservations(&sim).is_empty());
    let state = sim.world().get::<ObjectState>(toilet).unwrap();
    assert_eq!(state.occupied_slots.get("use"), Some(&AgentId(1)));
}

/// Reservierungen gehören zum Zustand: Eine andere Verfallszeit ändert den Hash.
#[test]
fn reservations_are_part_of_the_state_hash() {
    let run = |shift: u64| {
        let mut sim = bathroom(13);
        needy(&mut sim, 1, "apt_1_living", 10.0);
        wake_now(&mut sim, &[1]);
        sim.step();
        let r = reservations(&sim).of(AgentId(1)).unwrap().clone();
        sim.world_mut()
            .resource_mut::<Reservations>()
            .set_expiry(AgentId(1), r.expires_at + shift);
        sim.state_hash()
    };
    assert_ne!(run(0), run(1));
}

/// Issue #79: Der Gegenstand einer laufenden Interaktion und eines
/// Schrittziels gehört zum Zustand.
#[test]
fn target_item_is_part_of_the_state_hash() {
    let active = |item: Option<ItemId>| {
        let mut sim = toilet_race([(1, "apt_1_living"), (2, "apt_1_bath")]);
        let e = entity(&sim, 2);
        let mut act = sim.world_mut().get_mut::<ActiveInteraction>(e).unwrap();
        act.item = item;
        sim.state_hash()
    };
    assert_ne!(active(None), active(Some(ItemId(1))));
    assert_ne!(active(Some(ItemId(1))), active(Some(ItemId(2))));

    let target = |item: Option<ItemId>| {
        let mut sim = bathroom(13);
        needy(&mut sim, 1, "apt_1_living", 10.0);
        wake_now(&mut sim, &[1]);
        sim.step();
        let e = entity(&sim, 1);
        let mut task = sim.world_mut().get_mut::<CurrentTask>(e).unwrap();
        task.target.as_mut().unwrap().item = item;
        sim.state_hash()
    };
    assert_ne!(target(None), target(Some(ItemId(1))));
    assert_ne!(target(Some(ItemId(1))), target(Some(ItemId(2))));
}

/// Ein Ziel ohne Objekt nennt keins und liegt am Ort des Gegenstands; im
/// Behälter gilt dessen Objekt. `ObjectId::NONE` wird nie vergeben.
#[test]
fn item_target_without_object() {
    use crate::tasks::StepTarget;
    let mut sim = bathroom(13);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let item = sim.place_loose_for_test("bread", None, living, SimTime(0));
    let loose = StepTarget::item(item, "item.pick_up", None);
    assert_eq!((loose.object_id, loose.object()), (ObjectId::NONE, None));
    assert_eq!(loose.place(sim.world()), Some(living));
    let container = (TOILET, toilet_entity(&sim));
    let inside = StepTarget::item(item, "item.pick_up", Some(container));
    assert_eq!(inside.object(), Some(TOILET));
    assert_eq!(inside.place(sim.world()), Some(bath));

    needy(&mut sim, 1, "apt_1_living", 10.0);
    wake_now(&mut sim, &[1]);
    sim.step();
    let mut task = sim
        .world()
        .get::<CurrentTask>(entity(&sim, 1))
        .unwrap()
        .clone();
    assert_eq!(task.object_id(), Some(TOILET));
    task.target = Some(loose);
    assert_eq!(task.object_id(), None);
    assert_eq!(task.interaction_id(), Some("item.pick_up"));

    assert_eq!(
        sim.spawn_object(ObjectId::NONE, "toilet", bath)
            .unwrap_err(),
        InteractionError::ReservedObjectId(ObjectId::NONE)
    );
}

/// Abbruch unterwegs gibt die Reservierung frei.
#[test]
fn abort_releases_the_reservation() {
    let mut sim = bathroom(9);
    needy(&mut sim, 1, "apt_1_living", 10.0);
    wake_now(&mut sim, &[1]);
    sim.step();
    let task = sim
        .world()
        .get::<CurrentTask>(entity(&sim, 1))
        .unwrap()
        .clone();
    assert_eq!(reservations(&sim).len(), 1);
    let bath = place(&sim, "apt_1_bath");
    sim.set_place_locked(bath, true);
    sim.run_until(task.expected_end + 1, true);
    let events = sim.drain_task_events();
    assert!(
        events
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::Unreachable)),
        "{events:?}"
    );
    assert!(reservations(&sim).is_empty());
}

/// Verfällt eine Reservierung unterwegs, bricht der Reisende ab. Der Verfall
/// ist ein Ereignis: Mit Ereignissprung ergibt sich derselbe Zustand.
#[test]
fn expiry_aborts_the_traveller_and_matches_full_run() {
    let run = |fast: bool| {
        let mut sim = bathroom(10);
        needy(&mut sim, 1, "apt_1_living", 10.0);
        wake_now(&mut sim, &[1]);
        sim.step();
        let departure = SimTime(sim.now().ticks() - 1);
        let arrival = sim
            .world()
            .get::<CurrentTask>(entity(&sim, 1))
            .unwrap()
            .expected_end;
        assert!(arrival > departure + 3, "Weg zu kurz für den Test");
        let expiry = departure + 2;
        sim.world_mut()
            .resource_mut::<Reservations>()
            .set_expiry(AgentId(1), expiry);
        sim.run_until(arrival + 20, fast);
        let events = sim.drain_task_events();
        (sim, events, expiry)
    };
    let (mut full, full_events, expiry) = run(false);
    let (mut fast, fast_events, _) = run(true);
    assert!(
        fast_events
            .iter()
            .any(|e| e.at == expiry
                && e.kind == TaskEventKind::Aborted(AbortReason::ReservationExpired)),
        "{fast_events:?}"
    );
    assert_eq!(full_events, fast_events);
    assert_eq!(full.state_hash(), fast.state_hash());
}

/// Despawn gibt Reservierung und belegten Slot frei.
#[test]
fn despawn_releases_reservation_and_slot() {
    let mut sim = bathroom(11);
    needy(&mut sim, 1, "apt_1_living", 10.0);
    wake_now(&mut sim, &[1]);
    sim.step();
    assert_eq!(reservations(&sim).len(), 1);
    assert!(sim.despawn_agent(AgentId(1)));
    assert!(!sim.despawn_agent(AgentId(1)));
    assert!(reservations(&sim).is_empty());

    // Jetzt bekommt der Nächste die Toilette und wird mitten darin entfernt.
    needy(&mut sim, 2, "apt_1_bath", 10.0);
    wake_now(&mut sim, &[2]);
    sim.step();
    assert!(
        sim.world()
            .get::<ActiveInteraction>(entity(&sim, 2))
            .is_some()
    );
    assert!(sim.despawn_agent(AgentId(2)));
    let toilet = toilet_entity(&sim);
    assert!(
        sim.world()
            .get::<ObjectState>(toilet)
            .unwrap()
            .is_slot_free("use")
    );
    assert!(
        sim.world()
            .resource::<InteractionSchedule>()
            .next_end()
            .is_none()
    );
    let later = sim.now() + 10 * SimTime::TICKS_PER_MINUTE;
    sim.run_until(later, true);
}

/// Verschwindet das Objekt einer Reservierung, bricht der Reisende bei Ankunft
/// ab und die Reservierung ist frei.
#[test]
fn removed_object_aborts_on_arrival_and_frees_the_reservation() {
    let mut sim = bathroom(12);
    needy(&mut sim, 1, "apt_1_living", 10.0);
    wake_now(&mut sim, &[1]);
    sim.step();
    let arrival = sim
        .world()
        .get::<CurrentTask>(entity(&sim, 1))
        .unwrap()
        .expected_end;
    let toilet = toilet_entity(&sim);
    sim.world_mut()
        .resource_mut::<ObjectIndex>()
        .0
        .remove(&TOILET);
    sim.world_mut().despawn(toilet);
    sim.run_until(arrival + 1, true);
    let events = sim.drain_task_events();
    assert!(
        events
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::ContractFailed)),
        "{events:?}"
    );
    assert!(reservations(&sim).is_empty());
}

// ---------------------------------------------------------------------------
// Eigenschaften
// ---------------------------------------------------------------------------

/// Prüft die Invarianten nach einem Schedule-Lauf:
/// - kein Slot ist doppelt belegt, jede Belegung gehört zu einer laufenden
///   Interaktion an genau diesem Slot; kein Gegenstand steckt in zwei
///   laufenden Interaktionen;
/// - eine Reservierung besteht genau dann, wenn ihr Inhaber zu diesem Slot
///   reist; ein reservierter Slot ist nicht belegt; nichts ist verfallen;
/// - ein Gegenstand ist genau dann reserviert, wenn der Inhaber mit
///   `item.pick_up` zu ihm reist oder ihn gerade aufhebt; beim Aufheben
///   verfällt die Reservierung [`RESERVATION_TOLERANCE`] nach dem Ende.
pub(crate) fn check_invariants(sim: &mut SimWorld) -> Result<(), String> {
    check_occupancy(sim)?;
    check_reservations(sim)
}

/// Der Teil zu den Belegungen. Er setzt voraus, dass niemand am Slot auf
/// Mitakteure wartet (belegt ohne Interaktion).
fn check_occupancy(sim: &mut SimWorld) -> Result<(), String> {
    let world = sim.world_mut();
    let mut using: BTreeMap<(Entity, String), AgentId> = BTreeMap::new();
    let mut q = world.query::<(&crate::components::Agent, &ActiveInteraction)>();
    for (agent, act) in q.iter(world) {
        if act.item.is_some() {
            continue;
        }
        if let Some(other) = using.insert((act.object_entity, act.slot.clone()), agent.id) {
            return Err(format!("{:?} doppelt: {other:?} und {:?}", act, agent.id));
        }
    }
    let mut objects = world.query::<(Entity, &SmartObject, &ObjectState)>();
    for (e, obj, state) in objects.iter(world) {
        for (slot, &agent) in &state.occupied_slots {
            if using.get(&(e, slot.clone())) != Some(&agent) {
                return Err(format!("Belegung {slot} an {:?} ohne Interaktion", obj.id));
            }
        }
    }
    Ok(())
}

/// Der Teil zu Reservierungen und Gegenständen.
pub(crate) fn check_reservations(sim: &mut SimWorld) -> Result<(), String> {
    let now = sim.now();
    let world = sim.world_mut();
    let mut in_use: BTreeMap<ItemId, AgentId> = BTreeMap::new();
    // Wer gerade welchen Gegenstand bis wann aufhebt.
    let mut picking: BTreeMap<AgentId, (ItemId, SimTime)> = BTreeMap::new();
    let mut q = world.query::<(&crate::components::Agent, &ActiveInteraction)>();
    for (agent, act) in q.iter(world) {
        if let Some(item) = act.item {
            if let Some(other) = in_use.insert(item, agent.id) {
                return Err(format!("{item:?} doppelt: {other:?} und {:?}", agent.id));
            }
            if act.interaction_id == PICK_UP {
                picking.insert(agent.id, (item, act.ends_at));
            }
        }
    }
    let mut objects = world.query::<(&SmartObject, &ObjectState)>();
    let mut occupied: BTreeMap<ReservationKey, AgentId> = BTreeMap::new();
    for (obj, state) in objects.iter(world) {
        for (slot, &agent) in &state.occupied_slots {
            occupied.insert(SlotKey::new(obj.id, slot.clone()).into(), agent);
        }
    }
    let reservations = world.resource::<Reservations>().clone();
    let index = world.resource::<AgentIndex>().0.clone();
    for (agent, r) in reservations.iter() {
        let task = index
            .get(&agent)
            .and_then(|&e| world.get::<CurrentTask>(e))
            .ok_or_else(|| format!("Reservierung ohne Task: {agent:?} {r:?}"))?;
        if let ReservationKey::Item(item) = r.key {
            let travelling = task.is_travelling()
                && task.interaction_id() == Some(PICK_UP)
                && task.target.as_ref().and_then(|t| t.item) == Some(item);
            let expires = |end| end + RESERVATION_TOLERANCE;
            let picks_up = picking
                .get(&agent)
                .is_some_and(|&(i, end)| i == item && r.expires_at == expires(end));
            if !travelling && !picks_up {
                return Err(format!("Reservierung passt nicht zum Task: {r:?} {task:?}"));
            }
        } else if !task.is_travelling()
            || task
                .object_id()
                .zip(task.slot())
                .map(|(object, slot)| SlotKey::new(object, slot).into())
                != Some(r.key.clone())
        {
            return Err(format!("Reservierung passt nicht zum Task: {r:?} {task:?}"));
        }
        if occupied.contains_key(&r.key) {
            return Err(format!("reservierter Slot belegt: {r:?}"));
        }
        if r.expires_at < now {
            return Err(format!(
                "verfallene Reservierung liegt noch: {r:?} bei {now:?}"
            ));
        }
    }
    let mut tasks = world.query::<(&crate::components::Agent, &CurrentTask)>();
    for (agent, task) in tasks.iter(world) {
        // Reisen zu `Interact`-Zielen reservieren, `GoTo` nicht (Notiz 0021),
        // mit einem Gegenstand nur das Aufheben.
        let Some(target) = task.target.as_ref().filter(|_| task.is_travelling()) else {
            continue;
        };
        let expected: Option<ReservationKey> = match target.item {
            Some(item) => (target.interaction_id == PICK_UP).then(|| item.into()),
            None => Some(SlotKey::new(target.object_id, target.slot.clone()).into()),
        };
        if reservations.of(agent.id).map(|r| &r.key) != expected.as_ref() {
            return Err(format!("Reise ohne Reservierung: {:?} {task:?}", agent.id));
        }
    }
    for (agent, (item, _)) in &picking {
        if reservations.holder(&(*item).into()) != Some(*agent) {
            return Err(format!("{agent:?} hebt {item:?} ohne Reservierung auf"));
        }
    }
    Ok(())
}

/// Läuft Ereignis für Ereignis bis `target` und prüft nach jedem
/// Schedule-Lauf die Invarianten.
fn run_checked(sim: &mut SimWorld, target: SimTime) -> Result<(), String> {
    run_checked_by(sim, target, check_invariants)
}

/// Wie [`run_checked`] mit der Prüfung `check`.
pub(crate) fn run_checked_by(
    sim: &mut SimWorld,
    target: SimTime,
    check: fn(&mut SimWorld) -> Result<(), String>,
) -> Result<(), String> {
    loop {
        let now = sim.now();
        let next = sim.next_event_tick(now);
        if next >= target {
            sim.run_until(target, true);
            return check(sim);
        }
        sim.run_until(next + 1, true);
        check(sim)?;
    }
}

/// Viele bedürftige Haushaltsmitglieder, wenige Toiletten.
fn crowded(seed: u64, agents: &[(bool, u8)], toilets: u32) -> SimWorld {
    let mut sim = bathroom(seed);
    let bath = place(&sim, "apt_1_bath");
    for i in 1..toilets {
        sim.spawn_object(ObjectId(1 + i), "toilet", bath).unwrap();
    }
    for (i, &(in_bath, bladder)) in agents.iter().enumerate() {
        let at = if in_bath {
            "apt_1_bath"
        } else {
            "apt_1_living"
        };
        needy(&mut sim, i as u32 + 1, at, f32::from(bladder));
    }
    let ids: Vec<u32> = (1..=agents.len() as u32).collect();
    wake_now(&mut sim, &ids);
    sim
}

fn slot_taken_decisions(sim: &SimWorld) -> usize {
    sim.world()
        .resource::<AgentIndex>()
        .0
        .values()
        .filter_map(|&e| sim.decision_log(e))
        .flat_map(|log| log.entries.iter())
        .filter(|d| d.outcome == DecisionOutcome::SlotTaken)
        .count()
}

/// Die Welt der Eigenschaftstests erzeugt tatsächlich Konflikte (sonst wären
/// die Eigenschaften leer erfüllt).
#[test]
fn crowded_world_produces_conflicts() {
    let agents = [(false, 5), (true, 8), (false, 12), (false, 3), (true, 20)];
    let mut sim = crowded(3, &agents, 1);
    let target = sim.now() + 2 * SimTime::TICKS_PER_HOUR;
    run_checked(&mut sim, target).unwrap();
    assert!(slot_taken_decisions(&sim) >= 3, "zu wenig Konflikte");
    let events = sim.drain_task_events();
    assert!(
        events
            .iter()
            .all(|e| e.kind != TaskEventKind::Aborted(AbortReason::SlotTaken)),
        "{events:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Abnahme #12: Kein Slot ist zu einem Tick doppelt belegt.
    #[test]
    fn no_slot_is_ever_double_booked(
        seed in any::<u64>(),
        agents in proptest::collection::vec((any::<bool>(), 0u8..40), 2..9),
        toilets in 1u32..=2,
    ) {
        let mut sim = crowded(seed, &agents, toilets);
        let target = sim.now() + 2 * SimTime::TICKS_PER_HOUR;
        prop_assert_eq!(run_checked(&mut sim, target), Ok(()));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4))]

    /// Abnahme #12: Jede Reservierung wird freigegeben; nach 3 Spieltagen
    /// liegen keine Leichen herum (geprüft nach jedem Schedule-Lauf).
    #[test]
    fn every_reservation_is_released_over_three_days(seed in any::<u64>()) {
        let mut sim = busy_world(seed, false);
        let living = place(&sim, "apt_1_living");
        for id in 6..10 {
            let role = if id % 2 == 0 { "unemployed" } else { "retiree" };
            spawn_role_agent(&mut sim, id, role, None, living);
        }
        prop_assert_eq!(run_checked(&mut sim, SimTime::at(3, 0, 0)), Ok(()));
    }
}

/// Auch unter Konkurrenz um Slots ergibt der Ereignissprung denselben Zustand
/// und dieselben Task-Ereignisse wie der Lauf Tick für Tick.
#[test]
fn contention_with_fast_path_matches_full_run() {
    let agents = [(false, 5), (true, 8), (false, 12), (false, 3), (true, 20)];
    let run = |fast: bool| {
        let mut sim = crowded(3, &agents, 1);
        let target = sim.now() + 2 * SimTime::TICKS_PER_HOUR;
        sim.run_until(target, fast);
        let conflicts = slot_taken_decisions(&sim);
        let events = sim.drain_task_events();
        (sim, events, conflicts)
    };
    let (mut full, full_events, conflicts) = run(false);
    let (mut fast, fast_events, fast_conflicts) = run(true);
    assert!(conflicts >= 3, "zu wenig Konflikte: {conflicts}");
    assert_eq!(conflicts, fast_conflicts);
    assert_eq!(full_events, fast_events);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert!(fast.schedule_runs() * 10 < full.schedule_runs());
}

/// Issue #190: `slot_free_for` nennt den nächsten lohnenden Blick, immer nach
/// `now`: nach der Nutzung, nach der Ankunft des anderen oder, wenn die
/// überfällig ist, nach dem Verfall.
#[test]
fn busy_slot_names_the_next_look() {
    let mut sim = bathroom(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let guest = needy(&mut sim, 1, "apt_1_bath", 50.0);
    needy(&mut sim, 2, "apt_1_living", 50.0);
    let key = toilet_key();
    let ReservationKey::Slot(slot) = key.clone() else {
        panic!("kein Slot");
    };
    let look = |sim: &SimWorld, agent: u32| {
        let world = sim.world();
        let state = world.get::<ObjectState>(toilet_entity(sim)).unwrap();
        crate::tasks::slot_free_for(world, AgentId(agent), slot.object, state, &slot.slot)
    };
    assert_eq!(look(&sim, 2), Ok(()));
    let now = sim.now();
    let overdue = SimTime::from_ticks(now.ticks() - 1);
    for (eta, next) in [
        (now + 100, Some(now + 101)),
        (now, Some(now + 1)),
        (overdue, Some(overdue + RESERVATION_TOLERANCE + 1)),
        (SimTime::at(0, 7, 0), None),
    ] {
        let mut reservations = sim.world_mut().resource_mut::<Reservations>();
        reservations.reserve(AgentId(1), key.clone(), eta).unwrap();
        assert_eq!(look(&sim, 2), Err(next), "Ankunft {eta}");
        assert_eq!(look(&sim, 1), Ok(()), "eigene Reservierung");
    }
    let mut reservations = sim.world_mut().resource_mut::<Reservations>();
    reservations.release(AgentId(1));
    let toilet = toilet_entity(&sim);
    let ctx = InteractionContext::npc(true, false);
    let world = sim.world_mut();
    let until = crate::objects::start_interaction_in_world(
        world,
        guest,
        toilet,
        "toilet.use",
        None,
        ctx,
        Some(500),
    );
    assert_eq!(look(&sim, 2), Err(Some(until.unwrap() + 1)));
}
