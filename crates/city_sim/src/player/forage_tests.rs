//! Pfand sammeln im Autopilot (Issue #177, Notiz 0081): welcher Schritt wann dran ist und für
//! wen. Den ganzen Weg über eine Woche prüft `city_headless/tests/pfand_spieler.rs`.

use super::tests::{START, registry, with_player};
use super::*;
use crate::ai::{DecisionLog, VisitedPlaces};
use crate::execution::CurrentTask;
use crate::goods::{CarrySlot, CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
use crate::test_support::{decide_now, set_needs};
use city_content::DEPOSIT_TAG;
use city_core::{Intent, ItemId, Money};
use std::collections::BTreeSet;

const HOME: &str = "a_flat_2_room";
const EMPTY: &str = "lemonade_empty";
/// Dienstag: Kiosk offen, und nach Ladenschluss.
const NOON: SimTime = SimTime::at(1, 12, 30);
const EVENING: SimTime = SimTime::at(1, 20, 30);

/// Im Autopilot zu Hause um `at`, mit leerer Tasche und ohne Bedürfnisse, und noch kein
/// Außenbereich ist besucht.
fn idle_at(registry: &Registry, at: SimTime) -> (SimWorld, Entity) {
    let (mut sim, player) = with_player(registry, &START);
    sim.run_until(at, true);
    let id = sim.player().unwrap();
    assert_eq!(sim.world().resource::<Items>().carried_by(id).count(), 0);
    sim.push_intent(at, Intent::SetAutopilot(true)).unwrap();
    set_needs(&mut sim, player, &[]);
    sim.world_mut()
        .resource_mut::<crate::ai::DecisionLogging>()
        .0 = true;
    sim.world_mut()
        .get_mut::<DecisionLog>(player)
        .unwrap()
        .entries
        .clear();
    (sim, player)
}

fn jobless() -> Registry {
    let mut reg = registry();
    crate::test_support::without_openings(&mut reg);
    crate::test_support::without_gigs(&mut reg);
    reg
}

/// Der nächste Schritt fürs Leergut, den er jetzt bewertet; es ist höchstens einer.
fn step_now(sim: &mut SimWorld, player: Entity) -> Option<String> {
    if sim.world().get::<CurrentTask>(player).is_some() {
        let id = sim.player().unwrap();
        let task = sim.world().get::<CurrentTask>(player).cloned().unwrap();
        let reason = crate::execution::AbortReason::PlayerAborted;
        crate::execution::abort_task(sim.world_mut(), id, player, &task, reason);
        sim.world_mut()
            .entity_mut(player)
            .remove::<crate::tasks::TaskPenalties>();
    }
    set_needs(sim, player, &[]);
    decide_now(sim, player);
    let log = sim.world().get::<DecisionLog>(player).unwrap();
    let all = log
        .latest()
        .unwrap()
        .candidates
        .iter()
        .map(|c| c.task_id.as_str());
    let steps: BTreeSet<&str> = all.filter(|id| id.starts_with("deposit.")).collect();
    assert!(steps.len() <= 1, "{steps:?}");
    steps.first().map(|&id| id.to_owned())
}

fn add(sim: &mut SimWorld, at: ItemLocation, n: usize) -> Vec<ItemId> {
    let owner = sim.player_household().map(AccountId::Household);
    let create = ItemChange::Create {
        good: EMPTY.into(),
        qty: 1,
        owner,
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Initial,
    };
    let changes = vec![create; n];
    let applied = sim.world_mut().resource_mut::<Items>().apply(&changes);
    applied.unwrap().ids
}

fn give(sim: &mut SimWorld, n: usize) {
    let agent = sim.player().unwrap();
    add(
        sim,
        ItemLocation::Carried {
            agent,
            slot: CarrySlot::Bag,
        },
        n,
    );
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

/// Legt `n` Stück in seine Wohnung.
fn store(sim: &mut SimWorld, n: usize) {
    let room = place(sim, HOME);
    let owner = sim.player_household().map(AccountId::Household);
    for _ in 0..n {
        sim.place_loose_for_test(EMPTY, owner.clone(), room, sim.now());
    }
}

/// Alle Außenbereiche waren um `at` dran.
fn visit_all(sim: &mut SimWorld, player: Entity, at: SimTime) {
    let places = sim.world().resource::<PlaceIndex>();
    let outdoor = places.places().filter(|&p| {
        let meta = places.meta(p).unwrap();
        matches!(meta.category, city_content::PlaceCategory::Outdoor(_))
    });
    let visited = VisitedPlaces(outdoor.map(|p| (p, at)).collect());
    sim.world_mut().entity_mut(player).insert(visited);
}

/// Bei offenem Laden: sammeln, mit voller Tasche abgeben, und Gelagertes nimmt er mit, wenn er
/// ohnehin zu Hause ist.
#[test]
fn open_shop_collect_return_fetch() {
    let reg = jobless();
    let (mut sim, player) = idle_at(&reg, NOON);
    assert_eq!(
        step_now(&mut sim, player).as_deref(),
        Some("deposit.forage")
    );
    give(&mut sim, 5);
    assert_eq!(
        step_now(&mut sim, player).as_deref(),
        Some("deposit.forage")
    );
    store(&mut sim, 1);
    assert_eq!(step_now(&mut sim, player).as_deref(), Some("deposit.fetch"));
    give(&mut sim, 1);
    assert_eq!(
        step_now(&mut sim, player).as_deref(),
        Some("deposit.forage_return")
    );
}

/// Nach Ladenschluss legt er zu Hause alles ab, sammelt noch einmal und hört dann auf.
#[test]
fn closed_shop_stores_at_home() {
    let reg = jobless();
    let (mut sim, player) = idle_at(&reg, EVENING);
    give(&mut sim, 1);
    assert_eq!(step_now(&mut sim, player).as_deref(), Some("deposit.store"));
    let (mut sim, player) = idle_at(&reg, EVENING);
    store(&mut sim, 3);
    assert_eq!(
        step_now(&mut sim, player).as_deref(),
        Some("deposit.forage")
    );
    visit_all(&mut sim, player, EVENING);
    assert_eq!(step_now(&mut sim, player), None);
}

/// Wie lange ein Außenbereich ruht: tagsüber fünf Stunden mit Verkauf, abends zwei, und über
/// Nacht zählt nichts.
#[test]
fn zones_rest_while_nothing_is_sold() {
    let reg = jobless();
    let due = |last: SimTime, now: SimTime| {
        let (mut sim, player) = idle_at(&reg, now);
        visit_all(&mut sim, player, last);
        step_now(&mut sim, player).as_deref() == Some("deposit.forage")
    };
    assert!(!due(SimTime::at(1, 8, 30), SimTime::at(1, 12, 30)));
    assert!(due(SimTime::at(1, 8, 30), SimTime::at(1, 13, 30)));
    assert!(!due(EVENING, SimTime::at(2, 6, 30)));
    // Sonntags ist zu, auch wenn er seit gestern Abend nicht mehr draußen war.
    assert!(!due(SimTime::at(5, 21, 0), SimTime::at(6, 14, 0)));
}

/// Nur der Spieler im Autopilot, und mit Aussicht auf Arbeit sucht er erst die.
#[test]
fn who_collects() {
    let reg = jobless();
    let (mut sim, player) = with_player(&reg, &START);
    sim.run_until(NOON, true);
    let id = sim.player().unwrap();
    let forages =
        |sim: &SimWorld, id, euros| job::forages(sim.world(), id, Some(Money::from_euros(euros)));
    assert!(forages(&sim, id, 250));
    assert!(!is_on_autopilot(sim.world(), id), "von Hand");
    decide_now(&mut sim, player);
    assert!(sim.world().get::<CurrentTask>(player).is_none());
    let residents: Vec<AgentId> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    for other in residents.into_iter().filter(|&other| other != id) {
        assert!(!forages(&sim, other, 0));
        assert!(!is_on_autopilot(sim.world(), other));
    }

    let (sim, _) = with_player(&registry(), &START);
    assert!(!forages(&sim, id, 0), "die Bäckerei nähme ihn");
    // Mit Stelle nur, wenn die Kasse fast leer ist.
    let hired = PlayerStartDef {
        job: Some("bakery".into()),
        ..START
    };
    let (sim, _) = with_player(&registry(), &hired);
    assert!(sim.player_job().is_some());
    assert!(forages(&sim, id, 99));
    assert!(!forages(&sim, id, 100));
}

/// Wer nicht mehr sammelt, bringt trotzdem weg, was noch zu Hause liegt.
#[test]
fn stored_bottles_are_not_forgotten() {
    let mut reg = jobless();
    reg.balance.items.forage_money_below = Money::ZERO;
    let (mut sim, player) = idle_at(&reg, NOON);
    sim.world_mut()
        .resource_mut::<crate::intents::SimInputs>()
        .autopilot = true;
    store(&mut sim, 2);
    visit_all(&mut sim, player, NOON);
    assert_eq!(step_now(&mut sim, player).as_deref(), Some("deposit.fetch"));
}

/// Gelagertes ist eigenes Leergut, das er noch tragen kann.
#[test]
fn stored_goods_fit_and_belong() {
    let reg = jobless();
    let (mut sim, player) = idle_at(&reg, NOON);
    let room = place(&sim, HOME);
    let found = |sim: &SimWorld| {
        let access = crate::ai::agent_access(sim.world(), player);
        let source = city_content::BindingSource::StoredGoods(DEPOSIT_TAG.into());
        crate::ai::resolve_binding_source_in_world(sim.world(), player, &source, room, &access)
    };
    assert_eq!(found(&sim), None);
    sim.place_loose_for_test(EMPTY, None, room, NOON);
    sim.place_loose_for_test(
        "beer",
        sim.player_household().map(AccountId::Household),
        room,
        NOON,
    );
    assert_eq!(found(&sim), None, "herrenlos oder voll");
    let own = sim.player_household().map(AccountId::Household);
    let case = sim.place_loose_for_test("beer_crate_empty", own.clone(), room, NOON);
    let bottle = sim.place_loose_for_test(EMPTY, own, room, NOON);
    assert_eq!(found(&sim), Some(crate::tasks::Binding::Item(case)));
    // Mit etwas in der Hand geht der Kasten nicht mehr, die Flasche schon.
    let agent = sim.player().unwrap();
    add(
        &mut sim,
        ItemLocation::Carried {
            agent,
            slot: CarrySlot::RightHand,
        },
        1,
    );
    assert_eq!(found(&sim), Some(crate::tasks::Binding::Item(bottle)));
    give(&mut sim, 6);
    add(
        &mut sim,
        ItemLocation::Carried {
            agent,
            slot: CarrySlot::LeftHand,
        },
        1,
    );
    assert_eq!(found(&sim), None, "alles voll");
}
