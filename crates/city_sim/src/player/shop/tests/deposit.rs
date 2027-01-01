//! Der Spieler am Pfandautomaten von `mini` (Issue #79).

use super::*;
use crate::business::{Businesses, DepositCounters};
use crate::economy::{Booking, BookingPurpose, Party};
use crate::goods::{CarrySlot, CreateReason, DepartReason, GoodsError, ItemChange, ItemLocation};
use crate::objects::ObjectCatalog;
use crate::test_support::set_needs;
use city_content::ExecutionMode;
use city_core::{FlowCategory, ItemId};

const RETURN: &str = "deposit.return";
const DEPOSIT: Money = Money::from_cents(25);
const TARGET: u32 = 12;
const SEARCH: &str = "trash_bin.search";

fn machine() -> ObjectId {
    object_id("mini", "kiosk_deposit_machine")
}

/// Der Mülleimer an `sidewalk_e`, dem Gehweg vor dem Kiosk.
fn bin() -> ObjectId {
    object_id("mini", "trash_bin_e")
}

fn kiosk_account() -> AccountId {
    AccountId::business("mini", "kiosk")
}

/// Der Kiosk von `mini`, in dem nur der Spieler Pfand bewegt, und nur mit Wasser.
fn with_water() -> Registry {
    let mut reg = registry();
    // Andere Ware mit Pfand und andere Käufer blieben nur in den Zählern hängen.
    reg.balance.businesses.walk_in_drinks.clear();
    reg.tasks.remove("kiosk.buy_drink").unwrap();
    let other = ["beer", "lemonade", "beer_crate_empty"];
    let kiosk = reg.businesses.get_mut("kiosk").unwrap();
    kiosk
        .assortment
        .retain(|o| !other.contains(&o.good.as_str()));
    reg
}

impl Shop {
    /// Legt dem Spieler ein eigenes Stück in die Tasche.
    fn own(&mut self, good: &str, qty: u32) -> ItemId {
        let household = self.sim.player_household().unwrap();
        let create = ItemChange::Create {
            good: good.into(),
            qty,
            owner: Some(AccountId::Household(household)),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: self.id,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Remains,
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&[create]).unwrap().ids[0]
    }

    /// `n` weggeworfene Bierflaschen im Mülleimer.
    fn litter(&mut self, n: usize) -> Vec<ItemId> {
        let bottle = ItemChange::Create {
            good: "beer_empty".into(),
            qty: 1,
            owner: None,
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object: bin() },
            reason: CreateReason::Remains,
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&vec![bottle; n]).unwrap().ids
    }

    fn walk_to(&mut self, key: &str) {
        stand_in(&mut self.sim, key);
        self.sim.step();
    }

    /// Verbraucht `item`; ein Intent dafür fehlt noch.
    fn drink(&mut self, item: ItemId) {
        let world = self.sim.world();
        let consume = &world.resource::<ObjectCatalog>().interactions["item.consume"];
        let npc = ExecutionMode::Npc;
        let plan = crate::item_actions::plan_in_world(world, self.player, consume, npc, item, None);
        let changes = plan.unwrap().changes;
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&changes).unwrap();
    }

    fn deposit(&self) -> DepositCounters {
        let businesses = self.sim.world().resource::<Businesses>();
        let state = &businesses.by_account[&kiosk_account()];
        state.counters.deposit.clone()
    }

    /// Geldbewegungen, die nur dem Pfand gelten.
    fn deposit_flows(&self) -> Vec<Booking> {
        let outside = Party::OutsideWorld(FlowCategory::Deposit);
        let all = self.sim.bookings().iter();
        all.filter(|b| {
            b.purpose == BookingPurpose::DepositPayout || b.from == outside || b.to == outside
        })
        .cloned()
        .collect()
    }
}

/// Issue #246: Der Kühlschrank bietet dem Spieler jedes Getränk an, den leeren Kasten
/// nicht. Er bezahlt es mit Pfand an der Kasse, trinkt es am Stehtisch, und das Leergut
/// nimmt der Automat. Vor dem Bezahlen gibt es dort nichts zu trinken.
#[test]
fn player_buys_and_drinks_by_hand() {
    const DRINK: &str = "drink.finish_out";
    let table = object_id("mini", "kiosk_table_1");
    for (good, price, deposit, thirst) in [
        ("beer", 188, 8, 8.0),
        ("lemonade", 175, 25, 15.0),
        ("water", 125, 25, 25.0),
    ] {
        let mut s = kiosk();
        s.display = object_id("mini", "kiosk_cooler");
        let offered = s.sim.player_options(s.display);
        let offered: Vec<_> = offered.iter().map(|o| o.interaction.as_str()).collect();
        assert_eq!(
            offered,
            ["goods.take_beer", "goods.take_lemonade", "goods.take_water"]
        );
        let drinks = |s: &Shop| {
            let all = s.sim.player_options(table);
            all.into_iter().find(|o| o.interaction == DRINK)
        };
        assert_eq!(drinks(&s), None);
        let before = s.balance();
        s.take(good);
        assert_eq!(s.options(s.counter, PAY).price, Money(price));
        // Unbezahlt trinkt er nichts.
        assert!(drinks(&s).unwrap().blocked.is_some(), "{good}");
        s.choose(s.counter, PAY);
        s.wait_for(|k| matches!(k, Finished));
        assert_eq!(s.balance(), before - Money(price));

        let value = |s: &Shop| s.sim.needs_now(s.player).unwrap().values["thirst"];
        for _ in 0..2_000 {
            if drinks(&s).unwrap().blocked.is_none() {
                break;
            }
            s.sim.step();
        }
        set_needs(&mut s.sim, s.player, &[("thirst", 40.0)]);
        let Started { ends_at } = s.answer(table, DRINK) else {
            panic!("{good}: nicht begonnen");
        };
        s.sim.run_until(ends_at + 1, true);
        assert_eq!(s.kinds(), [Finished]);
        // Der Verbrauch in höchstens fünf Minuten liegt unter einem Punkt.
        let gained = value(&s) - 40.0;
        assert!(
            (thirst - 1.0..=thirst).contains(&gained),
            "{good}: {gained}"
        );
        assert_eq!(drinks(&s), None, "{good}");
        let Started { ends_at } = s.answer(machine(), RETURN) else {
            panic!("{good}: Automat");
        };
        s.sim.run_until(ends_at + 1, true);
        assert_eq!(s.balance(), before - Money(price - deposit));
        assert_eq!(s.carried(), [0, 0], "{good}");
    }
}

/// Der ganze Kreislauf einer Flasche: Anfangsbestand, Kauf, Trinken, Rückgabe,
/// Lieferung mit Abholung. Je Schritt stimmen Parteien, Beträge und Zähler, und
/// am Ende bleibt niemandem Pfand.
#[test]
fn deposit_cycle_books_every_leg() {
    let start = PlayerStartDef {
        balance: Some(Money(200)),
        ..PlayerStartDef::default()
    };
    let mut s = kiosk_from(&with_water(), &start);
    s.display = object_id("mini", "kiosk_cooler");
    let mut want = DepositCounters {
        initial: DEPOSIT.times(TARGET),
        ..DepositCounters::default()
    };
    assert_eq!(s.deposit(), want);
    assert_eq!(s.deposit_flows(), []);

    // Kauf: 1,00 € und 0,25 € Pfand.
    s.take("water");
    assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
    s.wait_for(|k| matches!(k, Finished));
    assert_eq!(s.balance(), Money(200 - 125));
    want.collected = DEPOSIT;
    assert_eq!(s.deposit(), want);

    // Trinken: Es bleibt die leere Flasche, sie gehört dem Haushalt.
    let nothing = InteractionError::ConditionFailed(Condition::InventoryHasTag("deposit".into()));
    assert_eq!(s.options(machine(), RETURN).blocked, Some(nothing));
    let items = s.sim.world().resource::<Items>();
    let bottle = items.carried_by(s.id).next().unwrap().0;
    s.drink(bottle);
    assert_eq!(s.deposit(), want);

    // Rückgabe: der Kiosk zahlt an die Haushaltskasse.
    let option = s.options(machine(), RETURN);
    assert_eq!(option.blocked, None);
    assert_eq!((option.price, option.ticks), (Money::ZERO, (24, 38)));
    let now = s.sim.now();
    let Started { ends_at } = s.answer(machine(), RETURN) else {
        panic!("nicht begonnen");
    };
    let took = ends_at.ticks() - now.ticks();
    assert!((24..=39).contains(&took), "{took}");
    s.sim.run_until(ends_at + 1, true);
    assert_eq!(s.kinds(), [DepositPaid { amount: DEPOSIT }, Finished]);
    assert_eq!(s.balance(), Money(200 - 100));
    assert_eq!(s.carried(), [0, 0]);
    want.accepted = DEPOSIT;
    want.paid_out = DEPOSIT;
    want.returned_units.insert("water_empty".into(), 1);
    assert_eq!(s.deposit(), want);

    // Lieferung: Sie bringt die neue Flasche und nimmt die leere mit.
    let mut left = 4 * SimTime::TICKS_PER_HOUR;
    while s.deposit().refunded == Money::ZERO && left > 0 {
        s.sim.step();
        left -= 1;
    }
    // Eine Lieferung anderer Ware darf früher kommen als das Wasser.
    s.sim
        .run_until(s.sim.now() + 2 * SimTime::TICKS_PER_HOUR, true);
    want.paid = DEPOSIT;
    want.picked_up = DEPOSIT;
    want.refunded = DEPOSIT;
    assert_eq!(s.deposit(), want);
    let items = s.sim.world().resource::<Items>();
    assert_eq!(items.in_object(machine()).count(), 0);
    let gone = &items.counters().departed;
    let key = ("water_empty".to_owned(), DepartReason::Wholesale);
    assert_eq!(gone.get(&key), Some(&1));

    let shop = Party::Account(kiosk_account());
    let home = Party::Account(AccountId::Household(s.sim.player_household().unwrap()));
    let outside = Party::OutsideWorld(FlowCategory::Deposit);
    let mut flows = s.deposit_flows();
    assert!(
        flows
            .iter()
            .all(|b| b.amount == DEPOSIT && b.result.is_ok())
    );
    // Lieferung und Abholung können in jeder Reihenfolge kommen.
    flows[1..].sort_by_key(|b| b.purpose == BookingPurpose::DepositRefund);
    let delivery = BookingPurpose::DepositDelivery {
        good: "water".into(),
        qty: 1,
    };
    let flows: Vec<_> = flows.iter().map(|b| (&b.from, &b.to, &b.purpose)).collect();
    let expected = [
        (&shop, &home, &BookingPurpose::DepositPayout),
        (&shop, &outside, &delivery),
        (&outside, &shop, &BookingPurpose::DepositRefund),
    ];
    assert_eq!(flows, expected);
    let ledger = s.sim.world().resource::<Ledger>();
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
}

/// Voll, kaputt und geschlossen: Der Grund steht an der Aktion, und die Flasche
/// bleibt beim Spieler.
#[test]
fn locked_machine_names_its_reason() {
    let mut s = kiosk();
    s.own("water_empty", 1);
    assert_eq!(s.options(machine(), RETURN).blocked, None);
    let entity = s.sim.world().resource::<ObjectIndex>().0[&machine()];
    for (flag, text) in [("full", "Automat voll"), ("broken", "Kaputt")] {
        let set = |s: &mut Shop, on| {
            let mut state = s.sim.world_mut().get_mut::<ObjectState>(entity).unwrap();
            state.set_flag(flag, on);
        };
        set(&mut s, true);
        let locked = InteractionError::ConditionFailed(Condition::NotObjectFlag(flag.into()));
        assert_eq!(locked.to_string(), text);
        let option = s.options(machine(), RETURN);
        assert_eq!(option.blocked, Some(locked.clone()));
        assert_eq!(s.answer(machine(), RETURN), Rejected(locked));
        set(&mut s, false);
    }
    // Ein Kasten passt nicht mehr hinein, das Flag steht aber noch nicht.
    let volume = s.sim.world().resource::<ObjectCatalog>().objects["deposit_machine"]
        .container
        .as_ref()
        .unwrap()
        .volume;
    let fill = ItemChange::Create {
        good: "beer_empty".into(),
        qty: volume - 1,
        owner: Some(kiosk_account()),
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: machine() },
        reason: CreateReason::Remains,
    };
    let mut items = s.sim.world_mut().resource_mut::<Items>();
    items.apply(&[fill]).unwrap();
    let full = InteractionError::Goods(GoodsError::MachineFull);
    assert_eq!(s.options(machine(), RETURN).blocked, Some(full));

    let mut s = kiosk();
    let bottle = s.own("water_empty", 1);
    s.sim.run_until(SimTime::at(1, 23, 30), true);
    stand_in(&mut s.sim, "kiosk_shop");
    s.sim.step();
    let closed = s.options(machine(), RETURN).blocked;
    assert_eq!(closed, Some(InteractionError::RoomInaccessible));
    let items = s.sim.world().resource::<Items>();
    assert!(items.get(bottle).is_some());
}

/// Der Automat hat keine Schlange: Wer an der Theke ansteht, hält ihn nicht auf.
#[test]
fn queue_at_the_counter_does_not_block_the_machine() {
    let mut s = kiosk();
    s.own("water_empty", 1);
    let queue = object_id("mini", "kiosk_queue_1");
    let mut tries = 0;
    // Bis jemand wirklich ansteht.
    loop {
        if s.sim.world().resource::<Queues>().len(queue) > 0 {
            assert_eq!(s.options(machine(), RETURN).blocked, None);
            break;
        }
        s.sim.step();
        tries += 1;
        assert!(tries < 2 * SimTime::TICKS_PER_DAY, "nie eine Schlange");
    }
}

/// Der Spieler durchsucht den Mülleimer und bringt den Fund zum Automaten.
#[test]
fn player_searches_the_bin_and_cashes_in() {
    let mut s = kiosk();
    let before = s.balance();
    s.walk_to("sidewalk_e");
    let nothing = InteractionError::Goods(GoodsError::NothingToCollect);
    assert_eq!(s.options(bin(), SEARCH).blocked, Some(nothing.clone()));
    assert_eq!(s.answer(bin(), SEARCH), Rejected(nothing));
    s.litter(3);
    let option = s.options(bin(), SEARCH);
    assert_eq!((option.blocked, option.ticks), (None, (40, 80)));
    let Started { ends_at } = s.answer(bin(), SEARCH) else {
        panic!("nicht begonnen");
    };
    s.sim.run_until(ends_at + 1, true);
    assert_eq!(s.kinds(), [Finished]);
    assert_eq!(s.carried(), [0, 3]);
    let items = s.sim.world().resource::<Items>();
    assert_eq!(items.in_object(bin()).count(), 0);

    s.walk_to("kiosk_shop");
    let Started { ends_at } = s.answer(machine(), RETURN) else {
        panic!("nicht begonnen");
    };
    s.sim.run_until(ends_at + 1, true);
    let amount = Money(3 * 8);
    assert_eq!(s.kinds(), [DepositPaid { amount }, Finished]);
    assert_eq!(s.carried(), [0, 0]);
    assert_eq!(s.balance(), before + Money(3 * 8));
}

/// Geht er vor dem Ende weg, behält er den Anteil bis dahin.
#[test]
fn leaving_the_bin_early_keeps_a_share() {
    let mut s = kiosk();
    s.walk_to("sidewalk_e");
    let all = s.litter(6);
    let started = s.sim.now();
    let Started { ends_at } = s.answer(bin(), SEARCH) else {
        panic!("nicht begonnen");
    };
    let (from, whole) = (started.ticks(), ends_at.ticks() - started.ticks());
    s.sim.run_until(SimTime(from + whole / 2), true);
    s.walk_to("main_street");
    let aborted = s.kinds();
    assert!(matches!(aborted[..], [Aborted { .. }]), "{aborted:?}");
    let [_, taken] = s.carried();
    assert!((2..=4).contains(&taken), "{taken} nach der halben Zeit");
    let items = s.sim.world().resource::<Items>();
    let left: Vec<ItemId> = items.in_object(bin()).map(|(id, _)| id).collect();
    assert_eq!(left, all[taken as usize..]);
}

/// Die ganze Zone auf einmal: Loses und Mülleimer, dann noch einmal vergeblich.
#[test]
fn area_is_collected_automatically() {
    const COLLECT: &str = "area.collect_deposit";
    let mut s = kiosk();
    s.walk_to("sidewalk_e");
    let area = object_id("mini", "area_sidewalk_e");
    let at = place(&s.sim, "sidewalk_e");
    // Nur was der Test hinlegt, liegt da.
    let mut items = s.sim.world_mut().resource_mut::<Items>();
    let swept: Vec<ItemChange> = items
        .loose_in(at)
        .map(|(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::Disposal,
        })
        .collect();
    items.apply(&swept).unwrap();
    s.litter(2);
    let now = s.sim.now();
    s.sim.place_loose_for_test("beer_empty", None, at, now);
    // Ein bis zwei Minuten und 5 s je Stück, dann nur noch die Suchzeit.
    for ticks in [(150, 270), (120, 240)] {
        let option = s.options(area, COLLECT);
        assert_eq!((option.blocked, option.ticks), (None, ticks));
        let Started { ends_at } = s.answer(area, COLLECT) else {
            panic!("nicht begonnen");
        };
        s.sim.run_until(ends_at + 1, true);
        assert_eq!(s.kinds(), [Finished]);
        assert_eq!(s.carried(), [0, 3]);
    }
    let items = s.sim.world().resource::<Items>();
    assert_eq!(items.in_object(bin()).count(), 0);
    assert_eq!(items.loose_in(at).count(), 0);
}
