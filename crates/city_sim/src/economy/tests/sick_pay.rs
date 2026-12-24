//! Lohnausfall durch Krankmeldung am Zahltag (Issue #57).

use super::*;
use crate::status::{SickLeave, StatusEvent};
use city_content::SickPay;

fn first_with_role(sim: &SimWorld, role: &str) -> AgentId {
    let index = &sim.world().resource::<AgentIndex>().0;
    *index
        .keys()
        .find(|&&id| role_of(sim, id).is_some_and(|r| r.role_id == role))
        .unwrap()
}

fn set_sick_days(sim: &mut SimWorld, id: AgentId, days: impl IntoIterator<Item = u64>) {
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let days = days.into_iter().collect();
    sim.world_mut()
        .entity_mut(entity)
        .insert(SickLeave { days });
}

/// Zahltag Tag 7 mit den krankgemeldeten Tagen `days`: gebuchte Löhne von `id`
/// (höchstens einer) und die Ereignisse. Prüft die Geld-Erhaltung.
fn payday(sim: &mut SimWorld) -> (Vec<Booking>, Vec<StatusEvent>) {
    let _ = sim.drain_bookings();
    let _ = sim.drain_status_events();
    pay_on_day_seven(sim);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    (sim.drain_bookings(), sim.drain_status_events())
}

fn wages_of(bookings: &[Booking], id: AgentId) -> Vec<Money> {
    bookings
        .iter()
        .filter(|b| b.purpose == BookingPurpose::Wage(id))
        .map(|b| b.amount)
        .collect()
}

/// Je Fehltag fehlt dem Pendler ein Fünftel von 640 €. Bei fünf von fünf gibt es
/// keine Buchung, aber das Ereignis. Gebucht wird nur der gekürzte Lohn: Der
/// Zufluss aus der Außenwelt sinkt um genau den Ausfall.
#[test]
fn commuter_loses_a_share_per_missed_shift() {
    let reg = registry();
    let commuter = first_with_role(&mini(&reg), "commuter");
    let inflow = |days: std::ops::Range<u64>| {
        let mut sim = mini(&reg);
        set_sick_days(&mut sim, commuter, days);
        let (bookings, events) = payday(&mut sim);
        (
            wages_of(&bookings, commuter),
            events,
            sim.ledger().inflow(FlowCategory::CommuterWage),
        )
    };
    let (full, events, all) = inflow(0..0);
    assert_eq!(full, [Money::from_euros(640)]);
    assert!(events.is_empty());
    for missed in 1..=5 {
        let lost = Money::from_euros(128 * missed as i64);
        let (paid, events, total) = inflow(0..missed);
        let rest = Money::from_euros(640) - lost;
        let expected: &[Money] = if missed == 5 { &[] } else { &[rest] };
        assert_eq!(paid, expected, "{missed} Tage");
        let lost_event = StatusEvent {
            at: SimTime::at(7, 8, 0),
            agent: commuter,
            kind: StatusEventKind::WageLost {
                week: 1,
                days: missed as u32,
                amount: lost,
            },
        };
        assert_eq!(events, [lost_event]);
        assert_eq!(all - total, lost, "{missed} Tage");
    }
}

/// Es zählen nur Tage der abgerechneten Woche mit einer Schicht.
#[test]
fn only_shifts_of_the_paid_week_count() {
    let reg = registry();
    let mut sim = mini(&reg);
    let commuter = first_with_role(&sim, "commuter");
    // Samstag, Sonntag, der Zahltag selbst und eine spätere Woche.
    set_sick_days(&mut sim, commuter, [5, 6, 7, 10]);
    let (bookings, events) = payday(&mut sim);
    assert_eq!(wages_of(&bookings, commuter), [Money::from_euros(640)]);
    assert!(events.is_empty());
    // Eine Woche später zählen Tag 7 und 10.
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(14, 8, 0);
    weekly_payments(sim.world_mut());
    let paid = wages_of(&sim.drain_bookings(), commuter);
    assert_eq!(paid, [Money::from_euros(384)]);
}

/// Lohnfortzahlung: Der Bäcker bekommt auch nach einer Woche krank alles, vom
/// Konto der Bäckerei.
#[test]
fn baker_keeps_the_full_wage() {
    let reg = registry();
    assert_eq!(reg.roles["baker"].sick_pay, SickPay::Continued);
    let mut sim = mini(&reg);
    let baker = first_with_role(&sim, "baker");
    set_sick_days(&mut sim, baker, 0..7);
    let (bookings, events) = payday(&mut sim);
    assert_eq!(wages_of(&bookings, baker), [Money::from_euros(560)]);
    assert!(events.is_empty());
}

/// Der gekürzte Lohn ist das Einkommen für die Sozialleistung: Fällt der
/// Haushalt damit unter die Schwelle, stockt sie auf.
#[test]
fn benefit_tops_up_the_reduced_income() {
    let reg = registry();
    let mut sim = mini(&reg);
    let hh = household_id("mini", "c_flat_1");
    let members = sim.world().resource::<Households>().0[&hh].members.clone();
    let commuters: Vec<AgentId> = members
        .iter()
        .copied()
        .filter(|&id| role_of(&sim, id).is_some_and(|r| r.role_id == "commuter"))
        .collect();
    assert_eq!(commuters.len(), 2);
    for &id in &commuters {
        set_sick_days(&mut sim, id, 0..5);
    }
    let (bookings, events) = payday(&mut sim);
    assert_eq!(events.len(), 2);
    let account = AccountId::Household(hh);
    let need = reg.balance.money.social_benefit.basic_need_per_member;
    assert_eq!(
        received(&bookings, &account, |p| *p == BookingPurpose::SocialBenefit),
        need.times(members.len() as u32)
    );
    let stats = sim.world().resource::<BenefitStats>();
    assert!(stats.recipients[&7].contains(&hh));
}

/// Ein Zahltag in Woche 0 hat keine Vorwoche und kürzt nichts.
#[test]
fn payday_in_week_zero_pays_in_full() {
    let mut reg = registry();
    reg.balance.money.wages.first_payment_week = 0;
    let mut sim = mini(&reg);
    let commuter = first_with_role(&sim, "commuter");
    set_sick_days(&mut sim, commuter, [0]);
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(0, 8, 0);
    weekly_payments(sim.world_mut());
    let paid = wages_of(&sim.drain_bookings(), commuter);
    assert_eq!(paid, [Money::from_euros(640)]);
}
