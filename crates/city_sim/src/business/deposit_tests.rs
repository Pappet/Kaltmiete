//! Pfand an Startbestand und Lieferung (Issue #79) im Testviertel der
//! Bestandstests. Das Wasser steht dort im Sortiment des Kiosks.

use super::stock_tests::{
    KIOSK_DISPLAY_1, assert_conserved, consume, kiosk, shop_registry, shop_world_with, state,
    stock, wholesale_bookings,
};
use super::*;
use crate::economy::{Booking, BookingPurpose};
use crate::world::SimWorld;
use city_content::OfferDef;

const TARGET: u32 = 12;
/// Pfand einer Wasserflasche.
pub(super) const DEPOSIT: Money = Money::from_cents(25);

/// Der Kiosk führt Wasser: am Regal zu nehmen, stündlich geliefert.
pub(super) fn drinks_registry() -> Registry {
    let mut reg = shop_registry(7);
    let mut take = reg.interactions["goods.take_snack"].clone();
    take.id = "test.take_water".into();
    take.effects = vec![Effect::TakeGoods("water".into())];
    let display = reg.objects.get_mut("kiosk_display").unwrap();
    display.interactions.push(take.id.clone());
    reg.insert_interaction(take).unwrap();
    let kiosk = reg.businesses.get_mut("kiosk").unwrap();
    kiosk.assortment.push(OfferDef {
        good: "water".into(),
        target: TARGET,
        supply: Supply::Delivery {
            every_hours: 1,
            lead_minutes: 7,
        },
    });
    reg
}

fn drinks_world(seed: u64) -> SimWorld {
    shop_world_with(&drinks_registry(), seed, true)
}

/// Buchungen mit der Außenwelt der Kategorie Pfand.
pub(super) fn deposit_bookings(sim: &SimWorld) -> Vec<Booking> {
    let outside = Party::OutsideWorld(FlowCategory::Deposit);
    sim.bookings()
        .iter()
        .filter(|b| b.from == outside || b.to == outside)
        .cloned()
        .collect()
}

/// Der Startbestand ist gedeckt, ohne dass Geld fließt.
#[test]
fn initial_stock_counts_its_deposit_without_booking() {
    let sim = drinks_world(1);
    let want = DepositCounters {
        initial: DEPOSIT.times(TARGET),
        ..DepositCounters::default()
    };
    assert_eq!(state(&sim, &kiosk()).counters.deposit, want);
    assert_eq!(deposit_bookings(&sim), []);
    // Ware ohne Pfand zählt nicht.
    let bakery = AccountId::business("ai_test", "shop_bakery");
    let other = &state(&sim, &bakery).counters.deposit;
    assert_eq!(*other, DepositCounters::default());
}

/// Eine Lieferung bucht Einkaufspreis und Pfand getrennt; Pfand ist kein
/// Wareneinkauf.
#[test]
fn delivery_books_the_deposit_separately() {
    let mut sim = drinks_world(2);
    let k = kiosk();
    consume(&mut sim, KIOSK_DISPLAY_1, "water", 5);
    consume(&mut sim, KIOSK_DISPLAY_1, "snack", 2);
    let before = sim.ledger().balance(&k).unwrap();
    // Bestellt um 00:00, da um 00:07.
    sim.run_until(SimTime::at(0, 0, 8), true);
    assert_eq!(stock(&sim, KIOSK_DISPLAY_1, &k, "water"), 6);
    let deposit = DEPOSIT.times(5);
    let booked = deposit_bookings(&sim);
    assert_eq!(booked.len(), 1, "{booked:?}");
    let want = Booking {
        at: SimTime::at(0, 0, 7),
        from: Party::Account(k.clone()),
        to: Party::OutsideWorld(FlowCategory::Deposit),
        amount: deposit,
        purpose: BookingPurpose::DepositDelivery {
            good: "water".into(),
            qty: 5,
        },
        result: Ok(()),
    };
    assert_eq!(booked[0], want);
    let bought: Money = wholesale_bookings(&sim).iter().map(|b| b.3).sum();
    assert_eq!(bought, Money::from_cents(5 * 35 + 2 * 110));
    let c = &state(&sim, &k).counters;
    assert_eq!((c.purchase_cost, c.deposit.paid), (bought, deposit));
    assert_eq!(c.deliveries, 2);
    let after = sim.ledger().balance(&k).unwrap();
    assert_eq!(before - after, bought + deposit);
    assert_eq!(sim.ledger().outflow(FlowCategory::Deposit), deposit);
    assert_conserved(&sim);
}

/// Jeder Pfandzähler steht im Hash.
#[test]
fn state_hash_covers_deposit_counters() {
    let mut sim = drinks_world(3);
    let base = sim.state_hash();
    let cent = Money::from_cents(1);
    let mutations: [fn(&mut DepositCounters, Money); 9] = [
        |d, m| d.initial += m,
        |d, m| d.paid += m,
        |d, m| d.collected += m,
        |d, m| d.accepted += m,
        |d, m| d.paid_out += m,
        |d, m| d.picked_up += m,
        |d, m| d.refunded += m,
        |d, _| {
            d.returned_units.insert("water_empty".into(), 1);
        },
        |d, _| d.full_minutes += 5,
    ];
    let mut seen = vec![base];
    for mutate in mutations {
        let saved = sim.world().resource::<Businesses>().clone();
        let mut businesses = sim.world_mut().resource_mut::<Businesses>();
        let state = businesses.by_account.get_mut(&kiosk()).unwrap();
        mutate(&mut state.counters.deposit, cent);
        let hash = sim.state_hash();
        assert!(!seen.contains(&hash));
        seen.push(hash);
        sim.world_mut().insert_resource(saved);
        assert_eq!(sim.state_hash(), base);
    }
}

/// Stände von vor dem Pfand haben das Feld nicht; es ist dann leer.
#[test]
fn counters_without_deposit_still_load() {
    #[derive(Serialize)]
    struct Old {
        closings: u64,
        closed_days: u64,
        delivered: BTreeMap<String, u64>,
        produced: BTreeMap<String, u64>,
        deliveries: u64,
        purchase_cost: Money,
        sold_out_minutes: BTreeMap<String, u64>,
        open_minutes: u64,
        walk_in_units: BTreeMap<String, u64>,
        walk_in_revenue: Money,
        swept: u64,
        extension_minutes: u64,
    }
    let old = Old {
        closings: 3,
        closed_days: 0,
        delivered: BTreeMap::from([("snack".into(), 4)]),
        produced: BTreeMap::new(),
        deliveries: 2,
        purchase_cost: Money::from_cents(440),
        sold_out_minutes: BTreeMap::new(),
        open_minutes: 600,
        walk_in_units: BTreeMap::new(),
        walk_in_revenue: Money::ZERO,
        swept: 0,
        extension_minutes: 0,
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let new: BusinessCounters = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!((new.closings, new.deliveries), (3, 2));
    assert_eq!(new.deposit, DepositCounters::default());
}
