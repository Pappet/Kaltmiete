//! Tragen (Issue #79): Platzwahl, Kapazität, Reste und die Größen in den
//! Welt-Invarianten. Eigener Katalog mit festen Größen, damit nichts vom
//! ausgelieferten Content abhängt.

use super::carry::{choose_slot, stow_slot};
use super::contract_tests::{
    AGENT, DISPLAY, FRIDGE, actor, bakery, checkout, good, home, npc_only, object, without_ids,
};
use super::*;
use crate::test_support::{place, registry, spawn_role_agent};
use crate::world::SimWorld;
use CarrySlot::{Bag, BothHands, LeftHand, RightHand};
use city_content::ContainerDef;
use city_content::ItemSize::{Bulky, Large, Medium, Small};
use proptest::prelude::*;

/// Je Größe eine Ware; `bottle` hinterlässt `empty`. Alle tragen `any` und
/// ihren Namen als Tag.
const GOODS: [(&str, Option<ItemSize>); 7] = [
    ("small", Some(Small)),
    ("medium", Some(Medium)),
    ("large", Some(Large)),
    ("bulky", Some(Bulky)),
    ("portion", None),
    ("bottle", Some(Medium)),
    ("empty", Some(Small)),
];

fn catalog() -> GoodsCatalog {
    let goods = GOODS.iter().map(|&(id, size)| {
        let def = GoodsDef {
            size,
            remains: (id == "bottle").then(|| "empty".into()),
            ..good(id, &["any", id], 100, &[("thirst", 10)])
        };
        (id.to_owned(), def)
    });
    GoodsCatalog {
        goods: goods.collect(),
    }
}

fn carry(slot: CarrySlot) -> ItemLocation {
    ItemLocation::Carried { agent: AGENT, slot }
}

fn create(good: &str, qty: u32, owner: AccountId, at: ItemLocation) -> ItemChange {
    ItemChange::Create {
        good: good.into(),
        qty,
        owner: Some(owner),
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Initial,
    }
}

fn view<'a>(items: impl Iterator<Item = (ItemId, &'a Item)>) -> Vec<HeldGoods> {
    items
        .map(|(id, item)| HeldGoods::of(id, item, false))
        .collect()
}

/// Plan der Interaktion am Objekt `at` (die Auslage gehört der Bäckerei) für
/// den Agenten mit Taschenvolumen `bag_volume`. Die Schätzung ohne IDs muss
/// dieselbe Sicht und denselben Fehler liefern, aber keine Änderungen.
fn plan(
    items: &Items,
    interaction: &Interaction,
    at: ObjectId,
    bag_volume: u32,
) -> Result<GoodsPlan, GoodsError> {
    let (household, business, catalog) = (home(), bakery(), catalog());
    let run = |held: &[HeldGoods], stock: &[HeldGoods]| {
        let actor = ActorGoods {
            capacity: CarryCapacity { bag_volume },
            ..actor(Some(&household), Some(100_000), held)
        };
        let business = (at == DISPLAY).then_some(&business);
        plan_effects(interaction, &actor, &object(at, business, stock), &catalog)
    };
    let held = view(items.carried_by(AGENT));
    let stock = view(items.in_object(at));
    let real = run(&held, &stock);
    let estimated = run(&without_ids(&held), &without_ids(&stock));
    match (&real, &estimated) {
        (Ok(real), Ok(estimated)) => {
            assert!(estimated.changes.is_empty());
            assert_eq!(
                without_ids(&real.held_after),
                without_ids(&estimated.held_after)
            );
        }
        (real, estimated) => assert_eq!(real, estimated),
    }
    real
}

/// Getragene Ware als (Ware, Platz), nach ID.
fn carried(items: &Items) -> Vec<(String, CarrySlot)> {
    view(items.carried_by(AGENT))
        .into_iter()
        .map(|h| (h.good, h.slot.unwrap()))
        .collect()
}

/// Die Regel Zeile für Zeile: Tasche, wenn sie passt; sonst freie Hand, die
/// rechte zuerst; `Bulky` nur in beide leeren Hände; Portionsware immer in
/// die Tasche.
#[test]
fn slot_choice_follows_the_rule() {
    let choose = |held: &[(&str, u32, CarrySlot)], size| {
        let mut items = Items::default();
        for &(good, qty, slot) in held {
            items
                .apply(&[create(good, qty, home(), carry(slot))])
                .unwrap();
        }
        let held = view(items.carried_by(AGENT));
        choose_slot(&held, size, CarryCapacity { bag_volume: 6 }, &catalog())
    };
    let full = ("medium", 3, Bag);
    let (left, right) = (("small", 1, LeftHand), ("small", 1, RightHand));
    let bulky = ("bulky", 1, BothHands);
    for (held, small, medium, large, big) in [
        (
            vec![],
            Some(Bag),
            Some(Bag),
            Some(RightHand),
            Some(BothHands),
        ),
        // Volumen 5 von 6: `Small` passt noch, `Medium` nicht mehr.
        (
            vec![("small", 5, Bag)],
            Some(Bag),
            Some(RightHand),
            Some(RightHand),
            Some(BothHands),
        ),
        (
            vec![full, right],
            Some(LeftHand),
            Some(LeftHand),
            Some(LeftHand),
            None,
        ),
        (
            vec![full, left],
            Some(RightHand),
            Some(RightHand),
            Some(RightHand),
            None,
        ),
        (vec![full, left, right], None, None, None, None),
        (vec![left, right], Some(Bag), Some(Bag), None, None),
        (vec![bulky], Some(Bag), Some(Bag), None, None),
        (vec![full, bulky], None, None, None, None),
        // Portionsware belegt kein Volumen.
        (
            vec![("portion", 24, Bag)],
            Some(Bag),
            Some(Bag),
            Some(RightHand),
            Some(BothHands),
        ),
    ] {
        assert_eq!(choose(&held, Some(Small)), small, "{held:?}");
        assert_eq!(choose(&held, Some(Medium)), medium, "{held:?}");
        assert_eq!(choose(&held, Some(Large)), large, "{held:?}");
        assert_eq!(choose(&held, Some(Bulky)), big, "{held:?}");
        assert_eq!(choose(&held, None), Some(Bag), "{held:?}");
    }
}

/// Umlagern: aus der Hand nur in die Tasche, aus der Tasche in eine freie
/// Hand; `Large`, `Bulky` und Portionsware bleiben, wo sie sind.
#[test]
fn stow_moves_between_hand_and_bag() {
    let mut items = Items::default();
    let stow = |items: &Items, from, size| {
        let held = view(items.carried_by(AGENT));
        let capacity = CarryCapacity { bag_volume: 2 };
        stow_slot(&held, from, size, capacity, &catalog())
    };
    assert_eq!(stow(&items, RightHand, Some(Medium)), Some(Bag));
    assert_eq!(stow(&items, RightHand, Some(Large)), None);
    assert_eq!(stow(&items, BothHands, Some(Bulky)), None);
    assert_eq!(stow(&items, Bag, Some(Medium)), Some(RightHand));
    assert_eq!(stow(&items, Bag, None), None);
    let in_bag = create("small", 1, home(), carry(Bag));
    let in_hand = create("small", 1, home(), carry(RightHand));
    items.apply(&[in_bag, in_hand]).unwrap();
    assert_eq!(stow(&items, RightHand, Some(Small)), Some(Bag));
    assert_eq!(stow(&items, LeftHand, Some(Medium)), None);
    assert_eq!(stow(&items, Bag, Some(Small)), Some(LeftHand));
}

/// `PayForGoods` lässt jede Ware auf ihrem Platz und behält die ID, in der
/// Hand wie in der Tasche.
#[test]
fn pay_keeps_the_slot() {
    let mut items = Items::default();
    let stock = ItemLocation::InObject { object: DISPLAY };
    let goods = ["medium", "large", "small"];
    for good in goods {
        items.apply(&[create(good, 5, bakery(), stock)]).unwrap();
        let take = npc_only(vec![Effect::TakeGoods(good.into())]);
        let plan = plan(&items, &take, DISPLAY, 2).unwrap();
        assert_eq!(plan.bind_change, Some(0));
        items.apply(&plan.changes).unwrap();
    }
    // Tasche 2: Das zweite Stück geht als `Large` rechts, das dritte links.
    let slots = [Bag, RightHand, LeftHand];
    let expected: Vec<_> = goods.map(str::to_owned).into_iter().zip(slots).collect();
    assert_eq!(carried(&items), expected);
    let ids: Vec<ItemId> = items.carried_by(AGENT).map(|(id, _)| id).collect();
    let pay = plan(&items, &checkout(), DISPLAY, 2).unwrap();
    assert_eq!(pay.price, Money::from_cents(300));
    items.apply(&pay.changes).unwrap();
    assert_eq!(carried(&items), expected);
    assert!(items.carried_by(AGENT).map(|(id, _)| id).eq(ids));
    for (_, item) in items.carried_by(AGENT) {
        assert_eq!(item.owner, Some(home()));
        assert_eq!(item.status, ItemStatus::Owned);
    }
}

/// Kein Platz: `TakeGoods` und `TakeOwnGoods` scheitern lesbar und planen
/// nichts; zuerst zählt aber, ob es die Ware gibt.
#[test]
fn taking_without_space_is_rejected() {
    let mut items = Items::default();
    items
        .apply(&[
            create("bulky", 1, home(), carry(BothHands)),
            create(
                "large",
                5,
                bakery(),
                ItemLocation::InObject { object: DISPLAY },
            ),
            create(
                "large",
                5,
                home(),
                ItemLocation::InObject { object: FRIDGE },
            ),
        ])
        .unwrap();
    let err = GoodsError::NoCarrySpace {
        good: "large".into(),
    };
    assert_eq!(err.to_string(), "kein Platz zum Tragen für `large`");
    let take = |good: &str| npc_only(vec![Effect::TakeGoods(good.into())]);
    let own = npc_only(vec![Effect::TakeOwnGoods("large".into())]);
    assert_eq!(plan(&items, &take("large"), DISPLAY, 6), Err(err.clone()));
    assert_eq!(plan(&items, &own, FRIDGE, 6), Err(err));
    assert_eq!(
        plan(&items, &take("bulky"), DISPLAY, 6),
        Err(GoodsError::OutOfStock {
            good: "bulky".into()
        })
    );
}

/// Der Rest entsteht am Ort des verbrauchten Stücks, mit demselben
/// Eigentümer: in jeder Hand, in der Tasche und im Objekt. Die Erhaltung gilt
/// je Typ.
#[test]
fn consume_leaves_remains_in_place() {
    let fridge = ItemLocation::InObject { object: FRIDGE };
    for (at, qty) in [
        (carry(LeftHand), 1),
        (carry(RightHand), 1),
        (carry(Bag), 1),
        // Vom größeren Posten bleibt der Rest liegen.
        (carry(Bag), 2),
        (fridge, 1),
        (fridge, 2),
    ] {
        let mut items = Items::default();
        items.apply(&[create("bottle", qty, home(), at)]).unwrap();
        let drink = npc_only(vec![Effect::ConsumeTag("bottle".into())]);
        let plan = plan(&items, &drink, FRIDGE, 6).unwrap();
        assert_eq!(plan.gains, BTreeMap::from([("thirst".to_owned(), 10)]));
        items.apply(&plan.changes).unwrap();
        let empties: Vec<_> = items.iter().filter(|(_, i)| i.good == "empty").collect();
        assert_eq!(empties.len(), 1, "{at:?}");
        let (_, empty) = empties[0];
        assert_eq!((empty.qty, empty.location), (1, at));
        assert_eq!(empty.owner, Some(home()));
        assert_eq!(empty.status, ItemStatus::Owned);
        // Die Sicht nach dem Plan ist die neue Tasche.
        assert_eq!(
            without_ids(&plan.held_after),
            without_ids(&view(items.carried_by(AGENT)))
        );
        let c = items.counters();
        assert_eq!(c.consumed, BTreeMap::from([("bottle".to_owned(), 1)]));
        assert_eq!(c.created[&("empty".to_owned(), CreateReason::Remains)], 1);
        for (good, _) in GOODS {
            assert_eq!(items.conservation_gap(good), 0, "{good} {at:?}");
        }
    }
}

/// Ohne `remains` bleibt nichts übrig.
#[test]
fn consume_without_remains_leaves_nothing() {
    let mut items = Items::default();
    let at = carry(RightHand);
    items.apply(&[create("small", 1, home(), at)]).unwrap();
    let eat = npc_only(vec![Effect::ConsumeTag("any".into())]);
    let plan = plan(&items, &eat, FRIDGE, 6).unwrap();
    assert!(plan.held_after.is_empty());
    items.apply(&plan.changes).unwrap();
    assert_eq!(items.iter().count(), 0);
}

#[derive(Clone, Debug)]
enum Op {
    /// Ware `GOODS[n]` aus der Auslage nehmen (unbezahlt).
    Take(usize),
    /// Ware `GOODS[n]` aus dem Kühlschrank nehmen.
    TakeOwn(usize),
    Pay,
    /// Den n-ten getragenen Posten umlagern.
    Stow(usize),
    Consume,
    StoreAll,
}

fn arb_op() -> impl Strategy<Value = Op> {
    let good = 0..GOODS.len();
    prop_oneof![
        6 => good.clone().prop_map(Op::Take),
        4 => good.prop_map(Op::TakeOwn),
        2 => Just(Op::Pay),
        4 => (0usize..8).prop_map(Op::Stow),
        2 => Just(Op::Consume),
        1 => Just(Op::StoreAll),
    ]
}

/// Was der Agent trägt, unabhängig von `carry.rs` nachgerechnet: Volumen der
/// Tasche und die Größen in den Händen.
fn load(items: &Items) -> (u32, Vec<ItemSize>) {
    let (mut volume, mut hands) = (0, Vec::new());
    for (_, item) in items.carried_by(AGENT) {
        let (_, size) = GOODS.iter().find(|(id, _)| *id == item.good).unwrap();
        let ItemLocation::Carried { slot, .. } = item.location else {
            unreachable!()
        };
        if slot == Bag {
            volume += item.qty
                * match size {
                    None => 0,
                    Some(Small) => 1,
                    Some(Medium) => 2,
                    Some(size) => panic!("{size:?} in der Tasche"),
                };
        } else {
            hands.push(size.expect("Portionsware in der Hand"));
        }
    }
    (volume, hands)
}

/// Passt noch ein Stück der Größe `size` irgendwohin?
fn has_space(items: &Items, size: Option<ItemSize>, bag_volume: u32) -> bool {
    let (volume, hands) = load(items);
    let hand_free = hands.len() < 2 && !hands.contains(&Bulky);
    match size {
        None => true,
        Some(Small) => volume < bag_volume || hand_free,
        Some(Medium) => volume + 2 <= bag_volume || hand_free,
        Some(Large) => hand_free,
        Some(Bulky) => hands.is_empty(),
    }
}

/// Plan von `item.stow` für den n-ten getragenen Posten.
fn plan_stow(held: &[HeldGoods], n: usize, bag_volume: u32) -> Result<GoodsPlan, GoodsError> {
    use crate::item_actions::{ItemPlace, ItemSpot, ItemTarget, plan_item};
    let h = &held[n];
    let target = ItemTarget {
        id: h.item,
        good: h.good.clone(),
        qty: h.qty,
        owner: h.owner.clone(),
        status: h.status,
        at: ItemPlace::Held(h.slot.unwrap()),
    };
    let spot = ItemSpot {
        place: PlaceId(0),
        public: false,
        has_floor: false,
        loose_here: 0,
        loose_public: 0,
        limits: &city_content::ItemsBalance::default(),
        pose: None,
        container: None,
    };
    let household = home();
    let actor = ActorGoods {
        capacity: CarryCapacity { bag_volume },
        ..actor(Some(&household), None, held)
    };
    let stow = npc_only(vec![Effect::StowItem]);
    plan_item(&stow, &actor, &target, &spot, SimTime(0), &catalog())
}

proptest! {
    /// Abnahme #79: Nach jeder Folge aus Nehmen, Bezahlen, Umlagern,
    /// Verbrauchen und Einlagern sind höchstens zwei Dinge in den Händen,
    /// `Bulky` ist dort allein, und die Tasche hält ihr Volumen. Abgelehnt
    /// wird nur, was wirklich nirgends passt.
    #[test]
    fn carry_limits_hold(
        bag_volume in prop_oneof![Just(6u32), Just(20), 1u32..8],
        ops in prop::collection::vec(arb_op(), 1..40),
    ) {
        let mut items = Items::default();
        for (good, _) in GOODS {
            for (owner, object) in [(bakery(), DISPLAY), (home(), FRIDGE)] {
                let at = ItemLocation::InObject { object };
                items.apply(&[create(good, 50, owner, at)]).unwrap();
            }
        }
        for op in ops {
            let before = carried(&items);
            match op {
                Op::Take(n) | Op::TakeOwn(n) => {
                    let (good, size) = GOODS[n];
                    let fits = has_space(&items, size, bag_volume);
                    let (effect, at) = match op {
                        Op::Take(_) => (Effect::TakeGoods(good.into()), DISPLAY),
                        _ => (Effect::TakeOwnGoods(good.into()), FRIDGE),
                    };
                    match plan(&items, &npc_only(vec![effect]), at, bag_volume) {
                        Ok(plan) => {
                            prop_assert!(fits, "{} passt nicht: {:?}", good, before);
                            items.apply(&plan.changes).unwrap();
                        }
                        Err(GoodsError::NoCarrySpace { .. }) => {
                            prop_assert!(!fits, "{} passt: {:?}", good, before);
                        }
                        // Der Kühlschrank kann leer gegessen sein.
                        Err(err) => {
                            let emptied = matches!(err, GoodsError::NothingOwned { .. });
                            prop_assert!(emptied, "{}", err);
                        }
                    }
                }
                Op::Pay => {
                    if let Ok(plan) = plan(&items, &checkout(), DISPLAY, bag_volume) {
                        items.apply(&plan.changes).unwrap();
                        prop_assert_eq!(carried(&items), before);
                    }
                }
                Op::Stow(n) => {
                    let held = view(items.carried_by(AGENT));
                    let Some(h) = held.get(n) else { continue };
                    let (from, size) = (h.slot.unwrap(), catalog().size(&h.good));
                    let capacity = CarryCapacity { bag_volume };
                    let to = stow_slot(&held, from, size, capacity, &catalog());
                    // `item.stow` geht genau dann, wenn ein Platz frei ist,
                    // auch unbezahlt, und lässt Status und Eigentum stehen.
                    let plan = match plan_stow(&held, n, bag_volume) {
                        Ok(plan) => plan,
                        Err(err) => {
                            prop_assert_eq!(to, None, "{}", err);
                            continue;
                        }
                    };
                    let to = to.expect("Umlagern ohne Platz");
                    prop_assert_ne!(from.is_hand(), to.is_hand());
                    let expected = ItemChange::Move {
                        item: h.item.unwrap(),
                        qty: 1,
                        to: carry(to),
                        owner: h.owner.clone(),
                        status: h.status,
                    };
                    prop_assert_eq!(&plan.changes, &[expected]);
                    items.apply(&plan.changes).unwrap();
                }
                Op::Consume | Op::StoreAll => {
                    let effect = match op {
                        Op::Consume => Effect::ConsumeTag("any".into()),
                        _ => Effect::StoreGoods("any".into()),
                    };
                    if let Ok(plan) = plan(&items, &npc_only(vec![effect]), FRIDGE, bag_volume) {
                        items.apply(&plan.changes).unwrap();
                    }
                }
            }
            let (volume, hands) = load(&items);
            prop_assert!(volume <= bag_volume, "Tasche {} von {}", volume, bag_volume);
            prop_assert!(hands.len() <= 2);
            prop_assert!(!hands.contains(&Bulky) || hands.len() == 1, "{:?}", hands);
            prop_assert!(items.check_invariants());
        }
        for (good, _) in GOODS {
            prop_assert_eq!(items.conservation_gap(good), 0);
        }
    }
}

/// Die Komponente ist aus der Rolle abgeleitet: 6, mit Rollen-Ausrüstung 20,
/// ohne Rolle der Standardwert. Sie geht nicht in den Hash.
#[test]
fn capacity_matches_role() {
    let mut reg = registry();
    reg.roles.get_mut("baker").unwrap().gear_bag = true;
    let mut sim = SimWorld::new(1, &reg);
    let bakery = place(&sim, "bakery_floor");
    let baker = spawn_role_agent(&mut sim, 1, "baker", Some(bakery), bakery);
    let jobless = spawn_role_agent(&mut sim, 2, "unemployed", None, bakery);
    let plain = sim.spawn_agent(AgentId(3));
    for (entity, bag_volume) in [(baker, 20), (jobless, 6), (plain, 6)] {
        let world = sim.world();
        let capacity = CarryCapacity { bag_volume };
        assert_eq!(world.get::<CarryCapacity>(entity), Some(&capacity));
        assert_eq!(CarryCapacity::of(world, entity), capacity);
        let role = world.get::<crate::day_plan::Role>(entity);
        let role = role.map(|r| &reg.roles[&r.role_id]);
        assert_eq!(CarryCapacity::for_role(&reg.balance.items, role), capacity);
        let actor = ActorInWorld::of(world, entity, &[]).unwrap();
        assert_eq!(actor.view().capacity, capacity);
    }
    let hash = sim.state_hash();
    sim.world_mut().entity_mut(plain).remove::<CarryCapacity>();
    assert_eq!(sim.state_hash(), hash);
    let standard = CarryCapacity { bag_volume: 6 };
    assert_eq!(CarryCapacity::of(sim.world(), plain), standard);
}

/// Die Welt-Invarianten melden Größe und Platz, Taschen- und
/// Behältervolumen, Raum und Pose; genau an der Grenze ist noch alles gut.
#[test]
fn world_invariants_cover_sizes_and_poses() {
    let mut reg = registry();
    for (good, size) in [
        ("bread", Some(Medium)),
        ("snack", Some(Small)),
        ("tools", Some(Large)),
        ("breakfast", Some(Bulky)),
        ("groceries", None),
    ] {
        reg.goods.get_mut(good).unwrap().size = size;
    }
    reg.objects.get_mut("fridge").unwrap().container = Some(ContainerDef {
        volume: 9,
        accepts: Vec::new(),
        public: false,
    });
    let mut sim = SimWorld::new(1, &reg);
    let living = place(&sim, "apt_1_living");
    sim.spawn_agent(AGENT);
    sim.spawn_object(FRIDGE, "fridge", living).unwrap();
    // Orte ohne Grundriss gibt es im Testviertel nicht; ein unbekannter Ort
    // verhält sich gleich.
    let nowhere = PlaceId(u32::MAX);
    let rect = {
        let places = sim.world().resource::<crate::ai::PlaceIndex>();
        assert!(places.meta(nowhere).is_none());
        places.meta(living).unwrap().rect.unwrap()
    };
    let (x, y) = (rect.x * 50, rect.y * 50);
    let (w, h) = (rect.w as i32 * 50, rect.h as i32 * 50);
    let loose = |room, x_cm, y_cm| ItemLocation::Loose {
        room,
        pose: LoosePose {
            x_cm,
            y_cm,
            yaw_deg: 0,
        },
        since: SimTime(0),
    };
    let fridge = ItemLocation::InObject { object: FRIDGE };
    for (goods, expected) in [
        (vec![("bread", 3, carry(Bag))], None),
        (vec![("tools", 1, carry(LeftHand))], None),
        (vec![("breakfast", 1, carry(BothHands))], None),
        (vec![("groceries", 48, carry(Bag))], None),
        // 4 + 2 · 2 + 1 = 9.
        (
            vec![
                ("tools", 1, fridge),
                ("bread", 2, fridge),
                ("snack", 1, fridge),
            ],
            None,
        ),
        (vec![("snack", 1, loose(living, x, y))], None),
        (vec![("snack", 1, loose(living, x + w, y + h))], None),
        (
            vec![("bread", 3, carry(Bag)), ("snack", 1, carry(Bag))],
            Some("überfüllt: Volumen 7 von 6"),
        ),
        (vec![("tools", 1, carry(Bag))], Some("auf Bag")),
        (
            vec![("breakfast", 1, carry(LeftHand))],
            Some("auf LeftHand"),
        ),
        (vec![("snack", 1, carry(BothHands))], Some("auf BothHands")),
        (
            vec![("groceries", 1, carry(RightHand))],
            Some("auf RightHand"),
        ),
        (
            vec![("breakfast", 1, fridge), ("bread", 2, fridge)],
            Some("überfüllt: Volumen 10 von 9"),
        ),
        (
            vec![("snack", 1, loose(living, x - 1, y))],
            Some("außerhalb"),
        ),
        (
            vec![("snack", 1, loose(living, x, y + h + 1))],
            Some("außerhalb"),
        ),
        (
            vec![("snack", 1, loose(nowhere, x, y))],
            Some("ohne Grundriss"),
        ),
    ] {
        let mut items = Items::default();
        for (good, qty, at) in &goods {
            items.apply(&[create(good, *qty, home(), *at)]).unwrap();
        }
        *sim.world_mut().resource_mut::<Items>() = items;
        let found = world_invariant_violations(sim.world());
        assert_eq!(found.len(), usize::from(expected.is_some()), "{found:#?}");
        if let Some(text) = expected {
            assert!(found[0].contains(text), "{goods:?}: {found:#?}");
        }
    }
}
