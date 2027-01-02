//! Abnahme des MVP-Vermieters (5.8, Notiz 0103): `vernachlaessigtes_haus.ron` und
//! `gepflegtes_haus.ron`, 56 Tage mit dem Spieler als Vermieter von Haus C, auf den Seeds 1–5. Haus,
//! Mangel und Start sind gleich, nur seine Entscheidungen nicht.
//!
//! Dazu eine Rechnung, die im Autopilot über die Frist hinaus offen bleibt (Notiz 0097).
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test hauspflege -- --nocapture

use city_content::{Registry, ScenarioDef, ScenarioIntent};
use city_core::{Intent, Money, SimTime};
use city_headless::{PlayerMetrics, Report, RunConfig, build_world, run};
use city_sim::economy::{BookingPurpose, Party};
use city_sim::player::MessageKind;
use city_sim::{AccountId, SimWorld};
use std::path::PathBuf;

const SEEDS: std::ops::RangeInclusive<u64> = 1..=5;
const NEGLECTED: &str = "vernachlaessigtes_haus.ron";
const KEPT: &str = "gepflegtes_haus.ron";
const FLAT: &str = "mini/c_flat_1";
/// Zahltage in 56 Tagen, ab Tag 8.
const PAYDAYS: u32 = 7;
/// 144 € kalt und 24 € Nebenkosten je Woche.
const RENT: Money = Money(16_800);
const UTILITIES: Money = Money(2_400);
/// Festpreis für die Heizung.
const PRICE: Money = Money(7_900);

fn scenario(file: &str, seed: u64) -> ScenarioDef {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scenario = ScenarioDef::load(root.join("scenarios").join(file)).unwrap();
    scenario.seed = seed;
    scenario
}

fn prepared(scenario: &ScenarioDef) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(scenario), registry)
}

/// Der ganze Lauf; jede Erwartung des Szenarios gilt.
fn lived(scenario: &ScenarioDef) -> Report {
    let (config, registry) = prepared(scenario);
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations, [], "Seed {}", scenario.seed);
    assert_eq!(report.days.len(), 56);
    report
}

fn players(report: &Report) -> impl Iterator<Item = (u64, &PlayerMetrics)> {
    let days = report.days.iter();
    days.map(|d| (d.day, d.player.as_ref().unwrap()))
}

/// Spieltage, an denen ein Brief der Art `kind` kam.
fn letters(report: &Report, kind: &str) -> Vec<u64> {
    let days = players(report).filter(|(_, p)| p.messages.contains_key(kind));
    days.map(|(day, _)| day).collect()
}

/// Was in allen Wochen zusammenkam: `income` nach Art.
fn income(report: &Report, kind: &str) -> Money {
    let days = players(report).filter_map(|(_, p)| p.income.get(kind));
    days.sum()
}

fn expense(report: &Report, kind: &str) -> Money {
    let days = players(report).filter_map(|(_, p)| p.expenses.get(kind));
    days.sum()
}

fn funds(report: &Report) -> Money {
    players(report).last().unwrap().1.funds.unwrap()
}

/// Tage am Stück, an deren Ende C1 leer steht.
fn vacant_days(report: &Report) -> usize {
    // C3 steht in beiden Läufen leer.
    let houses = players(report).map(|(_, p)| p.house.unwrap());
    houses.filter(|h| h.vacant == 2).count()
}

/// Mittlere Zufriedenheit des Mieters von C1, solange er da ist, in ganzen Punkten.
fn satisfaction(report: &Report) -> u32 {
    let values = report.days.iter();
    let values: Vec<u32> = values
        .filter_map(|d| d.satisfaction.tenants.get(FLAT).copied())
        .collect();
    values.iter().sum::<u32>() / values.len() as u32 / 1_000
}

fn describe(name: &str, report: &Report) {
    println!(
        "{name}: Mieten {}, Sozialleistung {}, Nebenkosten {}, Reparatur {}, Kasse {}, \
         Zufriedenheit C1 {}, C1 leer {} Tage",
        income(report, "miete"),
        income(report, "sozialleistung"),
        expense(report, "nebenkosten"),
        expense(report, "reparatur"),
        funds(report),
        satisfaction(report),
        vacant_days(report),
    );
}

/// Jeder Cent seiner Kasse steht im Report: Bestand, Einnahmen und Ausgaben gehen auf.
fn balanced(scenario: &ScenarioDef, report: &Report) {
    let start = scenario.player.as_ref().unwrap().balance.unwrap();
    let all: Money = players(report)
        .map(|(_, p)| p.income.values().sum::<Money>() - p.expenses.values().sum::<Money>())
        .sum();
    // Den Kauf beim Einzug zählt der erste Tag nicht, er liegt vor der ersten Messung.
    let bought = expense(report, "hauskauf");
    let closing = prepared(scenario).1.balance.estate.due_at_purchase() - bought;
    assert_eq!(funds(report), start + all - closing);
}

/// Die beiden Dateien unterscheiden sich nur in Name, Entscheidungen und Erwartungen.
#[test]
fn nur_die_entscheidungen_sind_anders() {
    let (mut neglected, kept) = (scenario(NEGLECTED, 1), scenario(KEPT, 1));
    assert_eq!(neglected.intents, []);
    assert_eq!(kept.intents.len(), 2);
    neglected.name.clone_from(&kept.name);
    neglected.intents.clone_from(&kept.intents);
    neglected.expectations.clone_from(&kept.expectations);
    assert_eq!(neglected, kept);
}

/// Ein vernachlässigter Mangel senkt die Zufriedenheit des Mieters bis zum Auszug, jeder Schritt
/// mit Geldwirkung. Danach steht die Wohnung leer.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn vernachlaessigt_bis_zum_leerstand() {
    for seed in SEEDS {
        let scenario = scenario(NEGLECTED, seed);
        let report = lived(&scenario);
        describe(&format!("Seed {seed}, vernachlässigt"), &report);
        balanced(&scenario, &report);
        let day = |kind: &str| {
            let days = letters(&report, kind);
            assert_eq!(days.len(), 1, "Seed {seed}, {kind}: {days:?}");
            days[0]
        };
        // Gemindert wird ab dem dritten Tag des Mangels, der Brief kommt mit der ersten Miete.
        let (reduced, warned) = (day("mietminderung"), day("mieter_unzufrieden"));
        let (notice, gone) = (day("mieter_gekuendigt"), day("mieter_ausgezogen"));
        assert!(warned < notice && reduced < notice && notice < gone);
        println!(
            "Seed {seed}: Warnung Tag {warned}, geminderte Miete Tag {reduced}, Kündigung Tag \
             {notice}, Auszug Tag {gone}"
        );

        // Die Zufriedenheit fällt jeden Tag bis auf 0 und erholt sich nicht.
        let values = report.days.iter();
        let values: Vec<u32> = values
            .filter_map(|d| d.satisfaction.tenants.get(FLAT).copied())
            .collect();
        assert!(values.is_sorted_by(|a, b| a >= b), "{values:?}");
        assert_eq!(values.last(), Some(&0));

        // Zwei geminderte Mieten, dann keine mehr. Der andere Mieter zahlt siebenmal voll.
        let reductions: Vec<Money> = (report.days.iter())
            .map(|d| d.satisfaction.reduction)
            .filter(|m| m.is_positive())
            .collect();
        // 40 % von 144 €: erst fünf Tage der Woche, dann alle sieben.
        assert_eq!(reductions, [Money(4_114), Money(5_760)], "Seed {seed}");
        let lost: Money = reductions.iter().sum();
        let rents = RENT.times(PAYDAYS) + RENT.times(2) - lost;
        assert_eq!(income(&report, "miete"), rents);
        assert_eq!(
            expense(&report, "nebenkosten"),
            UTILITIES.times(PAYDAYS + 2)
        );
        assert_eq!(expense(&report, "reparatur"), Money::ZERO);

        // Leer vom Auszug bis zum Ende.
        assert_eq!(vacant_days(&report) as u64, 56 - gone + 1);
        let house = players(&report).last().unwrap().1.house.unwrap();
        assert_eq!((house.tenants, house.vacant), (1, 2));
    }
}

/// Ein behobener Mangel nicht: Der Mieter bleibt und zahlt jede Miete voll, und die Reparatur
/// kostet nur ihren Festpreis.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn gepflegt_bleibt_der_mieter() {
    for seed in SEEDS {
        let scenario = scenario(KEPT, seed);
        let report = lived(&scenario);
        describe(&format!("Seed {seed}, gepflegt"), &report);
        balanced(&scenario, &report);
        for kind in [
            "mietminderung",
            "mieter_unzufrieden",
            "mieter_gekuendigt",
            "mieter_ausgezogen",
            "rechnung_ueberfaellig",
        ] {
            assert_eq!(letters(&report, kind), [0; 0], "Seed {seed}, {kind}");
        }
        assert_eq!(letters(&report, "handwerkerrechnung"), [1], "Seed {seed}");
        // Am Abend danach gezahlt, ohne Mahngebühr.
        let paid = players(&report).filter(|(_, p)| p.expenses.contains_key("reparatur"));
        assert_eq!(paid.map(|(day, _)| day).collect::<Vec<_>>(), [2]);
        assert_eq!(expense(&report, "reparatur"), PRICE);
        assert_eq!(income(&report, "miete"), RENT.times(2 * PAYDAYS));
        assert_eq!(
            expense(&report, "nebenkosten"),
            UTILITIES.times(2 * PAYDAYS)
        );
        assert_eq!(vacant_days(&report), 0);
        let last = report.days.last().unwrap();
        assert_eq!(last.satisfaction.tenants[FLAT], 100_000);
    }
}

/// Lohnt sich die Pflege? Mit Sozialleistung und ohne. Ohne bekommt sie, wer genug Lohn hat; die
/// übrigen Beträge bleiben dabei gleich.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn pflege_lohnt_sich() {
    for no_benefit in [false, true] {
        let [neglected, kept] = [NEGLECTED, KEPT].map(|file| {
            let mut scenario = scenario(file, 1);
            scenario.player.as_mut().unwrap().no_benefit = no_benefit;
            lived(&scenario)
        });
        let of = match no_benefit {
            false => "mit Sozialleistung",
            true => "ohne Sozialleistung",
        };
        describe(&format!("Vernachlässigt, {of}"), &neglected);
        describe(&format!("Gepflegt, {of}"), &kept);
        let gain = funds(&kept) - funds(&neglected);
        println!("Pflege bringt {gain}");
        assert!(gain.is_positive());
    }
}

/// Jeder Tick einzeln gerechnet ergibt dasselbe, von der Minderung bis nach dem Auszug.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn voller_lauf_gleich() {
    for file in [NEGLECTED, KEPT] {
        let (config, registry) = prepared(&scenario(file, 1));
        let [fast, slow] = [true, false].map(|fast| {
            let mut sim = build_world(&config, &registry).unwrap().0;
            sim.run_until(SimTime::at(20, 0, 0), fast);
            sim.state_hash()
        });
        assert_eq!(fast, slow, "{file}");
    }
}

/// Nach dem Auszug vermietet er C1 mit kaputter Heizung neu. Zufriedenheit, Warnung und Kündigung
/// beginnen für den neuen Mieter von vorn. Gemindert wird vom ersten Tag an, denn gemeldet ist der
/// Mangel schon (Notiz 0098). Er geht wie der erste.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn neu_vermietet_mit_kaputter_heizung() {
    for seed in SEEDS {
        let (config, registry) = prepared(&scenario(NEGLECTED, seed));
        let mut sim = build_world(&config, &registry).unwrap().0;
        // Freitag nach dem Auszug.
        sim.run_until(SimTime::at(18, 9, 0), true);
        let unit = FLAT.to_owned();
        let advertise = Intent::AdvertiseFlat { unit, on: true };
        sim.push_intent(sim.now(), advertise).unwrap();
        sim.run_until(SimTime::at(20, 12, 0), true);
        let all = sim.player_applicants();
        let applicant = all.iter().find(|a| a.can_pay).expect("kann zahlen").number;
        let accept = true;
        let answer = Intent::AnswerApplicant { applicant, accept };
        sim.push_intent(sim.now(), answer).unwrap();
        let moved_in = SimTime::at(21, 18, 0);
        sim.run_until(SimTime::at(22, 9, 0), true);
        let (id, paid) = {
            let tenants = sim.player_tenants();
            let new = tenants.iter().find(|c| c.unit.0 == FLAT).unwrap();
            assert_eq!(new.start, moved_in, "Seed {seed}");
            (new.id, new.stats.paid)
        };
        assert_eq!(paid, RENT, "die erste Woche voll");
        let value = &sim.satisfaction().0[&id];
        assert_eq!((value.value_milli, value.low_days), (80_000, 0));

        sim.run_until(SimTime::at(50, 0, 0), true);
        let mine = sim.player_messages().filter(|m| m.at > moved_in);
        let steps: Vec<(u64, &str, Money)> = mine
            .filter_map(|m| {
                let (contract, step, amount) = match m.kind {
                    MessageKind::RentReduced {
                        contract, amount, ..
                    } => (contract, "mindert", amount),
                    MessageKind::TenantUnhappy { contract, .. } => (contract, "warnt", Money::ZERO),
                    MessageKind::TenantLeaves { contract, .. } => {
                        (contract, "kündigt", Money::ZERO)
                    }
                    MessageKind::TenantMovedOut {
                        contract, refund, ..
                    } => (contract, "ist weg", refund),
                    _ => return None,
                };
                assert_eq!(contract, id, "Seed {seed}: Post zum alten Vertrag");
                Some((m.at.day() + 1, step, amount))
            })
            .collect();
        let expected = [
            (28, "warnt", Money::ZERO),
            (29, "mindert", Money(5_760)),
            (34, "kündigt", Money::ZERO),
            (41, "ist weg", Money(28_800)),
        ];
        assert_eq!(steps, expected, "Seed {seed}");
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    }
}

/// Briefe zu überfälligen Rechnungen: wann, was offen war und die Gebühr darin.
fn overdue(sim: &SimWorld) -> Vec<(SimTime, Money, Money)> {
    let all = sim.player_messages().filter_map(|m| match m.kind {
        MessageKind::BillOverdue { open, fee, .. } => Some((m.at, open, fee)),
        _ => None,
    });
    all.collect()
}

/// Nach dem Kauf ist die Kasse leer. Er bestellt auf Pump und überlässt dem Autopilot den Rest:
/// Der zahlt, sobald es reicht, auch nach der Frist, mit genau einer Mahngebühr auf den Rest.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn autopilot_mit_ueberfaelliger_rechnung() {
    for seed in SEEDS {
        let mut scenario = scenario(KEPT, seed);
        scenario.days = 15;
        let (_, registry) = prepared(&scenario);
        let player = scenario.player.as_mut().unwrap();
        player.balance = Some(registry.balance.estate.due_at_purchase());
        scenario
            .intents
            .retain(|i| matches!(i, ScenarioIntent::DecideRepair { .. }));
        scenario.intents.push(ScenarioIntent::Autopilot {
            at: "1 10:06".into(),
            on: true,
        });
        let (config, registry) = prepared(&scenario);
        let mut sim = build_world(&config, &registry).unwrap().0;
        while sim.player_bills().next().is_none() {
            sim.run_until(sim.now() + 60, true);
            assert!(
                sim.now() < SimTime::at(1, 0, 0),
                "Seed {seed}: keine Rechnung"
            );
        }
        let due = {
            let bill = sim.player_bills().next().unwrap().1;
            assert_eq!(bill.amount, PRICE);
            bill.due
        };
        let me = Party::Account(AccountId::Household(sim.player_household().unwrap()));
        sim.drain_bookings();
        let mut paid = Money::ZERO;
        let mut go = |sim: &mut SimWorld, to| {
            sim.run_until(to, true);
            let bookings = sim.drain_bookings();
            let repairs = bookings.iter().filter(|b| {
                let repair = matches!(b.purpose, BookingPurpose::Repair { .. });
                b.result.is_ok() && repair && b.from == me
            });
            paid += repairs.map(|b| b.amount).sum::<Money>();
            paid
        };
        // Er bucht nichts in Teilen, solange die Frist läuft.
        assert_eq!(go(&mut sim, due), Money::ZERO, "Seed {seed}");
        // Am Ende der Frist geht alles, was da ist, weg, und auf den Rest kommt die Gebühr.
        let first = go(&mut sim, due + 1);
        let rest = PRICE - first;
        let fee = rest.percent(5);
        assert!(fee.is_positive(), "Seed {seed}: schon bezahlt");
        assert_eq!(overdue(&sim), [(due, rest + fee, fee)], "Seed {seed}");
        assert_eq!(sim.player_funds(), Some(Money::ZERO));
        // Danach bucht jeder Morgen ab, was da ist, und sobald es reicht, zahlt er den Rest auf
        // einmal.
        let mut all = first;
        while sim.player_bills().next().is_some() {
            assert!(
                sim.now() < SimTime::at(14, 0, 0),
                "Seed {seed}: nie bezahlt"
            );
            let morning = sim.now().tick_of_day() == due.tick_of_day();
            let next = sim.now() + 1;
            let now = go(&mut sim, next);
            assert!(now == all || morning || now == PRICE + fee, "Seed {seed}");
            all = now;
        }
        assert_eq!(all, PRICE + fee, "Seed {seed}");
        println!(
            "Seed {seed}: am {due} {first} gezahlt, {fee} Gebühr, erledigt {}",
            sim.now()
        );
        sim.run_until(SimTime::at(15, 0, 0), true);
        assert_eq!(overdue(&sim).len(), 1, "Seed {seed}");
        assert_eq!(sim.player_tenants().len(), 2);
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    }
}
