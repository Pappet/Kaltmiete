use super::*;
use crate::objects::{InteractionContext, InteractionError, ObjectIndex};
use crate::population::{household_id, object_id};
use crate::world::SimWorld;
use city_content::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, Interruptibility,
};
use city_core::rules::{Condition, Effect, MoneyParty};
use proptest::prelude::*;
use std::path::Path;

mod sick_pay;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

/// Rolle (falls vorhanden) eines Agenten.
fn role_of(sim: &SimWorld, id: AgentId) -> Option<&Role> {
    let entity = *sim.world().resource::<AgentIndex>().0.get(&id)?;
    sim.world().get::<Role>(entity)
}

/// Haushalte mit ihrem Wocheneinkommen (Löhne und Renten laut Rolle).
fn household_incomes(sim: &SimWorld, registry: &Registry) -> Vec<(HouseholdId, usize, Money)> {
    sim.world()
        .resource::<Households>()
        .0
        .values()
        .map(|hh| {
            let income = hh
                .members
                .iter()
                .filter_map(|&m| role_of(sim, m))
                .map(|r| registry.roles[&r.role_id].weekly_income())
                .sum();
            (hh.id, hh.members.len(), income)
        })
        .collect()
}

fn received(bookings: &[Booking], to: &AccountId, pick: impl Fn(&BookingPurpose) -> bool) -> Money {
    bookings
        .iter()
        .filter(|b| b.to == Party::Account(to.clone()) && pick(&b.purpose) && b.result.is_ok())
        .map(|b| b.amount)
        .sum()
}

/// Ströme der Betriebe, die im Viertel unabhängig vom Zahltag laufen:
/// Einkäufe an der Kasse (#49), Großhandel, Zutaten und Laufkundschaft
/// (#51), deren Getränke und das Pfand (#79).
fn business_flow(purpose: &BookingPurpose) -> bool {
    matches!(
        purpose,
        BookingPurpose::Purchase { .. }
            | BookingPurpose::Wholesale { .. }
            | BookingPurpose::Ingredients { .. }
            | BookingPurpose::WalkIn
            | BookingPurpose::WalkInDrinks
            | BookingPurpose::WalkInDeposit
            | BookingPurpose::DepositDelivery { .. }
            | BookingPurpose::DepositRefund
            | BookingPurpose::DepositPayout
    )
}

// ---------------------------------------------------------------------------
// Kontenbuch
// ---------------------------------------------------------------------------

/// Konten für den proptest: drei ohne, zwei mit Überziehungsrecht.
const ACCOUNTS: usize = 5;
const CATEGORIES: [FlowCategory; 3] = [
    FlowCategory::CommuterWage,
    FlowCategory::SocialBenefit,
    FlowCategory::Utilities,
];

/// Partei `i`: Konten, dann Außenwelt-Kategorien, zuletzt ein unbekanntes Konto.
fn party(i: usize) -> Party {
    if i < ACCOUNTS {
        Party::Account(AccountId::Business(format!("konto_{i}")))
    } else if i < ACCOUNTS + CATEGORIES.len() {
        Party::OutsideWorld(CATEGORIES[i - ACCOUNTS])
    } else {
        Party::Account(AccountId::Person(AgentId(99)))
    }
}

proptest! {
    /// Abnahme #50, „Geld bleibt erhalten“: Nach zufälligen Folgen von
    /// Buchungen zwischen zufälligen Konten und der Außenwelt gilt
    /// `Σ Konten − Σ Startguthaben = Σ Zuflüsse − Σ Abflüsse`, auf den Cent
    /// genau. Abgelehnte Buchungen ändern nichts, und kein Konto ohne
    /// Überziehungsrecht wird negativ.
    #[test]
    fn money_is_conserved(
        openings in proptest::collection::vec(0i64..5_000, ACCOUNTS),
        ops in proptest::collection::vec((0usize..9, 0usize..9, -200i64..4_000), 0..80),
    ) {
        let mut ledger = Ledger::default();
        for (i, &opening) in openings.iter().enumerate() {
            let Party::Account(id) = party(i) else { unreachable!() };
            ledger.open_account(id, Money(opening), i >= 3).unwrap();
        }
        for (from, to, cents) in ops {
            let before = ledger.clone();
            if ledger.transfer(&party(from), &party(to), Money(cents)).is_err() {
                prop_assert_eq!(&ledger, &before);
            }
            prop_assert_eq!(
                ledger.total_balance() - ledger.total_opening(),
                ledger.total_inflow() - ledger.total_outflow()
            );
            prop_assert_eq!(ledger.conservation_gap(), Money::ZERO);
            for (_, account) in ledger.accounts() {
                prop_assert!(account.overdraft || !account.balance.is_negative());
            }
        }
    }
}

/// Ergänzung zum proptest: Jede Buchungsart (Konto an Konto, Zufluss,
/// Abfluss) wird angenommen, bewegt genau ihren Betrag und hält die Erhaltung.
#[test]
fn every_booking_kind_is_accepted_and_conserved() {
    let mut ledger = Ledger::default();
    let a = AccountId::Business("a".into());
    let b = AccountId::Business("b".into());
    ledger.open_account(a.clone(), Money(1_000), false).unwrap();
    ledger.open_account(b.clone(), Money(0), false).unwrap();
    let (pa, pb) = (Party::Account(a.clone()), Party::Account(b.clone()));
    let pension = Party::OutsideWorld(FlowCategory::Pension);
    let utilities = Party::OutsideWorld(FlowCategory::Utilities);

    ledger.transfer(&pa, &pb, Money(300)).unwrap();
    assert_eq!(ledger.balance(&a), Some(Money(700)));
    assert_eq!(ledger.balance(&b), Some(Money(300)));
    assert_eq!(ledger.total_balance(), Money(1_000));

    ledger.transfer(&pension, &pb, Money(50)).unwrap();
    assert_eq!(ledger.balance(&b), Some(Money(350)));
    assert_eq!(ledger.inflow(FlowCategory::Pension), Money(50));
    assert_eq!(ledger.total_inflow(), Money(50));

    ledger.transfer(&pa, &utilities, Money(20)).unwrap();
    assert_eq!(ledger.balance(&a), Some(Money(680)));
    assert_eq!(ledger.outflow(FlowCategory::Utilities), Money(20));
    assert_eq!(ledger.total_outflow(), Money(20));

    assert_eq!(ledger.total_balance(), Money(1_030));
    assert_eq!(
        ledger.total_balance() - ledger.total_opening(),
        ledger.total_inflow() - ledger.total_outflow()
    );
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
}

#[test]
fn rejected_bookings_name_their_reason() {
    let mut ledger = Ledger::default();
    let a = AccountId::Business("a".into());
    let b = AccountId::Owner("b".into());
    ledger.open_account(a.clone(), Money(100), false).unwrap();
    ledger.open_account(b.clone(), Money(0), true).unwrap();
    let (pa, pb) = (Party::Account(a.clone()), Party::Account(b.clone()));
    let out = Party::OutsideWorld(FlowCategory::Utilities);
    let before = ledger.clone();
    assert_eq!(
        ledger.transfer(&pa, &pb, Money(101)),
        Err(BookingError::InsufficientFunds {
            account: a.clone(),
            balance: Money(100),
            amount: Money(101)
        })
    );
    assert_eq!(
        ledger.transfer(&pa, &pb, Money(0)),
        Err(BookingError::NonPositiveAmount(Money(0)))
    );
    assert_eq!(
        ledger.transfer(&pa, &pa, Money(1)),
        Err(BookingError::SameParty(pa.clone()))
    );
    assert_eq!(
        ledger.transfer(&Party::OutsideWorld(FlowCategory::Pension), &out, Money(1)),
        Err(BookingError::OutsideToOutside)
    );
    let ghost = AccountId::Person(AgentId(1));
    assert_eq!(
        ledger.transfer(&pa, &Party::Account(ghost.clone()), Money(1)),
        Err(BookingError::UnknownAccount(ghost))
    );
    assert_eq!(
        ledger.open_account(a.clone(), Money(5), false),
        Err(BookingError::DuplicateAccount(a.clone()))
    );
    assert_eq!(ledger, before);
    // Betriebe dürfen ins Minus.
    ledger.transfer(&pb, &out, Money(30)).unwrap();
    assert_eq!(ledger.balance(&b), Some(Money(-30)));
    assert_eq!(ledger.outflow(FlowCategory::Utilities), Money(30));
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
}

#[test]
fn payday_is_monday_eight_on_absolute_weeks() {
    assert_eq!(payday_week(SimTime::at(0, 8, 0)), Some(0));
    assert_eq!(payday_week(SimTime::at(7, 8, 0)), Some(1));
    assert_eq!(payday_week(SimTime::at(14, 8, 0)), Some(2));
    assert_eq!(payday_week(SimTime::at(7, 8, 0) + 1), None);
    assert_eq!(payday_week(SimTime::at(1, 8, 0)), None);
    assert_eq!(payday_week(SimTime::at(0, 7, 59)), None);
    // Der Zahltag ist der Wochentakt der periodischen Systeme.
    assert!(
        crate::scheduler::PERIODIC_TICKS.contains(&(SimTime::TICKS_PER_WEEK, PAYDAY_OFFSET_TICKS))
    );
}

#[test]
fn money_cost_follows_price_balance_and_thrift() {
    let rules = DecisionBalance::default();
    let money_cost = |price, balance, thrift| super::money_cost(price, balance, thrift, &rules);
    assert_eq!(money_cost(Money::ZERO, Some(Money(100)), 1.0), 0.0);
    let cheap = money_cost(Money(100), Some(Money(10_000)), 0.0);
    let dear = money_cost(Money(5_000), Some(Money(10_000)), 0.0);
    assert!(0.0 < cheap && cheap < dear, "{cheap} {dear}");
    let thrifty = money_cost(Money(100), Some(Money(1_000)), 1.0);
    let spendthrift = money_cost(Money(100), Some(Money(1_000)), -1.0);
    assert!(thrifty > spendthrift);
    assert_eq!(thrifty, 3.0 * spendthrift);
    assert_eq!(
        money_cost(Money(100), Some(Money(50)), 0.0),
        rules.money_cost_points
    );
    assert_eq!(money_cost(Money(100), None, 0.0), rules.money_cost_points);
    // Issue #58: Höhe und Einfluss der Sparsamkeit kommen aus `balance.ron`.
    let steep = DecisionBalance {
        money_cost_points: 80.0,
        money_cost_thrift: 0.25,
        ..rules
    };
    let steep = |thrift| super::money_cost(Money(100), None, thrift, &steep);
    assert_eq!([steep(-1.0), steep(0.0), steep(1.0)], [60.0, 80.0, 100.0]);

    let pay = |from, amount| Effect::TransferMoney {
        from,
        to: MoneyParty::ObjectBusiness,
        amount: Money(amount),
    };
    assert_eq!(
        interaction_price(&[
            pay(MoneyParty::ActorHousehold, 250),
            pay(MoneyParty::OutsideWorld(FlowCategory::Wholesale), 999),
            Effect::ChangeNeed("hunger".into(), 10),
        ]),
        Money(250)
    );
    assert!(money_condition_met(Money(250), Some(Money(250))));
    assert!(!money_condition_met(Money(250), Some(Money(249))));
    assert!(!money_condition_met(Money(250), None));
    assert!(money_condition_met(Money::ZERO, None));
}

// ---------------------------------------------------------------------------
// Konten im Viertel
// ---------------------------------------------------------------------------

/// Haushalte, Betriebe (Ladeneinheiten) und Eigentümer bekommen Konten mit
/// Startguthaben aus `balance.ron`, jeder Haushalt dazu ein Kautionskonto;
/// Gebäude der Stadt nicht. Kopien des Viertels haben eigene Konten.
#[test]
fn populate_opens_accounts() {
    let mut reg = registry();
    reg.copy_district("mini", 2).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let start = reg.balance.money.start_balance;
    let ledger = sim.ledger();
    let households = sim.world().resource::<Households>();
    for id in households.0.keys() {
        let account = ledger.get(&AccountId::Household(*id)).unwrap();
        assert_eq!(
            (account.balance, account.overdraft),
            (start.household, false)
        );
    }
    for unit in ["bakery", "kiosk", "estate_agency", "pub"] {
        let account = ledger.get(&AccountId::business("mini", unit)).unwrap();
        assert_eq!((account.balance, account.overdraft), (start.business, true));
    }
    for owner in [
        "landlord_a",
        "landlord_b",
        "landlord_c",
        "bakery_owner",
        "kiosk_owner",
    ] {
        let account = ledger.get(&AccountId::owner("mini", owner)).unwrap();
        assert_eq!((account.balance, account.overdraft), (start.owner, false));
    }
    assert!(ledger.get(&AccountId::owner("mini", "city")).is_none());
    // Dazu ein Kautionskonto je Haushalt (Issue #55): 13 × 288 €.
    let n = households.0.len() as i64;
    assert_eq!(n, 13);
    assert_eq!(ledger.accounts().count() as i64, n + 4 + 5 + n);
    let deposits = Money::from_euros(3_744);
    assert_eq!(
        ledger.total_opening(),
        Money(start.household.cents() * n + start.business.cents() * 4 + start.owner.cents() * 5)
            + deposits
    );
    // Alle Räume der Bäckerei gehören zum Betriebskonto.
    let directory = sim.world().resource::<AccountDirectory>();
    for room in ["bakery_shop", "bakehouse", "bakery_staff_room"] {
        let place = reg.place_id("mini", room).unwrap();
        assert_eq!(
            directory.business_by_place.get(&place),
            Some(&AccountId::business("mini", "bakery"))
        );
    }
    assert!(
        ledger
            .get(&AccountId::business("mini_2", "bakery"))
            .is_none()
    );

    sim.populate_district(&reg, "mini_2").unwrap();
    assert_eq!(
        sim.ledger()
            .balance(&AccountId::business("mini_2", "bakery")),
        Some(start.business)
    );
    assert_eq!(sim.ledger().accounts().count() as i64, 2 * (n + 9 + n));
}

/// Abnahme #50: Am Montag 08:00 bekommt jeder Haushalt die Summe der
/// Wochenlöhne seiner Mitglieder. Der Bäckerlohn wird vom Bäckerei-Konto
/// abgebucht, der Pendlerlohn als Außenwelt-Zufluss protokolliert. Der erste
/// Zahltag ist Tag 7 (Tag 0 deckt das Startguthaben).
#[test]
fn weekly_wages_reach_every_household() {
    let reg = registry();
    let mut sim = mini(&reg);
    let payday = SimTime::at(7, 8, 0);
    sim.run_until(payday, true);
    // Vor dem Zahltag buchen nur die Betriebe (#49 Einkäufe, #51 Großhandel,
    // Zutaten, Laufkundschaft); Löhne, Renten und Sozialleistung kommen erst
    // an Tag 7.
    let early = sim.drain_bookings();
    assert!(
        early.iter().all(|b| business_flow(&b.purpose)),
        "vor Tag 7 nur Ströme der Betriebe: {early:?}"
    );
    let before = sim.ledger().clone();
    sim.run_until(payday + 1, true);
    let all = sim.drain_bookings();
    // Ströme der Betriebe im selben Tick (etwa eine Lieferung um 08:00)
    // gehören nicht zum Zahltag; die Bäckerei rechnet sie unten heraus.
    let bakery_flows: Money = all
        .iter()
        .filter(|b| business_flow(&b.purpose) && b.result.is_ok())
        .map(|b| {
            let bakery = Party::Account(AccountId::business("mini", "bakery"));
            match (&b.from, &b.to) {
                (from, _) if *from == bakery => b.amount,
                (_, to) if *to == bakery => Money::ZERO - b.amount,
                _ => Money::ZERO,
            }
        })
        .sum();
    let bookings: Vec<Booking> = all
        .into_iter()
        .filter(|b| !business_flow(&b.purpose))
        .collect();
    assert!(!bookings.is_empty());
    assert!(bookings.iter().all(|b| b.at == payday && b.result.is_ok()));
    let after = sim.ledger().clone();

    let benefit = &reg.balance.money.social_benefit;
    for (hh, members, income) in household_incomes(&sim, &reg) {
        let account = AccountId::Household(hh);
        let wages = received(&bookings, &account, |p| {
            matches!(p, BookingPurpose::Wage(_) | BookingPurpose::Pension(_))
        });
        assert_eq!(wages, income, "{account}");
        // Sozialleistung getrennt: Aufstockung bis zum Grundbedarf, nur unter
        // der Einkommensschwelle.
        let social = received(&bookings, &account, |p| *p == BookingPurpose::SocialBenefit);
        let n = members as i64;
        let expected_social = if income < Money(benefit.income_threshold_per_member.cents() * n) {
            Money(benefit.basic_need_per_member.cents() * n) - income
        } else {
            Money::ZERO
        };
        assert_eq!(social, expected_social, "{account}");
        // Wohnkostenanteil (Issue #55): bis Grundbedarf + 168 € Miete; ganz für
        // den Arbeitslosen, 148 € für zwei Personen mit 320 € Rente.
        let housing = received(&bookings, &account, |p| {
            matches!(p, BookingPurpose::HousingBenefit { .. })
        });
        let own = (income - Money(benefit.basic_need_per_member.cents() * n)).max(Money::ZERO);
        // Danach zahlt jeder Haushalt die volle Bruttomiete (Issue #55).
        let rent: Money = bookings
            .iter()
            .filter(|b| b.from == Party::Account(account.clone()))
            .map(|b| {
                assert!(matches!(
                    b.purpose,
                    BookingPurpose::Rent { late: false, .. }
                ));
                b.amount
            })
            .sum();
        assert_eq!(rent, Money::from_euros(168), "{account}");
        assert_eq!(
            housing,
            (Money::from_euros(168) - own).max(Money::ZERO),
            "{account}"
        );
        assert_eq!(
            after.balance(&account).unwrap() - before.balance(&account).unwrap(),
            income + social + housing - rent,
            "{account}"
        );
    }

    // Bäcker zahlt die Bäckerei, Pendler die Außenwelt, Rentner die Rente.
    let count = |role: &str| {
        sim.world()
            .resource::<AgentIndex>()
            .0
            .keys()
            .filter(|&&id| role_of(&sim, id).is_some_and(|r| r.role_id == role))
            .count() as i64
    };
    let wage = |role: &str| reg.roles[role].weekly_income();
    let bakery = AccountId::business("mini", "bakery");
    assert!(count("baker") > 0 && count("commuter") > 0 && count("retiree") > 0);
    assert_eq!(
        before.balance(&bakery).unwrap() - after.balance(&bakery).unwrap() - bakery_flows,
        Money(wage("baker").cents() * count("baker"))
    );
    for b in &bookings {
        if let BookingPurpose::Wage(agent) = b.purpose {
            let role = &role_of(&sim, agent).unwrap().role_id;
            let payer = match role.as_str() {
                "baker" => Party::Account(bakery.clone()),
                "shopkeeper" => Party::Account(AccountId::business("mini", "kiosk")),
                "publican" | "bar_staff" => Party::Account(AccountId::business("mini", "pub")),
                // Der Handwerker arbeitet in der Außenwelt (Issue #54).
                "commuter" | "craftsman" => Party::OutsideWorld(FlowCategory::CommuterWage),
                other => panic!("unerwarteter Lohn für {other}"),
            };
            assert_eq!(b.from, payer, "{agent}");
        }
    }
    assert!(count("craftsman") > 0);
    assert_eq!(
        after.inflow(FlowCategory::CommuterWage),
        Money(
            wage("commuter").cents() * count("commuter")
                + wage("craftsman").cents() * count("craftsman")
        )
    );
    assert_eq!(
        after.inflow(FlowCategory::Pension),
        Money(wage("retiree").cents() * count("retiree"))
    );
    assert!(after.inflow(FlowCategory::SocialBenefit).is_positive());
    assert_eq!(
        after.inflow(FlowCategory::HousingBenefit),
        Money::from_euros(168 + 148)
    );
    assert_eq!(
        after.outflow(FlowCategory::Utilities),
        Money::from_euros(13 * 24)
    );
    assert_eq!(after.conservation_gap(), Money::ZERO);

    // Bis zum nächsten Zahltag kommen nur Ströme der Betriebe dazu, also auch
    // keine Nachzahlung auf eine Miete.
    sim.run_until(SimTime::at(14, 8, 0), true);
    assert!(
        sim.drain_bookings()
            .iter()
            .all(|b| business_flow(&b.purpose))
    );
}

/// 13.2 `craftsman_wage_is_600_euros` (Issue #54, Kritik 1 I8): Der
/// Handwerker aus `a_flat_5` bekommt am ersten Zahltag (Tag 7, 08:00) 600 €
/// Wochenlohn aus der Außenwelt (`CommuterWage`), nicht 60 000 €.
#[test]
fn craftsman_wage_is_600_euros() {
    let reg = registry();
    assert_eq!(
        reg.roles["craftsman"].weekly_income(),
        Money::from_euros(600)
    );
    let mut sim = mini(&reg);
    let craftsman = sim
        .world()
        .resource::<crate::craft::CraftCatalog>()
        .staff_of("mini")[0];
    let hh = sim
        .world()
        .resource::<Households>()
        .0
        .values()
        .find(|h| h.members.contains(&craftsman))
        .map(|h| h.id)
        .unwrap();
    assert_eq!(hh, household_id("mini", "a_flat_5"));
    let _ = sim.drain_bookings();
    let payday = SimTime::at(7, 8, 0);
    sim.world_mut().resource_mut::<Clock>().now = payday;
    weekly_payments(sim.world_mut());
    let wages: Vec<Booking> = sim
        .drain_bookings()
        .into_iter()
        .filter(|b| b.purpose == BookingPurpose::Wage(craftsman))
        .collect();
    assert_eq!(wages.len(), 1, "{wages:?}");
    let wage = &wages[0];
    assert_eq!(wage.amount, Money::from_euros(600));
    assert_eq!(wage.from, Party::OutsideWorld(FlowCategory::CommuterWage));
    assert_eq!(wage.to, Party::Account(AccountId::Household(hh)));
    assert_eq!(wage.at, payday);
    assert!(wage.result.is_ok());
}

/// Abnahme #50: Im Wochentakt werden alle Zuflüsse vor allen Abbuchungen
/// gebucht. Die Haushalte starten ohne Guthaben; eine Test-Abbuchung in Höhe
/// des Wocheneinkommens gelingt nur, wenn das Einkommen im selben Tick schon
/// gebucht ist. Eine Abbuchung über das Guthaben hinaus wird abgelehnt und
/// ändert nichts. Ohne Miete: Sie läuft nicht über Daueraufträge und folgt erst
/// danach (`rent::rent_tick`).
#[test]
fn inflows_are_booked_before_debits() {
    let mut reg = registry();
    reg.balance.rent = city_content::RentBalance::default();
    reg.balance.money.start_balance.household = Money::ZERO;
    let mut sim = mini(&reg);
    let incomes = household_incomes(&sim, &reg);
    let (payer, _, income) = *incomes
        .iter()
        .find(|(_, _, income)| income.is_positive())
        .unwrap();
    let (greedy, _, greedy_income) = *incomes.iter().rev().find(|(id, ..)| *id != payer).unwrap();
    {
        let mut orders = sim.world_mut().resource_mut::<StandingOrders>();
        // „a…“ sortiert vor allen Haushalts-IDs nichts: Abbuchungen sind eine
        // eigene Gruppe nach den Zuflüssen, egal wie ihre IDs heißen.
        orders.0.insert(
            "a_test_abbuchung".into(),
            StandingOrder {
                from: AccountId::Household(payer),
                to: Party::OutsideWorld(FlowCategory::Utilities),
                amount: income,
            },
        );
        orders.0.insert(
            "b_zu_hoch".into(),
            StandingOrder {
                from: AccountId::Household(greedy),
                to: Party::OutsideWorld(FlowCategory::Utilities),
                amount: Money(10_000_000),
            },
        );
    }
    let payday = SimTime::at(7, 8, 0);
    sim.run_until(payday, true);
    let greedy_before = sim.ledger().balance(&AccountId::Household(greedy)).unwrap();
    assert_eq!(greedy_before, Money::ZERO);
    sim.run_until(payday + 1, true);
    // Ströme der Betriebe (#49, #51) laufen im selben Tick nebenher.
    let bookings: Vec<Booking> = sim
        .drain_bookings()
        .into_iter()
        .filter(|b| !business_flow(&b.purpose))
        .collect();
    let position = |id: &str| {
        bookings
            .iter()
            .position(|b| b.purpose == BookingPurpose::StandingOrder(id.into()))
            .unwrap()
    };
    let first_debit = position("a_test_abbuchung");
    assert!(
        bookings[..first_debit]
            .iter()
            .all(|b| matches!(b.from, Party::OutsideWorld(_))
                || matches!(b.to, Party::Account(AccountId::Household(_)))),
        "vor der ersten Abbuchung nur Zuflüsse"
    );
    assert_eq!(first_debit + 2, bookings.len(), "Abbuchungen zuletzt");
    assert_eq!(bookings[first_debit].result, Ok(()));
    assert_eq!(sim.ledger().outflow(FlowCategory::Utilities), income);
    // Abgelehnt: Der Haushalt behält genau seine Zuflüsse.
    let rejected = &bookings[position("b_zu_hoch")];
    assert!(matches!(
        rejected.result,
        Err(BookingError::InsufficientFunds { .. })
    ));
    let greedy_in = received(&bookings, &AccountId::Household(greedy), |_| true);
    assert!(greedy_in >= greedy_income);
    assert_eq!(
        sim.ledger().balance(&AccountId::Household(greedy)),
        Some(greedy_in)
    );
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Prüft den Zahltag `payday` (Tag) im Viertel: Lohnbuchungen liegen auf
/// absoluten Ticks (`SimTime::is_aligned`) und sind im Lauf mit
/// Ereignissprung identisch zum Lauf ohne. Für einen späten Zahltag laufen
/// beide Welten bis 07:00 des Zahltags mit Ereignissprung vor; verglichen
/// wird ab dort.
fn assert_payday_aligned_and_fast_path_equivalent(reg: &Registry, payday: u64) {
    let run = |fast: bool| {
        let mut sim = mini(reg);
        if payday > 0 {
            sim.run_until(SimTime::at(payday, 7, 0), true);
        }
        let runs_before = sim.schedule_runs();
        let mut hashes = Vec::new();
        for t in [
            SimTime::at(payday, 8, 0),
            SimTime::at(payday, 8, 0) + 1,
            SimTime::at(payday, 9, 0),
        ] {
            sim.run_until(t, fast);
            hashes.push(sim.state_hash());
        }
        let bookings: Vec<_> = sim
            .drain_bookings()
            .into_iter()
            .map(|b| (b.at, b.from, b.to, b.amount, b.purpose, b.result))
            .collect();
        (hashes, bookings, sim.schedule_runs() - runs_before)
    };
    let (full_hashes, full, full_runs) = run(false);
    let (fast_hashes, fast, fast_runs) = run(true);
    assert_eq!(full_hashes, fast_hashes);
    assert_eq!(full, fast);
    assert!(fast_runs * 10 < full_runs, "{fast_runs} / {full_runs}");
    // Ströme der Betriebe (#49, #51) laufen im Viertel nebenher; geprüft
    // werden die wöchentlichen Zahlungen.
    let weekly: Vec<_> = full
        .iter()
        .filter(|(_, _, _, _, purpose, _)| !business_flow(purpose))
        .collect();
    assert!(!weekly.is_empty());
    for (at, ..) in weekly {
        let since = SimTime::from_ticks(at.ticks() - PAYDAY_OFFSET_TICKS);
        assert!(since.is_aligned(SimTime::TICKS_PER_WEEK), "{at}");
        assert!(at.is_aligned(SimTime::NEEDS_PERIOD), "{at}");
        assert_eq!(*at, SimTime::at(payday, 8, 0));
    }
    // Zustand vor dem Zahltag ≠ danach: Die Buchungen gehen in den Hash.
    assert_ne!(full_hashes[0], full_hashes[1]);
}

/// Abnahme #50: Mit `first_payment_week: 0` fällt der Zahltag auf Tag 0;
/// beide Läufe starten am Tick 0.
#[test]
fn wage_bookings_are_aligned_and_fast_path_equivalent() {
    let mut reg = registry();
    reg.balance.money.wages.first_payment_week = 0;
    assert_payday_aligned_and_fast_path_equivalent(&reg, 0);
}

/// Abnahme #50 mit dem Standardprofil: erster Zahltag Montag, Tag 7, 08:00
/// (außerhalb von `--check-determinism --days 3` und `mini_7_tage`).
#[test]
fn default_payday_is_aligned_and_fast_path_equivalent() {
    let reg = registry();
    assert_eq!(reg.balance.money.wages.first_payment_week, 1);
    assert_payday_aligned_and_fast_path_equivalent(&reg, 7);
}

/// Abnahme #50, Hash-Test: Kontostände und Außenwelt-Summen gehen in den
/// Hash, der Buchungs-Ringpuffer nicht.
#[test]
fn ledger_is_hashed_but_booking_log_is_not() {
    let reg = registry();
    let base = || mini(&reg);
    let mut reference = base();
    let account = AccountId::Household(
        *reference
            .world()
            .resource::<Households>()
            .0
            .keys()
            .next()
            .unwrap(),
    );
    let reference_hash = reference.state_hash();

    // Nur das Protokoll ändert sich.
    let mut logged = base();
    logged.world_mut().resource_mut::<Bookings>().push(Booking {
        at: SimTime::ZERO,
        from: Party::OutsideWorld(FlowCategory::Pension),
        to: Party::Account(account.clone()),
        amount: Money(1),
        purpose: BookingPurpose::SocialBenefit,
        result: Ok(()),
    });
    assert_eq!(logged.state_hash(), reference_hash);

    // Ein Kontostand ändert sich (mit protokolliertem Zufluss).
    let mut credited = base();
    credited
        .world_mut()
        .resource_mut::<Ledger>()
        .transfer(
            &Party::OutsideWorld(FlowCategory::Pension),
            &Party::Account(account.clone()),
            Money(1),
        )
        .unwrap();
    assert_ne!(credited.state_hash(), reference_hash);

    // Nur die Außenwelt-Summen ändern sich: ein Cent hinein, einer hinaus.
    let mut flows = base();
    {
        let mut ledger = flows.world_mut().resource_mut::<Ledger>();
        let acc = Party::Account(account.clone());
        ledger
            .transfer(&Party::OutsideWorld(FlowCategory::Pension), &acc, Money(1))
            .unwrap();
        ledger
            .transfer(
                &acc,
                &Party::OutsideWorld(FlowCategory::Utilities),
                Money(1),
            )
            .unwrap();
    }
    assert_eq!(
        flows.ledger().balance(&account),
        reference.ledger().balance(&account)
    );
    assert_ne!(flows.state_hash(), reference_hash);

    // Daueraufträge gehören zum Zustand.
    let mut ordered = base();
    ordered
        .world_mut()
        .resource_mut::<StandingOrders>()
        .0
        .insert(
            "x".into(),
            StandingOrder {
                from: account,
                to: Party::OutsideWorld(FlowCategory::Utilities),
                amount: Money(1),
            },
        );
    assert_ne!(ordered.state_hash(), reference_hash);
}

/// Der Vertrag: `MoneyAtLeast` prüft die Haushaltskasse, `TransferMoney`
/// bucht beim Abschluss vom Haushalt an den Betrieb des Objekts.
#[test]
fn interaction_pays_the_business_of_its_object() {
    let mut reg = registry();
    let price = Money(250);
    reg.insert_interaction(Interaction {
        id: "test.pay".into(),
        name: "Testkauf".into(),
        tags: vec![],
        actors: vec![Actor {
            slot: "customer".into(),
            or_slots: Vec::new(),
            animation: String::new(),
        }],
        conditions: vec![Condition::MoneyAtLeast(price)],
        duration: DurationSpec::Fixed(GameDuration::Minutes(1)),
        modes: vec![ExecutionMode::Npc],
        interruptible: Interruptibility::Always,
        effects: vec![Effect::TransferMoney {
            from: MoneyParty::ActorHousehold,
            to: MoneyParty::ObjectBusiness,
            amount: price,
        }],
        advertises: Default::default(),
        ends_before_work: false,
        wake_below: Default::default(),
        autopilot_wakes_below: Default::default(),
        per_item: None,
    })
    .unwrap();
    reg.objects
        .get_mut("bakery_counter")
        .unwrap()
        .interactions
        .push("test.pay".into());
    reg.validate().unwrap();

    let mut sim = mini(&reg);
    let counter = sim.world().resource::<ObjectIndex>().0[&object_id("mini", "bakery_counter_1")];
    let households: Vec<_> = sim
        .world()
        .resource::<Households>()
        .0
        .values()
        .cloned()
        .collect();
    let (rich, poor) = (&households[0], &households[1]);
    let entity = |id: AgentId| sim.world().resource::<AgentIndex>().0[&id];
    let (buyer, broke) = (entity(rich.members[0]), entity(poor.members[0]));
    // Der zweite Haushalt hat einen Cent zu wenig.
    let poor_account = Party::Account(AccountId::Household(poor.id));
    let poor_balance = sim
        .ledger()
        .balance(&AccountId::Household(poor.id))
        .unwrap();
    sim.world_mut()
        .resource_mut::<Ledger>()
        .transfer(
            &poor_account,
            &Party::OutsideWorld(FlowCategory::MovingAway),
            poor_balance - price + Money(1),
        )
        .unwrap();
    let ctx = InteractionContext::npc(true, false);
    assert_eq!(
        sim.start_interaction_with_duration(broke, counter, "test.pay", ctx, Some(10)),
        Err(InteractionError::ConditionFailed(Condition::MoneyAtLeast(
            price
        )))
    );

    let before = sim.ledger().clone();
    sim.start_interaction_with_duration(buyer, counter, "test.pay", ctx, Some(10))
        .unwrap();
    sim.run_until(SimTime(20), false);
    let rich_account = AccountId::Household(rich.id);
    let bakery = AccountId::business("mini", "bakery");
    assert_eq!(
        sim.ledger().balance(&rich_account),
        before.balance(&rich_account).map(|b| b - price)
    );
    assert_eq!(
        sim.ledger().balance(&bakery),
        before.balance(&bakery).map(|b| b + price)
    );
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    let paid: Vec<_> = sim
        .drain_bookings()
        .into_iter()
        .filter(|b| b.purpose == BookingPurpose::Interaction("test.pay".into()))
        .collect();
    assert_eq!(paid.len(), 1);
    assert_eq!(paid[0].at, SimTime(10));
}

/// Verlässt das letzte Mitglied den Haushalt, geht das Restguthaben samt
/// erstatteter Kaution (288 €) als protokollierter Abfluss „Wegzug“ hinaus; die
/// Erhaltung bleibt.
#[test]
fn leaving_household_books_moving_away() {
    let reg = registry();
    let mut sim = mini(&reg);
    let household = sim
        .world()
        .resource::<Households>()
        .0
        .values()
        .next()
        .cloned()
        .unwrap();
    let account = AccountId::Household(household.id);
    let rest = sim.ledger().balance(&account).unwrap();
    assert!(rest.is_positive());
    for member in &household.members {
        assert!(sim.despawn_agent(*member));
    }
    assert_eq!(sim.ledger().balance(&account), Some(Money::ZERO));
    assert_eq!(
        sim.ledger().outflow(FlowCategory::MovingAway),
        rest + Money::from_euros(288)
    );
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

// ---------------------------------------------------------------------------
// Startguthaben je Wohnung und Bezieher der Sozialleistung (Issue #52)
// ---------------------------------------------------------------------------

/// Zahltag Tag 7, 08:00, ohne den Lauf bis dorthin: Uhr setzen und den
/// Wochentakt direkt aufrufen.
fn pay_on_day_seven(sim: &mut SimWorld) {
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(7, 8, 0);
    weekly_payments(sim.world_mut());
}

/// Haushalte, deren Einkommen unter der Schwelle liegt (Aufstockung > 0).
fn expected_recipients(sim: &SimWorld, reg: &Registry) -> BTreeSet<HouseholdId> {
    let benefit = &reg.balance.money.social_benefit;
    household_incomes(sim, reg)
        .into_iter()
        .filter(|&(_, n, income)| {
            let n = n as i64;
            income < Money(benefit.income_threshold_per_member.cents() * n)
                && (Money(benefit.basic_need_per_member.cents() * n) - income).is_positive()
        })
        .map(|(hh, ..)| hh)
        .collect()
}

/// Mini mit einer Überschreibung für `c_flat_2` (Szenario, Entwurf 1.9).
fn mini_with_override(change: city_content::HouseholdOverride) -> (Registry, SimWorld) {
    let mut reg = registry();
    let mut scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.households.insert("c_flat_2".into(), change);
    scenario.apply(&mut reg).unwrap();
    let sim = mini(&reg);
    (reg, sim)
}

/// Entwurf 8.1: Am Zahltag steht jeder Haushalt mit Aufstockung unter
/// seinem Tag in `BenefitStats`, kein anderer; außerhalb des Zahltags kommt
/// nichts dazu.
#[test]
fn benefit_recipients_are_counted() {
    let reg = registry();
    let mut sim = mini(&reg);
    assert!(sim.world().resource::<BenefitStats>().recipients.is_empty());
    let expected = expected_recipients(&sim, &reg);
    assert!(!expected.is_empty());
    pay_on_day_seven(&mut sim);
    let stats = sim.world().resource::<BenefitStats>().clone();
    assert_eq!(stats.recipients.len(), 1);
    assert_eq!(stats.recipients[&7], expected);
    assert_eq!(stats.count_on(7), expected.len());
    assert_eq!(stats.count_on(6), 0);
    // Gezählt wird genau, wer eine angenommene Sozialleistung bekam.
    let paid: BTreeSet<HouseholdId> = sim
        .drain_bookings()
        .iter()
        .filter(|b| b.purpose == BookingPurpose::SocialBenefit && b.result.is_ok())
        .filter_map(|b| match &b.to {
            Party::Account(AccountId::Household(hh)) => Some(*hh),
            _ => None,
        })
        .collect();
    assert_eq!(paid, expected);
    // Kein Zahltag: nichts Neues.
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(7, 8, 5);
    weekly_payments(sim.world_mut());
    assert_eq!(*sim.world().resource::<BenefitStats>(), stats);
}

/// Entwurf 8.1: Eine abgelehnte Sozialleistung (hier ein Überlauf der Kasse)
/// zählt nicht; die übrigen Bezieher schon. `mini` hat nur einen Bezieher,
/// `c_flat_2` wird deshalb per Überschreibung zum zweiten.
#[test]
fn benefit_not_counted_when_booking_fails() {
    let (reg, mut sim) = mini_with_override(city_content::HouseholdOverride {
        members: Some(vec!["unemployed".into(), "unemployed".into()]),
        ..Default::default()
    });
    let expected = expected_recipients(&sim, &reg);
    assert!(expected.len() >= 2, "{expected:?}");
    let failing = *expected.first().unwrap();
    let account = AccountId::Household(failing);
    let balance = sim.ledger().balance(&account).unwrap();
    sim.world_mut()
        .resource_mut::<Ledger>()
        .credit_without_counter_booking(&account, Money(i64::MAX) - balance)
        .unwrap();
    pay_on_day_seven(&mut sim);
    let bookings = sim.drain_bookings();
    assert!(bookings.iter().any(|b| {
        b.purpose == BookingPurpose::SocialBenefit
            && b.to == Party::Account(account.clone())
            && matches!(b.result, Err(BookingError::Overflow(_)))
    }));
    let stats = sim.world().resource::<BenefitStats>();
    let mut rest = expected.clone();
    rest.remove(&failing);
    assert_eq!(stats.recipients[&7], rest);
}

/// Entwurf 8.3: `start.balance` einer Wohnung ersetzt das Startguthaben aus
/// `balance.ron` nur für diesen Haushalt; die Summe der Startguthaben passt.
#[test]
fn plan_accounts_uses_household_start() {
    let (reg, sim) = mini_with_override(city_content::HouseholdOverride {
        balance: Some(Money::ZERO),
        ..Default::default()
    });
    let start = reg.balance.money.start_balance.household;
    assert!(start.is_positive());
    let target = household_id("mini", "c_flat_2");
    let ledger = sim.ledger();
    let households = sim.world().resource::<Households>();
    assert!(households.0.contains_key(&target));
    for id in households.0.keys() {
        let account = ledger.get(&AccountId::Household(*id)).unwrap();
        let expected = if *id == target { Money::ZERO } else { start };
        assert_eq!((account.balance, account.opening), (expected, expected));
    }
    // Ohne Überschreibung: Standard für alle (gleiche Liste, gleiche Reihenfolge).
    let plain = registry();
    let unit_start = city_content::HouseholdStartDef::default();
    let ids: Vec<HouseholdId> = households.0.keys().copied().collect();
    let plans = plan_accounts(&plain, "mini", ids.iter().map(|&id| (id, &unit_start)));
    let with_start = city_content::HouseholdStartDef {
        balance: Some(Money(123)),
        ..Default::default()
    };
    let changed = plan_accounts(
        &plain,
        "mini",
        ids.iter().map(|&id| {
            (
                id,
                if id == target {
                    &with_start
                } else {
                    &unit_start
                },
            )
        }),
    );
    assert_eq!(plans.len(), changed.len());
    for (a, b) in plans.iter().zip(&changed) {
        assert_eq!(a.id, b.id);
        let expected = if a.id == AccountId::Household(target) {
            Money(123)
        } else {
            a.opening
        };
        assert_eq!(b.opening, expected, "{}", a.id);
    }
}

/// Entwurf 8.2: `members` ersetzt die Rollen einer Wohnung (hier Rentnerin →
/// arbeitslos). Am Zahltag gibt es dort weder Lohn noch Rente, nur die
/// Sozialleistung für zwei und den Wohnkostenanteil, und der Haushalt zählt als
/// Bezieher.
#[test]
fn members_override_removes_income() {
    let (reg, mut sim) = mini_with_override(city_content::HouseholdOverride {
        members: Some(vec!["unemployed".into(), "unemployed".into()]),
        ..Default::default()
    });
    let target = household_id("mini", "c_flat_2");
    let account = AccountId::Household(target);
    let roles: Vec<String> = sim.world().resource::<Households>().0[&target]
        .members
        .iter()
        .map(|&m| role_of(&sim, m).unwrap().role_id.clone())
        .collect();
    assert_eq!(roles, ["unemployed", "unemployed"]);
    let before = sim.ledger().balance(&account).unwrap();
    pay_on_day_seven(&mut sim);
    let bookings = sim.drain_bookings();
    let income = received(&bookings, &account, |p| {
        matches!(p, BookingPurpose::Wage(_) | BookingPurpose::Pension(_))
    });
    assert_eq!(income, Money::ZERO);
    let benefit = &reg.balance.money.social_benefit;
    let social = received(&bookings, &account, |p| *p == BookingPurpose::SocialBenefit);
    assert_eq!(social, Money(benefit.basic_need_per_member.cents() * 2));
    // Ohne Einkommen trägt der Wohnkostenanteil die ganze Miete.
    let housing = received(&bookings, &account, |p| {
        matches!(p, BookingPurpose::HousingBenefit { .. })
    });
    assert_eq!(housing, Money::from_euros(168));
    assert_eq!(
        sim.ledger().balance(&account).unwrap() - before,
        social + housing
    );
    let stats = sim.world().resource::<BenefitStats>();
    assert!(stats.recipients[&7].contains(&target));
    assert!(stats.housing[&7].contains(&target));
}
