//! Was ihm von den Mieten bleibt, senkt am nächsten Zahltag die Sozialleistung (Notiz 0099).

use super::*;

const NEED: Money = Money(15_000);
/// Beide Mieten nach Nebenkosten, Steuer und Rate.
const KEPT: Money = Money(16_800);

/// Was ihm seit dem letzten Mal an Sozialleistung gebucht wurde und was vom Haus blieb, aus den
/// Buchungen gerechnet statt aus dem Zustand.
fn booked(b: &mut Buyer) -> (Money, Money) {
    let own = Party::Account(b.account());
    let (mut benefit, mut kept) = (Money::ZERO, Money::ZERO);
    for booking in b.sim.drain_bookings() {
        if booking.result.is_err() {
            continue;
        }
        let amount = booking.amount;
        match booking.purpose {
            BookingPurpose::SocialBenefit if booking.to == own => benefit += amount,
            BookingPurpose::Rent { .. } if booking.to == own => kept += amount,
            BookingPurpose::Utilities { .. }
            | BookingPurpose::PropertyTax
            | BookingPurpose::HouseRate
                if booking.from == own =>
            {
                kept -= amount;
            }
            _ => {}
        }
    }
    (benefit, kept)
}

fn cuts(b: &Buyer) -> Vec<(Money, Money)> {
    let messages = b.sim.player_messages();
    let cut = |kind: &MessageKind| match *kind {
        MessageKind::BenefitCut { amount, from_house } => Some((amount, from_house)),
        _ => None,
    };
    messages.filter_map(|m| cut(&m.kind)).collect()
}

/// Am ersten Zahltag nach dem Kauf bekommt er sie noch ganz: Bis dahin kam keine Miete. Danach
/// zählt jede Woche genau einmal, und die Post nennt den Grund.
#[test]
fn miete_zaehlt_ab_dem_naechsten_zahltag() {
    let mut b = landlord(&registry(), 0);
    booked(&mut b);
    for (week, want) in [(1, NEED), (2, Money::ZERO), (3, Money::ZERO)] {
        b.until(payday(week) + 1);
        assert_eq!(booked(&mut b), (want, KEPT), "Woche {week}");
    }
    assert_eq!(cuts(&b), [(Money::ZERO, KEPT); 2]);
    b.conserved();
}

/// Rechnet sechs Zahltage nach. `before` ändert die Lage kurz vor dem Zahltag der Woche.
fn recount(b: &mut Buyer, before: impl Fn(&mut Buyer, u64)) -> Vec<Money> {
    booked(b);
    let (mut last, mut benefits) = (Money::ZERO, Vec::new());
    for week in 1..=6 {
        b.until(payday(week));
        before(b, week);
        // Seit dem letzten Zahltag, auch Nachgezahltes unter der Woche.
        let (_, late) = booked(b);
        b.until(payday(week) + 1);
        let (benefit, kept) = booked(b);
        let income = (last + late).max(Money::ZERO);
        let want = (NEED - income).max(Money::ZERO);
        assert_eq!(benefit, want, "Woche {week}: {income} aus dem Haus");
        last = kept;
        benefits.push(benefit);
    }
    b.conserved();
    benefits
}

/// Es zählt, was einging, auch Nachgezahltes. Fällt ein Mieter aus, bleiben 24 €, und am nächsten
/// Zahltag ist der Rest der Leistung wieder da.
#[test]
fn ausgefallene_miete_faengt_sie_auf() {
    // Genug in der Kasse, damit er jede Rate ganz zahlt.
    let house = crate::player::tests::registry_with_new_house();
    let mut b = landlord(&house, 100_000);
    let tenant = b.sim.player_tenants()[0].id;
    let benefits = recount(&mut b, |b, week| {
        let mut contracts = b.sim.world_mut().resource_mut::<Contracts>();
        let contract = contracts.active.get_mut(&tenant).unwrap();
        match week {
            2 => contract.paid_until = Some(payday(2) + 1),
            4 => contract.arrears = Money(16_800),
            _ => {}
        }
    });
    let zero = Money::ZERO;
    assert_eq!(benefits, [NEED, zero, Money(12_600), zero, zero, zero]);
    let mut want = vec![(zero, KEPT); 5];
    want[1] = (Money(12_600), Money(2_400));
    // In Woche 4 kam die ausgefallene Miete nach.
    want[3] = (zero, KEPT + Money(16_800));
    assert_eq!(cuts(&b), want);
}

/// Zahlt er mehr Rate, als Miete kam, bleibt ihm die ganze Leistung, aber nicht mehr, und das
/// Minus zählt nur eine Woche. Mit der Rückgabe des Hauses endet die Anrechnung.
#[test]
fn raten_zaehlen_soweit_gezahlt() {
    let mut registry = registry();
    registry.balance.estate.weekly_rate = Money(100_000);
    let mut b = landlord(&registry, 0);
    let benefits = recount(&mut b, |b, week| {
        b.set_funds(Money(if week == 1 { 300_000 } else { 0 }));
    });
    assert_eq!(benefits[..2], [NEED, NEED]);
    assert!(benefits[2] < NEED, "{benefits:?}");
    assert!(b.sim.player_house().is_none());
    assert_eq!(benefits[5], NEED);
}

/// Ein Stand von vor dieser Regel kennt den Ertrag nicht und lädt mit 0.
#[test]
fn alter_stand_laedt_ohne_ertrag() {
    let mut b = landlord(&registry(), 0);
    b.until(payday(1) + 1);
    let recap = b.sim.player_recap().unwrap();
    let mut bytes = rmp_serde::to_vec_named(recap).unwrap();
    // Das Feld herausschneiden und die Zahl der Felder im Kopf mindern.
    let mut field = rmp_serde::to_vec_named("house").unwrap();
    field.extend(rmp_serde::to_vec_named(&KEPT).unwrap());
    let at = bytes.windows(field.len()).position(|w| w == field).unwrap();
    bytes.drain(at..at + field.len());
    bytes[0] -= 1;
    let old: crate::player::recap::Recap = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(old.house, Default::default());
    assert_eq!(old.open, recap.open);
}
