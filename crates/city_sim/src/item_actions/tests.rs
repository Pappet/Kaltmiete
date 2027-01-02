//! Tests der Gegenstands-Interaktionen (Issue #79). Waren, Behälter und
//! Grenzen setzen sie selbst; nur die sechs Interaktionen kommen aus dem
//! Content.

use super::*;
use crate::cleaning::{CLEANING_TICK_OF_DAY, city_cleaning};
use crate::economy::Ledger;
use crate::goods::{CreateReason, DepartReason, world_invariant_violations};
use crate::population::{Household, HouseholdMember, Households};
use crate::scheduler::{AgentIndex, AgentRng};
use crate::test_support::{home_known, place, registry};
use crate::world::SimWorld;
use CarrySlot::{Bag, BothHands, LeftHand, RightHand};
use city_content::ItemSize::{self, Bulky, Large, Medium, Small};
use city_content::Registry;
use city_core::{HouseholdId, Money};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const PICK_UP: &str = "item.pick_up";
const PUT_DOWN: &str = "item.put_down";
const DISCARD: &str = "item.discard";
const PUT_INTO: &str = "item.put_into";
const STOW: &str = "item.stow";
const CONSUME: &str = "item.consume";
const ACTIONS: [&str; 6] = [PICK_UP, PUT_DOWN, DISCARD, PUT_INTO, STOW, CONSUME];

/// (Ware, Größe, verzehrbar, Rest).
const GOODS: [(&str, Option<ItemSize>, bool, Option<&str>); 8] = [
    ("can", Some(Medium), true, Some("empty")),
    ("empty", Some(Small), false, None),
    ("apple", Some(Small), true, None),
    ("spare", Some(Large), false, None),
    ("crate", Some(Bulky), false, None),
    ("portion", None, true, None),
    ("keg", Some(Bulky), true, Some("keg_empty")),
    ("keg_empty", Some(Bulky), false, None),
];

/// Mülleimer auf der Straße (öffentlich, Volumen 3) und Kiste im Wohnraum
/// (privat, Volumen 3, nur `empty` und `spare`).
const BIN: ObjectId = ObjectId(901);
const BOX: ObjectId = ObjectId(902);
const FRIDGE: ObjectId = ObjectId(903);

/// 1 und 2 bilden Haushalt 1, 3 ist Haushalt 2, 4 hat keinen Haushalt.
const AGENTS: [(u32, Option<u32>); 4] = [(1, Some(1)), (2, Some(1)), (3, Some(2)), (4, None)];

/// Aufgaben für `flow`. Mit `inputs` sind sie keine Kandidaten, und die
/// Ladeprüfung kennt die Art der Eingabe nicht.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.all_steps",
            inputs: ["can", "apple", "box"],
            steps: [
                Interact(id: "item.pick_up", at: "$can", bind: "can"),
                Interact(id: "item.stow", at: "$can"),
                Interact(id: "item.consume", at: "$can", bind: "rest"),
                Interact(id: "item.put_down", at: "$rest", bind: "rest"),
                Interact(id: "item.pick_up", at: "$rest", bind: "rest"),
                Interact(id: "item.discard", at: "$apple"),
                Interact(id: "item.put_into", at: "$box", item: "$rest"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.all_steps_home",
            inputs: ["can", "apple", "home"],
            steps: [
                Interact(id: "item.pick_up", at: "$can"),
                Interact(id: "item.stow", at: "$can"),
                Interact(id: "item.consume", at: "$can", bind: "rest"),
                Interact(id: "item.put_down", at: "$rest"),
                Interact(id: "item.pick_up", at: "$rest"),
                Interact(id: "item.discard", at: "$apple"),
                Interact(id: "item.put_into", at: "$home", item: "$rest"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.eat_from_fridge",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "test.take_can", at: "$home", bind: "can"),
                Interact(id: "item.stow", at: "$can"),
                Interact(id: "item.consume", at: "$can", bind: "rest"),
                Interact(id: "item.put_into", at: "$home", item: "$rest"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.into_bin",
            inputs: ["item", "bin"],
            steps: [ Interact(id: "item.put_into", at: "$bin", item: "$item") ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.go_then_pick",
            inputs: ["place", "item"],
            steps: [ GoTo("$place"), Interact(id: "item.pick_up", at: "$item") ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.stow_twice",
            inputs: ["item"],
            steps: [
                Interact(id: "item.stow", at: "$item"),
                Interact(id: "item.stow", at: "$item"),
            ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.into_box_then_stow",
            inputs: ["item", "box", "other"],
            steps: [
                Interact(id: "item.put_into", at: "$box", item: "$item"),
                Interact(id: "item.stow", at: "$other"),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

fn test_registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(build_registry)
}

fn build_registry() -> Registry {
    let mut reg = registry();
    for (id, size, edible, remains) in GOODS {
        let mut good = reg.goods["bread"].clone();
        good.id = id.into();
        good.tags = vec![id.into()];
        good.size = size;
        good.remains = remains.map(Into::into);
        good.gains = edible.then(|| ("hunger".into(), 7)).into_iter().collect();
        reg.goods.insert(id.into(), good);
    }
    for (id, accepts, public) in [
        ("test_bin", vec![], true),
        ("test_box", vec!["empty".into(), "spare".into()], false),
    ] {
        let mut object = reg.objects["fridge"].clone();
        object.id = id.into();
        object.container = Some(ContainerDef {
            volume: 3,
            accepts,
            public,
        });
        reg.objects.insert(id.into(), object);
    }
    let mut take = reg.interactions["pantry.take"].clone();
    take.id = "test.take_can".into();
    take.effects = vec![Effect::TakeOwnGoods("can".into())];
    take.conditions = Vec::new();
    reg.insert_interaction(take).unwrap();
    let fridge = reg.objects.get_mut("fridge").unwrap();
    fridge.interactions.push("test.take_can".into());
    reg.load_tasks_str(TASKS).unwrap();
    reg.roles.get_mut("baker").unwrap().gear_bag = true;
    // Klein genug, dass kurze Folgen an die Grenzen stoßen.
    let limits = &mut reg.balance.items;
    limits.max_loose_public_room = 2;
    limits.max_loose_private_room = 3;
    limits.max_loose_public_total = 3;
    reg
}

fn household(n: u32) -> AccountId {
    AccountId::Household(HouseholdId(n))
}

/// Straße, Bäckerei (beide öffentlich), Wohnraum, Außenwelt.
struct Town {
    sim: SimWorld,
    places: [PlaceId; 4],
    entities: BTreeMap<u32, Entity>,
}

const STREET: usize = 0;
const SHOP: usize = 1;
const LIVING: usize = 2;
const OUTSIDE: usize = 3;

impl Town {
    fn new() -> Self {
        Self::with(test_registry(), 7)
    }

    fn with(registry: &Registry, seed: u64) -> Self {
        let mut sim = SimWorld::new(seed, registry);
        let places = [
            "street_main",
            "bakery_floor",
            "apt_1_living",
            "outside_work",
        ];
        let places = places.map(|key| place(&sim, key));
        for (id, ty, at) in [
            (BIN, "test_bin", places[STREET]),
            (BOX, "test_box", places[LIVING]),
            (FRIDGE, "fridge", places[LIVING]),
        ] {
            sim.spawn_object(id, ty, at).unwrap();
        }
        let mut entities = BTreeMap::new();
        for (id, home) in AGENTS {
            let entity = sim.spawn_agent(AgentId(id));
            entities.insert(id, entity);
            let known = home_known(&sim);
            sim.place_agent(entity, places[STREET], known);
            let Some(home) = home.map(HouseholdId) else {
                continue;
            };
            let world = sim.world_mut();
            world.entity_mut(entity).insert(HouseholdMember(home));
            let mut households = world.resource_mut::<Households>();
            let entry = households.0.entry(home).or_insert_with(|| Household {
                id: home,
                district: "ai_test".into(),
                unit: "apt_1".into(),
                home: Some(places[LIVING]),
                members: Vec::new(),
            });
            entry.members.push(AgentId(id));
            if entry.members.len() == 1 {
                world
                    .resource_mut::<Ledger>()
                    .open_account(AccountId::Household(home), Money::from_euros(10), false)
                    .unwrap();
            }
        }
        Self {
            sim,
            places,
            entities,
        }
    }

    fn items(&self) -> &Items {
        self.sim.world().resource::<Items>()
    }

    fn item(&self, id: ItemId) -> &Item {
        self.items().get(id).unwrap()
    }

    fn go(&mut self, agent: u32, to: usize) {
        let entity = self.entities[&agent];
        let mut world = self.sim.world_mut().entity_mut(entity);
        world.get_mut::<Location>().unwrap().place = self.places[to];
    }

    fn create(
        &mut self,
        good: &str,
        qty: u32,
        owner: Option<AccountId>,
        at: ItemLocation,
    ) -> ItemId {
        let create = ItemChange::Create {
            good: good.into(),
            qty,
            owner,
            status: ItemStatus::Owned,
            at,
            reason: CreateReason::Initial,
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&[create]).unwrap().ids[0]
    }

    /// `qty` Stück in der Hand oder Tasche von `agent`, Eigentum seines
    /// Haushalts.
    fn give(&mut self, agent: u32, good: &str, qty: u32, slot: CarrySlot) -> ItemId {
        let home = AGENTS.iter().find(|a| a.0 == agent).unwrap().1.unwrap();
        self.create(good, qty, Some(household(home)), held(agent, slot))
    }

    /// Ein Stück lose in der Raummitte.
    fn drop(&mut self, good: &str, owner: Option<AccountId>, at: usize) -> ItemId {
        let since = self.sim.now();
        self.sim
            .place_loose_for_test(good, owner, self.places[at], since)
    }

    fn plan(
        &self,
        agent: u32,
        action: &str,
        item: ItemId,
        container: Option<ObjectId>,
    ) -> Result<GoodsPlan, InteractionError> {
        let interaction = &test_registry().interactions[action];
        let world = self.sim.world();
        let entity = self.entities[&agent];
        let npc = ExecutionMode::Npc;
        let plan = plan_in_world(world, entity, interaction, npc, item, container);
        self.compare_estimate(agent, interaction, item, container, &plan);
        plan
    }

    /// Dieselbe Rechnung ohne ID und Pose (Schätzung): gleicher Fehler,
    /// gleiche Sicht, aber keine Änderungen.
    fn compare_estimate(
        &self,
        agent: u32,
        interaction: &Interaction,
        item: ItemId,
        container: Option<ObjectId>,
        real: &Result<GoodsPlan, InteractionError>,
    ) {
        let world = self.sim.world();
        let entity = self.entities[&agent];
        let here = world.get::<Location>(entity).unwrap().place;
        let Ok(mut target) = ItemTarget::in_world(world, AgentId(agent), item) else {
            return;
        };
        let without_ids = |held: &[HeldGoods]| -> Vec<HeldGoods> {
            let row = |h: &HeldGoods| HeldGoods {
                item: None,
                from_task: h.item == Some(item),
                ..h.clone()
            };
            held.iter().map(row).collect()
        };
        let mut actor = ActorInWorld::of(world, entity, &[]).unwrap();
        actor.held = without_ids(&actor.held);
        if matches!(target.at, ItemPlace::Held(_)) {
            let expected = ItemTarget::estimated(&actor.held).unwrap();
            target.id = None;
            assert_eq!(expected, target);
        }
        target.id = None;
        let container = match target.at {
            ItemPlace::InContainer(object) => Some(object),
            _ => container,
        };
        let estimated = check_item_contract(
            interaction,
            ExecutionMode::Npc,
            &actor.view(),
            &target,
            &ItemSpot::at(world, here, container).unwrap(),
            self.sim.now(),
            world.resource::<GoodsCatalog>(),
        );
        match (real, estimated) {
            (Ok(real), Ok(estimated)) => {
                assert!(estimated.changes.is_empty());
                assert_eq!(estimated.bind_change, None);
                assert_eq!(estimated.gains, real.gains);
                let plain = |held: &[HeldGoods]| -> Vec<HeldGoods> {
                    without_ids(held)
                        .into_iter()
                        .map(|h| HeldGoods {
                            from_task: false,
                            ..h
                        })
                        .collect()
                };
                assert_eq!(plain(&estimated.held_after), plain(&real.held_after));
            }
            (Err(real), Err(estimated)) => assert_eq!(*real, estimated),
            (real, estimated) => panic!("Plan {real:?}, Schätzung {estimated:?}"),
        }
    }

    /// Plant und übernimmt. Liefert die ID, an der das Stück endet (den Rest
    /// beim Verzehr), und prüft, dass die Sicht des Plans danach stimmt.
    fn act(
        &mut self,
        agent: u32,
        action: &str,
        item: ItemId,
        container: Option<ObjectId>,
    ) -> Result<Option<ItemId>, InteractionError> {
        let plan = self.plan(agent, action, item, container)?;
        assert!(!plan.changes.is_empty(), "{action}");
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        let ids = items.apply(&plan.changes).unwrap().ids;
        // Je (Ware, Platz, Eigentümer) dieselbe Zahl.
        let count = |held: &[HeldGoods]| {
            let mut by_row: BTreeMap<_, u32> = BTreeMap::new();
            for h in held {
                let row = (h.good.clone(), h.slot, h.owner.clone());
                *by_row.entry(row).or_default() += h.qty;
            }
            by_row
        };
        let world = self.sim.world();
        let actor = ActorInWorld::of(world, self.entities[&agent], &[]).unwrap();
        assert_eq!(count(&actor.held), count(&plan.held_after), "{action}");
        Ok(plan.bind_change.map(|i| ids[i]))
    }

    /// `act`, das mit einem Waren-Grund scheitern muss.
    fn goods_error(
        &mut self,
        agent: u32,
        action: &str,
        item: ItemId,
        container: Option<ObjectId>,
    ) -> GoodsError {
        match self.act(agent, action, item, container) {
            Err(InteractionError::Goods(err)) => err,
            other => panic!("{action}: {other:?}"),
        }
    }

    fn assert_sound(&self) {
        assert!(self.items().check_invariants());
        let found = world_invariant_violations(self.sim.world());
        assert_eq!(found, Vec::<String>::new());
        for (good, ..) in GOODS {
            assert_eq!(self.items().conservation_gap(good), 0, "{good}");
        }
    }
}

fn held(agent: u32, slot: CarrySlot) -> ItemLocation {
    ItemLocation::Carried {
        agent: AgentId(agent),
        slot,
    }
}

fn in_object(object: ObjectId) -> ItemLocation {
    ItemLocation::InObject { object }
}

/// `ItemOwner` oder `CarryFree` ist nicht erfüllt.
fn is_condition<T>(result: &Result<T, InteractionError>, owner: bool) -> bool {
    matches!(
        result,
        Err(InteractionError::ConditionFailed(c)) if matches!(c, Condition::ItemOwner(_)) == owner
    )
}

/// Den Plan allein, ohne die Bedingungen der Interaktion: Er sichert den
/// Abschluss auch dann, wenn die Bedingung fehlt.
fn bare(town: &Town, agent: u32, action: &str, item: ItemId) -> Result<GoodsPlan, GoodsError> {
    let mut interaction = test_registry().interactions[action].clone();
    interaction.conditions.clear();
    let entity = town.entities[&agent];
    let npc = ExecutionMode::Npc;
    let container = (action == PUT_INTO).then_some(BIN);
    match plan_in_world(town.sim.world(), entity, &interaction, npc, item, container) {
        Ok(plan) => Ok(plan),
        Err(InteractionError::Goods(err)) => Err(err),
        Err(err) => panic!("{err}"),
    }
}

// ---------------------------------------------------------------------------
// Eigentum
// ---------------------------------------------------------------------------

/// Abnahme #79: Fremdes ist nicht nehmbar, auch nicht für einen Haushalt,
/// der daneben steht. Gegenprobe: Der Eigentümer hebt es auf.
#[test]
fn foreign_item_not_takeable() {
    let mut town = Town::new();
    let business = AccountId::business("ai_test", "shop_bakery");
    let theirs = town.drop("can", Some(household(1)), STREET);
    let ware = town.drop("can", Some(business), STREET);
    let before = town.items().clone();
    for (agent, item) in [(3, theirs), (3, ware), (1, ware), (4, theirs)] {
        assert!(is_condition(&town.act(agent, PICK_UP, item, None), true));
        let bare = bare(&town, agent, PICK_UP, item);
        assert_eq!(bare, Err(GoodsError::NotOwned { good: "can".into() }));
    }
    assert_eq!(*town.items(), before);
    // Auch das zweite Mitglied des Haushalts darf es nehmen.
    assert_eq!(town.act(2, PICK_UP, theirs, None), Ok(Some(theirs)));
    assert_eq!(town.item(theirs).owner, Some(household(1)));
    assert_eq!(town.item(theirs).location, held(2, Bag));
}

/// Herrenloses gehört nach dem Aufheben dem Haushalt und behält seine ID;
/// ohne Haushalt geht es nicht.
#[test]
fn ownerless_becomes_household_property() {
    let mut town = Town::new();
    let item = town.drop("empty", None, STREET);
    let err = town.goods_error(4, PICK_UP, item, None);
    assert_eq!(err, GoodsError::NoHousehold);
    assert_eq!(town.act(3, PICK_UP, item, None), Ok(Some(item)));
    assert_eq!(town.item(item).owner, Some(household(2)));
    assert_eq!(town.item(item).location, held(3, Bag));
    // Aus dem öffentlichen Mülleimer ebenso.
    let item = town.create("empty", 1, None, in_object(BIN));
    assert_eq!(town.act(1, PICK_UP, item, None), Ok(Some(item)));
    assert_eq!(town.item(item).owner, Some(household(1)));
    town.assert_sound();
}

/// Wegwerfen gibt das Eigentum auf, Ablegen behält es. Beides teilt ein Stück
/// aus der Tasche ab und stempelt den Tick.
#[test]
fn discard_gives_up_put_down_keeps() {
    let mut town = Town::new();
    let stack = town.give(1, "empty", 3, Bag);
    town.sim.world_mut().resource_mut::<Clock>().now = SimTime(500);
    for (action, owner) in [(PUT_DOWN, Some(household(1))), (DISCARD, None)] {
        let dropped = town.act(1, action, stack, None).unwrap().unwrap();
        assert_ne!(dropped, stack);
        let item = town.item(dropped);
        assert_eq!((item.qty, &item.owner), (1, &owner), "{action}");
        let ItemLocation::Loose { room, since, .. } = item.location else {
            panic!("{:?}", item.location);
        };
        assert_eq!((room, since), (town.places[STREET], SimTime(500)));
    }
    assert_eq!(town.item(stack).qty, 1);
    // Straße voll (2): Der letzte bleibt in der Tasche.
    let err = town.goods_error(1, PUT_DOWN, stack, None);
    assert_eq!(err, GoodsError::PlaceFull);
    town.assert_sound();
}

/// Fremdes in der Hand lässt sich ablegen (das Eigentum bleibt), aber nicht
/// wegwerfen, einlegen oder verzehren.
#[test]
fn foreign_item_in_hand_can_only_be_put_down() {
    let mut town = Town::new();
    let business = AccountId::business("ai_test", "shop_bakery");
    let item = town.create("can", 1, Some(business.clone()), held(1, RightHand));
    let before = town.items().clone();
    for action in [DISCARD, PUT_INTO, CONSUME] {
        assert!(is_condition(&town.act(1, action, item, Some(BIN)), true));
        let err = bare(&town, 1, action, item);
        assert_eq!(err, Err(GoodsError::NotOwned { good: "can".into() }));
    }
    assert_eq!(*town.items(), before);
    assert_eq!(town.act(1, PUT_DOWN, item, None), Ok(Some(item)));
    assert_eq!(town.item(item).owner, Some(business));
    assert!(matches!(
        town.item(item).location,
        ItemLocation::Loose { .. }
    ));
    town.assert_sound();
}

// ---------------------------------------------------------------------------
// Unbezahlte Ware
// ---------------------------------------------------------------------------

fn unpaid(town: &mut Town, agent: u32, good: &str, qty: u32, slot: CarrySlot) -> ItemId {
    let create = ItemChange::Create {
        good: good.into(),
        qty,
        owner: Some(AccountId::business("ai_test", "shop_bakery")),
        status: ItemStatus::Unpaid { display: FRIDGE },
        at: held(agent, slot),
        reason: CreateReason::Initial,
    };
    let mut items = town.sim.world_mut().resource_mut::<Items>();
    items.apply(&[create]).unwrap().ids[0]
}

/// Abnahme #79: Unbezahlte Ware lässt sich nicht ablegen, wegwerfen, einlegen
/// oder verzehren.
#[test]
fn unpaid_goods_are_locked() {
    let mut town = Town::new();
    let item = unpaid(&mut town, 1, "can", 1, Bag);
    let before = town.items().clone();
    let locked = GoodsError::Locked { good: "can".into() };
    assert_eq!(town.goods_error(1, PUT_DOWN, item, None), locked);
    for action in [PUT_DOWN, DISCARD, PUT_INTO, CONSUME] {
        assert!(town.act(1, action, item, Some(BIN)).is_err(), "{action}");
        assert_eq!(bare(&town, 1, action, item), Err(locked.clone()));
    }
    assert_eq!(*town.items(), before);
}

/// Umlagern geht auch unbezahlt; Status und Eigentümer bleiben, und die
/// Rückgabe findet die Ware in der Hand.
#[test]
fn unpaid_goods_can_be_stowed_and_return_from_hand() {
    let mut town = Town::new();
    let item = unpaid(&mut town, 1, "can", 1, Bag);
    let before = town.item(item).clone();
    assert_eq!(town.act(1, STOW, item, None), Ok(Some(item)));
    let stowed = Item {
        location: held(1, RightHand),
        ..before
    };
    assert_eq!(*town.item(item), stowed);
    let cause = crate::goods::ReturnCause::AgentRemoved;
    let world = town.sim.world_mut();
    let returned = crate::goods::return_goods(world, AgentId(1), item, cause).unwrap();
    assert_eq!((returned.display, returned.qty), (FRIDGE, 1));
    assert_eq!(town.item(returned.item).location, in_object(FRIDGE));
    town.assert_sound();
}

// ---------------------------------------------------------------------------
// Verzehren, Einlegen, Umlagern
// ---------------------------------------------------------------------------

/// `item.consume`: Der Rest entsteht am selben Platz mit demselben Eigentümer
/// und ist das Ergebnis der Interaktion; ohne Rest gibt es keines.
#[test]
fn consume_leaves_remains_in_place() {
    for (good, empty, slot) in [
        ("can", "empty", Bag),
        ("can", "empty", LeftHand),
        ("can", "empty", RightHand),
        ("keg", "keg_empty", BothHands),
    ] {
        let mut town = Town::new();
        let can = town.give(1, good, 1, slot);
        let plan = town.plan(1, CONSUME, can, None).unwrap();
        assert_eq!(plan.gains, BTreeMap::from([("hunger".to_owned(), 7)]));
        assert_eq!(plan.alcohol, 0);
        // Ein Binding zeigt auf den Rest.
        assert!(plan.held_after[0].from_task);
        let rest = town.act(1, CONSUME, can, None).unwrap().unwrap();
        let item = town.item(rest).clone();
        assert_eq!((item.good.as_str(), item.qty), (empty, 1));
        assert_eq!(item.owner, Some(household(1)));
        assert_eq!(item.location, held(1, slot));
        assert!(town.items().get(can).is_none());
        let err = town.goods_error(1, CONSUME, rest, None);
        let good = empty.into();
        assert_eq!(err, GoodsError::NotConsumable { good });
        town.assert_sound();
    }
    // Aus einem Stapel wird genau ein Stück verbraucht.
    let mut town = Town::new();
    let apples = town.give(1, "apple", 3, Bag);
    assert_eq!(town.act(1, CONSUME, apples, None), Ok(None));
    assert_eq!(town.item(apples).qty, 2);
    // Verzehrt wird nur Getragenes.
    let loose = town.drop("apple", Some(household(1)), STREET);
    let good = "apple".into();
    let err = town.goods_error(1, CONSUME, loose, None);
    assert_eq!(err, GoodsError::NotCarried { good });
}

/// Im öffentlichen Behälter wird der Gegenstand herrenlos, im privaten bleibt
/// er Eigentum und lässt sich nicht aufheben.
#[test]
fn put_into_public_makes_ownerless() {
    let mut town = Town::new();
    let item = town.give(1, "empty", 1, RightHand);
    assert_eq!(town.act(1, PUT_INTO, item, Some(BIN)), Ok(Some(item)));
    assert_eq!(town.item(item).owner, None);
    assert_eq!(town.item(item).location, in_object(BIN));

    town.go(1, LIVING);
    let item = town.give(1, "empty", 1, RightHand);
    assert_eq!(town.act(1, PUT_INTO, item, Some(BOX)), Ok(Some(item)));
    assert_eq!(town.item(item).owner, Some(household(1)));
    assert_eq!(town.item(item).location, in_object(BOX));
    let err = town.goods_error(1, PICK_UP, item, None);
    let good = "empty".into();
    assert_eq!(err, GoodsError::NotLoose { good });
    town.assert_sound();
}

/// Voll, falscher Typ, kein Behälter, Behälter an einem anderen Ort.
#[test]
fn container_rejects_when_full() {
    let mut town = Town::new();
    let can = town.give(1, "can", 1, RightHand);
    let empties = town.give(1, "empty", 3, Bag);
    // 2 + 1 = 3 von 3.
    town.act(1, PUT_INTO, can, Some(BIN)).unwrap();
    town.act(1, PUT_INTO, empties, Some(BIN)).unwrap();
    let before = town.items().clone();
    let err = town.goods_error(1, PUT_INTO, empties, Some(BIN));
    assert_eq!(err, GoodsError::ContainerFull);

    let rejects = |good: &str| GoodsError::ContainerRejects { good: good.into() };
    for container in [Some(BOX), None] {
        let err = town.goods_error(1, PUT_INTO, empties, container);
        assert_eq!(err, rejects("empty"), "{container:?}");
    }
    assert_eq!(*town.items(), before);
    town.go(1, LIVING);
    let can = town.give(1, "can", 1, RightHand);
    let err = town.goods_error(1, PUT_INTO, can, Some(BOX));
    assert_eq!(err, rejects("can"));
    let err = town.goods_error(1, PUT_INTO, empties, Some(FRIDGE));
    assert_eq!(err, rejects("empty"));
    assert!(town.act(1, PUT_INTO, empties, Some(BOX)).is_ok());
    town.assert_sound();
}

/// Kein Platz, falsche Größe, falscher Ort.
#[test]
fn pick_up_needs_space_and_reach() {
    let mut town = Town::new();
    let crate_ = town.drop("crate", None, STREET);
    let can = town.give(1, "can", 1, LeftHand);
    assert!(is_condition(&town.act(1, PICK_UP, crate_, None), false));
    let good = || "crate".into();
    let bare_error = bare(&town, 1, PICK_UP, crate_);
    assert_eq!(bare_error, Err(GoodsError::NoCarrySpace { good: good() }));
    town.act(1, STOW, can, None).unwrap();
    assert_eq!(town.item(can).location, held(1, Bag));
    town.go(1, SHOP);
    let err = town.goods_error(1, PICK_UP, crate_, None);
    assert_eq!(err, GoodsError::NotLoose { good: good() });
    town.go(1, STREET);
    town.act(1, PICK_UP, crate_, None).unwrap();
    assert_eq!(town.item(crate_).location, held(1, BothHands));
    // Wer ihn trägt, hat ihn: Für andere ist er weg, für ihn selbst liegt er
    // nicht mehr da.
    let err = town.goods_error(3, PICK_UP, crate_, None);
    assert_eq!(err, GoodsError::ItemGone);
    let err = town.goods_error(1, STOW, crate_, None);
    assert_eq!(err, GoodsError::NoCarrySpace { good: good() });
    // Portionsware ist kein einzelner Gegenstand.
    let portion = town.give(3, "portion", 2, Bag);
    for action in [PUT_DOWN, STOW] {
        let good = "portion".into();
        let err = town.goods_error(3, action, portion, None);
        assert_eq!(err, GoodsError::NoSize { good }, "{action}");
    }
    town.assert_sound();
}

/// Ein Volumen in `CarryFree` misst die Tasche oder eine freie Hand, nicht
/// den Gegenstand.
#[test]
fn carry_free_with_volume_counts_bag_or_hand() {
    let mut town = Town::new();
    let entity = town.entities[&1];
    let free = |town: &Town, volume| {
        let world = town.sim.world();
        let actor = ActorInWorld::of(world, entity, &[]).unwrap();
        let catalog = world.resource::<GoodsCatalog>();
        carry::volume_free(&actor.held, volume, actor.capacity, catalog)
    };
    assert!(free(&town, 6));
    town.give(1, "can", 2, Bag);
    town.give(1, "spare", 1, LeftHand);
    // Die rechte Hand ist frei.
    assert!(free(&town, 99));
    town.give(1, "spare", 1, RightHand);
    assert!(free(&town, 2));
    assert!(!free(&town, 3));
}

// ---------------------------------------------------------------------------
// Ort und Pose
// ---------------------------------------------------------------------------

/// Die Pose liegt mit Rand im Raum, hängt nur an Seed, Tick und Agent, und
/// das Ablegen verbraucht keinen Zufall des Agenten.
#[test]
fn drop_pose_is_stable_and_inside() {
    let run = |tick: u64| {
        let mut town = Town::new();
        town.sim.world_mut().resource_mut::<Clock>().now = SimTime(tick);
        let rng = |town: &Town, agent| {
            let world = town.sim.world();
            let rng = world.get::<AgentRng>(town.entities[&agent]).unwrap();
            rng.0.get_word_pos()
        };
        // Zwei Agenten legen im selben Tick ab.
        let poses = [1, 3].map(|agent| {
            let before = rng(&town, agent);
            let item = town.give(agent, "empty", 1, RightHand);
            town.act(agent, PUT_DOWN, item, None).unwrap();
            assert_eq!(rng(&town, agent), before);
            let ItemLocation::Loose { room, pose, .. } = town.item(item).location else {
                unreachable!()
            };
            let world = town.sim.world();
            let rect = world.resource::<PlaceIndex>().meta(room).unwrap();
            let rect = rect.rect.unwrap();
            let margin = world.resource::<ItemRules>().0.drop_margin_cm as i32;
            assert!(margin > 0);
            for (value, from, cells) in [(pose.x_cm, rect.x, rect.w), (pose.y_cm, rect.y, rect.h)] {
                let (from, to) = (from * 50, (from + cells as i32) * 50);
                assert!((from + margin..=to - margin).contains(&value), "{pose:?}");
            }
            assert!(pose.yaw_deg < 360);
            pose
        });
        assert_ne!(poses[0], poses[1]);
        town.assert_sound();
        poses
    };
    let poses = run(1_000);
    assert_eq!(poses, run(1_000));
    assert_ne!(poses, run(1_001));
}

/// Issue #127: Ein Bewohner legt nichts in ein Möbel. Hier füllt es den Raum bis auf einen
/// Streifen; jede gezogene Pose landet darin, zu jeder Zeit dieselbe.
#[test]
fn drop_moves_out_of_furniture() {
    let mut town = Town::new();
    let living = town.places[LIVING];
    let world = town.sim.world();
    let rect = world.resource::<PlaceIndex>().meta(living).unwrap();
    let rect = rect.rect.unwrap();
    let [x0, y0, x1, y1] = {
        let area = city_graybox::boxes::PlanRect::from_grid(&rect);
        [area.x0, area.y0, area.x1, area.y1]
    };
    let edge = x1 - 600;
    let bed = [x0, y0, edge, y1];
    let ground = ground::Ground::one_room_for_test(living, [x0, y0, x1, y1], &[bed]);
    town.sim.world_mut().insert_resource(ground);
    town.go(1, LIVING);
    let item = town.give(1, "empty", 1, RightHand);
    let mut moved = 0;
    for _ in 0..40 {
        town.sim.step();
        let now = town.sim.now();
        let pose = |town: &Town| {
            let plan = town.plan(1, DISCARD, item, None).unwrap();
            match &plan.changes[0] {
                ItemChange::Move {
                    to: ItemLocation::Loose { pose, .. },
                    ..
                } => *pose,
                other => panic!("{other:?}"),
            }
        };
        let found = pose(&town);
        assert_eq!(found, pose(&town));
        assert!(found.x_cm * 10 >= edge, "{found:?} liegt im Möbel");
        let drawn = drawn_pose(town.sim.world(), AgentId(1), living, now).unwrap();
        moved += u32::from(drawn != found);
    }
    assert!(moved > 10, "{moved}");
}

/// Schmale Räume legen auf die Mittellinie, ohne die übrige Folge zu
/// verschieben; ohne Rand reicht die Pose bis an die Kanten.
#[test]
fn drop_pose_handles_narrow_rooms() {
    use city_content::GridRect;
    let pose = |rect: GridRect, margin, tick| {
        let mut rng = drop_rng(1, SimTime(tick), AgentId(1));
        loose::drop_pose(&mut rng, &rect, margin)
    };
    let wide = GridRect {
        x: -2,
        y: 4,
        w: 8,
        h: 8,
    };
    let narrow = GridRect { w: 1, ..wide };
    for tick in 0..200 {
        let (a, b) = (pose(wide, 25, tick), pose(narrow, 25, tick));
        assert_eq!(b.x_cm, -75);
        assert_eq!((a.y_cm, a.yaw_deg), (b.y_cm, b.yaw_deg));
        assert_eq!(pose(narrow, 1_000, tick).y_cm, 400);
    }
    let seen: BTreeSet<i32> = (0..400).map(|t| pose(narrow, 23, t).x_cm).collect();
    assert_eq!(seen, (-77..=-73).collect());
}

/// Die Außenwelt hat keinen Grundriss: nichts ablegen, nichts wegwerfen.
#[test]
fn outside_world_takes_no_items() {
    let mut town = Town::new();
    let outside = town.places[OUTSIDE];
    let places = town.sim.world().resource::<PlaceIndex>();
    assert_eq!(places.meta(outside).unwrap().rect, None);
    town.go(1, OUTSIDE);
    let item = town.give(1, "empty", 1, RightHand);
    for action in [PUT_DOWN, DISCARD] {
        let err = town.goods_error(1, action, item, None);
        assert_eq!(err, GoodsError::NoFloor, "{action}");
    }
    // Umlagern und Verzehren gehen überall.
    town.act(1, STOW, item, None).unwrap();
    let apple = town.give(1, "apple", 1, RightHand);
    town.act(1, CONSUME, apple, None).unwrap();
    town.assert_sound();
}

/// Öffentlich sind Straße und Verkaufsraum, nicht Wohnung und Außenwelt. Die
/// Grenzen gelten je Raum und für alle öffentlichen Räume zusammen.
#[test]
fn loose_limits_follow_the_room() {
    let mut town = Town::new();
    let is_public = |town: &Town, at: usize| {
        let places = town.sim.world().resource::<PlaceIndex>();
        loose::is_public(places.meta(town.places[at]).unwrap())
    };
    let public = [STREET, SHOP, LIVING, OUTSIDE].map(|at| is_public(&town, at));
    assert_eq!(public, [true, true, false, false]);

    // Eins mehr, als überall zusammen Platz hat.
    let stack = town.give(1, "apple", 7, Bag);
    // Je Raum 2, zusammen 3, privat 3.
    for (at, free) in [(STREET, 2), (SHOP, 1), (LIVING, 3)] {
        town.go(1, at);
        for _ in 0..free {
            town.act(1, PUT_DOWN, stack, None).unwrap();
        }
        let err = town.goods_error(1, DISCARD, stack, None);
        assert_eq!(err, GoodsError::PlaceFull, "{at}");
    }
    assert_eq!(loose::public_count(town.sim.world()), 3);
}

/// Über einen Tag findet ein Schritt mit Behälter nur das Einlegen, einer
/// ohne nur die übrigen Interaktionen, auch wenn beide den Tag tragen.
#[test]
fn tag_finds_putting_in_only_with_a_container() {
    let mut town = Town::new();
    let mut catalog = town.sim.world_mut().resource_mut::<ObjectCatalog>();
    for id in [PUT_INTO, STOW] {
        let interaction = catalog.interactions.get_mut(id).unwrap();
        interaction.tags.push("test_tag".into());
    }
    let item = town.give(1, "empty", 1, Bag);
    let entity = town.entities[&1];
    let matcher = InteractionMatch::Tag("test_tag");
    for (container, expected) in [(Some(BIN), PUT_INTO), (None, STOW)] {
        let world = town.sim.world();
        let (target, _) = target_at_item(world, entity, item, matcher, container).unwrap();
        assert_eq!(target.interaction_id, expected);
        assert_eq!(target.object(), container);
    }
}

/// Was nur dem Spieler erlaubt ist, beginnt kein Bewohner, und beim Spieler
/// gilt der Modus auch im Abschluss.
#[test]
fn player_mode_holds_until_completion() {
    let mut town = Town::new();
    let mut catalog = town.sim.world_mut().resource_mut::<ObjectCatalog>();
    catalog.interactions.get_mut(PUT_DOWN).unwrap().modes = vec![ExecutionMode::PlayerAuto];
    let begin = |town: &mut Town, agent: u32, item: ItemId| {
        let entity = town.entities[&agent];
        let world = town.sim.world_mut();
        let matcher = InteractionMatch::Id(PUT_DOWN);
        let (target, _) = target_at_item(world, entity, item, matcher, None).unwrap();
        start(world, entity, &target, item, ExecutionMode::PlayerAuto)
    };
    let theirs = town.give(2, "empty", 1, RightHand);
    assert!(matches!(
        begin(&mut town, 2, theirs),
        Err(InteractionError::ModeNotAllowed { .. })
    ));
    let player = town.entities[&1];
    let mut agent = town.sim.world_mut().entity_mut(player);
    agent.insert(crate::components::PlayerControlled);
    let item = town.give(1, "empty", 1, RightHand);
    let ends_at = begin(&mut town, 1, item).unwrap();
    while town.sim.now() <= ends_at {
        town.sim.step();
    }
    assert!(matches!(
        town.item(item).location,
        ItemLocation::Loose { .. }
    ));
}

// ---------------------------------------------------------------------------
// Reservierung und Wegzug
// ---------------------------------------------------------------------------

#[test]
fn locked_by_names_the_holder() {
    let mut town = Town::new();
    let item = town.drop("empty", None, STREET);
    let other = town.drop("empty", None, STREET);
    assert_eq!(locked_by(town.sim.world(), item), None);
    let now = town.sim.now();
    let mut reservations = town.sim.world_mut().resource_mut::<Reservations>();
    reservations.reserve(AgentId(3), item, now).unwrap();
    assert_eq!(locked_by(town.sim.world(), item), Some(AgentId(3)));
    assert_eq!(locked_by(town.sim.world(), other), None);
}

/// Abnahme #79: Mit dem letzten Mitglied werden die losen Gegenstände des
/// Haushalts überall herrenlos; Getragenes und Eingelagertes geht als Abgang
/// „Wegzug“ mit. Danach gehört ihm nichts mehr. Fremdes bleibt.
#[test]
fn moving_out_disowns_loose_items() {
    let mut town = Town::new();
    let (own, other) = (household(1), household(2));
    let loose: Vec<ItemId> = [STREET, SHOP, LIVING]
        .map(|at| town.drop("can", Some(own.clone()), at))
        .to_vec();
    let foreign = town.drop("can", Some(other.clone()), LIVING);
    let in_box = town.create("empty", 2, Some(own.clone()), in_object(BOX));
    let bag = town.give(1, "apple", 2, Bag);
    let hand = town.give(2, "spare", 1, LeftHand);
    let theirs = town.give(3, "apple", 1, Bag);

    // Geht eines von zwei Mitgliedern, nimmt es nur mit, was es trägt.
    assert!(town.sim.despawn_agent(AgentId(1)));
    assert!(town.items().get(bag).is_none());
    for id in loose.iter().chain([&in_box, &hand]) {
        assert_eq!(town.item(*id).owner, Some(own.clone()));
    }
    town.assert_sound();

    let before: Vec<Item> = loose.iter().map(|&id| town.item(id).clone()).collect();
    assert!(town.sim.despawn_agent(AgentId(2)));
    for (&id, before) in loose.iter().zip(before) {
        let disowned = Item {
            owner: None,
            ..before
        };
        assert_eq!(*town.item(id), disowned);
    }
    for id in [in_box, hand] {
        assert!(town.items().get(id).is_none());
    }
    assert_eq!(town.item(foreign).owner, Some(other.clone()));
    assert_eq!(town.item(theirs).owner, Some(other));
    assert!(
        town.items()
            .iter()
            .all(|(_, i)| i.owner != Some(own.clone()))
    );
    let departed = |good: &str| {
        let key = (good.to_owned(), DepartReason::MovingAway);
        town.items().counters().departed.get(&key).copied()
    };
    assert_eq!(departed("apple"), Some(2));
    assert_eq!(departed("spare"), Some(1));
    assert_eq!(departed("empty"), Some(2));
    assert_eq!(departed("can"), None);
    town.assert_sound();
}

/// Herrenlos darf nur sein, was lose liegt oder in einem öffentlichen
/// Behälter steckt.
#[test]
fn ownerless_belongs_on_the_floor_or_in_public_containers() {
    let mut town = Town::new();
    town.drop("can", None, STREET);
    town.drop("can", None, LIVING);
    town.create("empty", 1, None, in_object(BIN));
    town.create("empty", 1, Some(household(1)), in_object(BOX));
    town.give(1, "apple", 1, Bag);
    assert_eq!(loose::ownerless_misplaced(town.sim.world()), 0);
    town.create("empty", 1, None, in_object(BOX));
    assert_eq!(loose::ownerless_misplaced(town.sim.world()), 1);
    town.create("empty", 1, None, in_object(FRIDGE));
    town.create("empty", 1, None, held(1, LeftHand));
    assert_eq!(loose::ownerless_misplaced(town.sim.world()), 3);
}

// ---------------------------------------------------------------------------
// Folgen
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Op {
    Go(usize, usize),
    /// Agent, Interaktion, n-ter Gegenstand in Reichweite bzw. (`true`) im
    /// ganzen Viertel, Behälter.
    Act(usize, usize, usize, bool, usize),
    Leave(usize),
    /// Zeit bis zum nächsten 04:00, dann die Stadtreinigung.
    Clean,
}

fn arb_ops() -> impl Strategy<Value = Vec<Op>> {
    let agent = 0..AGENTS.len();
    let act = (
        agent.clone(),
        0..ACTIONS.len(),
        0usize..64,
        prop::bool::weighted(0.1),
        0usize..4,
    );
    let op = prop_oneof![
        4 => (agent.clone(), 0usize..4).prop_map(|(a, p)| Op::Go(a, p)),
        24 => act.prop_map(|(a, i, n, far, c)| Op::Act(a, i, n, far, c)),
        1 => agent.prop_map(Op::Leave),
        3 => Just(Op::Clean),
    ];
    prop::collection::vec(op, 20..80)
}

/// Startbestand: je zwei Haushalte mit vollen und leeren Dosen, Äpfeln,
/// Ersatzteil und Kasten, lose, getragen und im Behälter.
fn stocked_town() -> Town {
    let mut town = Town::new();
    town.drop("crate", None, STREET);
    town.drop("can", Some(household(1)), LIVING);
    town.drop("can", Some(household(2)), LIVING);
    town.create("empty", 1, None, in_object(BIN));
    town.give(1, "can", 2, Bag);
    town.give(1, "empty", 2, Bag);
    town.give(2, "spare", 1, RightHand);
    town.give(3, "apple", 3, Bag);
    town.give(3, "can", 1, LeftHand);
    town.give(3, "portion", 2, Bag);
    town
}

/// Reinigt und zählt Geräumtes und Aufgegebenes. Danach liegt nichts länger,
/// als die Räumfrist erlaubt, und Privates ist unberührt.
fn clean(town: &mut Town, seen: &mut BTreeMap<String, u32>) {
    let now = town.sim.now();
    let limits = town.sim.world().resource::<ItemRules>().0.clone();
    let empties_bins = limits.bin_days.contains(&now.weekday());
    let deadline = u64::from(limits.clear_after_days) * SimTime::TICKS_PER_DAY;
    let before = town.items().clone();
    city_cleaning(town.sim.world_mut());
    for (id, old) in before.iter() {
        let new = town.items().get(id);
        let expired = match old.location {
            ItemLocation::Loose { room, since, .. } if room != town.places[LIVING] => {
                since + deadline <= now
            }
            _ => false,
        };
        let disowned = Item {
            owner: None,
            ..old.clone()
        };
        let in_street = matches!(old.location,
            ItemLocation::Loose { room, .. } if room == town.places[STREET]);
        let emptied = empties_bins && old.location == in_object(BIN);
        let (expected, case) = match (expired, old.owner.is_some()) {
            (false, false) if emptied => (None, Some("Geleert")),
            (true, true) => (Some(&disowned), Some("Aufgegeben")),
            (true, false) if in_street => (None, Some("Entsorgt")),
            _ => (Some(old), None),
        };
        assert_eq!(new, expected, "{id}");
        if let Some(case) = case {
            *seen.entry(case.into()).or_default() += 1;
        }
    }
    // Nichts Neues; über die Grenzen kommen diese Folgen nicht.
    assert_eq!(town.items().last_id(), before.last_id());
}

/// Spielt die Folge und zählt, was vorkam. Nach jedem Schritt gilt: Jeder
/// Gegenstand hat genau einen Ort, nichts geht verloren, und Abgelehntes
/// ändert weder die Waren noch den Zustands-Hash.
fn play(ops: &[Op], seen: &mut BTreeMap<String, u32>) {
    let mut town = stocked_town();
    town.assert_sound();
    let mut living = AGENTS.map(|a| a.0).to_vec();
    let mut now = SimTime(0);
    for op in ops {
        now = now + 1;
        if matches!(op, Op::Clean) {
            let day = now.day() + u64::from(now.tick_of_day() > CLEANING_TICK_OF_DAY);
            now = SimTime::at(day, 4, 0);
        }
        town.sim.world_mut().resource_mut::<Clock>().now = now;
        match *op {
            Op::Clean => clean(&mut town, seen),
            Op::Go(a, to) => {
                if living.contains(&AGENTS[a].0) {
                    town.go(AGENTS[a].0, to);
                }
            }
            Op::Act(a, action, n, far, c) => {
                let agent = AGENTS[a].0;
                if !living.contains(&agent) {
                    continue;
                }
                let here = town.sim.world().get::<Location>(town.entities[&agent]);
                let here = here.unwrap().place;
                let near = |i: &Item| match i.location {
                    ItemLocation::Carried { agent: by, .. } => by == AgentId(agent),
                    ItemLocation::Loose { room, .. } => room == here,
                    ItemLocation::InObject { object } => {
                        container_at(town.sim.world(), object, here).is_some()
                    }
                };
                let ids: Vec<ItemId> = town
                    .items()
                    .iter()
                    .filter(|(_, i)| far || near(i))
                    .map(|(id, _)| id)
                    .collect();
                if ids.is_empty() {
                    continue;
                }
                let action = ACTIONS[action];
                let container = [Some(BIN), Some(BOX), Some(FRIDGE), None][c];
                let items = town.items().clone();
                let hash = town.sim.state_hash();
                let outcome = match town.act(agent, action, ids[n % ids.len()], container) {
                    Ok(_) => {
                        assert_ne!(*town.items(), items);
                        action.to_owned()
                    }
                    Err(err) => {
                        assert_eq!(*town.items(), items);
                        assert_eq!(town.sim.state_hash(), hash);
                        let text = format!("{err:?}");
                        text.split([' ', '{']).next().unwrap().to_owned()
                    }
                };
                *seen.entry(outcome).or_default() += 1;
            }
            Op::Leave(a) => {
                let (agent, home) = AGENTS[a];
                if !living.contains(&agent) {
                    continue;
                }
                living.retain(|&l| l != agent);
                assert!(town.sim.despawn_agent(AgentId(agent)));
                let last = !AGENTS.iter().any(|a| a.1 == home && living.contains(&a.0));
                if let Some(home) = home.filter(|_| last) {
                    let gone = Some(household(home));
                    assert!(town.items().iter().all(|(_, i)| i.owner != gone));
                    *seen.entry("Wegzug".into()).or_default() += 1;
                }
            }
        }
        town.assert_sound();
    }
    assert_eq!(
        town.sim.world().resource::<AgentIndex>().0.len(),
        living.len()
    );
}

proptest! {
    #![proptest_config(Config::with_cases(48))]

    /// Abnahme #79: Jeder Gegenstand hat nach jeder Folge aus den sechs
    /// Interaktionen, Wegzug und Räumung genau einen Ort, und keine Ware geht
    /// verloren.
    #[test]
    fn every_item_has_one_place(ops in arb_ops()) {
        play(&ops, &mut BTreeMap::new());
    }
}

/// Die Folgen oben erreichen jede Interaktion, Wegzug, Räumung und Grenzen;
/// sonst prüfte der Test wenig. Fester Zufall, damit das Ergebnis steht.
#[test]
fn sequences_reach_every_case() {
    let seen = RefCell::new(BTreeMap::new());
    let rng = proptest::test_runner::TestRng::deterministic_rng(Default::default());
    TestRunner::new_with_rng(Config::with_cases(48), rng)
        .run(&arb_ops(), |ops| {
            play(&ops, &mut seen.borrow_mut());
            Ok(())
        })
        .unwrap();
    let seen = seen.into_inner();
    let errors = [
        "ConditionFailed(ItemOwner",
        "ConditionFailed(CarryFree",
        "Wegzug",
        "Aufgegeben",
        "Entsorgt",
        "Geleert",
    ];
    let goods = [
        "NotLoose",
        "NoHousehold",
        "NoCarrySpace",
        "NoFloor",
        "PlaceFull",
        "ContainerRejects",
        "ContainerFull",
        "NotConsumable",
        "NotCarried",
        "NoSize",
        "ItemGone",
    ]
    .map(|e| format!("Goods({e}"));
    let expected = ACTIONS.iter().chain(&errors).map(|e| (*e).to_owned());
    for case in expected.chain(goods) {
        let n: u32 = seen
            .iter()
            .filter(|(k, _)| k.starts_with(&case))
            .map(|(_, n)| n)
            .sum();
        assert!(n > 0, "`{case}` kommt nicht vor: {seen:#?}");
    }
}

mod area;
mod flow;
mod search;
mod weighted;
