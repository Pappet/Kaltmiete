//! Vertrag mit Warensicht und Waren-Plan (Issue #49, Entwurf 1.4, 3.2;
//! Tests 10.2 „Plan“, „Vertrag“, „Verzehr“, „Spieler-Pfad“).

use super::*;
use crate::household::EligibilityRules;
use crate::objects::{InteractionContext, InteractionError, ObjectState, check_contract};
use city_content::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interruptibility, SlotBinding,
};
use city_core::HouseholdId;

const BAKERY: &str = "mini/bakery";
const KIOSK: &str = "mini/kiosk";
pub(super) const DISPLAY: ObjectId = ObjectId(10);
pub(super) const FRIDGE: ObjectId = ObjectId(20);
pub(super) const AGENT: AgentId = AgentId(1);
const BREAD_CENTS: i64 = 350;
const GROCERIES_CENTS: i64 = 250;

pub(super) fn bakery() -> AccountId {
    AccountId::Business(BAKERY.into())
}

fn kiosk() -> AccountId {
    AccountId::Business(KIOSK.into())
}

pub(super) fn home() -> AccountId {
    AccountId::Household(HouseholdId(1))
}

pub(super) fn good(id: &str, tags: &[&str], cents: i64, gains: &[(&str, i32)]) -> GoodsDef {
    GoodsDef {
        id: id.into(),
        name: id.into(),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        price: Money::from_cents(cents),
        purchase_price: Money::from_cents(cents / 2),
        gains: gains.iter().map(|(n, g)| ((*n).to_owned(), *g)).collect(),
        size: None,
        remains: None,
        model: None,
        deposit: Money::ZERO,
        alcohol: 0,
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
        // Haushalt (Issue #52): Zutat und Tafel-Portion.
        good(
            "groceries",
            &["groceries", "ingredient", "pantry"],
            GROCERIES_CENTS,
            &[],
        ),
        good(
            "food_parcel",
            &["ingredient", "pantry", "food_bank"],
            250,
            &[],
        ),
    ];
    GoodsCatalog {
        goods: goods.into_iter().map(|g| (g.id.clone(), g)).collect(),
    }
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
        or_slots: Vec::new(),
        animation: "use".into(),
    }];
    if staff {
        actors.push(Actor {
            slot: "staff".into(),
            or_slots: Vec::new(),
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
        autopilot_wakes_below: BTreeMap::new(),
        per_item: None,
    }
}

pub(super) fn npc_only(effects: Vec<Effect>) -> Interaction {
    interaction(Vec::new(), effects, vec![ExecutionMode::Npc], false)
}

/// Kasse wie `checkout.pay`: Bedingungen und `PayForGoods` an der Kundin.
pub(super) fn checkout() -> Interaction {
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
        slot: Some(CarrySlot::Bag),
        from_task: false,
    }
}

/// Bestand im Objekt: wie [`held`], ohne Tragplatz.
fn stocked(item: u32, good: &str, owner: AccountId) -> HeldGoods {
    HeldGoods {
        slot: None,
        ..held(Some(item), good, owner, ItemStatus::Owned)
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

pub(super) fn actor<'a>(
    household: Option<&'a AccountId>,
    cents: Option<i64>,
    held: &'a [HeldGoods],
) -> ActorGoods<'a> {
    ActorGoods {
        agent: AGENT,
        household,
        balance: cents.map(Money::from_cents),
        held,
        capacity: CarryCapacity { bag_volume: 6 },
        members: u32::from(household.is_some()),
        pantry_need: 0,
        food_bank_need: 0,
        housed: household.map(|_| true),
        rights: ActorRights::default(),
        statuses: &[],
    }
}

pub(super) fn object<'a>(
    id: ObjectId,
    business: Option<&'a AccountId>,
    stock: &'a [HeldGoods],
) -> ObjectGoods<'a> {
    ObjectGoods {
        object: id,
        business,
        stock,
        production: None,
        container: None,
        locks: None,
    }
}

/// Vertrag an Slot `slot` (NPC, Raum zugänglich, Slot frei).
fn contract(
    interaction: &Interaction,
    slot: &str,
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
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
        (
            &catalog(),
            &GoodsRules(GoodsBalance::default()),
            &EligibilityRules::default(),
        ),
        true,
    )
}

/// Vor einem Kunden-Slot gilt die Kundenzeit auch für Personal (Notiz 0030, E2 b), vor
/// jedem anderen Slot nicht.
#[test]
fn customer_slots_need_customer_hours() {
    let use_it = npc_only(vec![]);
    let b = bakery();
    let check = |binding: SlotBinding, is_staff: bool, customer_admitted: bool| {
        check_contract(
            &use_it,
            &ObjectState::default(),
            "use",
            binding,
            InteractionContext {
                customer_admitted,
                ..InteractionContext::npc(true, is_staff)
            },
            &actor(None, None, &[]),
            &object(ObjectId(1), Some(&b), &[]),
            (
                &catalog(),
                &GoodsRules(GoodsBalance::default()),
                &EligibilityRules::default(),
            ),
            true,
        )
    };
    let closed = Err(InteractionError::RoomInaccessible);
    for is_staff in [false, true] {
        assert_eq!(check(SlotBinding::Customer, is_staff, false), closed);
        assert_eq!(check(SlotBinding::Customer, is_staff, true), Ok(()));
        assert_eq!(check(SlotBinding::Any, is_staff, false), Ok(()));
    }
    assert_eq!(check(SlotBinding::Staff, true, false), Ok(()));
}

/// Sicht ohne `item` (Vergleich echter und geschätzter Tasche).
pub(super) fn without_ids(held: &[HeldGoods]) -> Vec<HeldGoods> {
    held.iter()
        .map(|h| HeldGoods {
            item: None,
            ..h.clone()
        })
        .collect()
}

/// Mit Bestand nimmt `TakeGoods` aus dem Posten mit der kleinsten ID; ohne
/// Bestand ist die Ware nicht vorrätig.
#[test]
fn take_uses_stock_with_smallest_id_or_is_out_of_stock() {
    let take = npc_only(vec![Effect::TakeGoods("bread".into())]);
    let b = bakery();
    let stock = [stocked(4, "bread", bakery()), stocked(7, "bread", bakery())];
    let plan = plan_effects(
        &take,
        &actor(None, None, &[]),
        &object(DISPLAY, Some(&b), &stock),
        &catalog(),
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
        contract(&take, "customer", &actor(None, None, &[]), &empty),
        Err(InteractionError::Goods(GoodsError::OutOfStock {
            good: "bread".into()
        }))
    );
    // Ohne Betrieb kein Nehmen.
    assert_eq!(
        contract(
            &take,
            "customer",
            &actor(None, None, &[]),
            &object(DISPLAY, None, &[])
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
    // Bestand in der Auslage (Issue #51: kein Nachfüllen beim Nehmen); die
    // Schätzung sieht ihn ohne IDs.
    let stock = [stocked(9, "bread", bakery())];
    let stock_estimated = without_ids(&stock);
    let display = object(DISPLAY, Some(&b), &stock);
    let display_estimated = object(DISPLAY, Some(&b), &stock_estimated);
    let fridge = object(FRIDGE, None, &[]);

    // Nehmen, bezahlen, dann essen bzw. einlagern.
    let mut real = vec![HeldGoods {
        from_task: true,
        ..unpaid(Some(3), "bread", bakery())
    }];
    let mut estimated = without_ids(&real);
    let step = |i: &Interaction, o: &ObjectGoods<'_>, bag: &[HeldGoods]| {
        plan_effects(i, &actor(Some(&h), Some(1000), bag), o, &catalog()).unwrap()
    };
    for i in [&take, &pay] {
        let r = step(i, &display, &real);
        let e = step(i, &display_estimated, &estimated);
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
        reason: CreateReason::Initial,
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
            &catalog()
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
            &display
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
            &display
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
    assert_eq!(contract(&checkout(), "staff", &nothing, &display), Ok(()));
    assert!(contract(&checkout(), "customer", &nothing, &display).is_err());
    assert_eq!(
        contract(
            &checkout(),
            "customer",
            &ActorGoods::money_only(AGENT, Some(Money::from_cents(1000))),
            &display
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
            contract(i, "customer", &actor(Some(&h), None, &paid), &fridge),
            Ok(())
        );
        assert!(contract(i, "customer", &actor(None, None, &paid), &fridge).is_err());
    }
    assert_eq!(
        contract(&store, "customer", &actor(None, None, &paid), &fridge),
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
            &fridge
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
    let fridge_stock = [stocked(9, "bread", home())];
    let fridge = object(FRIDGE, None, &fridge_stock);
    let plan = |bag: &[HeldGoods]| {
        plan_effects(&eat, &actor(Some(&h), None, bag), &fridge, &catalog()).unwrap()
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
            &catalog()
        ),
        Err(GoodsError::NothingOwned { tag: "food".into() })
    );
}

/// Spieler-Pfad: Ist `TakeGoods` nur für NPCs erlaubt, lehnt der Vertrag den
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
            customer_admitted: true,
            from_queue: false,
        },
        &actor(None, None, &[]),
        &object(DISPLAY, Some(&b), &[]),
        (
            &catalog(),
            &GoodsRules(GoodsBalance::default()),
            &EligibilityRules::default(),
        ),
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
        reason: CreateReason::Initial,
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

// ---------------------------------------------------------------------------
// Haushalt (Issue #52, Entwurf 1.4, 1.5; Tests 14.2 „Waren“, „Bedingung“)
// ---------------------------------------------------------------------------

/// Akteur mit Haushalt `home()`, `members` Mitgliedern und Bedarf `need`.
fn household_actor<'a>(
    household: &'a AccountId,
    cents: Option<i64>,
    members: u32,
    need: u32,
) -> ActorGoods<'a> {
    ActorGoods {
        members,
        pantry_need: need,
        food_bank_need: need,
        ..actor(Some(household), cents, &[])
    }
}

fn bag() -> ItemLocation {
    ItemLocation::Carried {
        agent: AGENT,
        slot: CarrySlot::Bag,
    }
}

fn post(item: u32, good: &str, owner: AccountId, qty: u32) -> HeldGoods {
    HeldGoods {
        qty,
        ..stocked(item, good, owner)
    }
}

/// `TakeOwnGoods` nimmt eine Portion des eigenen Postens mit der kleinsten
/// ID, der den Tag trägt; der Posten wird geteilt, das Binding zeigt auf den
/// Move.
#[test]
fn take_own_goods_moves_one_portion() {
    let h = home();
    let take = npc_only(vec![Effect::TakeOwnGoods("ingredient".into())]);
    let stock = [
        post(3, "bread", home(), 2),
        post(5, "groceries", home(), 3),
        post(8, "groceries", home(), 1),
    ];
    let plan = plan_effects(
        &take,
        &household_actor(&h, Some(0), 2, 0),
        &object(FRIDGE, None, &stock),
        &catalog(),
    )
    .unwrap();
    assert_eq!(
        plan.changes,
        vec![ItemChange::Move {
            item: ItemId(5),
            qty: 1,
            to: bag(),
            owner: Some(home()),
            status: ItemStatus::Owned,
        }]
    );
    assert_eq!(plan.bind_change, Some(0));
    assert_eq!(plan.price, Money::ZERO);
    assert_eq!(
        plan.held_after,
        vec![HeldGoods {
            item: None,
            good: "groceries".into(),
            qty: 1,
            owner: Some(home()),
            status: ItemStatus::Owned,
            slot: Some(CarrySlot::Bag),
            from_task: true,
        }]
    );
}

/// Fremde Ware und Ware ohne den Tag zählen nicht; ohne Haushalt nimmt
/// niemand eigene Ware.
#[test]
fn take_own_goods_ignores_foreign_owner() {
    let h = home();
    let take = npc_only(vec![Effect::TakeOwnGoods("ingredient".into())]);
    let foreign = AccountId::Household(HouseholdId(2));
    let stock = [
        post(2, "groceries", foreign, 4),
        post(4, "bread", home(), 1),
    ];
    let nothing = Err(InteractionError::Goods(GoodsError::NothingOwned {
        tag: "ingredient".into(),
    }));
    assert_eq!(
        contract(
            &take,
            "customer",
            &household_actor(&h, Some(0), 1, 0),
            &object(FRIDGE, None, &stock)
        ),
        nothing
    );
    assert_eq!(
        contract(
            &take,
            "customer",
            &actor(None, None, &[]),
            &object(FRIDGE, None, &stock)
        ),
        Err(InteractionError::Goods(GoodsError::NoHousehold))
    );
}

/// Menge von `TakeGoodsForPantry`: das Minimum aus Bedarf, Höchstmenge je
/// Mitglied, Bestand des kleinsten Postens und bezahlbaren Stück.
#[test]
fn take_goods_for_pantry_quantity_bounds() {
    let k = kiosk();
    let h = home();
    // (Bedarf, je Mitglied, Mitglieder, Bestand Posten 4, Kasse) → Menge.
    for (need, per_member, members, first, cents, expected) in [
        (5, 12, 2, 10, 100_000, 5),
        (30, 12, 2, 40, 100_000, 24),
        (8, 12, 1, 3, 100_000, 3),
        (8, 12, 1, 10, 1_000, 4),
        (8, 12, 1, 10, 1_249, 4),
        (8, 2, 3, 10, 100_000, 6),
    ] {
        let take = npc_only(vec![Effect::TakeGoodsForPantry {
            good: "groceries".into(),
            max_per_member: per_member,
        }]);
        let stock = [
            post(4, "groceries", kiosk(), first),
            post(7, "groceries", kiosk(), 50),
        ];
        let plan = plan_effects(
            &take,
            &household_actor(&h, Some(cents), members, need),
            &object(DISPLAY, Some(&k), &stock),
            &catalog(),
        )
        .unwrap();
        let case = (need, per_member, members, first, cents);
        assert_eq!(
            plan.changes,
            vec![ItemChange::Move {
                item: ItemId(4),
                qty: expected,
                to: bag(),
                owner: Some(kiosk()),
                status: ItemStatus::Unpaid { display: DISPLAY },
            }],
            "{case:?}"
        );
        assert_eq!(plan.bind_change, Some(0));
        assert_eq!(plan.price, Money::ZERO, "bezahlt wird an der Kasse");
        assert_eq!(plan.held_after.len(), 1);
        assert_eq!(plan.held_after[0].qty, expected, "{case:?}");
        assert!(plan.held_after[0].is_unpaid_of(Some(&k)));
        // Die Kasse rechnet danach den Preis der ganzen Menge.
        let held = without_ids(&plan.held_after);
        assert_eq!(
            unpaid_price(
                &actor(Some(&h), Some(cents), &held),
                &object(DISPLAY, Some(&k), &[]),
                &catalog()
            ),
            Money::from_cents(GROCERIES_CENTS * i64::from(expected))
        );
    }
}

/// Reicht die Kasse nicht für ein Stück, scheitert der Plan mit
/// `CannotAfford` (auch ohne Kassenstand und bei negativem Stand).
#[test]
fn take_goods_for_pantry_cannot_afford() {
    let k = kiosk();
    let h = home();
    let take = npc_only(vec![Effect::TakeGoodsForPantry {
        good: "groceries".into(),
        max_per_member: 12,
    }]);
    let stock = [post(4, "groceries", kiosk(), 10)];
    for cents in [Some(GROCERIES_CENTS - 1), Some(0), Some(-500), None] {
        assert_eq!(
            contract(
                &take,
                "customer",
                &household_actor(&h, cents, 2, 6),
                &object(DISPLAY, Some(&k), &stock)
            ),
            Err(InteractionError::Goods(GoodsError::CannotAfford {
                good: "groceries".into()
            })),
            "{cents:?}"
        );
    }
}

/// Ohne Bedarf (oder ohne Mitglieder) scheitert der Plan mit
/// `NothingNeeded`, vor Kasse und Bestand; ohne Bestand mit `OutOfStock`.
#[test]
fn take_goods_for_pantry_nothing_needed() {
    let k = kiosk();
    let h = home();
    let take = npc_only(vec![Effect::TakeGoodsForPantry {
        good: "groceries".into(),
        max_per_member: 12,
    }]);
    let stock = [post(4, "groceries", kiosk(), 10)];
    let run = |actor: &ActorGoods<'_>, stock: &[HeldGoods]| {
        contract(&take, "customer", actor, &object(DISPLAY, Some(&k), stock))
    };
    let goods_err = |e| Err(InteractionError::Goods(e));
    assert_eq!(
        run(&household_actor(&h, Some(10_000), 2, 0), &stock),
        goods_err(GoodsError::NothingNeeded)
    );
    assert_eq!(
        run(&household_actor(&h, Some(10_000), 0, 5), &stock),
        goods_err(GoodsError::NothingNeeded)
    );
    assert_eq!(
        run(&household_actor(&h, Some(0), 2, 0), &[]),
        goods_err(GoodsError::NothingNeeded),
        "Bedarf vor Kasse und Bestand"
    );
    assert_eq!(
        run(&household_actor(&h, Some(0), 2, 5), &[]),
        goods_err(GoodsError::CannotAfford {
            good: "groceries".into()
        }),
        "Kasse vor Bestand"
    );
    assert_eq!(
        run(&household_actor(&h, Some(10_000), 2, 5), &[]),
        goods_err(GoodsError::OutOfStock {
            good: "groceries".into()
        })
    );
    assert!(run(&household_actor(&h, Some(10_000), 2, 5), &stock).is_ok());
}

/// `ReceiveGoods` erzeugt die Portionen in der Tasche, Eigentümer der
/// Haushalt, Status `Owned`, Grund `FoodBank`; Menge nach Bedarf und
/// Mitgliedern; kein Preis.
#[test]
fn receive_goods_creates_owned_in_pocket() {
    let h = home();
    let receive = npc_only(vec![Effect::ReceiveGoods {
        good: "food_parcel".into(),
        per_member: 12,
    }]);
    for (need, members, expected) in [(20, 1, 12), (20, 2, 20), (3, 4, 3)] {
        let plan = plan_effects(
            &receive,
            &household_actor(&h, Some(0), members, need),
            &object(DISPLAY, None, &[]),
            &catalog(),
        )
        .unwrap();
        assert_eq!(
            plan.changes,
            vec![ItemChange::Create {
                good: "food_parcel".into(),
                qty: expected,
                owner: Some(home()),
                status: ItemStatus::Owned,
                at: bag(),
                reason: CreateReason::FoodBank,
            }],
            "{need} {members}"
        );
        assert_eq!(plan.bind_change, Some(0));
        assert_eq!(plan.price, Money::ZERO);
        assert_eq!(plan.payment, None);
        assert_eq!(plan.held_after[0].qty, expected);
        assert!(plan.held_after[0].from_task);
    }
}

/// Ohne Haushalt keine Tafel-Portion, ohne Bedarf auch nicht.
#[test]
fn receive_goods_without_household_fails() {
    let h = home();
    let receive = npc_only(vec![Effect::ReceiveGoods {
        good: "food_parcel".into(),
        per_member: 12,
    }]);
    let counter = object(DISPLAY, None, &[]);
    assert_eq!(
        contract(&receive, "customer", &actor(None, Some(0), &[]), &counter),
        Err(InteractionError::Goods(GoodsError::NoHousehold))
    );
    assert_eq!(
        contract(
            &receive,
            "customer",
            &household_actor(&h, Some(0), 2, 0),
            &counter
        ),
        Err(InteractionError::Goods(GoodsError::NothingNeeded))
    );
}

/// Die Tafel-Ausgabe zählt als Erzeugung (`created[(Ware, FoodBank)]`); die
/// Warenerhaltung bleibt geschlossen, der Posten bekommt beim Anwenden eine
/// neue ID.
#[test]
fn item_conservation_counts_food_bank_inflow() {
    let h = home();
    let receive = npc_only(vec![Effect::ReceiveGoods {
        good: "food_parcel".into(),
        per_member: 12,
    }]);
    let plan = plan_effects(
        &receive,
        &household_actor(&h, Some(0), 1, 9),
        &object(DISPLAY, None, &[]),
        &catalog(),
    )
    .unwrap();
    let mut items = Items::default();
    let applied = items.apply(&plan.changes).unwrap();
    let id = applied.ids[plan.bind_change.unwrap()];
    assert_eq!(items.get(id).map(|i| i.qty), Some(9));
    assert_eq!(
        items
            .counters()
            .created
            .get(&("food_parcel".to_owned(), CreateReason::FoodBank)),
        Some(&9)
    );
    assert_eq!(items.conservation_gap("food_parcel"), 0);
    assert_eq!(CreateReason::FoodBank.hash_tag(), 4);
}

/// Vertrag mit Tafel-Schwelle 50 € je Mitglied.
fn eligible(slot: &str, actor: &ActorGoods<'_>) -> Result<(), InteractionError> {
    let food_bank = interaction(
        vec![Condition::FoodBankEligible],
        Vec::new(),
        vec![ExecutionMode::Npc],
        true,
    );
    check_contract(
        &food_bank,
        &ObjectState::default(),
        slot,
        if slot == "staff" {
            SlotBinding::Staff
        } else {
            SlotBinding::Any
        },
        InteractionContext::npc(true, slot == "staff"),
        actor,
        &object(DISPLAY, None, &[]),
        (
            &catalog(),
            &GoodsRules(GoodsBalance::default()),
            &EligibilityRules {
                food_bank_threshold_per_member: Money::from_euros(50),
            },
        ),
        true,
    )
}

/// Berechtigt nur unter der Schwelle (strikt), nie ohne Haushalt; für das
/// Personal (nicht zahlender Slot) gilt die Bedingung als erfüllt.
#[test]
fn food_bank_eligible_below_threshold_only() {
    let h = home();
    let failed = Err(InteractionError::ConditionFailed(
        Condition::FoodBankEligible,
    ));
    assert!(eligible("customer", &household_actor(&h, Some(4_999), 1, 0)).is_ok());
    assert!(eligible("customer", &household_actor(&h, Some(-100), 1, 0)).is_ok());
    assert_eq!(
        eligible("customer", &household_actor(&h, Some(5_000), 1, 0)),
        failed
    );
    assert_eq!(
        eligible("customer", &household_actor(&h, None, 1, 0)),
        failed
    );
    assert_eq!(eligible("customer", &actor(None, Some(0), &[])), failed);
    assert_eq!(
        eligible("customer", &household_actor(&h, Some(0), 0, 0)),
        failed,
        "ohne Mitglieder nie"
    );
    assert!(eligible("staff", &actor(None, None, &[])).is_ok());
}

/// Die Schwelle wächst mit der Zahl der Mitglieder.
#[test]
fn food_bank_eligible_scales_with_members() {
    let h = home();
    for (members, limit) in [(1, 5_000), (2, 10_000), (4, 20_000)] {
        assert!(
            eligible(
                "customer",
                &household_actor(&h, Some(limit - 1), members, 0)
            )
            .is_ok(),
            "{members}"
        );
        assert!(
            eligible("customer", &household_actor(&h, Some(limit), members, 0)).is_err(),
            "{members}"
        );
    }
}

/// Die Welt liest die Schwelle aus `balance.ron` (50 € je Mitglied) und die
/// Mitglieder aus `Households`: Der Start (`prepare_start`) gelingt erst
/// unter der Schwelle.
#[test]
fn check_contract_callers_pass_eligibility() {
    use crate::economy::Ledger;
    use crate::population::{Household, HouseholdMember, Households};
    use crate::world::SimWorld;
    let mut reg = crate::test_support::registry();
    let mut food_bank = reg.interactions["faucet.drink"].clone();
    food_bank.id = "test.food_bank".into();
    food_bank.conditions = vec![Condition::FoodBankEligible];
    reg.objects
        .get_mut("faucet")
        .unwrap()
        .interactions
        .push(food_bank.id.clone());
    reg.insert_interaction(food_bank).unwrap();
    reg.validate().unwrap();

    let mut sim = SimWorld::new(5, &reg);
    assert_eq!(
        crate::tasks::goods_rules(sim.world())
            .2
            .food_bank_threshold_per_member,
        Money::from_euros(50)
    );
    let agent = sim.spawn_agent(AGENT);
    let faucet = sim
        .spawn_object(ObjectId(1), "faucet", city_core::PlaceId(0))
        .unwrap();
    let world = sim.world_mut();
    world
        .entity_mut(agent)
        .insert(HouseholdMember(HouseholdId(1)));
    world.resource_mut::<Households>().0.insert(
        HouseholdId(1),
        Household {
            id: HouseholdId(1),
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(city_core::PlaceId(0)),
            members: vec![AGENT, AgentId(2)],
        },
    );
    world
        .resource_mut::<Ledger>()
        .open_account(home(), Money::from_euros(100), false)
        .unwrap();
    let start = |sim: &mut SimWorld| {
        sim.start_interaction(
            agent,
            faucet,
            "test.food_bank",
            InteractionContext::npc(true, false),
        )
    };
    // Zwei Mitglieder: Schwelle 100 €, die Kasse liegt genau darauf.
    assert_eq!(
        start(&mut sim),
        Err(InteractionError::ConditionFailed(
            Condition::FoodBankEligible
        ))
    );
    crate::test_support::debit(&mut sim, &home(), Money::from_cents(1));
    assert!(start(&mut sim).is_ok());
}
