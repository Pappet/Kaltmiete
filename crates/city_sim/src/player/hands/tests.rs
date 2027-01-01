//! `Intent::UseItem` in `mini` (Issue #177).

use super::super::tests::{START, pose, registry, stand_in, with_player};
use super::*;
use crate::cleaning::{CLEANING_TICK_OF_DAY, city_cleaning};
use crate::economy::AccountId;
use crate::goods::{
    CarrySlot, CreateReason, GoodsCatalog, Item, ItemChange, ItemStatus, world_invariant_violations,
};
use crate::objects::ObjectIndex;
use crate::population::object_id;
use crate::scheduler::AgentIndex;
use crate::world::SimWorld;
use city_core::{Intent, ItemAction, SimTime, Vec3};
use proptest::prelude::*;

const NOON: SimTime = SimTime::at(1, 12, 0);
const HOME: &str = "a_flat_2_room";
const WALK: &str = "sidewalk_a";
const EMPTY: &str = "lemonade_empty";

fn at_noon() -> (SimWorld, Entity) {
    let (mut sim, player) = with_player(&registry(), &START);
    sim.run_until(NOON, true);
    (sim, player)
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    let places = sim.world().resource::<PlaceIndex>();
    places.place_id(key).unwrap()
}

fn own(sim: &SimWorld) -> Option<AccountId> {
    sim.player_household().map(AccountId::Household)
}

/// Stellt ihn in den Raum `key`, den Fuß auf (`x`, `z`) in Metern.
fn stand_at(sim: &mut SimWorld, key: &str, x: f32, z: f32) {
    let meta = sim.world().resource::<PlaceIndex>().meta(place(sim, key));
    let floor = meta.unwrap().floor;
    pose(sim, Vec3::new(x, f32::from(floor) * 3.0 + 1.65, z));
    sim.step();
}

/// Raummitte in Metern.
fn middle(sim: &SimWorld, key: &str) -> (f32, f32) {
    let meta = sim.world().resource::<PlaceIndex>().meta(place(sim, key));
    let (x, z) = meta.unwrap().rect.unwrap().center_meters();
    (x as f32, z as f32)
}

fn send(sim: &mut SimWorld, item: ItemId, action: ItemAction) -> PlayerEventKind {
    sim.drain_player_events();
    sim.push_intent(sim.now(), Intent::UseItem { item, action })
        .unwrap();
    sim.step();
    let mut events = sim.drain_player_events();
    assert_eq!(events.len(), 1, "genau eine Antwort: {events:?}");
    events.remove(0).kind
}

fn used(sim: &mut SimWorld, item: ItemId, action: ItemAction) {
    assert_eq!(
        send(sim, item, action),
        PlayerEventKind::ItemUsed { item },
        "{action:?}"
    );
}

/// Absage, und der Gegenstand, alles Lose und was er trägt, ist danach dasselbe.
fn refused(sim: &mut SimWorld, item: ItemId, action: ItemAction) -> InteractionError {
    let me = sim.player().unwrap();
    // In den Läden wird nebenher verkauft.
    let items = |sim: &SimWorld| -> Vec<(ItemId, Item)> {
        let all = sim.world().resource::<Items>().iter();
        all.filter(|(id, i)| match i.location {
            ItemLocation::Loose { .. } => i.owner.is_some() || *id == item,
            ItemLocation::Carried { agent, .. } => agent == me || *id == item,
            ItemLocation::InObject { .. } => *id == item,
        })
        .map(|(id, i)| (id, i.clone()))
        .collect()
    };
    let before = items(sim);
    let answer = send(sim, item, action);
    assert_eq!(items(sim), before, "{action:?}");
    match answer {
        PlayerEventKind::ItemRejected { item: about, error } if about == item => error,
        other => panic!("{action:?}: {other:?}"),
    }
}

fn item(sim: &SimWorld, id: ItemId) -> Item {
    sim.world().resource::<Items>().get(id).unwrap().clone()
}

/// Ein Stück mit Besitzer und Status an einem Ort.
fn create(
    sim: &mut SimWorld,
    good: &str,
    owner: Option<AccountId>,
    status: ItemStatus,
    at: ItemLocation,
) -> ItemId {
    let change = ItemChange::Create {
        good: good.into(),
        qty: 1,
        owner,
        status,
        at,
        reason: CreateReason::Initial,
    };
    let applied = sim.world_mut().resource_mut::<Items>().apply(&[change]);
    applied.unwrap().ids[0]
}

/// In der Hand oder Tasche des Spielers.
fn held(sim: &mut SimWorld, good: &str, slot: CarrySlot) -> ItemId {
    let (agent, owner) = (sim.player().unwrap(), own(sim));
    let at = ItemLocation::Carried { agent, slot };
    create(sim, good, owner, ItemStatus::Owned, at)
}

const fn put_down(x: f32, z: f32) -> ItemAction {
    let position = Vec3::new(x, 0.0, z);
    ItemAction::PutDown {
        position,
        yaw: 90.0,
    }
}

const fn discard(x: f32, z: f32) -> ItemAction {
    let position = Vec3::new(x, 0.0, z);
    ItemAction::Discard { position, yaw: 0.0 }
}

/// Der ganze Weg einer Flasche: aufheben, umlagern, daheim ablegen, wiederfinden, in den
/// Mülleimer, wieder heraus, wegwerfen. Jeder Griff wirkt im selben Tick.
#[test]
fn a_bottle_goes_through_all_hands() {
    let (mut sim, _) = at_noon();
    let (x, z) = middle(&sim, WALK);
    let walk = place(&sim, WALK);
    let bottle = sim.place_loose_for_test(EMPTY, None, walk, sim.now());
    stand_at(&mut sim, WALK, x + 1.5, z);
    used(&mut sim, bottle, ItemAction::PickUp);
    let (me, mine) = (sim.player().unwrap(), own(&sim));
    let carried = |slot| ItemLocation::Carried { agent: me, slot };
    assert_eq!(item(&sim, bottle).location, carried(CarrySlot::Bag));
    assert_eq!(item(&sim, bottle).owner, mine);
    used(&mut sim, bottle, ItemAction::Stow);
    assert_eq!(item(&sim, bottle).location, carried(CarrySlot::RightHand));

    // Daheim legt er sie hin, wo er will. Sie bleibt seine, auch nach der Stadtreinigung.
    stand_in(&mut sim, HOME);
    sim.step();
    let (hx, hz) = middle(&sim, HOME);
    used(&mut sim, bottle, put_down(hx, hz));
    let ItemLocation::Loose { room, pose, .. } = item(&sim, bottle).location else {
        panic!("{:?}", item(&sim, bottle));
    };
    assert_eq!((room, pose.yaw_deg), (place(&sim, HOME), 90));
    let week = SimTime::at(9, 0, 0) + CLEANING_TICK_OF_DAY;
    sim.world_mut().resource_mut::<Clock>().now = week;
    bevy_ecs::system::RunSystemOnce::run_system_once(sim.world_mut(), city_cleaning).unwrap();
    sim.world_mut().resource_mut::<Clock>().now = NOON + 100;
    assert_eq!(item(&sim, bottle).owner, mine);
    used(&mut sim, bottle, ItemAction::PickUp);

    // In den Mülleimer auf dem Gehweg, dort ist sie herrenlos, und wieder heraus.
    let bin = object_id("mini", "trash_bin_a");
    stand_at(&mut sim, WALK, 14.0, 1.2);
    used(&mut sim, bottle, ItemAction::PutInto { container: bin });
    assert_eq!(item(&sim, bottle).owner, None);
    assert_eq!(
        item(&sim, bottle).location,
        ItemLocation::InObject { object: bin }
    );
    used(&mut sim, bottle, ItemAction::PickUp);
    used(&mut sim, bottle, discard(13.0, 1.2));
    assert_eq!(item(&sim, bottle).owner, None);
    assert_eq!(world_invariant_violations(sim.world()), [""; 0]);
}

/// Reichweite 2 m vom Fuß, zum Gegenstand, zur Ablagestelle und zum Behälter.
#[test]
fn nothing_beyond_reach() {
    let (mut sim, _) = at_noon();
    let (x, z) = middle(&sim, WALK);
    let walk = place(&sim, WALK);
    let bottle = sim.place_loose_for_test(EMPTY, None, walk, sim.now());
    let bin = object_id("mini", "trash_bin_a");
    // Ohne Pose weiß die Simulation nicht, wo im Raum er steht.
    assert_eq!(
        refused(&mut sim, bottle, ItemAction::PickUp),
        InteractionError::OutOfReach
    );
    stand_at(&mut sim, WALK, x + 2.02, z);
    assert_eq!(
        refused(&mut sim, bottle, ItemAction::PickUp),
        InteractionError::OutOfReach
    );
    stand_at(&mut sim, WALK, x + 1.98, z);
    used(&mut sim, bottle, ItemAction::PickUp);
    stand_at(&mut sim, WALK, 11.0, 1.2);
    assert_eq!(
        refused(&mut sim, bottle, put_down(8.9, 1.2)),
        InteractionError::OutOfReach
    );
    assert_eq!(
        refused(&mut sim, bottle, ItemAction::PutInto { container: bin }),
        InteractionError::OutOfReach
    );
    used(&mut sim, bottle, put_down(9.1, 1.2));
    // Von nebenan nicht, auch wenn es nah wäre.
    stand_in(&mut sim, HOME);
    sim.step();
    assert_eq!(
        refused(&mut sim, bottle, ItemAction::PickUp),
        InteractionError::OutOfReach
    );
}

/// Wer etwas ins Bett legen will, findet es daneben; hinter der Wand bleibt es im Raum.
#[test]
fn invalid_poses_move_to_free_ground() {
    let (mut sim, _) = at_noon();
    let bed = object_id("mini", "a_flat_2_bed");
    let area = sim
        .world()
        .resource::<Player>()
        .ground
        .furniture_for_test(bed);
    let center = [
        (area[0] + area[2]) as f32 / 2000.0,
        (area[1] + area[3]) as f32 / 2000.0,
    ];
    stand_at(&mut sim, HOME, center[0], center[1]);
    let bottle = held(&mut sim, EMPTY, CarrySlot::RightHand);
    let home = place(&sim, HOME);
    let rect = sim
        .world()
        .resource::<PlaceIndex>()
        .meta(home)
        .unwrap()
        .rect
        .unwrap();
    let wall = rect.x as f32 * 0.25 - 0.5;
    for (x, z) in [
        (center[0], center[1]),
        (wall.max(center[0] - 1.9), center[1]),
    ] {
        used(&mut sim, bottle, put_down(x, z));
        let ItemLocation::Loose { room, pose, .. } = item(&sim, bottle).location else {
            panic!("{:?}", item(&sim, bottle));
        };
        assert_eq!(room, home);
        assert!(pose.is_inside(&rect));
        assert!(
            sim.world().resource::<Player>().ground.is_free(home, pose),
            "{pose:?}"
        );
        used(&mut sim, bottle, ItemAction::PickUp);
    }
}

/// Volle Hände, Fremdes, Unbezahltes, Reserviertes, Verschwundenes und ein laufender Task:
/// Absage mit Grund, nichts ändert sich.
#[test]
fn refusals_change_nothing() {
    let (mut sim, _) = at_noon();
    let (x, z) = middle(&sim, WALK);
    let walk = place(&sim, WALK);
    let free = sim.place_loose_for_test(EMPTY, None, walk, sim.now());
    let neighbour = sim.world().resource::<crate::Households>().0.values();
    let neighbour = neighbour
        .map(|h| h.id)
        .find(|h| Some(*h) != sim.player_household());
    let neighbour = neighbour.map(AccountId::Household);
    let foreign = sim.place_loose_for_test(EMPTY, neighbour, walk, sim.now());
    stand_at(&mut sim, WALK, x, z);
    let not_owned = refused(&mut sim, foreign, ItemAction::PickUp);
    assert!(
        matches!(not_owned, InteractionError::ConditionFailed(_)),
        "{not_owned:?}"
    );

    // Reserviert für jemand anderen.
    let me = sim.player().unwrap();
    let agents = &sim.world().resource::<AgentIndex>().0;
    let by = *agents.keys().find(|&&a| a != me).unwrap();
    let until = sim.now() + 1_000;
    let mut reservations = sim
        .world_mut()
        .resource_mut::<crate::reservations::Reservations>();
    reservations.release(by);
    reservations.reserve(by, free, until).unwrap();
    assert_eq!(
        refused(&mut sim, free, ItemAction::PickUp),
        InteractionError::ItemReserved { item: free, by }
    );
    sim.world_mut()
        .resource_mut::<crate::reservations::Reservations>()
        .release(by);

    // Tasche und Hände voll.
    let mut load = vec![held(&mut sim, EMPTY, CarrySlot::RightHand)];
    load.push(held(&mut sim, EMPTY, CarrySlot::LeftHand));
    for _ in 0..3 {
        load.push(held(&mut sim, "water_empty", CarrySlot::Bag));
    }
    let full = refused(&mut sim, free, ItemAction::PickUp);
    assert!(
        matches!(full, InteractionError::ConditionFailed(_)),
        "{full:?}"
    );
    let nowhere = refused(&mut sim, load[0], ItemAction::Stow);
    assert!(matches!(
        nowhere,
        InteractionError::Goods(GoodsError::NoCarrySpace { .. })
    ));
    let inedible = refused(&mut sim, load[0], ItemAction::Consume);
    assert!(matches!(
        inedible,
        InteractionError::Goods(GoodsError::NotConsumable { .. })
    ));
    used(&mut sim, load[0], discard(x, z));

    // Unbezahltes legt er nicht ab und trinkt es nicht; umlagern geht.
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    let shelf = object_id("mini", "kiosk_drinks");
    let shelf = if sim.world().resource::<ObjectIndex>().0.contains_key(&shelf) {
        shelf
    } else {
        object_id("mini", "kiosk_display_1")
    };
    let kiosk = Some(AccountId::business("mini", "kiosk"));
    let at = ItemLocation::Carried {
        agent: me,
        slot: CarrySlot::RightHand,
    };
    let status = ItemStatus::Unpaid { display: shelf };
    let beer = create(&mut sim, "beer", kiosk, status, at);
    let (kx, kz) = middle(&sim, "kiosk_shop");
    for action in [put_down(kx, kz), discard(kx, kz), ItemAction::Consume] {
        let error = refused(&mut sim, beer, action);
        assert!(
            matches!(
                error,
                InteractionError::Goods(GoodsError::Locked { .. })
                    | InteractionError::ConditionFailed(_)
            ),
            "{action:?}: {error:?}"
        );
    }
    let gone = refused(&mut sim, ItemId(4_000_000), ItemAction::PickUp);
    assert_eq!(gone, InteractionError::Goods(GoodsError::ItemGone));
}

/// Fragt erst und greift dann im selben Tick: Pose und Grund müssen dieselben sein. Zurück
/// kommt die Auskunft.
fn asked(
    sim: &mut SimWorld,
    what: &str,
    item: ItemId,
    action: ItemAction,
) -> Result<Option<LoosePose>, InteractionError> {
    let before = sim.state_hash();
    let told = sim.player_item_option(item, action);
    assert_eq!(sim.state_hash(), before, "{what}: die Frage ändert nichts");
    let answer = send(sim, item, action);
    match &told {
        Ok(pose) => {
            assert_eq!(answer, PlayerEventKind::ItemUsed { item }, "{what}");
            let location = sim.world().resource::<Items>().get(item).unwrap().location;
            let lies = match location {
                ItemLocation::Loose { pose, .. } => Some(pose),
                _ => None,
            };
            assert_eq!(lies, *pose, "{what}");
        }
        Err(error) => {
            let error = error.clone();
            assert_eq!(
                answer,
                PlayerEventKind::ItemRejected { item, error },
                "{what}"
            );
        }
    }
    told
}

/// Die Auskunft vorher stimmt mit dem Griff im selben Tick überein, in Pose und Grund.
#[test]
fn option_tells_what_the_grip_does() {
    let (mut sim, _) = at_noon();
    let (x, z) = middle(&sim, WALK);
    let walk = place(&sim, WALK);
    let free = sim.place_loose_for_test(EMPTY, None, walk, sim.now());
    let neighbour = sim.world().resource::<crate::Households>().0.values();
    let mut neighbour = neighbour.map(|h| h.id);
    let neighbour = neighbour.find(|h| Some(*h) != sim.player_household());
    let neighbour = neighbour.map(AccountId::Household);
    let foreign = sim.place_loose_for_test(EMPTY, neighbour, walk, sim.now());

    stand_at(&mut sim, WALK, x + 2.1, z);
    let far = asked(&mut sim, "zu weit", free, ItemAction::PickUp);
    assert_eq!(far, Err(InteractionError::OutOfReach));
    stand_at(&mut sim, WALK, x, z);
    let not_mine = asked(&mut sim, "fremd", foreign, ItemAction::PickUp);
    assert!(matches!(
        not_mine,
        Err(InteractionError::ConditionFailed(_))
    ));
    assert_eq!(asked(&mut sim, "frei", free, ItemAction::PickUp), Ok(None));
    assert_eq!(
        asked(&mut sim, "umlagern", free, ItemAction::Stow),
        Ok(None)
    );
    let spot = asked(&mut sim, "freie Fläche", free, put_down(x + 0.5, z));
    let want = LoosePose::snapped(f64::from(x + 0.5), f64::from(z), 90.0);
    assert_eq!(spot, Ok(Some(want)));
    let over = asked(&mut sim, "ablegen zu weit", free, put_down(x, z));
    assert!(
        matches!(over, Err(InteractionError::Goods(_))),
        "liegt schon: {over:?}"
    );

    let hands = [CarrySlot::RightHand, CarrySlot::LeftHand].map(|s| held(&mut sim, EMPTY, s));
    let bag = [(); 3].map(|()| held(&mut sim, "water_empty", CarrySlot::Bag));
    let full = asked(&mut sim, "voll", free, ItemAction::PickUp);
    assert!(matches!(full, Err(InteractionError::ConditionFailed(_))));
    let nowhere = asked(&mut sim, "ablegen zu weit", hands[0], put_down(x - 2.5, z));
    assert_eq!(nowhere, Err(InteractionError::OutOfReach));

    // Im Möbel und in der Tür liegt es daneben.
    let ground = sim.world().resource::<Player>().ground.clone();
    let [x0, y0, x1, y1] = ground.furniture_for_test(object_id("mini", "a_flat_2_bed"));
    let bed = [(x0 + x1) as f32 / 2000.0, (y0 + y1) as f32 / 2000.0];
    let registry = registry();
    let (gb, _) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let home = place(&sim, HOME);
    let door = gb.openings.iter().find(|o| [o.a, o.b].contains(&home));
    let door = door.unwrap().center();
    for (what, [x, z], item) in [
        ("Möbel", bed, hands[0]),
        ("Tür", [door.x, door.z], hands[1]),
        ("Tür, wegwerfen", [door.x, door.z], bag[0]),
    ] {
        stand_at(&mut sim, HOME, x, z);
        let action = match what {
            "Tür, wegwerfen" => discard(x, z),
            _ => put_down(x, z),
        };
        let pose = asked(&mut sim, what, item, action).unwrap().unwrap();
        let wanted = LoosePose::snapped(f64::from(x), f64::from(z), f64::from(pose.yaw_deg));
        assert_ne!(pose, wanted, "{what}");
    }

    let kiosk = Some(AccountId::business("mini", "kiosk"));
    let display = object_id("mini", "kiosk_display_1");
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    let at = ItemLocation::Carried {
        agent: sim.player().unwrap(),
        slot: CarrySlot::RightHand,
    };
    let beer = create(&mut sim, "beer", kiosk, ItemStatus::Unpaid { display }, at);
    let (kx, kz) = middle(&sim, "kiosk_shop");
    for action in [put_down(kx, kz), discard(kx, kz), ItemAction::Consume] {
        assert!(asked(&mut sim, "unbezahlt", beer, action).is_err());
    }
    let gone = asked(&mut sim, "weg", ItemId(4_000_000), ItemAction::PickUp);
    assert_eq!(gone, Err(InteractionError::Goods(GoodsError::ItemGone)));
}

/// Trinken dauert, und währenddessen sind die Hände beschäftigt. Danach hält er das Leergut.
#[test]
fn drinking_takes_time() {
    let (mut sim, _) = at_noon();
    stand_in(&mut sim, HOME);
    sim.step();
    let beer = held(&mut sim, "beer", CarrySlot::RightHand);
    let PlayerEventKind::Started { ends_at } = send(&mut sim, beer, ItemAction::Consume) else {
        panic!("beginnt nicht");
    };
    assert!(ends_at >= sim.now() + 100);
    let busy = refused(&mut sim, beer, ItemAction::Stow);
    assert_eq!(busy, InteractionError::AgentBusy(sim.player().unwrap()));
    sim.run_until(ends_at + 1, true);
    let kinds: Vec<_> = sim
        .drain_player_events()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, [PlayerEventKind::Finished]);
    let items = sim.world().resource::<Items>();
    let left: Vec<&str> = items
        .carried_by(sim.player().unwrap())
        .map(|(_, i)| &*i.good)
        .collect();
    assert_eq!(left, ["beer_empty"]);
}

/// In einer fremden Wohnung nimmt er nichts und lässt nichts da.
#[test]
fn no_business_in_a_foreign_flat() {
    let (mut sim, _) = at_noon();
    let room = place(&sim, "a_flat_1_living");
    let bottle = sim.place_loose_for_test(EMPTY, None, room, sim.now());
    let mine = held(&mut sim, EMPTY, CarrySlot::Bag);
    stand_in(&mut sim, "a_flat_1_living");
    sim.step();
    let (x, z) = middle(&sim, "a_flat_1_living");
    assert_eq!(
        refused(&mut sim, bottle, ItemAction::PickUp),
        InteractionError::RoomInaccessible
    );
    assert_eq!(
        refused(&mut sim, mine, discard(x, z)),
        InteractionError::RoomInaccessible
    );
    used(&mut sim, mine, ItemAction::Stow);
}

/// Im Autopilot greift er nicht selbst zu.
#[test]
fn autopilot_keeps_its_hands() {
    let (mut sim, player) = at_noon();
    let mine = held(&mut sim, EMPTY, CarrySlot::Bag);
    let now = sim.now();
    let action = ItemAction::Stow;
    sim.push_intent(now, Intent::UseItem { item: mine, action })
        .unwrap();
    sim.push_intent(now, Intent::SetAutopilot(true)).unwrap();
    sim.step();
    assert!(!by_hand(sim.world(), player));
    let events = sim.drain_player_events();
    let rejected = |e: &PlayerEvent| matches!(e.kind, PlayerEventKind::ItemRejected { .. });
    assert!(events.iter().any(rejected), "{events:?}");
}

/// Zufällige Griffe über viele Ticks: Jeder Gegenstand hat genau einen Ort, die Menge
/// ändert sich nur durchs Trinken, die Tragregeln gelten, und Abgelegtes liegt frei.
#[derive(Clone, Debug)]
enum Step {
    Use {
        which: usize,
        what: u8,
        dx: f32,
        dz: f32,
    },
    Walk {
        dx: f32,
        dz: f32,
    },
    Wait(u64),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let offset = || -2.5f32..2.5;
    let step = prop_oneof![
        6 => (0usize..12, 0u8..6, offset(), offset())
            .prop_map(|(which, what, dx, dz)| Step::Use { which, what, dx, dz }),
        2 => (offset(), offset()).prop_map(|(dx, dz)| Step::Walk { dx, dz }),
        1 => (1u64..400).prop_map(Step::Wait),
    ];
    proptest::collection::vec(step, 1..60)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]
    #[test]
    fn every_item_keeps_one_place(steps in steps()) {
        let (mut sim, _) = at_noon();
        let walk = place(&sim, WALK);
        let bin = object_id("mini", "trash_bin_a");
        let me = sim.player().unwrap();
        let mut items: Vec<ItemId> = Vec::new();
        for good in ["beer", "beer_empty", "water_empty", "tools", "beer_crate_empty", "lemonade"] {
            for owner in [None, own(&sim)] {
                items.push(sim.place_loose_for_test(good, owner, walk, NOON));
            }
        }
        let (mut x, mut z) = middle(&sim, WALK);
        stand_at(&mut sim, WALK, x, z);
        for step in steps {
            match step {
                Step::Walk { dx, dz } => {
                    // Nur, solange er dabei auf dem Gehweg bleibt.
                    x = (x + dx).clamp(1.0, 22.0);
                    z = (z + dz).clamp(0.3, 1.7);
                    stand_at(&mut sim, WALK, x, z);
                }
                Step::Wait(ticks) => sim.run_until(sim.now() + ticks, true),
                Step::Use { which, what, dx, dz } => {
                    let action = match what {
                        0 => ItemAction::PickUp,
                        1 => put_down(x + dx, z + dz),
                        2 => discard(x + dx, z + dz),
                        3 => ItemAction::Stow,
                        4 => ItemAction::PutInto { container: bin },
                        _ => ItemAction::Consume,
                    };
                    let item = items[which];
                    let before = sim.world().resource::<Items>().get(item).cloned();
                    let answer = send_any(&mut sim, item, action);
                    let after = sim.world().resource::<Items>().get(item).cloned();
                    if matches!(answer, Some(PlayerEventKind::ItemRejected { .. })) {
                        prop_assert_eq!(before, after);
                    } else if let Some(Item { location: ItemLocation::Loose { room, pose, .. }, .. }) = after {
                        prop_assert!(sim.world().resource::<Player>().ground.is_free(room, pose));
                    }
                }
            }
            prop_assert_eq!(world_invariant_violations(sim.world()), Vec::<String>::new());
            let stock = sim.world().resource::<Items>();
            for good in sim.world().resource::<GoodsCatalog>().goods.keys() {
                prop_assert_eq!(stock.conservation_gap(good), 0, "{}", good);
            }
            prop_assert!(stock.carried_by(me).all(|(_, i)| i.owner == own(&sim)));
        }
    }
}

fn send_any(sim: &mut SimWorld, item: ItemId, action: ItemAction) -> Option<PlayerEventKind> {
    sim.drain_player_events();
    sim.push_intent(sim.now(), Intent::UseItem { item, action })
        .unwrap();
    sim.step();
    let mut kinds = sim.drain_player_events().into_iter().map(|e| e.kind);
    kinds.find(|k| {
        matches!(
            k,
            PlayerEventKind::ItemUsed { .. } | PlayerEventKind::ItemRejected { .. }
        )
    })
}

/// Spieler und Sammler greifen nach derselben Flasche, im selben Tick oder einer kurz nach dem
/// anderen: Genau einer bekommt sie, und der andere geht leer aus.
#[test]
fn exactly_one_gets_the_bottle() {
    use crate::ai::VisitedPlaces;
    let mut reg = registry();
    crate::test_support::give_role(&mut reg, "bottle_collector");
    let now = SimTime::at(1, 7, 30);
    // So viele Ticks greift der Spieler vor dem Sammler.
    for lead in [0, 1] {
        let (mut sim, _) = with_player(&reg, &START);
        sim.run_until(now, true);
        let walk = place(&sim, WALK);
        let collector = (sim.world().resource::<crate::Households>().0.values())
            .find(|h| h.unit == "a_flat_4")
            .unwrap()
            .members[0];
        let other = sim.world().resource::<AgentIndex>().0[&collector];
        // Nur dieser Gehweg ist für seine Runde noch offen, und dort liegt nur eine Flasche.
        let lying: Vec<ItemChange> = (sim.world().resource::<Items>().loose_in(walk))
            .map(|(id, _)| ItemChange::Depart {
                item: id,
                reason: crate::goods::DepartReason::Disposal,
            })
            .collect();
        sim.world_mut()
            .resource_mut::<Items>()
            .apply(&lying)
            .unwrap();
        let places = sim.world().resource::<PlaceIndex>();
        let rest = places.places().filter(|&p| p != walk).map(|p| (p, now));
        let visited = VisitedPlaces(rest.collect());
        sim.world_mut().entity_mut(other).insert(visited);
        let (x, z) = middle(&sim, WALK);
        stand_at(&mut sim, WALK, x, z);
        let bottle = sim.place_loose_for_test(EMPTY, None, walk, sim.now());
        assert!(sim.park_agent_for_test(collector, walk, sim.now() + 10_000));
        crate::test_support::set_needs(&mut sim, other, &[]);

        let intent = Intent::UseItem {
            item: bottle,
            action: ItemAction::PickUp,
        };
        sim.drain_player_events();
        sim.push_intent(sim.now(), intent).unwrap();
        (0..lead).for_each(|_| sim.step());
        crate::test_support::decide_now(&mut sim, other);
        let task = crate::test_support::chosen(&sim, other).unwrap();
        assert_eq!(task.task_id, "deposit.collect_round", "Vorsprung {lead}");
        let kinds: Vec<_> = sim
            .drain_player_events()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        let me = sim.player().unwrap();
        let (winner, answer) = if lead == 0 {
            let error = InteractionError::ItemReserved {
                item: bottle,
                by: collector,
            };
            let item = bottle;
            (collector, PlayerEventKind::ItemRejected { item, error })
        } else {
            (me, PlayerEventKind::ItemUsed { item: bottle })
        };
        assert_eq!(kinds, [answer], "Vorsprung {lead}");
        sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
        let location = item(&sim, bottle).location;
        assert!(
            matches!(location, ItemLocation::Carried { agent, .. } if agent == winner),
            "Vorsprung {lead}: {location:?}"
        );
        assert_eq!(world_invariant_violations(sim.world()), [""; 0]);
    }
}
