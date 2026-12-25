//! Bestand, Lieferung, Backen und Laufkundschaft der Betriebe (Issue #51,
//! Entwurf 1.5, 3, 4) im Testviertel mit Bäckerei und Kiosk.

use super::*;
use crate::economy::BookingPurpose;
use crate::goods::{CarrySlot, GoodsError, ObjectInWorld};
use crate::objects::{InteractionContext, InteractionError};
use crate::test_support::{DISTRICT, KIOSK_UNIT, place, spawn_role_agent, without_cold};
use crate::world::SimWorld;
use city_core::ObjectId;
use std::path::Path;

const BAKERY_DISPLAY_1: ObjectId = ObjectId(11);
const BAKERY_DISPLAY_2: ObjectId = ObjectId(12);
const OVEN: ObjectId = ObjectId(13);
const BAKERY_COUNTER: ObjectId = ObjectId(14);
pub(super) const KIOSK_DISPLAY_1: ObjectId = ObjectId(21);
const KIOSK_DISPLAY_2: ObjectId = ObjectId(22);
pub(super) const KIOSK_COUNTER: ObjectId = ObjectId(23);

/// Testviertel mit der Bäckerei als Betrieb `bakery` und einem Kiosk als
/// Betrieb `kiosk`. Kein Nachfüllen beim Nehmen (#49-Platzhalter aus). Der
/// Imbiss kommt `snack_lead` Minuten nach der Bestellung.
pub(super) fn shop_registry(snack_lead: u16) -> Registry {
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
    assert!(district.contains("shop_kiosk") && district.contains("a: \"kiosk_floor\""));
    reg.load_district_str(&district).unwrap();
    without_cold(&mut reg);
    // Backen und Laufkundschaft schalten die Tests einzeln zu
    // ([`with_baking`], [`with_walk_in`]); der Content hat beides seit 8a.
    reg.balance.businesses.walk_in.clear();
    reg.balance.businesses.walk_in_drinks.clear();
    reg.interactions
        .get_mut(BAKE)
        .unwrap()
        .effects
        .retain(|e| !matches!(e, Effect::ProduceGoods { .. }));
    // Der Kiosk des Testviertels hat keinen Kühlschrank; Ware mit Pfand legen
    // die Tests selbst an (`deposit_tests::drinks_registry`).
    let goods = &reg.goods;
    let kiosk = reg.businesses.get_mut("kiosk").unwrap();
    kiosk
        .assortment
        .retain(|o| city_content::unit_deposit(goods, &o.good) == Money::ZERO);
    for offer in &mut kiosk.assortment {
        if offer.good == "snack" {
            offer.supply = Supply::Delivery {
                every_hours: 1,
                lead_minutes: snack_lead,
            };
        }
    }
    reg
}

/// Welt mit Wohnung, Bäckerei (zwei Auslagen, Ofen, Theke) und Kiosk (zwei
/// Auslagen mit `kiosk_displays`, Theke), Bäcker (Agent 1) und Verkäufer
/// (Agent 4); danach `populate_district` (Konten, Betriebe, Startbestand).
pub(super) fn shop_world_with(reg: &Registry, seed: u64, kiosk_displays: bool) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    let kiosk = place(&sim, "kiosk_floor");
    let mut objects = vec![
        (ObjectId(1), "bed", living),
        (ObjectId(2), "stove", living),
        (ObjectId(3), "faucet", living),
        (ObjectId(4), "toilet", bath),
        (BAKERY_DISPLAY_1, "bakery_display", bakery),
        (BAKERY_DISPLAY_2, "bakery_display", bakery),
        (OVEN, "bakery_oven", bakery),
        (BAKERY_COUNTER, "bakery_counter", bakery),
        (KIOSK_COUNTER, "kiosk_counter", kiosk),
    ];
    if kiosk_displays {
        objects.push((KIOSK_DISPLAY_1, "kiosk_display", kiosk));
        objects.push((KIOSK_DISPLAY_2, "kiosk_display", kiosk));
    }
    for (id, ty, at) in objects {
        sim.spawn_object(id, ty, at).unwrap();
    }
    spawn_role_agent(&mut sim, 1, "baker", Some(bakery), living);
    spawn_role_agent(&mut sim, 4, "shopkeeper", Some(kiosk), living);
    sim.populate_district(reg, "ai_test").unwrap();
    sim
}

fn shop_world(seed: u64) -> SimWorld {
    shop_world_with(&shop_registry(7), seed, true)
}

const BAKE: &str = "oven.bake";

/// `oven.bake` erzeugt Brot und Frühstück (Entwurf 2.3, O4), wie im Content.
fn with_baking(mut reg: Registry) -> Registry {
    let bake = reg.interactions.get_mut(BAKE).unwrap();
    bake.effects.push(Effect::ProduceGoods {
        good: "bread".into(),
        qty: 6,
    });
    bake.effects.push(Effect::ProduceGoods {
        good: "breakfast".into(),
        qty: 4,
    });
    reg.objects
        .get_mut("bakery_oven")
        .unwrap()
        .interactions
        .clone_from(&vec![BAKE.to_owned()]);
    reg
}

/// Laufkundschaft nach O2 (260 € bzw. 220 € je Öffnungstag, Abgang 30+15
/// bzw. 15+1+1 Stück), wie im Content.
fn with_walk_in(mut reg: Registry) -> Registry {
    let def = |cents: u32, units: &[(&str, u32)]| WalkInDef {
        daily_cents: cents,
        units: units.iter().map(|&(g, n)| (g.to_owned(), n)).collect(),
    };
    let walk_in = &mut reg.balance.businesses.walk_in;
    walk_in.insert(
        "bakery".into(),
        def(26_000, &[("bread", 30), ("breakfast", 15)]),
    );
    walk_in.insert(
        "kiosk".into(),
        def(22_000, &[("snack", 15), ("tools", 1), ("spare_parts", 1)]),
    );
    reg
}

fn walk_in_bookings(sim: &SimWorld) -> Vec<(AccountId, Money)> {
    sim.bookings()
        .iter()
        .filter_map(|b| match (&b.purpose, &b.to) {
            (BookingPurpose::WalkIn, Party::Account(to)) => {
                assert!(b.result.is_ok());
                assert_eq!(b.from, Party::OutsideWorld(FlowCategory::WalkInCustomers));
                Some((to.clone(), b.amount))
            }
            _ => None,
        })
        .collect()
}

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

fn object_entity(sim: &SimWorld, id: ObjectId) -> Entity {
    sim.world().resource::<crate::objects::ObjectIndex>().0[&id]
}

/// Startet `oven.bake` für den Agenten am Ofen `oven` mit fester Dauer.
fn start_bake(
    sim: &mut SimWorld,
    agent: AgentId,
    oven: ObjectId,
    ticks: u64,
) -> Result<SimTime, InteractionError> {
    let (agent, oven) = (entity(sim, agent), object_entity(sim, oven));
    sim.start_interaction_with_duration(
        agent,
        oven,
        BAKE,
        InteractionContext::npc(true, true),
        Some(ticks),
    )
}

fn ingredient_bookings(sim: &SimWorld) -> Vec<(AccountId, Money)> {
    sim.bookings()
        .iter()
        .filter_map(|b| match (&b.purpose, &b.from) {
            (BookingPurpose::Ingredients { interaction }, Party::Account(from)) => {
                assert_eq!(interaction, BAKE);
                assert!(b.result.is_ok());
                assert_eq!(b.to, Party::OutsideWorld(FlowCategory::Wholesale));
                Some((from.clone(), b.amount))
            }
            _ => None,
        })
        .collect()
}

fn bakery() -> AccountId {
    AccountId::business("ai_test", "shop_bakery")
}

pub(super) fn kiosk() -> AccountId {
    AccountId::business("ai_test", "shop_kiosk")
}

pub(super) fn stock(sim: &SimWorld, object: ObjectId, business: &AccountId, good: &str) -> u32 {
    display_stock(sim.world().resource::<Items>(), object, business, good)
}

pub(super) fn state<'a>(sim: &'a SimWorld, business: &AccountId) -> &'a BusinessState {
    &sim.world().resource::<Businesses>().by_account[business]
}

/// Verbraucht `qty` Stück `good` aus der Auslage `object` (Bestand senken,
/// ohne die Erhaltung zu verletzen).
pub(super) fn consume(sim: &mut SimWorld, object: ObjectId, good: &str, qty: u32) {
    let item = sim
        .world()
        .resource::<Items>()
        .in_object(object)
        .find(|(_, i)| i.good == good)
        .map(|(id, _)| id)
        .unwrap();
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Consume { item, qty }])
        .unwrap();
}

/// Erhaltung von Ware (je Warentyp) und Geld.
pub(super) fn assert_conserved(sim: &SimWorld) {
    let items = sim.world().resource::<Items>();
    for good in ["bread", "breakfast", "snack", "tools", "spare_parts"] {
        assert_eq!(items.conservation_gap(good), 0, "Ware {good}");
    }
    assert!(items.check_invariants());
    assert_eq!(
        sim.world().resource::<Ledger>().conservation_gap(),
        Money::ZERO
    );
}

pub(super) fn wholesale_bookings(sim: &SimWorld) -> Vec<(AccountId, String, u32, Money)> {
    sim.bookings()
        .iter()
        .filter_map(|b| match (&b.purpose, &b.from) {
            (BookingPurpose::Wholesale { good, qty }, Party::Account(from)) => {
                assert!(b.result.is_ok());
                Some((from.clone(), good.clone(), *qty, b.amount))
            }
            _ => None,
        })
        .collect()
}

fn purchase_price(sim: &SimWorld, good: &str) -> Money {
    sim.world().resource::<GoodsCatalog>().goods[good].purchase_price
}

#[test]
fn distribute_fills_smallest_stock_first() {
    let a = ObjectId(1);
    let b = ObjectId(2);
    assert_eq!(distribute(&[(a, 0), (b, 0)], 3), vec![(a, 2), (b, 1)]);
    assert_eq!(distribute(&[(a, 2), (b, 3)], 15), vec![(a, 8), (b, 7)]);
    assert_eq!(distribute(&[(a, 9), (b, 0)], 4), vec![(b, 4)]);
    assert!(distribute(&[], 4).is_empty());
    assert!(distribute(&[(a, 0)], 0).is_empty());
}

#[test]
fn shortfall_counts_displays_unpaid_and_pending() {
    let business = kiosk();
    let household = AccountId::Household(city_core::HouseholdId(1));
    let mut items = Items::default();
    let create = |qty, owner: &AccountId, status, at| ItemChange::Create {
        good: "snack".into(),
        qty,
        owner: Some(owner.clone()),
        status,
        at,
        reason: CreateReason::Initial,
    };
    let display = ItemLocation::InObject {
        object: KIOSK_DISPLAY_1,
    };
    let bag = ItemLocation::Carried {
        agent: AgentId(2),
        slot: CarrySlot::Bag,
    };
    items
        .apply(&[
            create(10, &business, ItemStatus::Owned, display),
            create(
                2,
                &business,
                ItemStatus::Unpaid {
                    display: KIOSK_DISPLAY_1,
                },
                bag,
            ),
            // Bezahlte Ware gehört dem Haushalt und zählt nicht.
            create(4, &household, ItemStatus::Owned, bag),
        ])
        .unwrap();
    assert_eq!(
        business_shortfall(&items, &business, &[], "snack", 20, 0),
        8
    );
    assert_eq!(
        business_shortfall(&items, &business, &[], "snack", 20, 5),
        3
    );
    assert_eq!(
        business_shortfall(&items, &business, &[], "snack", 10, 5),
        0
    );
    assert_eq!(
        business_shortfall(&items, &business, &[], "bread", 20, 0),
        20
    );
    // Was in einem Pfandautomaten liegt, ist kein Bestand (Issue #79).
    let machine = ObjectId(31);
    let inside = ItemLocation::InObject { object: machine };
    items
        .apply(&[create(6, &business, ItemStatus::Owned, inside)])
        .unwrap();
    assert_eq!(
        business_shortfall(&items, &business, &[machine], "snack", 20, 0),
        8
    );
}

#[test]
fn initial_stock_fills_displays_to_target() {
    let sim = shop_world(3);
    let b = bakery();
    let k = kiosk();
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 15);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "bread"), 15);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "breakfast"), 10);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "breakfast"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "snack"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "tools"), 2);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "tools"), 1);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "spare_parts"), 3);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "spare_parts"), 2);
    // Issue #52: Zutaten im Kiosk-Sortiment; Issue #105: Ziel 160 statt 80.
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "groceries"), 80);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "groceries"), 80);
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(created[&("bread".to_owned(), CreateReason::Initial)], 30);
    assert_eq!(created[&("snack".to_owned(), CreateReason::Initial)], 20);
    assert_eq!(
        created[&("groceries".to_owned(), CreateReason::Initial)],
        160
    );
    assert_eq!(created.len(), 6);
    // Ohne Buchung: Startbestand gehört zum Startvermögen.
    assert!(wholesale_bookings(&sim).is_empty());
    assert_conserved(&sim);
}

#[test]
fn copy_of_district_gets_own_stock() {
    let mut reg = shop_registry(7);
    reg.copy_district("ai_test", 2).unwrap();
    let mut sim = SimWorld::new(4, &reg);
    let display_a = reg.place_id("ai_test", "bakery_floor").unwrap();
    let display_b = reg.place_id("ai_test_2", "bakery_floor").unwrap();
    sim.spawn_object(ObjectId(1), "bakery_display", display_a)
        .unwrap();
    sim.spawn_object(ObjectId(2), "bakery_display", display_b)
        .unwrap();
    sim.populate_district(&reg, "ai_test").unwrap();
    sim.populate_district(&reg, "ai_test_2").unwrap();
    let a = bakery();
    let b = AccountId::business("ai_test_2", "shop_bakery");
    assert_eq!(stock(&sim, ObjectId(1), &a, "bread"), 30);
    assert_eq!(stock(&sim, ObjectId(2), &b, "bread"), 30);
    assert_eq!(stock(&sim, ObjectId(1), &b, "bread"), 0);
    assert_conserved(&sim);
}

#[test]
fn deliveries_fill_to_target_and_book_wholesale() {
    let reg = shop_registry(90);
    let mut sim = shop_world_with(&reg, 5, true);
    let k = kiosk();
    assert_eq!(sim.now(), SimTime::ZERO);
    // Bestand auf 5 senken: 2 und 3 in den Auslagen.
    consume(&mut sim, KIOSK_DISPLAY_1, "snack", 8);
    consume(&mut sim, KIOSK_DISPLAY_2, "snack", 7);
    let outflow = sim
        .world()
        .resource::<Ledger>()
        .outflow(FlowCategory::Wholesale);
    // 00:00 ist volle Stunde: eine Bestellung über 15, Ankunft 01:30.
    sim.run_until(SimTime::at(0, 0, 1), true);
    let pending: Vec<_> = sim
        .world()
        .resource::<Businesses>()
        .pending
        .iter()
        .cloned()
        .collect();
    assert_eq!(
        pending,
        vec![PendingDelivery {
            due: SimTime::at(0, 1, 30),
            business: k.clone(),
            good: "snack".into(),
            qty: 15,
            ordered_at: SimTime::ZERO,
        }]
    );
    assert_eq!(
        sim.world().resource::<BusinessSchedule>().next,
        Some(SimTime::at(0, 1, 30))
    );
    // In der Lieferzeit keine zweite Bestellung (volle Stunde 01:00).
    sim.run_until(SimTime::at(0, 1, 29), true);
    assert_eq!(sim.world().resource::<Businesses>().pending.len(), 1);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 2);
    sim.run_until(SimTime::at(0, 1, 31), true);
    assert!(sim.world().resource::<Businesses>().pending.is_empty());
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "snack"), 10);
    let cost = Money::from_cents(purchase_price(&sim, "snack").cents() * 15);
    assert_eq!(
        wholesale_bookings(&sim),
        vec![(k.clone(), "snack".to_owned(), 15, cost)]
    );
    assert_eq!(
        sim.world()
            .resource::<Ledger>()
            .outflow(FlowCategory::Wholesale),
        outflow + cost
    );
    let c = &state(&sim, &k).counters;
    assert_eq!(c.deliveries, 1);
    assert_eq!(c.delivered["snack"], 15);
    assert_eq!(c.purchase_cost, cost);
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(created[&("snack".to_owned(), CreateReason::Delivery)], 15);
    assert_conserved(&sim);
}

#[test]
fn no_display_no_order() {
    let reg = shop_registry(7);
    let mut sim = shop_world_with(&reg, 6, false);
    let k = kiosk();
    assert_eq!(
        business_shortfall(sim.world().resource::<Items>(), &k, &[], "snack", 20, 0),
        20
    );
    sim.run_until(SimTime::at(1, 2, 0), true);
    let businesses = sim.world().resource::<Businesses>();
    assert!(businesses.pending.is_empty());
    assert_eq!(businesses.by_account[&k].counters.deliveries, 0);
    assert!(wholesale_bookings(&sim).is_empty());
}

#[test]
fn sold_out_minutes_count_only_while_open() {
    let mut sim = shop_world(8);
    let k = kiosk();
    sim.world_mut()
        .resource_mut::<Businesses>()
        .suspend_deliveries_for_test(&k, "snack", true);
    // Montag 10:00: der Kiosk hat ein offenes Fenster (Dienst 08–18).
    let start = SimTime::at(0, 10, 0);
    sim.run_until(start, true);
    let before = state(&sim, &k).clone();
    assert!(before.counters.open_minutes > 0);
    assert!(before.counters.sold_out_minutes.is_empty());
    consume(&mut sim, KIOSK_DISPLAY_1, "snack", 10);
    consume(&mut sim, KIOSK_DISPLAY_2, "snack", 10);
    sim.run_until(start + 30 * SimTime::TICKS_PER_MINUTE, true);
    let after = state(&sim, &k);
    assert_eq!(after.counters.sold_out_minutes["snack"], 30);
    assert_eq!(
        after.counters.open_minutes,
        before.counters.open_minutes + 30
    );
    assert_eq!(after.days[&0].open_minutes, after.counters.open_minutes);
    // Lieferausfall: keine Bestellung zur vollen Stunde.
    sim.run_until(SimTime::at(0, 11, 1), true);
    assert!(sim.world().resource::<Businesses>().pending.is_empty());
    // Nach Ladenschluss wächst nichts mehr.
    sim.run_until(SimTime::at(0, 19, 0), true);
    let evening = state(&sim, &k).counters.clone();
    sim.run_until(SimTime::at(0, 22, 0), true);
    assert_eq!(
        state(&sim, &k).counters.sold_out_minutes,
        evening.sold_out_minutes
    );
    assert_eq!(state(&sim, &k).counters.open_minutes, evening.open_minutes);
    // Wieder aufgenommen: die nächste Lieferung füllt bis zum Ziel.
    sim.world_mut()
        .resource_mut::<Businesses>()
        .suspend_deliveries_for_test(&k, "snack", false);
    sim.run_until(SimTime::at(0, 23, 10), true);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "snack"), 10);
    assert_conserved(&sim);
}

/// Voller Lauf und Ereignissprung mit Lieferungen außerhalb des
/// 5-Minuten-Rasters (Ankunft 7 Minuten nach der Bestellung) und Backen.
#[test]
fn fast_path_matches_full_run_with_deliveries() {
    let reg = with_walk_in(with_baking(shop_registry(7)));
    let run = |fast: bool| {
        let mut sim = shop_world_with(&reg, 13, true);
        sim.run_until(SimTime::at(0, 10, 3), fast);
        consume(&mut sim, KIOSK_DISPLAY_1, "snack", 9);
        consume(&mut sim, KIOSK_DISPLAY_2, "snack", 6);
        consume(&mut sim, BAKERY_DISPLAY_2, "bread", 8);
        sim.run_until(SimTime::at(1, 12, 0), fast);
        let businesses = sim.world().resource::<Businesses>().clone();
        let schedule = *sim.world().resource::<BusinessSchedule>();
        let now = sim.now();
        refresh_derived(sim.world_mut(), now);
        assert_eq!(*sim.world().resource::<BusinessSchedule>(), schedule);
        assert_conserved(&sim);
        let first = sim
            .bookings()
            .iter()
            .find(|b| matches!(b.purpose, BookingPurpose::Wholesale { .. }))
            .map(|b| b.at);
        let walk_ins = walk_in_bookings(&sim);
        (
            sim.state_hash(),
            businesses,
            wholesale_bookings(&sim),
            first,
            walk_ins,
        )
    };
    let full = run(false);
    let fast = run(true);
    assert_eq!(full.1, fast.1);
    assert_eq!(full.2, fast.2);
    assert_eq!(full.4, fast.4);
    assert_eq!(full.0, fast.0);
    // Laufkundschaft am Montag 23:00 für beide Betriebe; der Kiosk bestellt
    // danach um 00:00 nach.
    assert_eq!(full.4.len(), 2);
    assert!(
        full.2
            .iter()
            .any(|(_, good, _, _)| good == "tools" || good == "spare_parts")
    );
    let c = &full.1.by_account[&kiosk()].counters;
    assert!(c.deliveries >= 1);
    // Gebacken: 8 Brot am Montag, nach dem Abgang um 23:00 am Dienstag mehr.
    let baked = &full.1.by_account[&bakery()].counters.produced;
    assert!(baked.get("bread").is_some_and(|&n| n > 8), "{baked:?}");
    assert!(baked.contains_key("breakfast"), "{baked:?}");
    assert_eq!(full.2[0].1, "snack");
    assert_eq!(full.2[0].2, 15);
    // Bestellt um 11:00, geliefert genau 7 Minuten später (Term im Fahrplan).
    assert_eq!(full.3, Some(SimTime::at(0, 11, 7)));
}

#[test]
fn state_hash_covers_stock_and_orders() {
    let mut sim = shop_world(9);
    let base = sim.state_hash();
    let order = PendingDelivery {
        due: SimTime::at(0, 1, 0),
        business: kiosk(),
        good: "snack".into(),
        qty: 3,
        ordered_at: SimTime::ZERO,
    };
    type Mutation = Box<dyn Fn(&mut Businesses)>;
    let mutations: Vec<Mutation> = vec![
        Box::new(|b| {
            b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .days
                .get_mut(&0)
                .unwrap()
                .open_minutes += 5
        }),
        Box::new(|b| {
            *b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .counters
                .delivered
                .entry("snack".into())
                .or_default() += 1
        }),
        Box::new(|b| b.by_account.get_mut(&kiosk()).unwrap().counters.deliveries += 1),
        Box::new(|b| {
            b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .counters
                .produced
                .insert("snack".into(), 1);
        }),
        Box::new(|b| {
            b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .counters
                .purchase_cost += Money::from_cents(1)
        }),
        Box::new(|b| {
            *b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .counters
                .sold_out_minutes
                .entry("snack".into())
                .or_default() += 5
        }),
        Box::new(|b| {
            b.by_account
                .get_mut(&kiosk())
                .unwrap()
                .counters
                .open_minutes += 5
        }),
        Box::new(move |b| {
            b.pending.insert(order.clone());
        }),
        Box::new(|b| {
            b.pending.insert(PendingDelivery {
                due: SimTime::at(0, 1, 0),
                business: kiosk(),
                good: "snack".into(),
                qty: 4,
                ordered_at: SimTime::ZERO,
            });
        }),
        Box::new(|b| b.suspend_deliveries_for_test(&kiosk(), "snack", true)),
    ];
    let mut seen = BTreeSet::new();
    for mutate in mutations {
        let saved = sim.world().resource::<Businesses>().clone();
        mutate(&mut sim.world_mut().resource_mut::<Businesses>());
        let hash = sim.state_hash();
        assert_ne!(hash, base);
        assert!(seen.insert(hash));
        sim.world_mut().insert_resource(saved);
        assert_eq!(sim.state_hash(), base);
    }
}

#[test]
fn bake_produces_up_to_shortfall_and_books_ingredients() {
    let reg = with_baking(shop_registry(7));
    let mut sim = shop_world_with(&reg, 15, true);
    let b = bakery();
    // Voller Bestand: Backen ist nicht startbar.
    assert_eq!(
        start_bake(&mut sim, AgentId(1), OVEN, 10),
        Err(InteractionError::Goods(GoodsError::StockFull {
            good: "bread".into()
        }))
    );
    // Fehlbestand 4 Brot (Ziel 30): es entstehen 4, nicht 6; kein Frühstück.
    consume(&mut sim, BAKERY_DISPLAY_1, "bread", 4);
    let wholesale = sim
        .world()
        .resource::<Ledger>()
        .outflow(FlowCategory::Wholesale);
    start_bake(&mut sim, AgentId(1), OVEN, 10).unwrap();
    sim.run_until(SimTime::from_ticks(20), false);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 15);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "bread"), 15);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "breakfast"), 10);
    let cost = Money::from_cents(purchase_price(&sim, "bread").cents() * 4);
    assert_eq!(ingredient_bookings(&sim), vec![(b.clone(), cost)]);
    assert_eq!(
        sim.world()
            .resource::<Ledger>()
            .outflow(FlowCategory::Wholesale),
        wholesale + cost
    );
    let c = &state(&sim, &b).counters;
    assert_eq!(c.produced["bread"], 4);
    assert!(!c.produced.contains_key("breakfast"));
    assert_eq!(c.purchase_cost, cost);
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(created[&("bread".to_owned(), CreateReason::Produced)], 4);
    assert!(wholesale_bookings(&sim).is_empty());
    assert_conserved(&sim);
}

#[test]
fn bake_counts_unpaid_goods_and_respects_both_goods() {
    let reg = with_baking(shop_registry(7));
    let mut sim = shop_world_with(&reg, 16, true);
    let b = bakery();
    consume(&mut sim, BAKERY_DISPLAY_1, "bread", 10);
    consume(&mut sim, BAKERY_DISPLAY_2, "breakfast", 1);
    // Eine Kundin trägt 3 Brot unbezahlt (aus den 20 in den Auslagen).
    let item = sim
        .world()
        .resource::<Items>()
        .in_object(BAKERY_DISPLAY_2)
        .find(|(_, i)| i.good == "bread")
        .map(|(id, _)| id)
        .unwrap();
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Move {
            item,
            qty: 3,
            to: ItemLocation::Carried {
                agent: AgentId(4),
                slot: CarrySlot::Bag,
            },
            owner: Some(b.clone()),
            status: ItemStatus::Unpaid {
                display: BAKERY_DISPLAY_2,
            },
        }])
        .unwrap();
    let world = sim.world();
    let bake = &world.resource::<ObjectCatalog>().interactions[BAKE];
    let view = ObjectInWorld::of(world, object_entity(&sim, OVEN), bake).unwrap();
    let production = view.production.as_ref().unwrap();
    assert_eq!(production.business, b);
    // Unbezahlt Getragenes gehört noch dem Betrieb: Fehlbestand 10, nicht 13.
    assert_eq!(production.shortfall["bread"], 10);
    assert_eq!(production.shortfall["breakfast"], 1);
    assert_eq!(
        production.displays["bread"],
        vec![(BAKERY_DISPLAY_1, 5), (BAKERY_DISPLAY_2, 12)]
    );
    // Plan: 6 Brot (Menge des Effekts) in die leerere Auslage, 1 Frühstück.
    let actor = crate::goods::ActorInWorld::of(world, entity(&sim, AgentId(1)), &[]).unwrap();
    let plan = crate::goods::plan_effects(
        bake,
        &actor.view(),
        &view.view(),
        world.resource::<GoodsCatalog>(),
    )
    .unwrap();
    assert!(plan.produce_requested);
    assert_eq!(plan.produced["bread"], 6);
    assert_eq!(plan.produced["breakfast"], 1);
    assert_eq!(plan.producer, Some(b.clone()));
    assert_eq!(
        plan.production_cost,
        Money::from_cents(
            purchase_price(&sim, "bread").cents() * 6 + purchase_price(&sim, "breakfast").cents()
        )
    );
    assert!(crate::goods::production_blocked(bake, &view.view(), &plan).is_ok());
    // Ohne Produktionssicht (kein Betrieb) wirkt der Effekt nicht und
    // blockiert nicht.
    let mut plain = view.view();
    plain.production = None;
    let plan = crate::goods::plan_effects(
        bake,
        &actor.view(),
        &plain,
        world.resource::<GoodsCatalog>(),
    )
    .unwrap();
    assert!(plan.produce_requested && plan.produced.is_empty() && plan.changes.is_empty());
    assert!(crate::goods::production_blocked(bake, &plain, &plan).is_ok());
}

#[test]
fn second_baker_finishes_without_goods_or_booking() {
    let reg = with_baking(shop_registry(7));
    let mut sim = shop_world_with(&reg, 17, true);
    let bakery_floor = place(&sim, "bakery_floor");
    let living = place(&sim, "apt_1_living");
    let oven_2 = ObjectId(15);
    sim.spawn_object(oven_2, "bakery_oven", bakery_floor)
        .unwrap();
    spawn_role_agent(&mut sim, 5, "baker", Some(bakery_floor), living);
    consume(&mut sim, BAKERY_DISPLAY_1, "bread", 3);
    // Beide sehen beim Start Fehlbestand.
    start_bake(&mut sim, AgentId(1), OVEN, 10).unwrap();
    start_bake(&mut sim, AgentId(5), oven_2, 12).unwrap();
    let second = entity(&sim, AgentId(5));
    sim.world_mut()
        .entity_mut(second)
        .insert(crate::ai::DecisionLog::default());
    // Bis nach dem Abschluss des zweiten (Tick 12), vor seiner Neuwahl.
    sim.run_until(SimTime::from_ticks(13), false);
    let b = bakery();
    assert_eq!(state(&sim, &b).counters.produced["bread"], 3);
    assert_eq!(ingredient_bookings(&sim).len(), 1);
    // Der zweite schließt regulär ab (kein `ContractFailed`, kein Malus):
    // Ein gescheiterter Abschluss setzte den Auslöser „Task abgebrochen“.
    assert_eq!(
        sim.world()
            .get::<crate::ai::DecisionLog>(second)
            .unwrap()
            .next_trigger,
        crate::ai::DecisionTrigger::TaskEnded
    );
    sim.run_until(SimTime::from_ticks(30), false);
    let events = sim.drain_task_events();
    assert!(crate::test_support::aborted(&events).is_none());
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 15);
    assert_conserved(&sim);
}

#[test]
fn cancelled_bake_produces_nothing() {
    let reg = with_baking(shop_registry(7));
    let mut sim = shop_world_with(&reg, 18, true);
    consume(&mut sim, BAKERY_DISPLAY_1, "bread", 5);
    start_bake(&mut sim, AgentId(1), OVEN, 20).unwrap();
    sim.run_until(SimTime::from_ticks(5), false);
    let baker = entity(&sim, AgentId(1));
    crate::objects::cancel_interaction(sim.world_mut(), AgentId(1), baker);
    sim.run_until(SimTime::from_ticks(40), false);
    let b = bakery();
    assert!(state(&sim, &b).counters.produced.is_empty());
    assert!(ingredient_bookings(&sim).is_empty());
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 10);
    assert_conserved(&sim);
}

#[test]
fn bake_without_purchase_price_books_nothing() {
    let mut reg = with_baking(shop_registry(7));
    reg.goods.get_mut("bread").unwrap().purchase_price = Money::ZERO;
    let mut sim = shop_world_with(&reg, 19, true);
    consume(&mut sim, BAKERY_DISPLAY_2, "bread", 2);
    start_bake(&mut sim, AgentId(1), OVEN, 10).unwrap();
    sim.run_until(SimTime::from_ticks(20), false);
    let b = bakery();
    assert_eq!(state(&sim, &b).counters.produced["bread"], 2);
    assert_eq!(state(&sim, &b).counters.purchase_cost, Money::ZERO);
    assert!(ingredient_bookings(&sim).is_empty());
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "bread"), 15);
    assert_conserved(&sim);
}

#[test]
fn oven_is_implicit_candidate_only_with_shortfall() {
    let reg = with_baking(shop_registry(7));
    let mut sim = shop_world_with(&reg, 20, true);
    // Montag 06:00: der Bäcker hat Dienst und steht im Laden.
    sim.run_until(SimTime::at(0, 6, 0), true);
    let bakery_floor = place(&sim, "bakery_floor");
    let known = crate::test_support::home_known(&sim);
    let baker = entity(&sim, AgentId(1));
    // Untätig im Laden (die Bewertung läuft nur ohne Task und Interaktion).
    crate::objects::cancel_interaction(sim.world_mut(), AgentId(1), baker);
    sim.world_mut()
        .entity_mut(baker)
        .remove::<crate::execution::CurrentTask>();
    sim.place_agent(baker, bakery_floor, known);
    let bakes = |sim: &SimWorld| {
        crate::ai::candidates_for_test(sim.world(), AgentId(1))
            .iter()
            .any(|c| c.interaction_id == BAKE)
    };
    assert!(!bakes(&sim), "voller Bestand: kein Backen");
    consume(&mut sim, BAKERY_DISPLAY_1, "breakfast", 2);
    assert!(bakes(&sim), "Fehlbestand: Backen ist Kandidat");
    let bake = &sim.world().resource::<ObjectCatalog>().interactions[BAKE];
    assert!(!crate::goods::moves_goods(bake));
}

#[test]
fn walk_in_books_and_departs_on_open_days() {
    let reg = with_walk_in(shop_registry(7));
    let mut sim = shop_world_with(&reg, 22, true);
    let (b, k) = (bakery(), kiosk());
    let start = SimTime::at(0, 23, 0);
    sim.run_until(start, true);
    let money = sim.world().resource::<Ledger>().clone();
    assert!(walk_in_bookings(&sim).is_empty());
    assert!(!state(&sim, &b).days[&0].walk_in_done);
    sim.run_until(start + 1, true);
    assert_eq!(
        walk_in_bookings(&sim),
        vec![
            (b.clone(), Money::from_cents(26_000)),
            (k.clone(), Money::from_cents(22_000)),
        ]
    );
    let ledger = sim.world().resource::<Ledger>();
    assert_eq!(
        ledger.balance(&b).unwrap(),
        money.balance(&b).unwrap() + Money::from_cents(26_000)
    );
    assert_eq!(
        ledger.inflow(FlowCategory::WalkInCustomers),
        money.inflow(FlowCategory::WalkInCustomers) + Money::from_cents(48_000)
    );
    // Brot ganz fort (ganze Posten), Frühstück aus der volleren Auslage
    // zuerst (Gleichstand: kleinste ObjectId).
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 0);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "bread"), 0);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "breakfast"), 2);
    assert_eq!(stock(&sim, BAKERY_DISPLAY_2, &b, "breakfast"), 3);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 2);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "snack"), 3);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "tools"), 1);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "tools"), 1);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "spare_parts"), 2);
    let departed = &sim.world().resource::<Items>().counters().departed;
    let walk = |g: &str| departed[&(g.to_owned(), crate::goods::DepartReason::WalkIn)];
    assert_eq!(walk("bread"), 30);
    assert_eq!(walk("breakfast"), 15);
    assert_eq!(walk("snack"), 15);
    assert_eq!(walk("tools"), 1);
    let c = &state(&sim, &b).counters;
    assert_eq!(c.walk_in_units["bread"], 30);
    assert_eq!(c.walk_in_units["breakfast"], 15);
    assert_eq!(c.walk_in_revenue, Money::from_cents(26_000));
    assert!(state(&sim, &b).days[&0].walk_in_done);
    assert_conserved(&sim);
    // Ein Neubau nach 23:00 (neuer Bäcker) behält den Merker; keine zweite
    // Buchung.
    let bakery_floor = place(&sim, "bakery_floor");
    let living = place(&sim, "apt_1_living");
    spawn_role_agent(&mut sim, 9, "baker", Some(bakery_floor), living);
    assert!(state(&sim, &b).days[&0].walk_in_done);
    sim.run_until(SimTime::at(1, 0, 30), true);
    assert_eq!(walk_in_bookings(&sim).len(), 2);
    // Der Kiosk bestellt um 00:00 nach, die Lieferung kommt 00:07.
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "snack"), 10);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_2, &k, "snack"), 10);
    assert_conserved(&sim);
}

#[test]
fn walk_in_skips_days_without_window() {
    let reg = with_walk_in(shop_registry(7));
    let mut sim = shop_world_with(&reg, 23, true);
    // Ohne Bäcker hat die Bäckerei heute kein Fenster.
    assert!(sim.despawn_agent(AgentId(1)));
    let (b, k) = (bakery(), kiosk());
    sim.run_until(SimTime::at(0, 23, 1), true);
    assert_eq!(state(&sim, &b).days[&0].open_minutes, 0);
    assert_eq!(
        walk_in_bookings(&sim),
        vec![(k.clone(), Money::from_cents(22_000))]
    );
    assert_eq!(stock(&sim, BAKERY_DISPLAY_1, &b, "bread"), 15);
    assert!(state(&sim, &b).counters.walk_in_units.is_empty());
    assert!(!state(&sim, &b).days[&0].walk_in_done);
    assert_conserved(&sim);
}

#[test]
fn walk_in_on_sunday_books_nothing() {
    let reg = with_walk_in(shop_registry(7));
    let mut sim = shop_world_with(&reg, 24, true);
    // Sonntag (Tag 6): beide Läden laut Öffnungszeiten zu.
    sim.run_until(SimTime::at(6, 22, 0), true);
    let before = walk_in_bookings(&sim).len();
    assert_eq!(before, 12);
    sim.run_until(SimTime::at(6, 23, 1), true);
    assert_eq!(walk_in_bookings(&sim).len(), before);
    assert_eq!(state(&sim, &bakery()).days[&6].open_minutes, 0);
    assert_conserved(&sim);
}

#[test]
fn state_hash_covers_walk_in() {
    let mut sim = shop_world(25);
    let base = sim.state_hash();
    type Mutation = fn(&mut BusinessState);
    let mutations: [Mutation; 3] = [
        |s| s.days.get_mut(&0).unwrap().walk_in_done = true,
        |s| {
            s.counters.walk_in_units.insert("bread".into(), 1);
        },
        |s| s.counters.walk_in_revenue += Money::from_cents(1),
    ];
    for mutate in mutations {
        let saved = sim.world().resource::<Businesses>().clone();
        mutate(
            sim.world_mut()
                .resource_mut::<Businesses>()
                .by_account
                .get_mut(&bakery())
                .unwrap(),
        );
        assert_ne!(sim.state_hash(), base);
        sim.world_mut().insert_resource(saved);
        assert_eq!(sim.state_hash(), base);
    }
}
