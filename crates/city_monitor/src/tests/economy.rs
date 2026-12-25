use super::buildings::broken_heating;
use super::{mini, registry};
use crate::economy::*;
use crate::history::{FlowKind, FlowSum, History, MoneyDay, flow_kind};
use crate::setup::build_world;
use city_content::ScenarioDef;
use city_core::{AgentId, ContractId, FlowCategory, HouseholdId, Money, SimTime};
use city_sim::business::Businesses;
use city_sim::economy::post;
use city_sim::{
    AccountId, BookingPurpose, Bookings, Households, ItemLocation, ItemStatus, Items, Ledger,
    Party, SimWorld,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn cents(cents: i64) -> Money {
    Money::from_cents(cents)
}

fn account(id: &AccountId) -> Party {
    Party::Account(id.clone())
}

/// Kontenbuch von Hand, dessen Buchungen wie im Lauf in einem [`MoneyDay`]
/// landen.
#[derive(Default)]
struct Book {
    ledger: Ledger,
    log: Bookings,
}

impl Book {
    fn post(&mut self, from: Party, to: Party, amount: i64, purpose: BookingPurpose) -> bool {
        let at = SimTime::at(0, 9, 0);
        let (ledger, log) = (&mut self.ledger, &mut self.log);
        post(ledger, log, at, from, to, cents(amount), purpose).is_ok()
    }

    fn day(&mut self) -> MoneyDay {
        let mut day = MoneyDay::default();
        for booking in self.log.drain() {
            day.record(&booking);
        }
        day
    }
}

fn flow(direction: Direction, category: &str, amount: i64, count: u64) -> FlowRow {
    FlowRow {
        direction,
        category: category.into(),
        amount: cents(amount),
        count,
    }
}

/// Ein Lauf über den ersten Zahltag: acht Tage `mini`.
fn week(registry: &city_content::Registry) -> (SimWorld, History) {
    let mut sim = mini(registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(8, 0, 0));
    (sim, history)
}

/// Netto-Bewegung eines Kontos aus den Buchungen.
fn net(days: &[&MoneyDay], id: &AccountId) -> Money {
    let party = account(id);
    let mut net = Money::ZERO;
    for (key, sum) in days.iter().flat_map(|d| &d.flows) {
        if key.to == party {
            net += sum.amount;
        }
        if key.from == party {
            net -= sum.amount;
        }
    }
    net
}

/// Stände, Änderungen und Flüsse auf den Cent, für einen Tag und seit dem
/// Start.
#[test]
fn economy_rows_from_hand_built_ledger() {
    use Direction::{Inflow, Internal, Outflow};
    let home = AccountId::Household(HouseholdId(1));
    let shop = AccountId::Business("x/shop".into());
    let landlord = AccountId::Owner("x/landlord".into());
    let outside = Party::OutsideWorld;
    let buy = || BookingPurpose::Purchase {
        interaction: "shop.pay".into(),
    };
    let wage = || BookingPurpose::Wage(AgentId(7));

    let mut book = Book::default();
    let ledger = &mut book.ledger;
    ledger
        .open_account(home.clone(), cents(10_000), false)
        .unwrap();
    ledger
        .open_account(shop.clone(), cents(5_000), true)
        .unwrap();

    // Erster Tag.
    assert!(book.post(account(&home), account(&shop), 350, buy()));
    let first = book.day();
    let before = book.ledger.clone();

    // Zweiter Tag; der Eigentümer kommt erst jetzt dazu.
    book.ledger
        .open_account(landlord.clone(), cents(2_000), false)
        .unwrap();
    assert!(book.post(account(&home), account(&shop), 350, buy()));
    assert!(book.post(account(&home), account(&shop), 125, buy()));
    assert!(book.post(account(&shop), account(&home), 6_001, wage()));
    assert!(book.post(
        outside(FlowCategory::CommuterWage),
        account(&home),
        4_000,
        wage(),
    ));
    assert!(book.post(
        outside(FlowCategory::Pension),
        account(&home),
        9_000,
        BookingPurpose::Pension(AgentId(8)),
    ));
    assert!(book.post(
        account(&shop),
        outside(FlowCategory::Wholesale),
        777,
        BookingPurpose::Ingredients {
            interaction: "oven.bake".into(),
        },
    ));
    // Ohne Deckung: abgelehnt, bewegt also kein Geld.
    assert!(!book.post(account(&landlord), account(&home), 2_001, buy()));
    let second = book.day();
    let after = &book.ledger;

    assert_eq!(
        flow_rows(Some(&before), after, &[&second]),
        [
            flow(Inflow, "Renten", 9_000, 1),
            flow(Inflow, "Löhne (Pendeljobs)", 4_000, 1),
            flow(Outflow, "Großhandel", 777, 1),
            flow(Internal, "Löhne", 6_001, 1),
            flow(Internal, "Einkäufe", 475, 2),
        ]
    );
    let total = flow_rows(None, after, &[&first, &second]);
    assert_eq!(total[4], flow(Internal, "Einkäufe", 825, 3));
    assert_eq!(total.len(), 5);
    assert_eq!(second.rejected.len(), 1);
    assert_eq!(second.rejected[0].amount, cents(2_001));

    // Stände und Änderungen: gegen den Vortag, sonst gegen das Startguthaben.
    assert_eq!(after.balance(&home), Some(cents(28_176)));
    assert_eq!(after.balance(&shop), Some(cents(-953)));
    let day = |id| account_change(Some(&before), after, id);
    let all = |id| account_change(None, after, id);
    assert_eq!((day(&home), all(&home)), (cents(18_526), cents(18_176)));
    assert_eq!((day(&shop), all(&shop)), (cents(-6_303), cents(-5_953)));
    assert_eq!((day(&landlord), all(&landlord)), (Money::ZERO, Money::ZERO));

    // Ampel: grün, und mit Geld aus dem Nichts rot mit Betrag.
    assert!(conservation(after).ok());
    assert_eq!(conservation(after).text(), "ERHALTUNG OK · 0 CENT");
    let mut broken = after.clone();
    broken
        .credit_without_counter_booking(&home, cents(500))
        .unwrap();
    let light = conservation(&broken);
    assert_eq!((light.ok(), light.gap), (false, cents(500)));
    assert_eq!(light.text(), "ERHALTUNG VERLETZT · +500 CENT");
}

/// Jede Buchung rund um die Miete hat ihre eigene Art.
#[test]
fn rent_purposes_have_their_own_kind() {
    let contract = ContractId(7);
    for (purpose, kind, label) in [
        (
            BookingPurpose::Rent {
                contract,
                late: false,
            },
            FlowKind::Rent,
            "Mieten",
        ),
        (
            BookingPurpose::Rent {
                contract,
                late: true,
            },
            FlowKind::Rent,
            "Mieten",
        ),
        (
            BookingPurpose::Utilities { contract },
            FlowKind::Utilities,
            "Nebenkosten",
        ),
        (
            BookingPurpose::HousingBenefit { contract },
            FlowKind::HousingBenefit,
            "Wohnkostenanteil",
        ),
        (
            BookingPurpose::RentDepositSettlement { contract },
            FlowKind::RentDepositSettlement,
            "Kaution an Eigentümer",
        ),
        (
            BookingPurpose::RentDepositRefund { contract },
            FlowKind::RentDepositRefund,
            "Kaution zurück",
        ),
    ] {
        assert_eq!(flow_kind(&purpose), kind);
        assert_eq!(kind.label(), label);
    }
}

/// Ein Zweck, den der Monitor nicht kennt, behält Namen und Betrag.
#[test]
fn unknown_purpose_keeps_its_name() {
    let home = AccountId::Household(HouseholdId(1));
    let landlord = AccountId::Owner("x/landlord".into());
    let mut book = Book::default();
    let ledger = &mut book.ledger;
    ledger
        .open_account(home.clone(), cents(1_000), false)
        .unwrap();
    ledger
        .open_account(landlord.clone(), Money::ZERO, false)
        .unwrap();
    let order = || BookingPurpose::StandingOrder("x".into());
    assert!(book.post(account(&home), account(&landlord), 300, order()));
    assert!(book.post(
        account(&home),
        Party::OutsideWorld(FlowCategory::Utilities),
        200,
        order(),
    ));
    let day = book.day();
    let kinds: Vec<_> = day.flows.keys().map(|k| k.kind.clone()).collect();
    assert_eq!(kinds, vec![FlowKind::Other("StandingOrder".into()); 2]);
    assert_eq!(
        flow_rows(None, &book.ledger, &[&day]),
        [
            flow(Direction::Outflow, "versorger", 200, 1),
            flow(Direction::Internal, "StandingOrder", 300, 1),
        ]
    );
    assert_eq!(net(&[&day], &home), cents(-500));
}

/// Je Tag und Kategorie zeigen Kontenbuch und Buchungen dasselbe, und die
/// Tage ergeben zusammen den ganzen Lauf.
#[test]
fn economy_day_matches_ledger_and_bookings() {
    let registry = registry();
    let (sim, history) = week(&registry);
    assert_eq!(history.lost_bookings, 0);
    let view = |scope| economy_view(&sim, &registry, &history, scope);

    let mut summed: BTreeMap<(Direction, String), FlowSum> = BTreeMap::new();
    let mut changes = Money::ZERO;
    for day in 0..8 {
        let shown = view(Scope::Day(day));
        assert!(shown.conservation.ok(), "Tag {day}");
        assert!(shown.rejected.is_empty(), "Tag {day}: {:?}", shown.rejected);
        // Erwartung nur aus den Buchungen; die Ansicht nimmt die
        // Außenwelt-Beträge aus dem Kontenbuch.
        let mut booked: BTreeMap<(Direction, String), FlowSum> = BTreeMap::new();
        for (key, sum) in &history.money[&day].flows {
            let row = match (&key.from, &key.to) {
                (Party::OutsideWorld(c), _) => (Direction::Inflow, flow_label(*c).to_owned()),
                (_, Party::OutsideWorld(c)) => (Direction::Outflow, flow_label(*c).to_owned()),
                _ => (Direction::Internal, key.kind.label().to_owned()),
            };
            for target in [&mut booked, &mut summed] {
                let entry = target.entry(row.clone()).or_default();
                entry.amount += sum.amount;
                entry.count += sum.count;
            }
        }
        assert_eq!(by_category(&shown.flows), booked, "Tag {day}");
        changes += shown.total_change;
    }
    // Der Zahltag (Tag 7, 08:00) ist dabei: Lohn vom Betrieb und Rente.
    let payday = by_category(&view(Scope::Day(7)).flows);
    assert!(payday.contains_key(&(Direction::Internal, "Löhne".into())));
    assert!(payday.contains_key(&(Direction::Inflow, "Renten".into())));

    let total = view(Scope::Total);
    assert!(total.conservation.ok());
    assert_eq!(by_category(&total.flows), summed);
    assert_eq!(total.total_change, changes);
    assert_eq!(total.total, sim.ledger().total_balance());
    assert_eq!(total.total - sim.ledger().total_opening(), changes);

    // Ein Tag ohne Aufzeichnung zeigt die jetzigen Stände ohne Bewegung.
    let unknown = view(Scope::Day(99));
    assert_eq!((unknown.total, unknown.flows.len()), (total.total, 0));
    assert_eq!(unknown.total_change, Money::ZERO);
}

fn by_category(rows: &[FlowRow]) -> BTreeMap<(Direction, String), FlowSum> {
    let map: BTreeMap<_, _> = rows
        .iter()
        .map(|r| {
            let sum = FlowSum {
                amount: r.amount,
                count: r.count,
            };
            ((r.direction, r.category.clone()), sum)
        })
        .collect();
    assert_eq!(map.len(), rows.len(), "Kategorie doppelt");
    map
}

/// Jedes Konto ändert sich um genau seine Buchungen, und die Betriebszeilen
/// stimmen mit den Zählern der Simulation und dem Bestand überein.
#[test]
fn business_rows_add_up() {
    let registry = registry();
    let (sim, history) = week(&registry);
    let live = sim.world().resource::<Items>();
    let scopes = (0..8).map(Scope::Day).chain([Scope::Total]);
    for scope in scopes {
        let view = economy_view(&sim, &registry, &history, scope);
        let days: Vec<&MoneyDay> = match scope {
            Scope::Day(day) => vec![&history.money[&day]],
            Scope::Total => history.money.values().collect(),
        };
        for row in &view.households {
            let id = AccountId::Household(row.id);
            assert_eq!(row.change, net(&days, &id), "{scope:?} {}", row.home);
        }
        for row in &view.owners {
            let id = AccountId::Owner(row.key.clone());
            assert_eq!(row.change, net(&days, &id), "{scope:?} {}", row.key);
        }
        for row in &view.businesses {
            let id = AccountId::Business(row.key.clone());
            assert_eq!(row.change, net(&days, &id), "{scope:?} {}", row.key);
            assert_eq!(
                row.change,
                row.sales + row.walk_in - row.purchases - row.wages + row.other
            );

            let revenue = |day: u64| {
                let counters = history.goods_at_day_start.get(&day);
                let counters = counters.unwrap_or(live.counters());
                counters.revenue.get(&id).copied().unwrap_or_default()
            };
            let sold = match scope {
                Scope::Day(day) => revenue(day + 1) - revenue(day),
                Scope::Total => revenue(8),
            };
            assert_eq!(row.sales, sold, "{scope:?} {}", row.key);
            // `other` ist der Rest und fängt jeden Fehler auf. Deshalb stehen
            // auch Einkauf und Laufkundschaft gegen die Zähler.
            let counted = |day: u64| {
                let live = &sim.world().resource::<Businesses>().by_account;
                let counters = match history.business_at_day_start.get(&day) {
                    Some(counters) => counters.get(&id),
                    None => live.get(&id).map(|state| &state.counters),
                };
                counters.map_or((Money::ZERO, Money::ZERO), |c| {
                    (c.purchase_cost, c.walk_in_revenue)
                })
            };
            let (from, to) = match scope {
                Scope::Day(day) => (counted(day), counted(day + 1)),
                Scope::Total => ((Money::ZERO, Money::ZERO), counted(8)),
            };
            assert_eq!(row.purchases, to.0 - from.0, "{scope:?} {}", row.key);
            assert_eq!(row.walk_in, to.1 - from.1, "{scope:?} {}", row.key);

            for cell in &row.stock {
                let qty: u64 = live
                    .iter()
                    .map(|(_, item)| item)
                    .filter(|i| i.good == cell.good && i.owner.as_ref() == Some(&id))
                    .filter(|i| i.status == ItemStatus::Owned)
                    .filter(|i| matches!(i.location, ItemLocation::InObject { .. }))
                    .map(|i| u64::from(i.qty))
                    .sum();
                assert_eq!(cell.qty, qty, "{} {}", row.key, cell.good);
                assert!(cell.sold_out_minutes <= row.open_minutes);
            }
        }
    }

    let total = economy_view(&sim, &registry, &history, Scope::Total);
    let row = |key: &str| total.businesses.iter().find(|b| b.key == key).unwrap();
    let bakery = row("mini/bakery");
    assert_eq!(bakery.name, "Bäckerei");
    assert!(bakery.sales.is_positive() && bakery.walk_in.is_positive());
    assert!(bakery.purchases.is_positive() && bakery.wages.is_positive());
    assert!(!bakery.stock.is_empty() && bakery.open_minutes > 0);
    assert_eq!(bakery.today, Some(ShopDay::OnPlan));
    // Ein Laden ohne Betriebstyp hat ein Konto, aber weder Sortiment noch
    // Öffnungsplan.
    let agency = row("mini/estate_agency");
    assert_eq!(agency.name, "Maklerbüro");
    assert!(agency.stock.is_empty());
    assert_eq!((agency.open_minutes, agency.today), (0, None));
}

/// Was im Pfandautomaten liegt, ist kein Bestand (Issue #79).
#[test]
fn stock_leaves_out_the_deposit_machine() {
    let registry = registry();
    let (mut sim, history) = week(&registry);
    let stock = |sim: &SimWorld| {
        let view = economy_view(sim, &registry, &history, Scope::Total);
        let rows = view.businesses;
        let row = rows.into_iter().find(|b| b.key == "mini/kiosk").unwrap();
        let cells = row.stock.into_iter();
        cells.map(|c| (c.good, c.qty)).collect::<Vec<_>>()
    };
    let before = stock(&sim);
    let kiosk = AccountId::business("mini", "kiosk");
    let machine = city_sim::object_id("mini", "kiosk_deposit_machine");
    sim.inject_unbalanced_item("snack", 7, kiosk, machine);
    assert_eq!(stock(&sim), before);
}

/// Minuten offen und ausverkauft zählen im Zeitraum, nicht seit dem Start. In
/// `mini` ist selten etwas ausverkauft, deshalb stehen die Zähler von Hand da.
#[test]
fn sold_out_minutes_count_within_the_scope() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(2, 0, 0));
    let bakery = AccountId::Business("mini/bakery".into());
    for (day, open, sold_out) in [(1, 300, 40), (2, 720, 100)] {
        let counters = history.business_at_day_start.get_mut(&day).unwrap();
        let counters = counters.get_mut(&bakery).unwrap();
        counters.open_minutes = open;
        counters.sold_out_minutes = BTreeMap::from([("bread".into(), sold_out)]);
    }
    let minutes = |day: u64| {
        let view = economy_view(&sim, &registry, &history, Scope::Day(day));
        let row = view.businesses.iter().find(|b| b.key == "mini/bakery");
        let row = row.unwrap();
        let sold_out = row
            .stock
            .iter()
            .map(|c| (c.good.clone(), c.sold_out_minutes));
        let sold_out: Vec<_> = sold_out.filter(|(_, minutes)| *minutes > 0).collect();
        (row.open_minutes, sold_out)
    };
    assert_eq!(minutes(0), (300, vec![("bread".into(), 40)]));
    assert_eq!(minutes(1), (420, vec![("bread".into(), 60)]));
}

/// Ohne Personal bleibt die Bäckerei außerplanmäßig zu, sonntags haben die
/// Läden Ruhetag. Beides ist nicht „nach Plan“.
#[test]
fn shops_tell_rest_days_from_closures() {
    let days = |sim: &SimWorld, registry: &city_content::Registry| {
        let history = History::default();
        let view = economy_view(sim, registry, &history, Scope::Total);
        ["mini/bakery", "mini/kiosk", "mini/estate_agency"]
            .map(|key| view.businesses.iter().find(|b| b.key == key).unwrap().today)
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("scenarios/baeckerei_ohne_personal.ron");
    let scenario = ScenarioDef::load(file).unwrap();
    let mut unstaffed = registry();
    scenario.apply(&mut unstaffed).unwrap();
    let mut sim = build_world(&unstaffed, &scenario).unwrap();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let (plan, unplanned) = (Some(ShopDay::OnPlan), Some(ShopDay::Unplanned));
    assert_eq!(days(&sim, &unstaffed), [unplanned, plan, None]);

    let registry = registry();
    let mut sim = mini(&registry);
    sim.run_until(SimTime::at(6, 12, 0), true);
    let rest = Some(ShopDay::RestDay);
    assert_eq!(days(&sim, &registry), [rest, rest, None]);
}

/// Die Zeile eines Eigentümers: seine Gebäude, das für den Auftrag
/// reservierte Geld, der offene Mangel und danach die bezahlte Reparatur.
#[test]
fn owner_row_follows_a_repair() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    let owner = |sim: &SimWorld, history: &History, scope| {
        let view = economy_view(sim, &registry, history, scope);
        let mut rows = view.owners.into_iter();
        rows.find(|o| o.key == "mini/landlord_c").unwrap()
    };
    // Vergeben, aber noch nicht begonnen.
    history.advance(&mut sim, SimTime::at(1, 7, 0));
    let waiting = owner(&sim, &history, Scope::Day(1));
    let price = sim
        .craft_jobs()
        .active
        .values()
        .next()
        .unwrap()
        .price
        .total();
    assert!(price.is_positive());
    assert_eq!(waiting.buildings, ["Haus C"]);
    assert_eq!((waiting.committed, waiting.open_defects), (price, 1));
    assert_eq!(
        (waiting.repairs, waiting.change),
        (Money::ZERO, Money::ZERO)
    );

    history.advance(&mut sim, SimTime::at(3, 0, 0));
    let repaired = owner(&sim, &history, Scope::Day(1));
    assert_eq!(
        (repaired.committed, repaired.open_defects),
        (Money::ZERO, 0)
    );
    assert_eq!(repaired.repairs, price);
    assert_eq!(repaired.change, Money::ZERO - price);
    assert_eq!(repaired.balance, waiting.balance - price);
    assert_eq!(owner(&sim, &history, Scope::Day(2)).repairs, Money::ZERO);
    assert_eq!(owner(&sim, &history, Scope::Total).repairs, price);
}

/// Jedes Konto steht in genau einer Tabelle, auch eines ohne eigene Tabelle
/// und eines, dessen Haushalt weggezogen ist.
#[test]
fn every_account_is_listed_once() {
    let person = AccountId::Person(AgentId(5));
    assert_eq!(account_group(&person), AccountGroup::Other);
    let mut book = Book::default();
    let ledger = &mut book.ledger;
    ledger
        .open_account(person.clone(), cents(1_234), false)
        .unwrap();
    ledger
        .open_account(AccountId::Owner("x/y".into()), cents(1), false)
        .unwrap();
    assert_eq!(
        other_account_rows(None, ledger),
        [AccountRow {
            name: person.to_string(),
            balance: cents(1_234),
            change: Money::ZERO,
        }]
    );

    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(0, 12, 0));
    let household = {
        let households = &sim.world().resource::<Households>().0;
        households.values().next().unwrap().clone()
    };
    let home = format!("{}/{}", household.district, household.unit);
    let members = household.members.len();
    let row = |sim: &SimWorld, history: &History| {
        let view = economy_view(sim, &registry, history, Scope::Day(0));
        assert_complete(&view, sim.ledger());
        let mut rows = view.households.into_iter();
        rows.find(|h| h.id == household.id).unwrap()
    };
    let before = row(&sim, &history);
    assert_eq!((&before.home, before.members), (&home, members));
    assert!(before.balance.is_positive());
    // Ohne Rückstand kommt die Kaution zurück und zieht mit weg.
    let deposit = sim.contracts().of_tenant(household.id).unwrap().deposit;
    assert!(deposit.is_positive());

    for id in &household.members {
        assert!(sim.despawn_agent(*id));
    }
    // Die Buchung „Wegzug“ holt erst der nächste Abschnitt ab.
    history.advance(&mut sim, SimTime::at(0, 12, 10));
    let after = row(&sim, &history);
    assert_eq!((&after.home, after.members), (&home, 0));
    assert_eq!(after.balance, Money::ZERO);
    assert_eq!(after.change, before.change - before.balance);
    let view = economy_view(&sim, &registry, &history, Scope::Day(0));
    let moved = by_category(&view.flows)[&(Direction::Outflow, "Wegzug".into())];
    assert_eq!((moved.amount, moved.count), (before.balance + deposit, 1));
}

fn assert_complete(view: &EconomyView, ledger: &Ledger) {
    let mut balances: Vec<Money> = Vec::new();
    balances.extend(view.businesses.iter().map(|r| r.balance));
    balances.extend(view.owners.iter().map(|r| r.balance));
    balances.extend(view.households.iter().map(|r| r.balance));
    balances.extend(view.other_accounts.iter().map(|r| r.balance));
    assert_eq!(balances.len(), ledger.accounts().count());
    assert_eq!(balances.iter().sum::<Money>(), ledger.total_balance());
    assert_eq!(view.total, ledger.total_balance());
}

/// Eine abgelehnte Buchung steht mit lesbaren Namen und Grund in der Liste
/// und in keiner Summe.
#[test]
fn rejected_bookings_are_listed_but_not_counted() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let quiet = economy_view(&sim, &registry, &history, Scope::Day(0));

    let flat = AccountId::Household(city_sim::household_id("mini", "c_flat_1"));
    let mut book = Book::default();
    let ledger = &mut book.ledger;
    ledger.open_account(flat.clone(), cents(5), false).unwrap();
    assert!(!book.post(
        account(&flat),
        Party::OutsideWorld(FlowCategory::Utilities),
        600,
        BookingPurpose::StandingOrder("strom".into()),
    ));
    history.money.insert(0, book.day());

    let view = economy_view(&sim, &registry, &history, Scope::Day(0));
    assert_eq!(
        view.rejected,
        [RejectedRow {
            at: SimTime::at(0, 9, 0),
            category: "StandingOrder".into(),
            from: "mini/c_flat_1".into(),
            to: "Außenwelt (versorger)".into(),
            amount: cents(600),
            reason: "Stand 0,05 € reicht nicht".into(),
        }]
    );
    assert_eq!((view.total, view.flows), (quiet.total, quiet.flows));
}

/// Pfand (Issue #79) hat eigene Etiketten, und Leergut steht mit seinem
/// Pfandwert in der Warenliste, nicht mit 0 €.
#[test]
fn deposits_are_labelled_and_priced() {
    assert_eq!(flow_label(FlowCategory::Deposit), "Pfand");
    let labels = [
        BookingPurpose::DepositDelivery {
            good: "water".into(),
            qty: 1,
        },
        BookingPurpose::DepositPayout,
        BookingPurpose::DepositRefund,
        BookingPurpose::WalkInDrinks,
        BookingPurpose::WalkInDeposit,
    ]
    .map(|purpose| crate::history::flow_kind(&purpose).label().to_owned());
    assert_eq!(
        labels,
        [
            "Pfand auf Lieferungen",
            "Pfandauszahlung",
            "Pfanderstattung",
            "Getränke an Laufkundschaft",
            "Pfand von Laufkundschaft",
        ]
    );

    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let first = crate::views::inventory_overview(&sim, &registry);
    let somewhere = sim
        .world()
        .resource::<city_sim::objects::ObjectIndex>()
        .0
        .keys()
        .next();
    let object = *somewhere.unwrap();
    let ids = ["water", "water_empty"].map(|g| sim.inject_unbalanced_item(g, 2, None, object));
    let view = crate::views::inventory_overview(&sim, &registry);
    assert_eq!(view.total_items, first.total_items + 2);
    let price = |id| {
        let row = view.all_items.iter().find(|r| r.id == id).unwrap();
        (row.unit_price, row.total_price)
    };
    assert_eq!(price(ids[0]), (cents(125), cents(250)));
    assert_eq!(price(ids[1]), (cents(25), cents(50)));
}

/// Was das Fenster über den Tabellen zeigt: Die Gruppen ergeben zusammen die
/// Geldmenge, der größte Fluss füllt seinen Balken.
#[test]
fn groups_and_shares_match_the_tables() {
    let registry = registry();
    let (sim, history) = week(&registry);
    for scope in [Scope::Day(7), Scope::Total] {
        let mut view = economy_view(&sim, &registry, &history, scope);
        let groups = view.groups();
        let names: Vec<_> = groups.iter().map(|g| g.name).collect();
        assert_eq!(
            names,
            ["Haushalte", "Betriebe", "Eigentümer", "übrige Konten"]
        );
        // Ohne eigene Tabelle sind bisher die Kautionskonten.
        let deposits: Money = sim.contracts().active.values().map(|c| c.deposit).sum();
        let other = &groups[3];
        assert_eq!(other.accounts, sim.contracts().active.len());
        assert_eq!((other.balance, other.change), (deposits, Money::ZERO));
        assert_eq!(groups[0].accounts, view.households.len());
        let sum = |read: fn(&GroupRow) -> Money| groups.iter().map(read).sum::<Money>();
        assert_eq!(sum(|g| g.balance), view.total);
        assert_eq!(sum(|g| g.change), view.total_change);
        // Die Geldmenge ändert sich nur über die Grenze zur Außenwelt.
        let [inflow, outflow] = [Direction::Inflow, Direction::Outflow].map(|d| view.flow_total(d));
        assert_eq!(inflow - outflow, view.total_change);

        let shares: Vec<f32> = view.flows.iter().map(|r| view.flow_share(r)).collect();
        assert_eq!(shares.iter().copied().reduce(f32::max), Some(1.0));
        assert!(shares.iter().all(|s| (0.0..=1.0).contains(s)), "{shares:?}");

        view.other_accounts.push(AccountRow {
            name: "person".into(),
            balance: cents(7),
            change: cents(-3),
        });
        let more = view.groups().pop().unwrap();
        assert_eq!((more.name, more.accounts), (other.name, other.accounts + 1));
        assert_eq!(
            (more.balance, more.change),
            (deposits + cents(7), cents(-3))
        );
    }
    assert_eq!(signed(cents(1_250)), "+12,50 €");
    assert_eq!(signed(cents(-1_250)), "-12,50 €");
    assert_eq!(signed(Money::ZERO), "0,00 €");
}

/// Mieteinnahmen und Nebenkosten je Eigentümer sind die der Verträge, je Tag
/// und über den ganzen Lauf, und kein Posten fehlt.
#[test]
fn owner_income_matches_contracts() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    // Gezahlte Mieten und Nebenkosten je Eigentümer seit dem Start.
    let paid = |sim: &SimWorld| {
        let contracts = sim.contracts();
        let mut sums: BTreeMap<String, (Money, Money)> = BTreeMap::new();
        for contract in contracts.active.values().chain(contracts.ended.values()) {
            let AccountId::Owner(key) = &contract.landlord else {
                panic!("{contract:?}");
            };
            let sum = sums.entry(key.clone()).or_default();
            sum.0 += contract.stats.paid;
            sum.1 += contract.stats.utilities_paid;
        }
        sums
    };
    let mut seen = vec![paid(&sim)];
    for day in 1..=15 {
        history.advance(&mut sim, SimTime::at(day, 0, 0));
        seen.push(paid(&sim));
    }
    let owners = |scope| economy_view(&sim, &registry, &history, scope).owners;
    let mut sums: BTreeMap<String, (Money, Money)> = BTreeMap::new();
    for day in 0..15 {
        for row in owners(Scope::Day(day)) {
            let [then, now] = [day, day + 1].map(|d| {
                let sums = &seen[usize::try_from(d).unwrap()];
                sums.get(&row.key).copied().unwrap_or_default()
            });
            let expected = (now.0 - then.0, now.1 - then.1);
            assert_eq!((row.rent, row.utilities), expected, "Tag {day}: {row:?}");
            let posts = row.rent + row.deposits_kept - row.utilities - row.repairs;
            assert_eq!((row.other, row.change), (Money::ZERO, posts), "{row:?}");
            let sum = sums.entry(row.key).or_default();
            sum.0 += row.rent;
            sum.1 += row.utilities;
        }
    }
    let income = |day| -> Money { owners(Scope::Day(day)).iter().map(|o| o.rent).sum() };
    assert!(income(7).is_positive() && income(14).is_positive());
    assert_eq!(income(6), Money::ZERO);
    for row in owners(Scope::Total) {
        assert_eq!((row.rent, row.utilities), sums[&row.key], "{row:?}");
        assert_eq!(row.other, Money::ZERO, "{row:?}");
    }
}

/// Kautionskonten heißen nach ihrer Wohnung, auch nach dem Vertragsende.
#[test]
fn deposit_accounts_are_named_after_the_flat() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let flat = city_sim::household_id("mini", "a_flat_4");
    let members = sim.world().resource::<Households>().0[&flat]
        .members
        .clone();
    let deposits = |sim: &SimWorld, history: &History| -> Vec<String> {
        let view = economy_view(sim, &registry, history, Scope::Total);
        view.other_accounts.into_iter().map(|a| a.name).collect()
    };
    let before = deposits(&sim, &history);
    assert!(before.contains(&"Kaution mini/a_flat_4".to_owned()));
    assert!(before.iter().all(|n| n.starts_with("Kaution mini/")));
    for id in members {
        assert!(sim.despawn_agent(id));
    }
    history.advance(&mut sim, SimTime::at(0, 0, 10));
    assert_eq!(deposits(&sim, &history), before);
}
