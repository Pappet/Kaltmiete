//! Bestand, Lieferung, Backen und Laufkundschaft der Betriebe (Issue #51,
//! Entwurf 1.5, 3, 4) im Testviertel mit Bäckerei und Kiosk.

use super::*;
use crate::economy::BookingPurpose;
use crate::goods::CarrySlot;
use crate::test_support::{DISTRICT, place, spawn_role_agent};
use crate::world::SimWorld;
use city_core::ObjectId;
use std::path::Path;

const BAKERY_DISPLAY_1: ObjectId = ObjectId(11);
const BAKERY_DISPLAY_2: ObjectId = ObjectId(12);
const OVEN: ObjectId = ObjectId(13);
const BAKERY_COUNTER: ObjectId = ObjectId(14);
const KIOSK_DISPLAY_1: ObjectId = ObjectId(21);
const KIOSK_DISPLAY_2: ObjectId = ObjectId(22);
const KIOSK_COUNTER: ObjectId = ObjectId(23);

/// Kiosk als zweite Ladeneinheit des Testviertels (Mo–Sa 08:00–18:00),
/// unterhalb der Straße.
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

/// Testviertel mit der Bäckerei als Betrieb `bakery` und einem Kiosk als
/// Betrieb `kiosk`. Kein Nachfüllen beim Nehmen (#49-Platzhalter aus). Der
/// Imbiss kommt `snack_lead` Minuten nach der Bestellung.
fn shop_registry(snack_lead: u16) -> Registry {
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
    reg.balance.goods.restock_on_demand = false;
    let kiosk = reg.businesses.get_mut("kiosk").unwrap();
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
fn shop_world_with(reg: &Registry, seed: u64, kiosk_displays: bool) -> SimWorld {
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

fn bakery() -> AccountId {
    AccountId::business("ai_test", "shop_bakery")
}

fn kiosk() -> AccountId {
    AccountId::business("ai_test", "shop_kiosk")
}

fn stock(sim: &SimWorld, object: ObjectId, business: &AccountId, good: &str) -> u32 {
    display_stock(sim.world().resource::<Items>(), object, business, good)
}

fn state<'a>(sim: &'a SimWorld, business: &AccountId) -> &'a BusinessState {
    &sim.world().resource::<Businesses>().by_account[business]
}

/// Verbraucht `qty` Stück `good` aus der Auslage `object` (Bestand senken,
/// ohne die Erhaltung zu verletzen).
fn consume(sim: &mut SimWorld, object: ObjectId, good: &str, qty: u32) {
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
fn assert_conserved(sim: &SimWorld) {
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

fn wholesale_bookings(sim: &SimWorld) -> Vec<(AccountId, String, u32, Money)> {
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
    assert_eq!(business_shortfall(&items, &business, "snack", 20, 0), 8);
    assert_eq!(business_shortfall(&items, &business, "snack", 20, 5), 3);
    assert_eq!(business_shortfall(&items, &business, "snack", 10, 5), 0);
    assert_eq!(business_shortfall(&items, &business, "bread", 20, 0), 20);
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
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(created[&("bread".to_owned(), CreateReason::Initial)], 30);
    assert_eq!(created[&("snack".to_owned(), CreateReason::Initial)], 20);
    assert_eq!(created.len(), 5);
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
        business_shortfall(sim.world().resource::<Items>(), &k, "snack", 20, 0),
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
/// 5-Minuten-Rasters (Ankunft 7 Minuten nach der Bestellung).
#[test]
fn fast_path_matches_full_run_with_deliveries() {
    let run = |fast: bool| {
        let mut sim = shop_world(13);
        sim.run_until(SimTime::at(0, 10, 3), fast);
        consume(&mut sim, KIOSK_DISPLAY_1, "snack", 9);
        consume(&mut sim, KIOSK_DISPLAY_2, "snack", 6);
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
        (
            sim.state_hash(),
            businesses,
            wholesale_bookings(&sim),
            first,
        )
    };
    let full = run(false);
    let fast = run(true);
    assert_eq!(full.1, fast.1);
    assert_eq!(full.2, fast.2);
    assert_eq!(full.0, fast.0);
    let c = &full.1.by_account[&kiosk()].counters;
    assert!(c.deliveries >= 1);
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
