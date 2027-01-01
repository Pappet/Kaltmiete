//! Ein abbezahltes Haus verliert er nie (Notiz 0093, Frage 4): Offene Grundsteuer wächst nur.

use super::*;

/// So hohe Steuer, dass Mieten und Sozialleistung sie nicht decken.
const MUCH: Money = Money(100_000);

/// Hat das Haus mit hoher Steuer und in der Lage `change`.
fn strapped(change: impl Fn(&mut House)) -> Buyer {
    let mut registry = registry();
    registry.balance.estate.weekly_tax = MUCH;
    let mut b = landlord(&registry, 0);
    change(house_mut(b.sim.world_mut()));
    b
}

fn threatened(b: &Buyer) -> bool {
    let mut mail = b.sim.player_messages();
    mail.any(|m| matches!(m.kind, MessageKind::HouseRateOpen { .. }))
}

/// Acht Wochen fast ohne Geld: Der Rückstand wächst um genau das, was fehlt, ohne Zinsen, und
/// niemand droht. Ist wieder Geld da, ist am nächsten Morgen alles gezahlt.
#[test]
fn steuer_waechst_und_das_haus_bleibt() {
    let mut b = strapped(|house| house.debt = Money::ZERO);
    let mut last = Money::ZERO;
    for week in 1..=8 {
        let paid = b.sim.ledger().outflow(FlowCategory::PropertyTax);
        b.until(payday(week) + 1);
        let house = b.house().clone();
        let paid_now = b.sim.ledger().outflow(FlowCategory::PropertyTax) - paid;
        assert_eq!(house.open_tax, last + MUCH - paid_now, "Woche {week}");
        assert!(house.open_tax > last, "Woche {week}");
        assert_eq!(house.overdue_since, Some(payday(1)));
        let letter = MessageKind::HouseTaxOpen {
            open: house.open_tax,
            building: house.building,
        };
        assert_eq!(b.mail().last(), Some(&letter), "Woche {week}");
        assert!(!threatened(&b));
        last = house.open_tax;
        b.set_funds(Money::ZERO);
    }
    b.set_funds(Money(2_000_000));
    b.until(payday(8) + SimTime::TICKS_PER_DAY + 1);
    let house = b.house();
    assert_eq!((house.open(), house.overdue_since), (Money::ZERO, None));
    b.conserved();
}

/// Steuer und letzte Rate sind seit Wochen offen: Solange die Rate fehlt, gilt die Frist. Mit
/// Geld für beides ist es abbezahlt, die Drohung verschwindet, und die nächste offene Steuer
/// zählt von vorn.
#[test]
fn letzte_rate_trotz_alter_steuer() {
    let old = |house: &mut House| {
        house.debt = Money::ZERO;
        house.open_rates = RATE;
        house.open_tax = MUCH;
        house.overdue_since = Some(payday(0));
    };
    // Ohne Geld ist es am dritten Termin weg, auch wenn nur noch eine Rate fehlt.
    let mut b = strapped(old);
    b.until(payday(1) + 1);
    assert!(threatened(&b));
    b.until(payday(2) + 1);
    assert!(b.sim.player_house().is_none());
    b.conserved();

    let mut b = strapped(old);
    b.until(payday(1) + 1);
    assert!(!b.house().is_paid_off());
    b.set_funds(Money(400_000));
    b.until(payday(1) + SimTime::TICKS_PER_DAY + 1);
    let house = b.house();
    assert!(house.is_paid_off());
    assert_eq!((house.open(), house.overdue_since), (Money::ZERO, None));
    assert!(!threatened(&b));
    assert!(matches!(
        b.mail().last(),
        Some(MessageKind::HousePaidOff { .. })
    ));
    b.set_funds(Money::ZERO);
    b.until(payday(5) + 1);
    assert_eq!(b.house().overdue_since, Some(payday(2)));
    b.conserved();
}

/// Ein Stand von vorher, abbezahlt, mit dem dritten Termin am nächsten Zahltag und der alten
/// Post: Nach dem Laden bleibt ihm das Haus, und die Drohung ist weg.
#[test]
fn alter_stand_vor_der_rueckgabe() {
    let mut registry = registry();
    registry.balance.estate.weekly_tax = MUCH;
    let mut b = strapped(|_| {});
    b.until(payday(2) + 1);
    assert!(threatened(&b));
    let house = house_mut(b.sim.world_mut());
    (house.debt, house.open_rates) = (Money::ZERO, Money::ZERO);
    let state = b.sim.snapshot();
    b.sim = SimWorld::restore(state, &registry, None).unwrap().0;
    b.entity = b.sim.world().resource::<AgentIndex>().0[&b.sim.player().unwrap()];
    assert!(threatened(&b));
    b.until(payday(4) + 1);
    assert!(b.house().open_tax.is_positive());
    assert_eq!(b.house().overdue_since, Some(payday(1)));
    assert!(!threatened(&b));
    b.conserved();
}
