//! Kündigung durch den Mieter und Auszug.

use super::*;
use crate::economy::AccountId;
use crate::rent::{
    Contract, ContractStatus, DunningStage, EndCause, RentCounters, RentEvent, RentEventKind,
};
use crate::test_support::{assert_moved_out, credit};

fn contract_mut<'a>(sim: &'a mut SimWorld, unit: &str) -> &'a mut Contract {
    let contracts = sim.world_mut().resource_mut::<Contracts>().into_inner();
    let id = contract_id("mini", unit);
    contracts.active.get_mut(&id).unwrap()
}

fn status(sim: &SimWorld) -> ContractStatus {
    sim.contracts().active[&flat()].status
}

/// Kündigung an der Staffel von [`FLAT`] am Tag `day`, Auszug `period` Tage
/// später.
fn notice(day: u64, period: u64) -> ContractStatus {
    ContractStatus::NoticeByTenant {
        at: morning(flat(), day),
        moves_out_at: payday(day + period),
    }
}

/// Der Mieter von `unit` lag schon an `low_days` Bewertungen unter der Grenze,
/// zuletzt bei `points` Punkten.
fn set_low(sim: &mut SimWorld, unit: &str, points: u32, low_days: u32) {
    let entry = TenantSatisfaction {
        value_milli: points * POINT,
        low_days,
        cool_seen: 0,
    };
    let id = contract_id("mini", unit);
    let mut all = sim.world_mut().resource_mut::<Satisfaction>();
    all.0.insert(id, entry);
}

/// Genau 25 Punkte sind nicht „unter 25“: Der Zähler beginnt wieder bei 0, und
/// niemand kündigt. Ein Tausendstel weniger zählt.
#[test]
fn exactly_the_threshold_is_not_below() {
    for (start, value, low_days) in [(19_000, 25_000, 0), (18_999, 24_999, 7)] {
        let mut sim = mini();
        set_low(&mut sim, FLAT, 0, 6);
        let mut all = sim.world_mut().resource_mut::<Satisfaction>();
        all.0.get_mut(&flat()).unwrap().value_milli = start;
        assert_eq!(assess_on(&mut sim, 20), (value, low_days));
        let expected = match low_days {
            0 => ContractStatus::Active,
            _ => notice(20, 7),
        };
        assert_eq!(status(&sim), expected);
    }
}

/// Der Mieter von [`FLAT`] kündigt am Tag `day`.
fn give_up(sim: &mut SimWorld, day: u64) {
    set_low(sim, FLAT, 0, 6);
    assert_eq!(assess_on(sim, day), (6_000, 7));
    assert_eq!(status(sim), notice(day, 7));
}

/// Offener Mahnvorgang seit dem Tag `since` um 08:00.
fn owe(sim: &mut SimWorld, euros: i64, since: u64, stage: DunningStage) {
    let contract = contract_mut(sim, FLAT);
    contract.arrears = Money::from_euros(euros);
    contract.stats.charged = Money::from_euros(euros);
    contract.overdue_since = Some(payday(since));
    contract.dunning = stage;
}

/// Mehr, als der Haushalt je zahlen kann.
const UNPAYABLE: i64 = 10_000;

/// Ereignisse des Vertrags von [`FLAT`].
fn events(sim: &mut SimWorld) -> Vec<RentEvent> {
    let mut events = sim.drain_rent_events();
    events.retain(|e| e.contract == flat());
    events
}

/// Der Haushalt aus [`FLAT`] zog am Tag `day` um 08:00 mit `cause` aus. Liefert
/// den beendeten Vertrag.
fn assert_left(sim: &mut SimWorld, members: &[AgentId], day: u64, cause: EndCause) -> Contract {
    assert_moved_out(sim, household_id("mini", FLAT), members);
    assert!(!sim.satisfaction().0.contains_key(&flat()));
    assert!(!sim.satisfaction_details().0.contains_key(&flat()));
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    let contract = sim.contracts().ended[&flat()].clone();
    assert_eq!(contract.ended, Some((payday(day), cause)));
    contract
}

/// Gekündigt wird bei der siebten Bewertung in Folge unter 25, nicht bei der
/// sechsten und nur einmal. Der Auszug liegt `notice_period_days` später um
/// 08:00, dann zieht der Haushalt aus.
#[test]
fn notice_period_lands_on_eight() {
    for period in [1, 7, 10] {
        let mut sim = mini();
        let members = members(&sim);
        let mut rules = sim.world_mut().resource_mut::<SatisfactionRules>();
        rules.balance.notice_period_days = period as u32;
        set_low(&mut sim, FLAT, 0, 5);
        assert_eq!(assess_on(&mut sim, 2), (6_000, 6));
        assert_eq!(status(&sim), ContractStatus::Active);
        assert!(events(&mut sim).is_empty());

        assert_eq!(assess_on(&mut sim, 3), (12_000, 7));
        assert_eq!(status(&sim), notice(3, period));
        let expected = RentEvent {
            at: morning(flat(), 3),
            contract: flat(),
            kind: RentEventKind::NoticeByTenant {
                satisfaction_milli: 12_000,
                moves_out_at: payday(3 + period),
            },
        };
        assert_eq!(events(&mut sim), [expected]);

        rent_at(&mut sim, payday(3));
        assert_eq!(assess_on(&mut sim, 4), (18_000, 8));
        assert_eq!(status(&sim), notice(3, period), "die erste Kündigung gilt");
        rent_at(&mut sim, SimTime(payday(3 + period).ticks() - DAY));
        assert!(sim.contracts().active.contains_key(&flat()));
        rent_at(&mut sim, payday(3 + period));
        let contract = assert_left(&mut sim, &members, 3 + period, EndCause::TenantNotice);
        assert_eq!(contract.status, notice(3, period));
        assert_eq!(sim.contracts().counters, RentCounters::default());
        assert_eq!(sim.contracts().active.len(), 12);
    }
}

/// Die Kündigung bleibt, auch wenn danach repariert wird und der Wert bis zum
/// Auszug wieder über 25 steigt.
#[test]
fn repair_does_not_withdraw_notice() {
    let mut sim = mini();
    let members = members(&sim);
    assess_on(&mut sim, 0);
    let start = morning(flat(), 0);
    defect(&mut sim, "c_flat_1_radiator", start, Some(start), None);
    for day in 1..=11 {
        assert_eq!(status(&sim), ContractStatus::Active, "Tag {day}");
        chill_all(&mut sim, 200);
        assess_on(&mut sim, day);
    }
    assert_eq!(status(&sim), notice(11, 7));
    fix_all(&mut sim, SimTime::at(11, 9, 0));
    let week: Vec<_> = (12..=18).map(|day| assess_on(&mut sim, day)).collect();
    assert_eq!((week[3], week[4]), ((24_000, 11), (30_000, 0)));
    assert_eq!(status(&sim), notice(11, 7));
    rent_at(&mut sim, payday(18));
    assert_left(&mut sim, &members, 18, EndCause::TenantNotice);
}

/// Ein einziger Tag ab 25 beginnt die Zählung neu: Gekündigt wird erst nach
/// wieder sieben Tagen darunter.
#[test]
fn recovery_resets_low_days() {
    let mut sim = mini();
    set_low(&mut sim, FLAT, 20, 6);
    assert_eq!(assess_on(&mut sim, 1), (26_000, 0));
    assert_eq!(status(&sim), ContractStatus::Active);
    let start = morning(flat(), 1);
    defect(&mut sim, "c_flat_1_radiator", start, Some(start), None);
    for day in 2..=8 {
        assert_eq!(status(&sim), ContractStatus::Active, "Tag {day}");
        chill_all(&mut sim, 200);
        assert_eq!(assess_on(&mut sim, day).1, day as u32 - 1);
    }
    assert_eq!(status(&sim), notice(8, 7));
}

/// Der Wert steigt nur langsam: Wer erst sieben Tage nach der Meldung repariert,
/// dem kündigt der Mieter vier Tage nach der Reparatur trotzdem (Notiz 0047,
/// vorläufig). Nach sechs Tagen reicht es noch.
#[test]
fn late_repair_can_still_lead_to_notice() {
    for (fixed, notice_day) in [(7, Some(11)), (6, None)] {
        let mut sim = mini();
        assess_on(&mut sim, 0);
        let start = morning(flat(), 0);
        defect(&mut sim, "c_flat_1_radiator", start, Some(start), None);
        for day in 1..=14 {
            if day <= fixed {
                chill_all(&mut sim, 200);
            }
            assess_on(&mut sim, day);
            if day == fixed {
                fix_all(&mut sim, morning(flat(), day));
            }
        }
        let expected = notice_day.map_or(ContractStatus::Active, |day| notice(day, 7));
        assert_eq!(status(&sim), expected, "behoben an Tag {fixed}");
    }
}

/// Hat der Vermieter gekündigt, kündigt der Mieter nicht mehr: Es bleibt bei der
/// Räumung zum ersten Termin.
#[test]
fn first_notice_wins_landlord_first() {
    let mut sim = mini();
    let members = members(&sim);
    assert!(sim.force_eviction_for_test(flat(), payday(5)));
    let terminated = status(&sim);
    events(&mut sim);
    set_low(&mut sim, FLAT, 0, 6);
    assert_eq!(assess_on(&mut sim, 3), (6_000, 7));
    assert_eq!(assess_on(&mut sim, 4), (12_000, 8));
    assert_eq!(status(&sim), terminated);
    assert!(events(&mut sim).is_empty());
    rent_at(&mut sim, payday(5));
    let contract = assert_left(&mut sim, &members, 5, EndCause::Eviction);
    assert_eq!(contract.status, terminated);
}

/// Hat der Mieter gekündigt, kündigt der Vermieter nicht mehr, gleich ob die
/// 14 Tage später oder am selben Morgen um sind. Der Mahnvorgang bleibt bei der
/// zweiten Mahnung stehen. Ohne Kündigung des Mieters endet er am Tag 14.
#[test]
fn first_notice_wins_tenant_first() {
    for notice_day in [None, Some(12), Some(14)] {
        let mut sim = mini();
        let members = members(&sim);
        owe(&mut sim, UNPAYABLE, 0, DunningStage::SecondReminder);
        for day in 12..=14 {
            if notice_day == Some(day) {
                give_up(&mut sim, day);
            }
            rent_at(&mut sim, payday(day));
        }
        let Some(notice_day) = notice_day else {
            let expected = ContractStatus::Terminated {
                at: payday(14),
                eviction_at: payday(21),
            };
            assert_eq!(status(&sim), expected);
            continue;
        };
        for day in 15..=notice_day + 7 {
            let contract = contract_mut(&mut sim, FLAT);
            assert_eq!(contract.status, notice(notice_day, 7), "Tag {day}");
            assert_eq!(contract.dunning, DunningStage::SecondReminder);
            rent_at(&mut sim, payday(day));
        }
        let contract = assert_left(&mut sim, &members, notice_day + 7, EndCause::TenantNotice);
        assert_eq!(contract.dunning, DunningStage::SecondReminder);
        assert_eq!(sim.contracts().counters, RentCounters::default());
        let events = events(&mut sim);
        let terminated = |e: &RentEvent| matches!(e.kind, RentEventKind::Terminated { .. });
        assert!(!events.iter().any(terminated), "{events:?}");
    }
}

/// Während der Frist laufen Miete, Nachzahlung, Mahnung und Gebühr weiter. Den
/// Rest deckt am Ende die Kaution, der Fehlbetrag wird abgeschrieben.
#[test]
fn dunning_continues_during_notice() {
    let mut sim = mini();
    let members = members(&sim);
    owe(&mut sim, UNPAYABLE, 3, DunningStage::None);
    give_up(&mut sim, 4);
    for day in 4..=11 {
        rent_at(&mut sim, payday(day));
    }
    let contract = assert_left(&mut sim, &members, 11, EndCause::TenantNotice);
    assert_eq!(contract.stats.charges, 1);
    let days = |events: &[RentEvent], pick: fn(&RentEventKind) -> bool| -> Vec<u64> {
        let picked = events.iter().filter(|e| pick(&e.kind));
        picked.map(|e| e.at.day()).collect()
    };
    let events = events(&mut sim);
    use RentEventKind as Kind;
    assert_eq!(days(&events, |k| matches!(k, Kind::Charged { .. })), [7]);
    assert_eq!(days(&events, |k| matches!(k, Kind::Reminder { .. })), [4]);
    assert_eq!(
        days(&events, |k| matches!(k, Kind::SecondReminder { .. })),
        [10]
    );
    let late = days(&events, |k| matches!(k, Kind::PaidLate { .. }));
    assert!(late.contains(&4) && late.contains(&7), "{late:?}");
    let expected = RentCounters {
        reminders: 1,
        second_reminders: 1,
        ..RentCounters::default()
    };
    assert_eq!(sim.contracts().counters, expected);
    let stats = contract.stats;
    assert!(stats.fees.is_positive());
    assert_eq!(stats.from_deposit, Money::from_euros(288));
    assert_eq!(
        stats.written_off,
        stats.charged + stats.fees - stats.paid - stats.from_deposit
    );
}

/// Zahlt der Mieter nach seiner Kündigung alles nach, endet der Mahnvorgang. Der
/// Auszug bleibt, und die Kaution kommt ganz zurück.
#[test]
fn settling_arrears_does_not_withdraw_notice() {
    let mut sim = mini();
    let members = members(&sim);
    owe(&mut sim, 100, 3, DunningStage::Reminder);
    give_up(&mut sim, 5);
    let account = AccountId::Household(household_id("mini", FLAT));
    credit(&mut sim, &account, Money::from_euros(1_000));
    rent_at(&mut sim, payday(5));
    let contract = contract_mut(&mut sim, FLAT);
    assert_eq!(contract.arrears, Money::ZERO);
    assert_eq!(contract.overdue_since, None);
    assert_eq!(contract.dunning, DunningStage::None);
    assert_eq!(contract.status, notice(5, 7));
    assert_eq!(sim.contracts().counters.settled, 1);
    rent_at(&mut sim, payday(7));
    let cash = sim.ledger().balance(&account).unwrap();
    sim.drain_bookings();
    rent_at(&mut sim, payday(12));
    let contract = assert_left(&mut sim, &members, 12, EndCause::TenantNotice);
    assert_eq!(contract.stats.from_deposit, Money::ZERO);
    let bookings = sim.drain_bookings();
    let amount = |purpose: BookingPurpose| {
        let mut picked = bookings.iter().filter(|b| b.purpose == purpose);
        picked.next().map(|b| (b.amount, picked.count()))
    };
    let refund = Money::from_euros(288);
    let deposit = BookingPurpose::RentDepositRefund { contract: flat() };
    assert_eq!(amount(deposit), Some((refund, 0)));
    assert_eq!(amount(BookingPurpose::MovingAway), Some((cash + refund, 0)));
}

/// Fällt der Auszug auf einen Zahltag, gibt es für den Vertrag weder Miete noch
/// Wohnkostenanteil noch Nebenkosten. In der Woche davor gab es alles.
#[test]
fn no_charge_on_monday_move_out() {
    const JOBLESS: &str = "a_flat_4";
    let id = contract_id("mini", JOBLESS);
    let mut sim = mini();
    set_low(&mut sim, JOBLESS, 0, 6);
    let world = sim.world_mut();
    world.resource_mut::<Clock>().now = morning(id, 7);
    satisfaction_tick(world);
    let status = contract_mut(&mut sim, JOBLESS).status;
    assert_eq!(status.moves_out_at(), Some(payday(14)));
    for (day, count) in [(7, 1), (14, 0)] {
        sim.drain_bookings();
        rent_at(&mut sim, payday(day));
        let bookings = sim.drain_bookings();
        for purpose in [
            BookingPurpose::Rent {
                contract: id,
                late: false,
            },
            BookingPurpose::HousingBenefit { contract: id },
            BookingPurpose::Utilities { contract: id },
        ] {
            let found = bookings.iter().filter(|b| b.purpose == purpose).count();
            assert_eq!(found, count, "Tag {day}, {purpose:?}");
        }
    }
    let contracts = sim.contracts();
    let contract = &contracts.ended[&id];
    assert_eq!(contract.ended, Some((payday(14), EndCause::TenantNotice)));
    assert_eq!(contract.stats.charges, 1);
    assert_eq!(contract.last_charge.unwrap().due, payday(7));
    assert!(contracts.active.values().all(|c| c.stats.charges == 2));
}

/// Voller Lauf und Ereignissprung gleichen sich über Kündigung und Auszug, hier
/// nach zwei Tagen unter 75 mit einem Tag Frist. Unter 75 fällt die Wohnung mit
/// der kaputten Heizung ohne Rücksicht auf die Kälte.
#[test]
fn notice_fast_path_matches_full_run() {
    let run = |fast: bool| {
        let mut registry = registry();
        let rules = &mut registry.balance.satisfaction;
        rules.notice_below = 75;
        rules.notice_after_days = 2;
        rules.notice_period_days = 1;
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let members = members(&sim);
        assert!(sim.fail_object_for_test(object_id("mini", "c_flat_1_radiator")));
        let mut hashes = Vec::new();
        for day in 0..=3 {
            for (hour, minute) in [(0, 0), (4, 37), (5, 20), (8, 0), (8, 5)] {
                sim.run_until(SimTime::at(day, hour, minute), fast);
                hashes.push(sim.state_hash());
            }
            let contract = sim.contracts().active.get(&flat());
            let expected = match day {
                0 | 1 => Some(ContractStatus::Active),
                2 => Some(notice(2, 1)),
                _ => None,
            };
            assert_eq!(contract.map(|c| c.status), expected, "Tag {day}");
        }
        assert_left(&mut sim, &members, 3, EndCause::TenantNotice);
        sim.run_until(SimTime::at(3, 12, 0), fast);
        hashes.push(sim.state_hash());
        (hashes, sim.contracts().clone(), sim.drain_rent_events())
    };
    assert_eq!(run(true), run(false));
}
