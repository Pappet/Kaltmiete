//! Vertrag mit Warensicht und Waren-Plan (Issue #49, Entwurf 1.4, 3.2;
//! Tests 10.2 „Plan“, „Vertrag“, „Verzehr“, „Spieler-Pfad“).

use super::*;
use crate::objects::{InteractionContext, InteractionError, ObjectState, check_contract};
use city_content::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interruptibility, SlotBinding,
};
use city_core::HouseholdId;

const BAKERY: &str = "mini/bakery";
const KIOSK: &str = "mini/kiosk";
const DISPLAY: ObjectId = ObjectId(10);
const FRIDGE: ObjectId = ObjectId(20);
const AGENT: AgentId = AgentId(1);
const BREAD_CENTS: i64 = 350;

fn bakery() -> AccountId {
    AccountId::Business(BAKERY.into())
}

fn kiosk() -> AccountId {
    AccountId::Business(KIOSK.into())
}

fn home() -> AccountId {
    AccountId::Household(HouseholdId(1))
}

fn good(id: &str, tags: &[&str], cents: i64, gains: &[(&str, i32)]) -> GoodsDef {
    GoodsDef {
        id: id.into(),
        name: id.into(),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        price: Money::from_cents(cents),
        purchase_price: Money::from_cents(cents / 2),
        gains: gains.iter().map(|(n, g)| ((*n).to_owned(), *g)).collect(),
    }
}

fn catalog() -> GoodsCatalog {
    let goods = [
        good("bread", &["food", "bread"], BREAD_CENTS, &[("hunger", 35)]),
        good(
            "breakfast",
            &["food"],
            450,
            &[("hunger", 55), ("energy", 20)],
        ),
    ];
    GoodsCatalog {
        goods: goods.into_iter().map(|g| (g.id.clone(), g)).collect(),
    }
}

fn rules(restock_on_demand: bool) -> GoodsRules {
    GoodsRules(GoodsBalance { restock_on_demand })
}

/// Interaktion mit einem Akteur (`customer`) oder, mit `staff`, mit Kundin
/// und Personal (Kundin zuerst: ihr Slot zahlt).
fn interaction(
    conditions: Vec<Condition>,
    effects: Vec<Effect>,
    modes: Vec<ExecutionMode>,
    staff: bool,
) -> Interaction {
    let mut actors = vec![Actor {
        slot: "customer".into(),
        animation: "use".into(),
    }];
    if staff {
        actors.push(Actor {
            slot: "staff".into(),
            animation: "serve".into(),
        });
    }
    Interaction {
        id: "test.goods".into(),
        name: "Waren".into(),
        tags: Vec::new(),
        actors,
        conditions,
        duration: DurationSpec::Fixed(GameDuration::Seconds(30)),
        modes,
        interruptible: Interruptibility::Always,
        effects,
        advertises: BTreeMap::new(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
    }
}

fn npc_only(effects: Vec<Effect>) -> Interaction {
    interaction(Vec::new(), effects, vec![ExecutionMode::Npc], false)
}

/// Kasse wie `checkout.pay`: Bedingungen und `PayForGoods` an der Kundin.
fn checkout() -> Interaction {
    interaction(
        vec![
            Condition::InventoryHasTag(UNPAID_GOODS_TAG.into()),
            Condition::MoneyCoversGoods,
        ],
        vec![Effect::PayForGoods, Effect::ChangeNeed("social".into(), 2)],
        vec![ExecutionMode::Npc, ExecutionMode::PlayerAuto],
        true,
    )
}

fn held(item: Option<u32>, good: &str, owner: AccountId, status: ItemStatus) -> HeldGoods {
    HeldGoods {
        item: item.map(ItemId),
        good: good.into(),
        qty: 1,
        owner: Some(owner),
        status,
        from_task: false,
    }
}

fn unpaid(item: Option<u32>, good: &str, business: AccountId) -> HeldGoods {
    held(
        item,
        good,
        business,
        ItemStatus::Unpaid { display: DISPLAY },
    )
}

fn actor<'a>(
    household: Option<&'a AccountId>,
    cents: Option<i64>,
    held: &'a [HeldGoods],
) -> ActorGoods<'a> {
    ActorGoods {
        agent: AGENT,
        household,
        balance: cents.map(Money::from_cents),
        held,
    }
}

fn object<'a>(
    id: ObjectId,
    business: Option<&'a AccountId>,
    stock: &'a [HeldGoods],
) -> ObjectGoods<'a> {
    ObjectGoods {
        object: id,
        business,
        stock,
        production: None,
    }
}

/// Vertrag an Slot `slot` (NPC, Raum zugänglich, Slot frei).
fn contract(
    interaction: &Interaction,
    slot: &str,
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    rules: &GoodsRules,
) -> Result<(), InteractionError> {
    let binding = if slot == "staff" {
        SlotBinding::Staff
    } else {
        SlotBinding::Any
    };
    check_contract(
        interaction,
        &ObjectState::default(),
        slot,
        binding,
        InteractionContext::npc(true, slot == "staff"),
        actor,
        object,
        (&catalog(), rules),
        true,
    )
}

/// Sicht ohne `item` (Vergleich echter und geschätzter Tasche).
fn without_ids(held: &[HeldGoods]) -> Vec<HeldGoods> {
    held.iter()
        .map(|h| HeldGoods {
            item: None,
            ..h.clone()
        })
        .collect()
}

/// Leere Auslage mit `restock_on_demand`: genau eine Änderung, ein `Create`
/// direkt unbezahlt in die Tasche; `check` und `apply` nehmen sie an.
#[test]
fn restock_plan_is_one_create_into_the_bag() {
    let take = npc_only(vec![Effect::TakeGoods("bread".into())]);
    let b = bakery();
    let plan = plan_effects(
        &take,
        &actor(None, None, &[]),
        &object(DISPLAY, Some(&b), &[]),
        &catalog(),
        &rules(true),
    )
    .unwrap();
    assert_eq!(
        plan.changes,
        vec![ItemChange::Create {
            good: "bread".into(),
            qty: 1,
            owner: Some(bakery()),
            status: ItemStatus::Unpaid { display: DISPLAY },
            at: ItemLocation::Carried {
                agent: AGENT,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Restock,
        }]
    );
    assert_eq!(plan.bind_change, Some(0));
    assert_eq!(plan.price, Money::ZERO);
    assert_eq!(
        plan.held_after,
        vec![HeldGoods {
            from_task: true,
            ..unpaid(None, "bread", bakery())
        }]
    );
    let mut items = Items::default();
    items.check(&plan.changes).unwrap();
    let applied = items.apply(&plan.changes).unwrap();
    assert_eq!(applied.ids, vec![ItemId(1)]);
    assert_eq!(
        items.counters().created[&("bread".into(), CreateReason::Restock)],
        1
    );
}

/// Mit Bestand nimmt `TakeGoods` aus dem Posten mit der kleinsten ID; ohne
/// Bestand und ohne `restock_on_demand` ist die Ware nicht vorrätig.
#[test]
fn take_uses_stock_with_smallest_id_or_is_out_of_stock() {
    let take = npc_only(vec![Effect::TakeGoods("bread".into())]);
    let b = bakery();
    let stock = [
        held(Some(4), "bread", bakery(), ItemStatus::Owned),
        held(Some(7), "bread", bakery(), ItemStatus::Owned),
    ];
    let plan = plan_effects(
        &take,
        &actor(None, None, &[]),
        &object(DISPLAY, Some(&b), &stock),
        &catalog(),
        &rules(false),
    )
    .unwrap();
    assert_eq!(
        plan.changes,
        vec![ItemChange::Move {
            item: ItemId(4),
            qty: 1,
            to: ItemLocation::Carried {
                agent: AGENT,
                slot: CarrySlot::Bag,
            },
            owner: Some(bakery()),
            status: ItemStatus::Unpaid { display: DISPLAY },
        }]
    );

    let empty = object(DISPLAY, Some(&b), &[]);
    assert_eq!(
        contract(
            &take,
            "customer",
            &actor(None, None, &[]),
            &empty,
            &rules(false)
        ),
        Err(InteractionError::Goods(GoodsError::OutOfStock {
            good: "bread".into()
        }))
    );
    assert_eq!(
        contract(
            &take,
            "customer",
            &actor(None, None, &[]),
            &empty,
            &rules(true)
        ),
        Ok(())
    );
    // Ohne Betrieb kein Nehmen.
    assert_eq!(
        contract(
            &take,
            "customer",
            &actor(None, None, &[]),
            &object(DISPLAY, None, &[]),
            &rules(true)
        ),
        Err(InteractionError::Goods(GoodsError::NoBusiness))
    );
}

/// Dieselbe Rechnung für echte und geschätzte Tasche: gleicher Preis,
/// gleiche Gewinne, gleiche Tasche danach (ohne IDs). Nur die echte erzeugt
/// Änderungen.
#[test]
fn plan_agrees_for_real_and_estimated_bag() {
    let b = bakery();
    let h = home();
    let take = npc_only(vec![Effect::TakeGoods("bread".into())]);
    let pay = checkout();
    let eat = npc_only(vec![Effect::ConsumeTag("food".into())]);
    let store = npc_only(vec![Effect::StoreGoods("food".into())]);
    let display = object(DISPLAY, Some(&b), &[]);
    let fridge = object(FRIDGE, None, &[]);

    // Nehmen, bezahlen, dann essen bzw. einlagern.
    let mut real = vec![HeldGoods {
        from_task: true,
        ..unpaid(Some(3), "bread", bakery())
    }];
    let mut estimated = without_ids(&real);
    let step = |i: &Interaction, o: &ObjectGoods<'_>, bag: &[HeldGoods]| {
        plan_effects(
            i,
            &actor(Some(&h), Some(1000), bag),
            o,
            &catalog(),
            &rules(true),
        )
        .unwrap()
    };
    for (i, o) in [(&take, &display), (&pay, &display)] {
        let r = step(i, o, &real);
        let e = step(i, o, &estimated);
        assert_eq!(r.price, e.price);
        assert_eq!(r.gains, e.gains);
        assert_eq!(without_ids(&r.held_after), without_ids(&e.held_after));
        real = r.held_after;
        estimated = e.held_after;
    }
    // Zwei Brote bezahlt; nur das echte mit bekannter ID ergibt eine
    // Änderung.
    assert_eq!(real.len(), 2);
    assert!(real.iter().all(|h| h.status == ItemStatus::Owned));
    for (i, o) in [(&eat, &fridge), (&store, &fridge)] {
        let r = step(i, o, &real);
        let e = step(i, o, &estimated);
        assert_eq!(r.price, e.price);
        assert_eq!(r.gains, e.gains);
        assert_eq!(without_ids(&r.held_after), without_ids(&e.held_after));
        assert!(!r.changes.is_empty());
        assert!(e.changes.is_empty(), "Schätzung erzeugt keine Änderungen");
    }
    let eaten = step(&eat, &fridge, &real);
    assert_eq!(eaten.gains, BTreeMap::from([("hunger".to_owned(), 35)]));
    assert_eq!(eaten.held_after.len(), 1);
}

/// `PayForGoods` bezahlt alle unbezahlten Posten des Betriebs in einer
/// Rechnung und behält ihre IDs.
#[test]
fn pay_moves_in_place_and_keeps_ids() {
    let mut items = Items::default();
    let bag = ItemLocation::Carried {
        agent: AGENT,
        slot: CarrySlot::Bag,
    };
    let create = |good: &str| ItemChange::Create {
        good: good.into(),
        qty: 1,
        owner: Some(bakery()),
        status: ItemStatus::Unpaid { display: DISPLAY },
        at: bag,
        reason: CreateReason::Restock,
    };
    items
        .apply(&[create("bread"), create("breakfast")])
        .unwrap();
    let bag_view: Vec<HeldGoods> = items
        .carried_by(AGENT)
        .map(|(id, item)| HeldGoods::of(id, item, false))
        .collect();
    let b = bakery();
    let h = home();
    let plan = plan_effects(
        &checkout(),
        &actor(Some(&h), Some(1000), &bag_view),
        &object(DISPLAY, Some(&b), &[]),
        &catalog(),
        &rules(true),
    )
    .unwrap();
    assert_eq!(plan.price, Money::from_cents(BREAD_CENTS + 450));
    assert_eq!(plan.paid.len(), 2);
    let applied = items.apply(&plan.changes).unwrap();
    assert_eq!(applied.ids, vec![ItemId(1), ItemId(2)]);
    for (_, item) in items.carried_by(AGENT) {
        assert_eq!(item.owner, Some(home()));
        assert_eq!(item.status, ItemStatus::Owned);
    }
    // Danach ist nichts mehr zu bezahlen.
    let after: Vec<HeldGoods> = items
        .carried_by(AGENT)
        .map(|(id, item)| HeldGoods::of(id, item, false))
        .collect();
    assert_eq!(
        plan_effects(
            &checkout(),
            &actor(Some(&h), Some(1000), &after),
            &object(DISPLAY, Some(&b), &[]),
            &catalog(),
            &rules(true),
        ),
        Err(GoodsError::NothingToPay)
    );
}

/// `InventoryHasTag("unpaid_goods")` gilt nur mit unbezahlter Ware des
/// Betriebs, dem das Objekt gehört.
#[test]
fn unpaid_goods_tag_only_for_the_objects_business() {
    let b = bakery();
    let h = home();
    let display = object(DISPLAY, Some(&b), &[]);
    let from_kiosk = [unpaid(Some(1), "bread", kiosk())];
    assert_eq!(
        contract(
            &checkout(),
            "customer",
            &actor(Some(&h), Some(1000), &from_kiosk),
            &display,
            &rules(true)
        ),
        Err(InteractionError::ConditionFailed(
            Condition::InventoryHasTag(UNPAID_GOODS_TAG.into())
        ))
    );
    let from_bakery = [unpaid(Some(1), "bread", bakery())];
    assert_eq!(
        contract(
            &checkout(),
            "customer",
            &actor(Some(&h), Some(1000), &from_bakery),
            &display,
            &rules(true)
        ),
        Ok(())
    );
}

/// `MoneyCoversGoods` an der Grenze: genau der Preis reicht, ein Cent
/// weniger nicht. Nur die Ware des Objekt-Betriebs zählt.
#[test]
fn money_covers_goods_at_the_boundary() {
    let b = bakery();
    let h = home();
    let display = object(DISPLAY, Some(&b), &[]);
    let bag = [
        unpaid(Some(1), "bread", bakery()),
        unpaid(Some(2), "breakfast", kiosk()),
    ];
    let check = |cents| {
        contract(
            &checkout(),
            "customer",
            &actor(Some(&h), Some(cents), &bag),
            &display,
            &rules(true),
        )
    };
    assert_eq!(check(BREAD_CENTS), Ok(()));
    assert_eq!(
        check(BREAD_CENTS - 1),
        Err(InteractionError::ConditionFailed(
            Condition::MoneyCoversGoods
        ))
    );
    assert_eq!(
        unpaid_price(&actor(Some(&h), None, &bag), &display, &catalog()),
        Money::from_cents(BREAD_CENTS)
    );
}

/// Der Partner-Slot (Personal) prüft weder Waren noch Geld noch den Plan:
/// Er hat keine Ware und keine Kasse und darf trotzdem kassieren.
#[test]
fn partner_slot_ignores_goods_conditions() {
    let b = bakery();
    let display = object(DISPLAY, Some(&b), &[]);
    let nothing = actor(None, None, &[]);
    assert_eq!(
        contract(&checkout(), "staff", &nothing, &display, &rules(true)),
        Ok(())
    );
    assert!(contract(&checkout(), "customer", &nothing, &display, &rules(true)).is_err());
    assert_eq!(
        contract(
            &checkout(),
            "customer",
            &ActorGoods::money_only(AGENT, Some(Money::from_cents(1000))),
            &display,
            &rules(true)
        ),
        Err(InteractionError::ConditionFailed(
            Condition::InventoryHasTag(UNPAID_GOODS_TAG.into())
        ))
    );
}

/// „Eigen“ heißt Eigentümer = eigene Haushaltskasse. Ohne Haushalt ist
/// keine Ware eigen.
#[test]
fn own_goods_need_a_household() {
    let h = home();
    let paid = [held(Some(1), "bread", home(), ItemStatus::Owned)];
    let has_paid = interaction(
        vec![Condition::InventoryHasTag(PAID_GOODS_TAG.into())],
        Vec::new(),
        vec![ExecutionMode::Npc],
        false,
    );
    let has_bread = interaction(
        vec![Condition::InventoryHasTag("bread".into())],
        Vec::new(),
        vec![ExecutionMode::Npc],
        false,
    );
    let store = npc_only(vec![Effect::StoreGoods("food".into())]);
    let fridge = object(FRIDGE, None, &[]);
    for i in [&has_paid, &has_bread, &store] {
        assert_eq!(
            contract(
                i,
                "customer",
                &actor(Some(&h), None, &paid),
                &fridge,
                &rules(true)
            ),
            Ok(())
        );
        assert!(
            contract(
                i,
                "customer",
                &actor(None, None, &paid),
                &fridge,
                &rules(true)
            )
            .is_err()
        );
    }
    assert_eq!(
        contract(
            &store,
            "customer",
            &actor(None, None, &paid),
            &fridge,
            &rules(true)
        ),
        Err(InteractionError::Goods(GoodsError::NothingOwned {
            tag: "food".into()
        }))
    );
    // Fremde Ware ist nicht eigen.
    let other = AccountId::Household(HouseholdId(2));
    assert!(
        contract(
            &has_bread,
            "customer",
            &actor(Some(&other), None, &paid),
            &fridge,
            &rules(true)
        )
        .is_err()
    );
}

/// `ConsumeTag` isst zuerst den Posten des laufenden Tasks (das eben
/// bezahlte Frühstück), sonst den getragenen mit der kleinsten ID, sonst
/// eigene Ware im Objekt.
#[test]
fn consume_prefers_task_item_then_carried_then_object() {
    let h = home();
    let eat = npc_only(vec![Effect::ConsumeTag("food".into())]);
    let fridge_stock = [held(Some(9), "bread", home(), ItemStatus::Owned)];
    let fridge = object(FRIDGE, None, &fridge_stock);
    let plan = |bag: &[HeldGoods]| {
        plan_effects(
            &eat,
            &actor(Some(&h), None, bag),
            &fridge,
            &catalog(),
            &rules(true),
        )
        .unwrap()
    };
    let older_bread = held(Some(1), "bread", home(), ItemStatus::Owned);
    let breakfast = held(Some(2), "breakfast", home(), ItemStatus::Owned);

    let with_task = plan(&[
        older_bread.clone(),
        HeldGoods {
            from_task: true,
            ..breakfast.clone()
        },
    ]);
    assert_eq!(
        with_task.changes,
        vec![ItemChange::Consume {
            item: ItemId(2),
            qty: 1
        }]
    );
    assert_eq!(
        with_task.gains,
        BTreeMap::from([("energy".to_owned(), 20), ("hunger".to_owned(), 55)])
    );
    assert_eq!(with_task.held_after, vec![older_bread.clone()]);

    let without_task = plan(&[breakfast.clone(), older_bread.clone()]);
    assert_eq!(
        without_task.changes,
        vec![ItemChange::Consume {
            item: ItemId(1),
            qty: 1
        }]
    );

    let from_fridge = plan(&[]);
    assert_eq!(
        from_fridge.changes,
        vec![ItemChange::Consume {
            item: ItemId(9),
            qty: 1
        }]
    );
    assert_eq!(
        from_fridge.gains,
        BTreeMap::from([("hunger".to_owned(), 35)])
    );

    // Unbezahlte Ware isst niemand.
    let only_unpaid = [unpaid(Some(5), "bread", bakery())];
    assert_eq!(
        plan_effects(
            &eat,
            &actor(Some(&h), None, &only_unpaid),
            &object(FRIDGE, None, &[]),
            &catalog(),
            &rules(true)
        ),
        Err(GoodsError::NothingOwned { tag: "food".into() })
    );
}

/// Spieler-Pfad: `TakeGoods` ist nur für NPCs erlaubt; der Vertrag lehnt den
/// Spieler vor jedem Waren-Plan ab.
#[test]
fn player_cannot_take_goods() {
    let take = npc_only(vec![Effect::TakeGoods("bread".into())]);
    let b = bakery();
    let result = check_contract(
        &take,
        &ObjectState::default(),
        "customer",
        SlotBinding::Any,
        InteractionContext {
            mode: ExecutionMode::PlayerAuto,
            room_accessible: true,
            is_staff: false,
            from_queue: false,
        },
        &actor(None, None, &[]),
        &object(DISPLAY, Some(&b), &[]),
        (&catalog(), &rules(true)),
        true,
    );
    assert!(matches!(
        result,
        Err(InteractionError::ModeNotAllowed { .. })
    ));
}

/// Die Warensicht wird nur für Interaktionen mit Waren gebaut.
#[test]
fn goods_view_only_when_needed() {
    assert!(!needs_goods_view(&npc_only(vec![Effect::ChangeNeed(
        "hunger".into(),
        5
    )])));
    assert!(needs_goods_view(&npc_only(vec![Effect::ConsumeTag(
        "food".into()
    )])));
    assert!(needs_goods_view(&checkout()));
    assert!(!has_goods_effects(&interaction(
        vec![Condition::MoneyCoversGoods],
        Vec::new(),
        vec![ExecutionMode::Npc],
        false
    )));
}

/// Der Start in der Welt (`prepare_start`) baut die Warensicht aus Kasse,
/// Haushalt und echter Tasche: Eine Interaktion mit
/// `InventoryHasTag("paid_goods")` startet erst, wenn der Agent eigene
/// bezahlte Ware trägt; fremde Ware zählt nicht.
#[test]
fn world_start_reads_household_and_real_bag() {
    use crate::population::HouseholdMember;
    use crate::world::SimWorld;
    let mut reg = crate::test_support::registry();
    let mut carried = reg.interactions["faucet.drink"].clone();
    carried.id = "test.with_own_goods".into();
    carried.conditions = vec![Condition::InventoryHasTag(PAID_GOODS_TAG.into())];
    reg.objects
        .get_mut("faucet")
        .unwrap()
        .interactions
        .push(carried.id.clone());
    reg.insert_interaction(carried).unwrap();
    reg.validate().unwrap();

    let mut sim = SimWorld::new(5, &reg);
    let agent = sim.spawn_agent(AGENT);
    let faucet = sim
        .spawn_object(ObjectId(1), "faucet", city_core::PlaceId(0))
        .unwrap();
    sim.world_mut()
        .entity_mut(agent)
        .insert(HouseholdMember(HouseholdId(1)));
    let start = |sim: &mut SimWorld| {
        sim.start_interaction(
            agent,
            faucet,
            "test.with_own_goods",
            InteractionContext::npc(true, false),
        )
    };
    let failed = Err(InteractionError::ConditionFailed(
        Condition::InventoryHasTag(PAID_GOODS_TAG.into()),
    ));
    assert_eq!(start(&mut sim), failed);

    let bag = ItemLocation::Carried {
        agent: AGENT,
        slot: CarrySlot::Bag,
    };
    let give = |owner: AccountId| ItemChange::Create {
        good: "bread".into(),
        qty: 1,
        owner: Some(owner),
        status: ItemStatus::Owned,
        at: bag,
        reason: CreateReason::Restock,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    items
        .apply(&[give(AccountId::Household(HouseholdId(2)))])
        .unwrap();
    assert_eq!(start(&mut sim), failed, "fremde Ware ist nicht eigen");

    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&[give(home())]).unwrap();
    assert!(start(&mut sim).is_ok());
}
