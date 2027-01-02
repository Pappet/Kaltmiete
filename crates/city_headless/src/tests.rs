use super::*;
use crate::business_report::*;
use crate::context::*;
use crate::goods_report::*;
use crate::household_report::*;
use crate::lod_report::*;
use crate::maintenance_report::*;
use crate::money_report::*;
use crate::queue_report::*;
use crate::status::SickDays;
use crate::task_report::*;
use city_content::{AccessRule, HouseholdKind};
use city_core::{AgentId, FlowCategory, HouseholdId, Money, ObjectId, PlaceId, Weekday};
use city_sim::business::{BusinessCatalog, BusinessCounters, Businesses, DepositCounters};
use city_sim::climate::outside_temperature;
use city_sim::craft::{CRAFT_JOB_TASK, CraftJobs};
use city_sim::day_plan::generate_day_plan;
use city_sim::household::{ChoreCounters, HouseholdChores, pantry_stock};
use city_sim::maintenance::{DefectCounters, Defects};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, BenefitStats, BlockHardness, BlockKind, ContractStats, Contracts, CurrentTask,
    DayPlans, EndCause, GoodsCounters, Households, Items, KnownPlaces, LodStats, NavStats,
    ObjectIndex, PlaceIndex, Role, SmartObject, StatusEvent, StuckKind, TaskEvent, TaskEventKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod sick_leave;
mod status_metrics;

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn registry() -> Registry {
    Registry::load_dir(repo("content")).unwrap()
}

/// Content ohne Betriebstypen (Issue #51): Die Läden in `mini` verweisen
/// dann auf keinen Betrieb und sind wie vor #51 nach ihren Öffnungszeiten
/// offen, ohne Kundenfenster, Bestand und Ladenschluss. Die Verweise zeigen
/// dann ins Leere; `ScenarioDef::apply` (prüft den Content) muss vorher laufen.
fn registry_without_businesses() -> Registry {
    let mut registry = registry();
    registry.businesses.clear();
    registry
}

/// Lädt ein Szenario aus `scenarios/` und wendet es auf frischen Content an.
fn scenario(file: &str) -> (RunConfig, Registry) {
    let mut registry = registry();
    let scenario = ScenarioDef::load(repo("scenarios").join(file)).unwrap();
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

fn config(days: u64, expectations: Vec<Expectation>) -> RunConfig {
    RunConfig {
        name: "Test".into(),
        districts: vec!["mini".into()],
        seed: 1,
        days,
        load_agents: 0,
        expectations,
        nav: NavMode::Off,
        intents: Vec::new(),
        player: None,
        start: None,
    }
}

fn rules(report: &Report) -> BTreeSet<&str> {
    report.violations.iter().map(|v| v.rule.as_str()).collect()
}

/// Abnahme #14: Das Szenario „Mini-Viertel, 7 Tage“ erfüllt alle Erwartungen
/// und liefert Kennzahlen für jeden Tag.
#[test]
fn mini_district_meets_all_expectations() {
    let (config, registry) = scenario("mini_7_tage.ron");
    assert_eq!(config.expectations.len(), 9);
    for e in [
        Expectation::MoneyConservation,
        Expectation::ItemConservation,
        Expectation::DepositBacked,
        Expectation::NewEmpties {
            min_per_open_day: 40,
            max_per_open_day: 80,
            min_zones: 4,
            min_resident_drinks: 1,
        },
        Expectation::ClosingTime {
            max_minutes_after_close: 15,
        },
    ] {
        assert!(config.expectations.contains(&e), "{e:?}");
    }
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations, Vec::new());
    assert_eq!(report.days.len(), 7);
    for d in &report.days {
        assert!(d.sleep_hours > 4.0, "Tag {}: {d:?}", d.day);
        assert!(d.meals > 0.5, "Tag {}: {d:?}", d.day);
        assert_eq!(d.stuck_agents, 0, "Tag {}", d.day);
        assert!(d.min_needs.contains_key("hunger"));
    }
    // Montag: alle drei Rollen mit Schicht arbeiten.
    let monday = &report.days[0].work_hours;
    for role in ["baker", "commuter", "shopkeeper"] {
        assert!(monday[role] > 4.0, "{role}: {monday:?}");
    }
    let csv = report.to_csv();
    assert!(csv.starts_with("tag,kennzahl,schluessel,wert\n"));
    assert!(csv.contains("\n1,arbeitsstunden,baker,"));
    // Geld-Kennzahlen: vor dem ersten Zahltag (Tag 7 08:00) fließt Geld
    // über die Kasse (#49) und, seit #51, über Laufkundschaft und
    // Wareneinkauf: Haushalte zahlen, die Betriebe nehmen ein und kaufen ein.
    // Am Tagesende gilt je Betrieb: Kontostand = Vortag + Umsatz +
    // Laufkundschaft − Wareneinkauf + Pfand (Löhne erst am Zahltag).
    let start = &registry.balance.money.start_balance;
    let mut before: BTreeMap<&str, Money> = BTreeMap::new();
    for d in &report.days {
        assert!(d.money.total.is_positive());
        assert!(d.money.household_min <= start.household, "Tag {}", d.day);
        for key in ["mini/bakery", "mini/kiosk"] {
            let balance = d.money.businesses[key];
            assert!(balance >= start.business, "Tag {}: {key}", d.day);
            let b = &d.businesses[key];
            let revenue = d.goods.revenue.get(key).copied().unwrap_or(Money::ZERO);
            let previous = before.insert(key, balance).unwrap_or(start.business);
            let deposit = d
                .deposit
                .businesses
                .get(key)
                .map_or(Money::ZERO, |b| b.balance);
            assert_eq!(
                balance,
                previous + revenue + b.walk_in_revenue - b.purchase_cost + deposit,
                "Tag {}: {key}",
                d.day
            );
        }
    }
    assert!(csv.contains("\n1,geldmenge_cent,,"));
    assert!(csv.contains("\n1,betrieb_cent,mini/bakery,"));
    // Betriebs-Kennzahlen (Issue #51) für beide Betriebe.
    assert!(csv.contains("\n1,bestand_stueck,mini/bakery/bread,"));
    assert!(csv.contains("\n1,geoeffnet_min,mini/kiosk,"));
    assert!(
        report.days.iter().any(|d| d
            .goods
            .revenue
            .get("mini/bakery")
            .is_some_and(|r| r.is_positive())),
        "Umsatz der Bäckerei"
    );
    assert!(csv.contains(",umsatz_cent,mini/bakery,"));
    // Getränke der Laufkundschaft und neues Leergut (Issue #79), sonntags keins.
    assert!(csv.contains("\n1,getraenke_laufkundschaft,beer,20\n"));
    assert!(csv.contains("\n1,leergut_neu,tram_stop,"));
    assert_eq!(report.days[6].deposit.new_total(), 0);
    // Einkäufe, Rückgaben und Verzehr (Issue #49): Über die Kasse kaufen die
    // Bewohner Frühstück beim Bäcker und Imbiss am Kiosk; zurückgegeben wird
    // nur nach einem Abbruch, mit dessen Grund. Jeder Wert steht im CSV.
    // Seit #51 bedienen die Bäcker an zwei Theken sofort, die Ungeduld in der
    // Schlange (bisher die einzige Quelle von Rückgaben bei Seed 1) fällt
    // weg; eine Rückgabe erzwingt `returns_appear_with_their_abort`.
    for key in ["mini/bakery/breakfast", "mini/kiosk/snack"] {
        assert!(
            report
                .days
                .iter()
                .any(|d| d.goods.purchases.get(key).is_some_and(|&n| n > 0)),
            "Einkäufe {key}"
        );
    }
    assert!(
        report.days.iter().any(|d| !d.goods.consumed.is_empty()),
        "Verzehr"
    );
    for d in &report.days {
        for (key, n) in &d.goods.purchases {
            assert!(csv.contains(&format!("\n{},einkaeufe,{key},{n}\n", d.day)));
        }
        for (cause, n) in &d.goods.returned {
            assert!(csv.contains(&format!("\n{},rueckgaben,{cause},{n}\n", d.day)));
            assert!(
                d.aborts.contains_key(cause),
                "Tag {}: Rückgabe „{cause}“ ohne Abbruch {:?}",
                d.day,
                d.aborts
            );
        }
        for (good, n) in &d.goods.consumed {
            assert!(csv.contains(&format!("\n{},verzehr,{good},{n}\n", d.day)));
        }
    }
    // Waren (Issue #49): Die beiden Invarianten stehen an jedem Tag im CSV.
    for d in &report.days {
        assert_eq!(
            (d.goods.ownerless, d.goods.unpaid_without_task),
            (0, 0),
            "Tag {}",
            d.day
        );
        assert!(csv.contains(&format!("\n{},ware_ohne_eigentuemer,,0\n", d.day)));
        assert!(csv.contains(&format!("\n{},unbezahlt_ohne_task,,0\n", d.day)));
        // Lose liegt nur weggeworfenes Leergut (Issue #79): herrenlos, unter der
        // Grenze je Raum und nach drei vollen Tagen geräumt.
        let loose = &d.goods.loose;
        assert!(loose.items > 0 && loose.items == loose.ownerless, "{d:?}");
        assert!(loose.max_per_public_room <= 40, "{d:?}");
        for (metric, n) in [
            ("lose_gegenstaende", loose.items),
            ("lose_max_je_raum", loose.max_per_public_room),
            ("lose_herrenlos", loose.ownerless),
        ] {
            assert!(csv.contains(&format!("\n{},{metric},,{n}\n", d.day)));
        }
        assert!(loose.disposed.keys().all(|good| good.ends_with("_empty")));
        let cleared: u64 = loose.disposed.values().sum();
        assert_eq!(d.deposit.fates.cleared, cleared);
    }
    // So lange bleibt neben dem Sammler nichts liegen (Notiz 0081). Ohne ihn räumt die
    // Stadtreinigung: `street_cleaning_without_a_collector`.
    // Seit 2.3 (#49) laufen Frühstück und Imbiss über die Kasse: Es wird
    // angestanden, und „Kunde wartet“ ruft das Personal (Zahlen in Notiz
    // 0025).
    assert!(report.days.iter().any(|d| !d.queue_wait.is_empty()));
    for metric in ["warten_mittel_min", "warten_max_min"] {
        assert!(csv.contains(&format!(",{metric},")), "{metric}");
    }
}

/// Issue #79: Lose Gegenstände und Geräumtes stehen im Report, und die
/// Waren-Erhaltung hält mit ihnen. Eigentümer ist ein Betrieb, damit niemand
/// etwas heimholt.
#[test]
fn loose_items_in_report() {
    let mut registry = registry();
    // Nur, was der Test hinlegt.
    registry.balance.businesses.walk_in_drinks.clear();
    registry.tasks.remove("kiosk.buy_drink");
    let config = config(5, vec![Expectation::ItemConservation]);
    let mut placed = false;
    let report = run_with_hook(&config, &registry, |sim| {
        if std::mem::replace(&mut placed, true) {
            return;
        }
        let bakery = AccountId::business("mini", "bakery");
        for (key, owner, good, n) in [
            ("tram_stop", None, "snack", 3),
            ("tram_stop", Some(&bakery), "bread", 2),
            ("kiosk_shop", None, "bread", 4),
            // Privat: zählt nicht für `lose_max_je_raum`.
            ("a_flat_1_living", Some(&bakery), "snack", 6),
        ] {
            let at = sim.world().resource::<PlaceIndex>().place_id(key).unwrap();
            for _ in 0..n {
                sim.place_loose_for_test(good, owner.cloned(), at, SimTime(0));
            }
        }
    })
    .unwrap();
    assert_eq!(report.violations, Vec::new());
    let loose = |items, max_per_public_room, ownerless, disposed: &[(&str, u64)]| LooseMetrics {
        items,
        max_per_public_room,
        ownerless,
        disposed: disposed.iter().map(|&(g, n)| (g.into(), n)).collect(),
    };
    // Report-Tag 4 enthält die Reinigung um 04:00 nach drei vollen Tagen.
    let expected = [
        loose(15, 5, 7, &[]),
        loose(15, 5, 7, &[]),
        loose(15, 5, 7, &[]),
        loose(12, 4, 6, &[("snack", 3)]),
        loose(10, 4, 4, &[("bread", 2)]),
    ];
    let csv = report.to_csv();
    for (d, expected) in report.days.iter().zip(&expected) {
        assert_eq!(d.goods.loose, *expected, "Tag {}", d.day);
        assert_eq!(d.goods.ownerless, 0);
        for (metric, n) in [
            ("lose_gegenstaende", expected.items),
            ("lose_max_je_raum", expected.max_per_public_room),
            ("lose_herrenlos", expected.ownerless),
        ] {
            assert!(csv.contains(&format!("\n{},{metric},,{n}\n", d.day)));
        }
        for (good, n) in &expected.disposed {
            assert!(csv.contains(&format!("\n{},entsorgt_stueck,{good},{n}\n", d.day)));
        }
    }
    assert_eq!(csv.matches(",entsorgt_stueck,").count(), 2);
}

/// Herrenlos in einem privaten Objekt ist ein Verstoß gegen die
/// Waren-Erhaltung, lose nicht. Gemessen in der Welt, wie im Report.
#[test]
fn misplaced_ownerless_goods_violate_item_conservation() {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let mut gaps = BTreeMap::new();
    let mut found = |sim: &SimWorld| -> (u64, Vec<String>) {
        let before = GoodsCounters::default();
        let metrics = goods_metrics(&before, sim);
        let all = check_item_conservation(&registry, sim, &before, &metrics, &mut gaps, 1);
        let messages = all.into_iter().map(|v| v.message).collect();
        (metrics.ownerless, messages)
    };
    let street = sim.world().resource::<PlaceIndex>();
    let street = street.place_id("main_street").unwrap();
    sim.place_loose_for_test("snack", None, street, SimTime(0));
    assert_eq!(found(&sim), (0, Vec::new()));

    let world = sim.world();
    let objects = &world.resource::<ObjectIndex>().0;
    let (&fridge, _) = objects
        .iter()
        .find(|(_, e)| world.get::<SmartObject>(**e).unwrap().type_id == "fridge")
        .unwrap();
    for _ in 0..2 {
        // Ohne Buchung, deshalb kommt die Lücke dazu.
        sim.inject_unbalanced_item("snack", 1, None, fridge);
    }
    let expected = [
        "Ware `snack`: Lücke 2 (Tag 1)",
        "2 Posten ohne Eigentümer, weder lose noch im öffentlichen Behälter",
    ];
    assert_eq!(found(&sim), (2, expected.map(String::from).to_vec()));
}

/// Pfanddeckung (Issue #79): Je Zähler eine Verletzung, und Leergut darf an
/// einem anderen Kiosk zurückgehen.
#[test]
fn deposit_backing_names_each_bent_counter() {
    let (a, b) = (
        AccountId::business("mini", "kiosk"),
        AccountId::business("mini_2", "kiosk"),
    );
    // `a` hat geliefert bekommen, `b` nahm alles zurück.
    let mut fair = BTreeMap::from([
        (a.clone(), BusinessCounters::default()),
        (b.clone(), BusinessCounters::default()),
    ]);
    let bought = &mut fair.get_mut(&a).unwrap().deposit;
    (bought.initial, bought.paid) = (Money(100), Money(200));
    bought.collected = Money(300);
    let taken = &mut fair.get_mut(&b).unwrap().deposit;
    (taken.accepted, taken.paid_out) = (Money(300), Money(300));
    (taken.picked_up, taken.refunded) = (Money(300), Money(300));
    assert_eq!(check_deposit_backed(&fair), Vec::<String>::new());

    type Bend = fn(&mut DepositCounters);
    let uncovered = "alle Betriebe: 3,00 € erstattet, aber nur 2,99 € mit der Ware gekommen";
    let cases: [(&AccountId, Bend, &str); 6] = [
        (
            &b,
            |d| d.paid_out += Money(1),
            "`mini_2/kiosk`: ausgezahlt 3,01 €, Pfandwert 3,00 €",
        ),
        (
            &b,
            |d| d.accepted += Money(1),
            "`mini_2/kiosk`: ausgezahlt 3,00 €, Pfandwert 3,01 €",
        ),
        (
            &b,
            |d| d.refunded -= Money(1),
            "`mini_2/kiosk`: vom Großhandel erstattet 2,99 €, Pfandwert 3,00 €",
        ),
        (
            &b,
            |d| d.picked_up -= Money(1),
            "`mini_2/kiosk`: vom Großhandel erstattet 3,00 €, Pfandwert 2,99 €",
        ),
        (&a, |d| d.paid -= Money(1), uncovered),
        (&a, |d| d.initial -= Money(1), uncovered),
    ];
    for (account, bend, message) in cases {
        let mut bent = fair.clone();
        bend(&mut bent.get_mut(account).unwrap().deposit);
        assert_eq!(check_deposit_backed(&bent), [message]);
    }
}

/// Die Erwartung läuft an jedem Tagesende mit: grün, bis ein Zähler nicht mehr
/// passt.
#[test]
fn deposit_backing_is_checked_every_day() {
    let registry = registry();
    let config = config(2, vec![Expectation::DepositBacked]);
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations, Vec::new());

    let kiosk = AccountId::business("mini", "kiosk");
    let mut bent = false;
    let report = run_with_hook(&config, &registry, |sim| {
        if sim.now() > SimTime::at(1, 0, 0) && !std::mem::replace(&mut bent, true) {
            sim.bend_deposit_for_test(&kiosk, |d| d.paid_out += Money(25));
        }
    })
    .unwrap();
    assert_eq!(rules(&report), BTreeSet::from(["Pfanddeckung"]));
    let days: Vec<_> = report.violations.iter().map(|v| v.day).collect();
    assert_eq!(days, [2]);
}

/// „Neues Leergut“ im Lauf: Kauft niemand Getränke, fehlt an jedem Öffnungstag
/// alles, am Laufende auch die Zonen und die Käufe an der Kasse.
#[test]
fn missing_empties_break_the_expectation() {
    let mut registry = registry();
    registry.balance.businesses.walk_in_drinks.clear();
    registry.tasks.remove("kiosk.buy_drink");
    let expectation = Expectation::NewEmpties {
        min_per_open_day: 1,
        max_per_open_day: 70,
        min_zones: 1,
        min_resident_drinks: 1,
    };
    let report = run(&config(2, vec![expectation]), &registry).unwrap();
    assert_eq!(rules(&report), BTreeSet::from(["Neues Leergut"]));
    let days: Vec<_> = report.violations.iter().map(|v| v.day).collect();
    assert_eq!(days, [1, 2, 2, 2]);
}

/// Issue #49, Entwurf 8.3: Eine Rückgabe steht mit dem Grund ihres Abbruchs
/// im CSV, und der Abbruch steht bei den Abbrüchen. Die Rückgabe wird
/// erzwungen: Ein erster Lauf sucht eine Kundin, die zu einem Messpunkt Ware
/// genommen und noch nicht bezahlt hat; im zweiten Lauf wird sie dort
/// geparkt („Unterbrochen“, `ReturnGoods`).
#[test]
fn returns_appear_with_their_abort() {
    let (mut config, registry) = scenario("mini_7_tage.ron");
    config.days = 1;
    config.expectations.clear();
    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let mut sim = SimWorld::new(config.seed, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let mut taken: BTreeMap<AgentId, SimTime> = BTreeMap::new();
    let mut target = None;
    while target.is_none() && sim.now() < SimTime::at(config.days, 0, 0) {
        let stop = sim.now() + step;
        sim.run_until(stop, true);
        for ev in sim.drain_task_events() {
            match ev.kind {
                // Nur unbezahlte Ware aus einer Auslage; eigene Ware aus dem
                // Kühlschrank (`pantry.take`, Issue #52) wird nicht
                // zurückgegeben.
                TaskEventKind::GoodsTaken { item, .. }
                    if sim
                        .world()
                        .resource::<city_sim::goods::Items>()
                        .get(item)
                        .is_some_and(|i| {
                            matches!(i.status, city_sim::goods::ItemStatus::Unpaid { .. })
                        }) =>
                {
                    taken.entry(ev.agent).or_insert(ev.at);
                }
                TaskEventKind::GoodsPaid { .. }
                | TaskEventKind::Finished
                | TaskEventKind::Aborted(_) => {
                    taken.remove(&ev.agent);
                }
                _ => {}
            }
        }
        // Wer am Messpunkt noch unbezahlte Ware trägt.
        target = taken.keys().next().map(|&agent| (agent, stop));
    }
    let (agent, at) = target.expect("eine Kundin mit unbezahlter Ware");
    let mut parked = false;
    let report = run_with_hook(&config, &registry, |sim| {
        if !parked && sim.now() == at {
            let world = sim.world();
            let entity = world.resource::<AgentIndex>().0[&agent];
            let place = world.get::<city_sim::Location>(entity).unwrap().place;
            assert!(sim.park_agent_for_test(agent, place, at + 1));
            parked = true;
        }
    })
    .unwrap();
    assert!(parked);
    let d = &report.days[0];
    assert!(
        d.goods
            .returned
            .get("Unterbrochen")
            .is_some_and(|&n| n >= 1),
        "{d:?}"
    );
    let csv = report.to_csv();
    for (cause, n) in &d.goods.returned {
        assert!(csv.contains(&format!("\n1,rueckgaben,{cause},{n}\n")));
        assert!(
            d.aborts.contains_key(cause),
            "Rückgabe „{cause}“ ohne Abbruch"
        );
    }
}

/// Issue #49, Entwurf 10.1 (K2-11): Mit Kühlschränken in allen Wohnungen
/// kaufen die Bewohner in `mini_7_tage` auch Brot (`shop.buy_bread`, im
/// Freizeit- und, seit O11, im Essensblock), nicht nur Frühstück und Imbiss,
/// und mindestens einmal wird am Kühlschrank eingeräumt oder gegessen. Fehlt
/// der Brotkauf, ist das ein Befund, kein Grund, den Test abzuschwächen.
#[test]
fn mini_purchases_with_checkout() {
    let (config, registry) = scenario("mini_7_tage.ron");
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations, Vec::new());
    let bought = |key: &str| -> u64 {
        report
            .days
            .iter()
            .filter_map(|d| d.goods.purchases.get(key))
            .sum()
    };
    assert!(bought("mini/bakery/bread") > 0, "kein Brotkauf in 7 Tagen");
    assert!(bought("mini/bakery/breakfast") + bought("mini/kiosk/snack") > 0);
    for d in &report.days {
        assert_eq!(
            (d.goods.ownerless, d.goods.unpaid_without_task),
            (0, 0),
            "Tag {}",
            d.day
        );
    }
    // Der Kühlschrank-Schritt: Ankunft an `pantry.store` oder `food.eat` an
    // einem Objekt vom Typ `fridge` (gleicher Lauf, eigene Ereignisse).
    let mut sim = SimWorld::new(config.seed, &registry);
    for district in &config.districts {
        sim.populate_district(&registry, district).unwrap();
    }
    let fridges: BTreeSet<ObjectId> = registry
        .district_layout("mini")
        .unwrap()
        .placed_objects()
        .iter()
        .filter(|o| o.object_type == "fridge")
        .map(|o| city_sim::object_id("mini", &o.key))
        .collect();
    assert_eq!(fridges.len(), 15, "ein Kühlschrank je Wohnung");
    let mut at_fridge = BTreeSet::new();
    // Seit Issue #52 kommt `pantry.take` (Zutat für `food.cook`) dazu; der
    // Lauf geht weiter, bis eingeräumt oder gegessen wurde.
    let stored_or_eaten =
        |seen: &BTreeSet<String>| seen.contains("pantry.store") || seen.contains("food.eat");
    while sim.now() < SimTime::at(config.days, 0, 0) && !stored_or_eaten(&at_fridge) {
        sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
        for ev in sim.drain_task_events() {
            if matches!(ev.kind, TaskEventKind::Arrived { .. })
                && ev.object_id.is_some_and(|o| fridges.contains(&o))
            {
                at_fridge.extend(ev.interaction_id);
            }
        }
    }
    assert!(
        stored_or_eaten(&at_fridge),
        "nie am Kühlschrank: {at_fridge:?}"
    );
}

/// Issue #49, Entwurf 8.2: Ein Posten ohne Erzeugung (Tag 3, 12:00) wird
/// als Lücke der Ware gemeldet, genau einmal, am Tag, an dem er entstand.
#[test]
fn item_conservation_reports_good_and_day() {
    let registry = registry();
    let config = config(4, vec![Expectation::ItemConservation]);
    let owner = AccountId::business("mini", "bakery");
    let counter = city_sim::object_id("mini", "bakery_counter_1");
    let injected_at = SimTime::at(2, 12, 0);
    let mut injected = 0;
    let report = run_with_hook(&config, &registry, |sim| {
        if sim.now() == injected_at {
            sim.inject_unbalanced_item("bread", 1, owner.clone(), counter);
            injected += 1;
        }
    })
    .unwrap();
    assert_eq!(injected, 1);
    assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
    assert_eq!(
        report.violations[0].to_string(),
        "Tag 3, Regel „Waren-Erhaltung“: Ware `bread`: Lücke 1 (Tag 3)"
    );
    // Betriebsware zählt nicht als Vorrat der Haushalte: derselbe Vorrat
    // wie ohne das eingeschmuggelte Brot (seit #51 kaufen Haushalte auch auf
    // Vorrat, der Vorrat ist also nicht mehr leer).
    let plain = run(&config, &registry).unwrap();
    for (d, p) in report.days.iter().zip(&plain.days) {
        assert_eq!(
            d.goods.stock_households, p.goods.stock_households,
            "Tag {}",
            d.day
        );
    }
}

/// Sonde zum Frühstück des Personals (Issue #49, Entwurf 5.3, O3): je Rolle
/// und Tag Mahlzeiten und Frühstücke im Morgenblock, dazu das
/// Hunger-Minimum der Bäcker über `mini_7_tage`. Die Schwelle stand vor der
/// Messung fest: `staff.meal` kommt als eigener Commit nur, wenn das
/// Hunger-Minimum eines Bäckers unter 20 fällt oder `CriticalNeeds` rot ist.
/// Für F7 (5.2) und O23/O25 zählt sie außerdem `bakery.breakfast` und
/// `kiosk.snack` je Rolle (begonnen, beendet, Abbrüche nach Grund, davon nach
/// dem Bezahlen), Mehrfach-Frühstück je Bewohner und Tag sowie die Schlangen
/// (eingereiht, bedient, Ungeduld) und `staff.meal` je Rolle und Planblock.
/// Die Sonde misst nur und gibt das Urteil aus; sie scheitert nicht.
/// Läuft nur auf Wunsch:
///   cargo test -p city_headless --release -- --ignored probe_staff_breakfast --nocapture
#[test]
#[ignore = "Sonde, Ergebnis in Notiz 0025"]
fn probe_staff_breakfast() {
    const THRESHOLD: f32 = 20.0;
    let (config, registry) = scenario("mini_7_tage.ron");
    let mut sim = SimWorld::new(config.seed, &registry);
    for district in &config.districts {
        sim.populate_district(&registry, district).unwrap();
    }
    let roles: BTreeMap<AgentId, String> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| {
            let role = sim.world().get::<Role>(e);
            (id, role.map_or("ohne Rolle".into(), |r| r.role_id.clone()))
        })
        .collect();
    let mut meals: BTreeMap<(String, u64), u32> = BTreeMap::new();
    let mut breakfasts: BTreeMap<(String, u64), u32> = BTreeMap::new();
    let mut baker_hunger: BTreeMap<u64, f32> = BTreeMap::new();
    // Frühstück und Imbiss (F7): Zähler je (Task, Rolle, Art).
    const MEAL_TASKS: [&str; 2] = ["bakery.breakfast", "kiosk.snack"];
    let mut meal_tasks: BTreeMap<(String, String, String), u32> = BTreeMap::new();
    let mut finished_per_day: BTreeMap<(String, AgentId, u64), u32> = BTreeMap::new();
    let mut paid: BTreeSet<(AgentId, String)> = BTreeSet::new();
    // Essen im Personalraum (O3) je (Rolle, Planblock).
    let mut staff_meals: BTreeMap<(String, String), u32> = BTreeMap::new();
    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        sim.run_until(sim.now() + step, true);
        for ev in sim.drain_task_events() {
            if let Some(role) = roles.get(&ev.agent)
                && MEAL_TASKS.contains(&ev.task_id.as_str())
            {
                let key = (ev.agent, ev.task_id.clone());
                let kind = match &ev.kind {
                    TaskEventKind::Started { .. } => {
                        paid.remove(&key);
                        Some("begonnen".to_owned())
                    }
                    TaskEventKind::GoodsPaid { .. } => {
                        paid.insert(key);
                        None
                    }
                    TaskEventKind::Finished => {
                        *finished_per_day
                            .entry((ev.task_id.clone(), ev.agent, ev.at.day() + 1))
                            .or_default() += 1;
                        Some("beendet".to_owned())
                    }
                    TaskEventKind::Aborted(reason) => {
                        let after = if paid.contains(&key) {
                            " (nach dem Bezahlen)"
                        } else {
                            ""
                        };
                        Some(format!("Abbruch {}{after}", reason.as_str()))
                    }
                    _ => None,
                };
                if let Some(kind) = kind {
                    *meal_tasks
                        .entry((ev.task_id.clone(), role.clone(), kind))
                        .or_default() += 1;
                }
            }
            let TaskEventKind::Arrived { .. } = ev.kind else {
                continue;
            };
            let eat = ev
                .interaction_id
                .as_deref()
                .is_some_and(|i| tags_of(&registry, i).iter().any(|t| t == "eat"));
            let Some(role) = roles.get(&ev.agent) else {
                continue;
            };
            if !eat {
                continue;
            }
            let key = (role.clone(), ev.at.day() + 1);
            *meals.entry(key.clone()).or_default() += 1;
            let world = sim.world();
            let block = world
                .resource::<AgentIndex>()
                .0
                .get(&ev.agent)
                .and_then(|&e| world.get::<DayPlans>(e))
                .and_then(|p| p.block_at(ev.at))
                .map(|b| b.kind);
            if ev.interaction_id.as_deref() == Some("staff.meal") {
                *staff_meals
                    .entry((role.clone(), format!("{block:?}")))
                    .or_default() += 1;
            }
            if block == Some(BlockKind::MorningRoutine) {
                *breakfasts.entry(key).or_default() += 1;
            }
        }
        let day = SimTime::from_ticks(sim.now().ticks() - 1).day() + 1;
        let world = sim.world();
        for (&id, &e) in &world.resource::<AgentIndex>().0 {
            if roles.get(&id).map(String::as_str) != Some("baker") {
                continue;
            }
            if let Some(h) = sim
                .needs_now(e)
                .and_then(|n| n.values.get("hunger").copied())
            {
                let m = baker_hunger.entry(day).or_insert(h);
                *m = m.min(h);
            }
        }
    }
    let report = run(&config, &registry).unwrap();
    let critical: Vec<String> = report
        .violations
        .iter()
        .filter(|v| v.rule == "kritische Bedürfnisse")
        .map(ToString::to_string)
        .collect();
    println!("Rolle, Tag: Mahlzeiten / davon im Morgenblock");
    for ((role, day), n) in &meals {
        let b = breakfasts.get(&(role.clone(), *day)).copied().unwrap_or(0);
        println!("{role}, Tag {day}: {n} / {b}");
    }
    println!("Hunger-Minimum der Bäcker je Tag: {baker_hunger:?}");
    println!("Frühstück und Imbiss über 7 Tage (Task, Rolle, Art: Anzahl):");
    for ((task, role, kind), n) in &meal_tasks {
        println!("  {task}, {role}, {kind}: {n}");
    }
    for task in MEAL_TASKS {
        let multiple = finished_per_day
            .iter()
            .filter(|((t, _, _), n)| t == task && **n >= 2)
            .count();
        println!("Mehrfach (O23): {task} mindestens zweimal je Bewohner und Tag: {multiple}");
    }
    println!("staff.meal über 7 Tage (Rolle, Planblock: Anzahl): {staff_meals:?}");
    println!("Schlangen je Tag (eingereiht = bedient + verlassen; Ungeduld; Abbrüche):");
    for d in &report.days {
        let waits: Vec<String> = d
            .queue_wait
            .iter()
            .map(|(q, w)| format!("{q}: {} bedient, {} verlassen", w.served, w.left))
            .collect();
        println!(
            "  Tag {}: {:?}, Ungeduld {}, Abbrüche {:?}",
            d.day, waits, d.impatience, d.aborts
        );
    }
    println!("CriticalNeeds: {critical:?}");
    // Messung, kein Gate: Das Urteil steht im Protokoll und in Notiz 0025.
    let min = baker_hunger.values().copied().fold(f32::INFINITY, f32::min);
    let reached = min < THRESHOLD || !critical.is_empty();
    println!(
        "Schwelle (O3, Hunger-Minimum < {THRESHOLD} oder CriticalNeeds rot) erreicht: {} \
         (Minimum {min:.1})",
        if reached { "ja" } else { "nein" }
    );
}

/// Zähler der Sonde zu Issue #65 über alle Seeds.
#[derive(Default)]
struct Probe65 {
    residents: usize,
    decisions: u64,
    overflows: u64,
    /// (a) Entscheidungen, deren Auswahl eine Task-ID doppelt enthält.
    dup_in_pool: BTreeMap<String, u64>,
    /// (b) Wahlen einer schlechteren Instanz derselben Task-ID.
    worse_instance: BTreeMap<String, u64>,
    /// (c) Imbiss-Folgen: Task → (Anzahl, davon Durst > 70, Hunger bei der
    /// Wahl, Durst bei der Wahl, Abstand in Minuten).
    repeats: BTreeMap<String, Vec<(f32, f32, u64)>>,
    meal_starts: BTreeMap<String, u64>,
    /// (d) Personal an Kunden-Slots: in der Auswahl, davon außerhalb der
    /// Kundensicht, dazu Starts.
    staff_customer_pool: BTreeMap<String, u64>,
    staff_customer_pool_closed: BTreeMap<String, u64>,
    staff_customer_logged_closed: BTreeMap<String, u64>,
    staff_customer_starts: BTreeMap<String, u64>,
    staff_customer_starts_closed: BTreeMap<String, u64>,
    closed_examples: Vec<String>,
    /// (e) Personalräume: Interaktion → (in Arbeitsblock ± 60 min, außerhalb).
    staff_rooms: BTreeMap<String, (u64, u64)>,
    /// (f) `DecisionOutcome::SlotTaken` je (Tag, Task).
    slot_taken: BTreeMap<(u64, String), u64>,
}

/// Begonnene Entscheidung (der gewählte Kandidat läuft an).
fn began(outcome: &city_sim::DecisionOutcome) -> bool {
    use city_sim::DecisionOutcome as O;
    matches!(
        outcome,
        O::Started { .. }
            | O::Travelling { .. }
            | O::Waiting { .. }
            | O::Completed
            | O::AwaitingPartners { .. }
            | O::Queued { .. }
    )
}

/// Kandidatentabelle einer Entscheidung (Sonde #65).
fn candidate_table(sim: &SimWorld, d: &city_sim::Decision) -> String {
    let places = sim.world().resource::<PlaceIndex>();
    let shares = d.selection_shares();
    let mut out = format!(
        "  {} {:?} Wurf {:?}, bewertet {}, Ergebnis {:?}\n",
        d.at, d.block, d.roll, d.considered, d.outcome
    );
    for (i, c) in d.candidates.iter().enumerate() {
        let place = places.meta(c.place).map_or("?", |m| m.key.as_str());
        let mark = if d.chosen == Some(i) { "*" } else { " " };
        out += &format!(
            "   {mark} {:<22} obj {:<10} {:<20} Weg {:>2} min  Score {:>6.2}  Anteil {:>4.2}  \
             Weg-Kosten {:.2}  Pflicht {:.2}\n",
            c.task_id,
            c.object_id.0,
            place,
            c.route_ticks / SimTime::TICKS_PER_MINUTE,
            c.total,
            shares[i],
            c.route_cost,
            c.duty,
        );
    }
    out
}

/// Seeds der Sonde aus `PROBE65_SEEDS` (`1-36` oder `1,2,3`), sonst 1–3.
fn probe65_seeds() -> Vec<u64> {
    probe_seeds("PROBE65_SEEDS")
}

/// Sonde zu Issue #65 (Entwurf, Commit 1): misst auf `mini_7_tage` vor der
/// Änderung, was die Zusammenfassung gleichartiger Kandidaten (Punkt 1) und
/// die Kunden-Slot-Sperre für Personal (Punkt 2) betrifft, und die
/// Imbiss-Folgen (Punkt 3). Sie zählt
/// - (a) Entscheidungen, deren Auswahl (die ersten drei, `selection_shares`)
///   zwei Kandidaten derselben Task-ID und desselben Rufs enthält;
/// - (b) Wahlen einer schlechteren Instanz derselben Task-ID;
/// - (c) direkte Folgen von `kiosk.snack` und `bakery.breakfast`: Der zuletzt
///   *beendete* Task des Bewohners ist derselbe (ein Neuversuch nach einem
///   Abbruch zählt nicht), mit Hunger und Durst bei der Wahl und dem
///   Abstand;
/// - (d) Personal an Kunden-Slots (Slot-Bindung `Customer`): in der Auswahl,
///   davon außerhalb der Kundensicht bei Ankunft, und Starts (`Arrived`,
///   jeder Schritt). Näherung: Das Protokoll kennt den Ausgangsort nicht;
///   bei Weg 0 gilt „drin“ (bis Ladenschluss), sonst „von außen“ (bis zum
///   letzten Einlass). Starts gelten als „drin“;
/// - (e) Nutzung von Personalräumen (`StaffOnly`) innerhalb und außerhalb
///   von Arbeitsblock ± 60 min, nach Interaktion;
/// - (f) `DecisionOutcome::SlotTaken` je Tag und Task.
///
/// Für Seed 1 gibt sie die Kandidatentabellen des ersten Bäckers an Tag 1–2
/// aus, wenn er Toilette oder Wasserhahn wählt (Snapshot `baker`). Das
/// Protokoll wird alle 5 Minuten abgeholt; Überläufe werden gezählt. Mit
/// `PROBE65_TABLES=all` kommen alle Entscheidungen der drei Snapshot-Bewohner
/// (Seed 1, Tag 1–2) dazu, für die Begründung der Snapshot-Diffs. Die
/// Sonde misst nur und scheitert nicht. Läuft nur auf Wunsch (Seeds über
/// `PROBE65_SEEDS`, Standard 1–3):
///   cargo test -p city_headless --release -- --ignored probe_selection_65 --nocapture
#[test]
#[ignore = "Sonde, Ergebnis in Notiz 0030"]
fn probe_selection_65() {
    const MEAL_TASKS: [&str; 2] = ["bakery.breakfast", "kiosk.snack"];
    const TABLE_TASKS: [&str; 2] = ["toilet.use", "faucet.drink"];
    let (config, registry) = scenario("mini_7_tage.ron");
    let seeds = probe65_seeds();
    let mut p = Probe65::default();
    let minute = SimTime::TICKS_PER_MINUTE;
    for &seed in &seeds {
        let mut sim = SimWorld::new(seed, &registry);
        for district in &config.districts {
            sim.populate_district(&registry, district).unwrap();
        }
        sim.set_decision_logging(true);
        let agents: Vec<_> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .collect();
        p.residents += agents.len();
        // Personal an einem Ort: wie `ai::is_staff_at` (Arbeitsort, dessen
        // Einheit, `staff_access` der Rolle).
        let roles: BTreeMap<AgentId, (String, Option<PlaceId>)> = agents
            .iter()
            .filter_map(|&(id, e)| {
                let role = sim.world().get::<Role>(e)?;
                Some((id, (role.role_id.clone(), role.workplace)))
            })
            .collect();
        let baker = roles
            .iter()
            .find(|(_, (r, _))| r == "baker")
            .map(|(&id, _)| id);
        // `PROBE65_TABLES=all`: alle Entscheidungen der drei Snapshot-Bewohner
        // (erster Bäcker, Pendler, Rentner) an Tag 1–2 für die Begründung der
        // Snapshot-Diffs.
        let snapshot_residents: BTreeMap<AgentId, &str> =
            if seed == 1 && std::env::var("PROBE65_TABLES").is_ok_and(|v| v == "all") {
                ["baker", "commuter", "retiree"]
                    .into_iter()
                    .filter_map(|role| {
                        roles
                            .iter()
                            .find(|(_, (r, _))| r == role)
                            .map(|(&id, _)| (id, role))
                    })
                    .collect()
            } else {
                BTreeMap::new()
            };
        let mut all_tables: BTreeMap<AgentId, String> = BTreeMap::new();
        let is_staff = |sim: &SimWorld, agent: AgentId, place: PlaceId| {
            let Some((role, workplace)) = roles.get(&agent) else {
                return false;
            };
            if *workplace == Some(place) {
                return true;
            }
            let places = sim.world().resource::<PlaceIndex>();
            let meta = places.meta(place);
            let unit = workplace
                .and_then(|w| places.meta(w))
                .and_then(|m| m.unit_id.as_ref());
            if meta.is_some_and(|m| unit.is_some() && m.unit_id.as_ref() == unit) {
                return true;
            }
            let access = registry
                .roles
                .get(role)
                .map_or(&[][..], |d| d.staff_access.as_slice());
            meta.is_some_and(|m| {
                access.iter().any(|s| {
                    *s == m.key
                        || m.unit_id.as_ref() == Some(s)
                        || m.building_id.as_ref() == Some(s)
                })
            })
        };
        // Kundensicht: `Some(false)`, wenn ein Verkaufsraum `place` um `at`
        // Kundschaft nicht einlässt.
        let customer_closed = |sim: &SimWorld, place: PlaceId, at: SimTime, inside: bool| {
            let view = sim.world().resource::<city_sim::CustomerHoursView>();
            let from = inside.then_some(place);
            view.0
                .admits(place, at, from, city_content::AccessPurpose::Activity)
                == Some(false)
        };
        // Bindung des Slots von `interaction` (Ein-Akteur) am Objekt.
        let customer_slot = |sim: &SimWorld, object: ObjectId, interaction: &str| {
            let world = sim.world();
            let smart = world
                .resource::<ObjectIndex>()
                .0
                .get(&object)
                .and_then(|&e| world.get::<SmartObject>(e))?;
            let def = registry.objects.get(&smart.type_id)?;
            let i = registry.interactions.get(interaction)?;
            let [actor] = i.actors.as_slice() else {
                return None;
            };
            let slot = def.slot(&actor.slot)?;
            Some((
                smart.place,
                slot.binding == city_content::SlotBinding::Customer,
            ))
        };
        let mut seen: BTreeMap<AgentId, SimTime> = BTreeMap::new();
        // Gewählt (Task, Hunger, Durst) je (Bewohner, Tick) für (c).
        let mut choices: BTreeMap<(AgentId, SimTime), (String, f32, f32)> = BTreeMap::new();
        let mut last_finished: BTreeMap<AgentId, (String, SimTime)> = BTreeMap::new();
        let mut tables = String::new();
        let end = SimTime::at(config.days, 0, 0);
        while sim.now() < end {
            sim.run_until(sim.now() + 5 * minute, true);
            // Erst das Protokoll (für die Bedürfnisse bei der Wahl), dann
            // die Ereignisse desselben Abschnitts.
            for &(id, e) in &agents {
                let log = sim.decision_log(e).unwrap();
                let since = seen.get(&id).copied();
                if let (Some(since), Some(first)) = (since, log.entries.front())
                    && first.at > since
                    && log.entries.len() == city_sim::ai::LOG_CAPACITY
                {
                    p.overflows += 1;
                }
                for d in log
                    .entries
                    .iter()
                    .filter(|d| since.is_none_or(|s| d.at > s))
                {
                    seen.insert(id, d.at);
                    p.decisions += 1;
                    if snapshot_residents.contains_key(&id) && d.at.day() <= 1 {
                        *all_tables.entry(id).or_default() += &candidate_table(&sim, d);
                    }
                    let shares = d.selection_shares();
                    let pool: Vec<usize> = (0..d.candidates.len())
                        .filter(|&i| shares[i] > 0.0)
                        .collect();
                    let key = |i: usize| (&d.candidates[i].task_id, &d.candidates[i].event);
                    // (a)
                    let mut dups: BTreeSet<&String> = BTreeSet::new();
                    for (n, &i) in pool.iter().enumerate() {
                        if pool[..n].iter().any(|&j| key(j) == key(i)) {
                            dups.insert(&d.candidates[i].task_id);
                        }
                    }
                    for t in dups {
                        *p.dup_in_pool.entry(t.clone()).or_default() += 1;
                    }
                    // (b)
                    if let Some(i) = d.chosen
                        && i < d.candidates.len()
                        && (0..i).any(|j| key(j) == key(i))
                    {
                        *p.worse_instance
                            .entry(d.candidates[i].task_id.clone())
                            .or_default() += 1;
                    }
                    // (d) Kandidaten
                    for (i, c) in d.candidates.iter().enumerate() {
                        let Some(object) = sim.world().get::<SmartObject>(c.object_entity) else {
                            continue;
                        };
                        let customer = registry
                            .objects
                            .get(&object.type_id)
                            .and_then(|def| def.slot(&c.slot))
                            .is_some_and(|s| s.binding == city_content::SlotBinding::Customer);
                        if !(c.is_staff && customer) {
                            continue;
                        }
                        let arrival = d.at + c.route_ticks;
                        let closed = customer_closed(&sim, c.place, arrival, c.route_ticks == 0);
                        if closed {
                            *p.staff_customer_logged_closed
                                .entry(c.task_id.clone())
                                .or_default() += 1;
                        }
                        if shares[i] > 0.0 {
                            *p.staff_customer_pool.entry(c.task_id.clone()).or_default() += 1;
                            if closed {
                                *p.staff_customer_pool_closed
                                    .entry(c.task_id.clone())
                                    .or_default() += 1;
                                if p.closed_examples.len() < 10 {
                                    p.closed_examples.push(format!(
                                        "Seed {seed}, {id}, {}: {} (Anteil {:.2})",
                                        d.at, c.task_id, shares[i]
                                    ));
                                }
                            }
                        }
                    }
                    // (f)
                    if d.outcome == city_sim::DecisionOutcome::SlotTaken {
                        let task = d
                            .chosen_candidate()
                            .map_or("?".to_owned(), |c| c.task_id.clone());
                        *p.slot_taken.entry((d.at.day() + 1, task)).or_default() += 1;
                    }
                    let Some(c) = d.chosen_candidate() else {
                        continue;
                    };
                    if began(&d.outcome) {
                        let need = |n: &str| {
                            c.need_terms
                                .iter()
                                .find(|t| t.need == n)
                                .map_or(f32::NAN, |t| t.value)
                        };
                        choices.insert(
                            (id, d.at),
                            (c.task_id.clone(), need("hunger"), need("thirst")),
                        );
                        // Kandidatentabellen des Bäckers (Snapshot `baker`).
                        if seed == 1
                            && Some(id) == baker
                            && d.at.day() <= 1
                            && TABLE_TASKS.contains(&c.task_id.as_str())
                        {
                            tables += &candidate_table(&sim, d);
                        }
                    }
                }
            }
            for ev in sim.drain_task_events() {
                match &ev.kind {
                    TaskEventKind::Started { .. } if MEAL_TASKS.contains(&ev.task_id.as_str()) => {
                        *p.meal_starts.entry(ev.task_id.clone()).or_default() += 1;
                        if let Some((task, at)) = last_finished.get(&ev.agent)
                            && *task == ev.task_id
                        {
                            let (hunger, thirst) = choices
                                .get(&(ev.agent, ev.at))
                                .filter(|(t, ..)| *t == ev.task_id)
                                .map_or((f32::NAN, f32::NAN), |&(_, h, t)| (h, t));
                            let gap = (ev.at.ticks() - at.ticks()) / minute;
                            p.repeats
                                .entry(ev.task_id.clone())
                                .or_default()
                                .push((hunger, thirst, gap));
                        }
                    }
                    TaskEventKind::Finished => {
                        last_finished.insert(ev.agent, (ev.task_id.clone(), ev.at));
                    }
                    TaskEventKind::Arrived { .. } => {
                        let (Some(object), Some(interaction)) =
                            (ev.object_id, ev.interaction_id.as_deref())
                        else {
                            continue;
                        };
                        let Some((place, customer)) = customer_slot(&sim, object, interaction)
                        else {
                            continue;
                        };
                        // (d) Starts
                        if customer && is_staff(&sim, ev.agent, place) {
                            *p.staff_customer_starts
                                .entry(interaction.to_owned())
                                .or_default() += 1;
                            if customer_closed(&sim, place, ev.at, true) {
                                *p.staff_customer_starts_closed
                                    .entry(interaction.to_owned())
                                    .or_default() += 1;
                            }
                        }
                        // (e) Personalräume
                        let staff_room = sim
                            .world()
                            .resource::<PlaceIndex>()
                            .meta(place)
                            .is_some_and(|m| m.access == AccessRule::StaffOnly);
                        if staff_room {
                            let world = sim.world();
                            let plans = world
                                .resource::<AgentIndex>()
                                .0
                                .get(&ev.agent)
                                .and_then(|&e| world.get::<DayPlans>(e));
                            let near_work = (-12i64..=12).any(|k| {
                                let t = ev.at.ticks() as i64 + k * 5 * minute as i64;
                                t >= 0
                                    && plans
                                        .and_then(|p| p.block_at(SimTime::from_ticks(t as u64)))
                                        .is_some_and(|b| b.kind == BlockKind::Work)
                            });
                            let entry = p.staff_rooms.entry(interaction.to_owned()).or_default();
                            if near_work {
                                entry.0 += 1;
                            } else {
                                entry.1 += 1;
                            }
                        }
                    }
                    _ => {}
                }
            }
            // Ältere Wahlen werden nicht mehr gebraucht.
            let keep = SimTime::from_ticks(sim.now().ticks().saturating_sub(60 * minute));
            choices.retain(|&(_, at), _| at >= keep);
        }
        if seed == 1 {
            println!("Kandidatentabellen des ersten Bäckers ({baker:?}), Seed 1, Tag 1–2:");
            print!("{tables}");
            for (id, role) in &snapshot_residents {
                println!("Alle Entscheidungen {role} ({id:?}), Seed 1, Tag 1–2:");
                print!("{}", all_tables.get(id).map_or("", String::as_str));
            }
        }
    }
    let weeks = config.days as f64 / 7.0;
    println!(
        "Seeds {seeds:?}: {} Bewohner, {} Entscheidungen, Protokoll-Überläufe {}",
        p.residents, p.decisions, p.overflows
    );
    println!(
        "(a) Auswahl mit doppelter Task-ID (Task: Entscheidungen): {:?}",
        p.dup_in_pool
    );
    println!(
        "(b) Wahl einer schlechteren Instanz (Task: Wahlen): {:?}",
        p.worse_instance
    );
    println!("(c) Imbiss-Folgen (zuletzt beendeter Task gleich):");
    for task in MEAL_TASKS {
        let list = p.repeats.get(task).map_or(&[][..], Vec::as_slice);
        let thirsty = list.iter().filter(|(_, t, _)| *t > 70.0).count();
        let mean = |f: &dyn Fn(&(f32, f32, u64)) -> f64| {
            if list.is_empty() {
                f64::NAN
            } else {
                list.iter().map(f).sum::<f64>() / list.len() as f64
            }
        };
        println!(
            "  {task}: {} Starts, {} direkte Folgen ({:.2} je Bewohner und Woche), davon \
             Durst > 70: {thirsty} ({:.2} je Bewohner und Woche); Mittel Hunger {:.1}, \
             Durst {:.1}, Abstand {:.0} min",
            p.meal_starts.get(task).copied().unwrap_or(0),
            list.len(),
            list.len() as f64 / p.residents as f64 / weeks,
            thirsty as f64 / p.residents as f64 / weeks,
            mean(&|r| f64::from(r.0)),
            mean(&|r| f64::from(r.1)),
            mean(&|r| r.2 as f64),
        );
        for (h, t, gap) in list.iter().take(12) {
            println!("    Hunger {h:.1}, Durst {t:.1}, Abstand {gap} min");
        }
    }
    println!("(d) Personal an Kunden-Slots:");
    println!("  in der Auswahl: {:?}", p.staff_customer_pool);
    println!(
        "  in der Auswahl, außerhalb der Kundensicht: {:?}",
        p.staff_customer_pool_closed
    );
    println!(
        "  protokolliert (beste {}), außerhalb der Kundensicht: {:?}",
        city_sim::ai::LOG_TOP,
        p.staff_customer_logged_closed
    );
    println!("  Starts: {:?}", p.staff_customer_starts);
    println!(
        "  Starts außerhalb der Kundensicht: {:?}",
        p.staff_customer_starts_closed
    );
    for e in &p.closed_examples {
        println!("    {e}");
    }
    println!("(e) Personalräume (Interaktion: Arbeitsblock ± 60 min, außerhalb):");
    for (i, (inside, outside)) in &p.staff_rooms {
        println!("  {i}: {inside}, {outside}");
    }
    let per_day: BTreeMap<u64, u64> =
        p.slot_taken
            .iter()
            .fold(BTreeMap::new(), |mut m, ((d, _), n)| {
                *m.entry(*d).or_default() += n;
                m
            });
    let per_task: BTreeMap<&str, u64> =
        p.slot_taken
            .iter()
            .fold(BTreeMap::new(), |mut m, ((_, t), n)| {
                *m.entry(t.as_str()).or_default() += n;
                m
            });
    println!("(f) SlotTaken je Tag: {per_day:?}");
    println!("(f) SlotTaken je Task: {per_task:?}");
}

/// Raumklima-Kennzahlen (2.7): je Wohnung Minimum, Mittel und Stunden unter
/// 16 °C, dazu der Außentemperatur-Verlauf. Eine Heizung fällt am ersten
/// Abend aus; nur diese Wohnung kühlt aus.
#[test]
fn climate_metrics_show_the_cold_flat() {
    let registry = registry();
    let radiator = city_sim::object_id("mini", "b_flat_1_radiator");
    let curve = &registry.balance.climate.outside_curve;
    let mut outside_checked = 0;
    let report = run_with_hook(&config(2, Vec::new()), &registry, |sim| {
        if sim.now() == SimTime::at(0, 22, 0) {
            assert!(sim.set_object_flag(radiator, "broken", true));
        }
        // Die Simulation führt dieselbe Kurve, die der Report ausgibt: Die
        // letzte Fortschreibung lag einen Takt vor dem Messpunkt.
        let updated = SimTime::from_ticks(sim.now().ticks() - SimTime::NEEDS_PERIOD);
        assert_eq!(
            sim.room_climate().outside(),
            outside_temperature(curve, updated),
            "{}",
            sim.now()
        );
        outside_checked += 1;
    })
    .unwrap();
    assert_eq!(outside_checked, 2 * 24 * 6, "jeder Messpunkt");
    for d in &report.days {
        // Kennzahl aus der Kurve (nicht gemessen, siehe `ClimateMetrics`).
        assert_eq!(&d.climate.outside_hourly, curve, "Tag {}", d.day);
        assert_eq!(d.climate.apartments.len(), 15, "alle Wohnungen");
    }
    let day2 = &report.days[1].climate.apartments;
    let cold = &day2["mini/b_flat_1"];
    assert!(cold.min < 14.0 && cold.hours_below_cold >= 18.0, "{cold:?}");
    for (flat, c) in day2.iter().filter(|(f, _)| *f != "mini/b_flat_1") {
        assert!(c.min > 20.0 && c.hours_below_cold == 0.0, "{flat}: {c:?}");
        assert!(c.mean <= c.min + 1.0 && c.mean >= c.min, "{flat}: {c:?}");
    }
    let csv = report.to_csv();
    assert!(csv.contains("\n2,stunden_unter_16_wohnung,mini/b_flat_1,"));
    assert!(csv.contains("\n1,temp_mittel_wohnung,mini/a_flat_1,"));
    assert!(csv.contains(&format!("\n1,aussentemperatur,14,{:.1}\n", curve[14])));
}

/// Abnahme #50: Über den ersten Zahltag (Tag 8, Montag 08:00) bleibt die
/// Geld-Erhaltung grün, und die Ströme stehen im Report. Eine absichtliche
/// Buchung ohne Gegenbuchung an Tag 3 wird mit Tag und Betrag gemeldet –
/// genau einmal, am Tag, an dem sie geschah.
#[test]
fn money_conservation_reports_day_and_amount() {
    let registry = registry();
    let config = config(8, vec![Expectation::MoneyConservation]);
    let account = AccountId::business("mini", "kiosk");
    let injected_at = SimTime::at(2, 12, 0);
    let mut injected = 0;
    let report = run_with_hook(&config, &registry, |sim| {
        if sim.now() == injected_at {
            sim.inject_unbalanced_booking(&account, Money(1_234))
                .unwrap();
            injected += 1;
        }
    })
    .unwrap();
    assert_eq!(injected, 1);
    assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
    let v = &report.violations[0];
    // Seit #51 fließen an jedem Öffnungstag Laufkundschaft herein und
    // Wareneinkauf hinaus; die Meldung nennt sie, die Lücke bleibt 12,34 €.
    let day3 = &report.days[2].money;
    let flows: Money = day3.inflows.values().copied().sum::<Money>()
        - day3.outflows.values().copied().sum::<Money>();
    assert!(flows.is_positive(), "{day3:?}");
    assert_eq!(
        v.to_string(),
        format!(
            "Tag 3, Regel „Geld-Erhaltung“: Geldmenge änderte sich um {}, protokollierte \
             Außenwelt-Ströme um {flows}: 12,34 € ohne Gegenbuchung",
            flows + Money(1_234)
        )
    );

    // Tag 8 ist der erste Zahltag: Löhne, Renten, Sozialleistung und
    // Wohnkostenanteil fließen; dazu wie an jedem Öffnungstag Laufkundschaft
    // herein und Wareneinkauf an den Großhandel hinaus (#51).
    let day = &report.days[7];
    let payday = &day.money;
    for cat in [
        "lohn_pendeljob",
        "rente",
        "sozialleistung",
        "wohnkostenanteil",
        "laufkundschaft",
    ] {
        assert!(payday.inflows[cat].is_positive(), "{cat}: {payday:?}");
    }
    let business = |key: &str| &day.businesses[key];
    // Montags hat die Kneipe zu, beliefert wird sie trotzdem (Notiz 0107).
    let shops = ["mini/bakery", "mini/kiosk", "mini/pub"].map(business);
    let walk_in: Money = shops.iter().map(|b| b.walk_in_revenue).sum();
    let purchases: Money = shops.iter().map(|b| b.purchase_cost).sum();
    assert_eq!(payday.inflows["laufkundschaft"], walk_in);
    // Pfand geht an den Großhandel und kommt von der Laufkundschaft (#79); an
    // Kasse und Automat fließt es zwischen Kiosk und Haushalten.
    let kiosk = &day.deposit.businesses["mini/kiosk"];
    let (paid, taken) = (payday.outflows["pfand"], payday.inflows["pfand"]);
    assert!(paid.is_positive() && taken.is_positive());
    let drinks = day.deposit.resident_drinks.iter();
    let at_checkout: Money = drinks
        .map(|(good, n)| {
            let each = city_content::unit_deposit(&registry.goods, good);
            each.times(u32::try_from(*n).unwrap())
        })
        .sum();
    let returned: Money = day.deposit.paid_out.values().copied().sum();
    assert_eq!(kiosk.balance, taken - paid + at_checkout - returned);
    // Die Eigentümer führen 24 € Nebenkosten je Vertrag ab (#55).
    let utilities = Money::from_euros(13 * 24);
    assert_eq!(
        payday.outflows,
        BTreeMap::from([
            ("grosshandel".to_owned(), purchases),
            ("pfand".to_owned(), paid),
            ("versorger".to_owned(), utilities),
        ])
    );
    let before = &report.days[6].money;
    let net_in: Money = payday.inflows.values().sum();
    assert_eq!(
        payday.total - before.total,
        net_in - purchases - utilities - paid
    );
    // Die Bäckerei zahlt zwei Bäckerlöhne und nimmt am selben Tag an der
    // Kasse (#49) und von der Laufkundschaft ein; sie kauft Zutaten (#51).
    let baker_wage = registry.roles["baker"].weekly_income();
    let revenue = day
        .goods
        .revenue
        .get("mini/bakery")
        .copied()
        .unwrap_or(Money::ZERO);
    let bakery = business("mini/bakery");
    assert_eq!(
        before.businesses["mini/bakery"] - payday.businesses["mini/bakery"],
        Money(baker_wage.cents() * 2) - revenue - bakery.walk_in_revenue + bakery.purchase_cost
    );
    assert!(payday.household_median > before.household_median);
}

/// Abnahme #14: Bäckerei ohne Personal schlägt mit lesbarer Meldung fehl.
#[test]
fn bakery_without_staff_fails_readably() {
    let (config, registry) = scenario("baeckerei_ohne_personal.ron");
    let report = run(&config, &registry).unwrap();
    let first = report.violations.first().expect("Verstoß erwartet");
    assert_eq!(first.rule, "Öffnungszeit");
    assert_eq!(first.day, 1);
    assert_eq!(
        first.to_string(),
        "Tag 1, Regel „Öffnungszeit“: Bäckerei (bakery_shop) öffnet am Montag um \
         07:00, aber den ganzen Tag kommt kein Personal"
    );
    // Der Kiosk hat Personal und öffnet pünktlich.
    assert!(
        report
            .violations
            .iter()
            .all(|v| v.message.contains("Bäckerei"))
    );
}

/// Jede Regel schlägt an, wenn ihre Schwelle unerreichbar ist. Für
/// „Ladenschluss“ (Issue #51) sitzt ein Rentner nach Schluss im Kiosk; das
/// Viertel ist `mini` mit Bäckerei und Kiosk als Betrieben.
#[test]
fn every_rule_can_fail() {
    let registry = registry();
    let (hook, _) =
        park_after_kiosk_close(&registry, first_retiree(&registry), SimTime::at(0, 23, 0));
    let report = run_with_hook(
        &config(
            1,
            vec![
                Expectation::TaskDuration {
                    max_minutes: 10,
                    allowed_tags: vec!["sleep".into(), "work".into()],
                },
                Expectation::ShiftAttendance {
                    min_share: 1.5,
                    roles: BTreeMap::new(),
                },
                Expectation::CriticalNeeds {
                    needs: vec!["fun".into()],
                    below: 101.0,
                    max_minutes: 60,
                },
                Expectation::ClosingTime {
                    max_minutes_after_close: 15,
                },
            ],
        ),
        &registry,
        hook,
    )
    .unwrap();
    assert_eq!(
        rules(&report),
        BTreeSet::from([
            "Task-Dauer",
            "Schichtzeit",
            "kritische Bedürfnisse",
            "Ladenschluss"
        ])
    );
    let shift = report
        .violations
        .iter()
        .find(|v| v.rule == "Schichtzeit")
        .unwrap();
    assert!(
        shift.agent.is_some() && shift.message.contains("verlangt 150 %"),
        "{shift}"
    );
    // Der früheste Verstoß steht vorn.
    assert!(report.violations.windows(2).all(|w| w[0].at <= w[1].at));
}

/// Jede Kennzahl eines Tages kommt aus ihrem eigenen Zähler. Zähler zählen seit
/// dem Beginn des Tages, größte Werte seit dem Start.
#[test]
fn lod_kennzahlen_eines_tages() {
    let before = LodStats {
        full_ticks: 1_000,
        promotions: 1_000,
        demotions: 1_000,
        promoted_en_route: 1_000,
        over_budget: 1_000,
        max_promote_offset_mm: 1_000,
        max_engage_offset_mm: 1_000,
    };
    let nav_before = NavStats {
        inner: 1_000,
        idle: 1_000,
        edges: 1_000,
        fallbacks: 1_000,
        resyncs: 1_000,
        late: 1_000,
        displaced: 1_000,
        sidesteps: 1_000,
        crowded: 1_000,
        sent_home: 1_000,
        ..NavStats::default()
    };
    let now = LodStats {
        full_ticks: 1_001,
        promotions: 1_002,
        demotions: 1_003,
        promoted_en_route: 1_004,
        over_budget: 1_005,
        max_promote_offset_mm: 1_006,
        max_engage_offset_mm: 1_007,
    };
    let nav = NavStats {
        inner: 1_010,
        idle: 1_020,
        edges: 1_040,
        fallbacks: 1_100,
        resyncs: 1_200,
        late: 1_400,
        displaced: 1_007,
        sidesteps: 1_008,
        crowded: 1_009,
        sent_home: 1_011,
        max_lag_ticks: 12,
        ..nav_before
    };
    let expected = LodMetrics {
        full_ticks: 1,
        promotions: 2,
        demotions: 3,
        promoted_en_route: 4,
        max_promote_offset_mm: 1_006,
        max_lag_ticks: 12,
        walks: 50,
        stuck: 700,
        displaced: 7,
        sidesteps: 8,
        sent_home: 11,
    };
    let day = LodMetrics::since(&(before, nav_before), &(now, nav));
    assert_eq!(day, expected);
}

/// Issue #121: „Festhänger“ ist rot ohne Navigation, bei jeder Art von
/// Festhänger und wenn an einem Tag zu wenige gehen; „Erreichbarkeit“ nur bei
/// einem Abbruch aus diesem Grund.
#[test]
fn erwartungen_werden_rot() {
    let walks = Expectation::NoStuckBodies {
        min_walks_per_day: 1,
    };
    let expectations = vec![Expectation::NoUnreachable, walks];
    let report = run(&config(1, expectations), &registry()).unwrap();
    assert_eq!(rules(&report), BTreeSet::from(["Festhänger"]));
    let v = &report.violations[0];
    assert_eq!((v.day, v.at), (1, SimTime::at(1, 0, 0)));
    assert!(v.message.contains("Körper gehen 0 Wege"), "{v}");

    // Der zweite Tag; was am ersten war, zählt nicht mehr.
    let end = SimTime::at(2, 0, 0);
    let before = NavStats {
        edges: 100,
        inner: 100,
        fallbacks: 5,
        resyncs: 5,
        late: 5,
        ..NavStats::default()
    };
    let label = |id: AgentId| format!("Bewohner {}", id.raw());
    let check = |stats: &NavStats| {
        let key = |place: PlaceId| format!("ort_{}", place.raw());
        check_stuck_bodies(&before, stats, 50, end, &label, &key)
    };
    let fine = NavStats {
        edges: 130,
        inner: 120,
        // Nichts davon ist ein Festhänger.
        displaced: 3,
        sidesteps: 3,
        crowded: 3,
        sent_home: 3,
        cut_short: 3,
        clamped: 3,
        max_lag_ticks: 300,
        ..before
    };
    assert!(check(&fine).is_empty());
    let few = NavStats { edges: 129, ..fine };
    assert!(check(&few)[0].message.contains("49 Wege"));
    let last = |kind| {
        Some(city_sim::Stuck {
            at: SimTime::at(1, 7, 30),
            agent: AgentId(7),
            place: PlaceId(9),
            kind,
        })
    };
    for (stats, word) in [
        (
            NavStats {
                fallbacks: 6,
                last_stuck: last(StuckKind::Fallback),
                ..fine
            },
            "kein Weg",
        ),
        (
            NavStats {
                resyncs: 6,
                last_stuck: last(StuckKind::Resync),
                ..fine
            },
            "umgesetzt",
        ),
        (
            NavStats {
                late: 6,
                last_stuck: last(StuckKind::Late),
                ..fine
            },
            "zu spät",
        ),
    ] {
        let found = check(&stats);
        assert_eq!(found.len(), 1);
        let v = &found[0];
        assert_eq!((v.day, v.at), (2, SimTime::at(1, 7, 30)));
        assert_eq!(v.agent.as_deref(), Some("Bewohner 7"));
        assert!(v.message.starts_with("1 Festhänger: "), "{v}");
        let ends = format!("zuletzt {word} in `ort_9`");
        assert!(v.message.ends_with(&ends), "{v}");
    }

    let counter = ObjectId(3);
    let keys = BTreeMap::from([(counter, "mini/theke".to_owned())]);
    let message = |object_id, kind| {
        let event = TaskEvent {
            at: SimTime::at(1, 7, 30),
            agent: AgentId(7),
            task_id: "test".into(),
            step: 0,
            object_id,
            interaction_id: None,
            kind,
        };
        check_unreachable(&event, &label, &keys).map(|v| v.message)
    };
    let unreachable = TaskEventKind::Aborted(AbortReason::Unreachable);
    let text = "`test` bricht ab, Ziel unerreichbar";
    assert_eq!(message(None, unreachable.clone()).as_deref(), Some(text));
    let at = format!("{text}: `mini/theke`");
    assert_eq!(message(Some(counter), unreachable), Some(at));
    let other = TaskEventKind::Aborted(AbortReason::Impatience);
    assert_eq!(message(None, other), None);
    assert_eq!(message(None, TaskEventKind::Finished), None);
}

/// Sperrt jemand die Läden, während Bewohner dorthin unterwegs sind, bricht
/// deren Task ab: Der ganze Lauf verletzt „Erreichbarkeit“, ohne Sperren nicht
/// (Issue #121).
#[test]
fn gesperrter_laden_verletzt_erreichbarkeit() {
    let registry = registry();
    let layout = registry.district_layout("mini").unwrap();
    let shops = ["bakery_shop", "kiosk_shop"].map(|key| layout.place_id(key).unwrap());
    let run = |locks: bool| {
        let config = config(1, vec![Expectation::NoUnreachable]);
        let mut calls = 0_u64;
        run_with_hook(&config, &registry, |sim| {
            calls += 1;
            for shop in shops {
                sim.set_place_locked(shop, locks && calls.is_multiple_of(2));
            }
        })
        .unwrap()
    };
    let report = run(true);
    assert_eq!(rules(&report), BTreeSet::from(["Erreichbarkeit"]));
    let v = &report.violations[0];
    assert!(v.message.contains("Ziel unerreichbar"), "{v}");
    assert!(run(false).violations.is_empty());
}

/// Notiz 0025, E2: Personalessen am eigenen Arbeitsort zählt für die
/// Schichtzeit als Anwesenheit (Pause im Laden), ab der Ankunft am Tisch.
/// Nicht zählen: Personalessen im anderen Betrieb, anderes Essen im eigenen
/// Laden, der Weg zum Tisch und ein Personalessen ohne Ankunft.
#[test]
fn staff_meal_at_own_workplace_counts_as_attendance() {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let residents = residents_of(&sim, &registry);
    let baker = residents
        .iter()
        .find(|(_, r)| r.role.as_deref() == Some("baker"))
        .map(|(&id, _)| id)
        .unwrap();
    let def = &registry.roles["baker"];
    let (day, start, end) = (0..7)
        .find_map(|day| {
            generate_day_plan(1, baker, day, def)
                .blocks
                .iter()
                .find(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
                .map(|b| (day, b.start_minute, b.end_minute))
        })
        .unwrap();
    let at = |minute: u16| SimTime::at(day, 0, 0) + u64::from(minute) * SimTime::TICKS_PER_MINUTE;
    let length = end - start;
    // Pflicht 85 %, danach 10 % Essen: mit dem Essen 95 %, ohne 85 %.
    let cut = start + length * 85 / 100;
    let meal_end = start + length * 95 / 100;
    let own = city_sim::object_id("mini", "bakery_staff_table");
    let other = city_sim::object_id("mini", "kiosk_staff_table");
    let shop_table = city_sim::object_id("mini", "bakery_table_1");
    let task = |interaction: &str, object, arrived: Option<u16>, duty| Task {
        agent: baker,
        interaction: interaction.into(),
        object: Some(object),
        start: at(if duty { start } else { cut }),
        route: 0,
        arrived: arrived.map(at),
        end: at(if duty { cut } else { meal_end }),
        duty,
    };
    let oven = city_sim::object_id("mini", "bakery_oven_1");
    let shift_short = |meal: Option<Task>| -> bool {
        let mut tasks = vec![task("oven.bake", oven, Some(start), true)];
        tasks.extend(meal);
        let mut violations = Vec::new();
        check_attendance(
            &config(day + 1, Vec::new()),
            &registry,
            &residents,
            &SickDays::new(),
            &BTreeMap::new(),
            &tasks,
            0.9,
            &BTreeMap::new(),
            &|id: AgentId| id.to_string(),
            &|object| place_of_object(&sim, object),
            &mut violations,
        );
        violations
            .iter()
            .any(|v| v.agent.as_deref() == Some(baker.to_string().as_str()))
    };
    assert!(shift_short(None), "85 % reichen nicht");
    assert!(
        !shift_short(Some(task("staff.meal", own, Some(cut + 1), false))),
        "Personalessen im eigenen Personalraum zählt"
    );
    assert!(
        shift_short(Some(task("staff.meal", other, Some(cut + 1), false))),
        "Personalessen im Kiosk-Lager zählt nicht für den Bäcker"
    );
    assert!(
        shift_short(Some(task("food.eat_out", shop_table, Some(cut + 1), false))),
        "anderes Essen im eigenen Laden zählt nicht"
    );
    assert!(
        shift_short(Some(task("staff.meal", own, None, false))),
        "ohne Ankunft zählt nichts"
    );
    assert!(
        shift_short(Some(task("staff.meal", own, Some(meal_end - 1), false))),
        "der Weg zum Tisch zählt nicht"
    );
}

/// Review #41: Alle Erwartungen „kritische Bedürfnisse“ zählen, nicht nur die
/// erste. Die erste ist hier unerreichbar harmlos, erst die zweite schlägt an.
#[test]
fn every_critical_needs_expectation_counts() {
    let registry = registry();
    let critical = |below| Expectation::CriticalNeeds {
        needs: vec!["fun".into()],
        below,
        max_minutes: 60,
    };
    let report = run(&config(1, vec![critical(0.0), critical(101.0)]), &registry).unwrap();
    assert!(!report.violations.is_empty());
    assert!(
        report
            .violations
            .iter()
            .all(|v| v.rule == "kritische Bedürfnisse" && v.message.contains("unter 101"))
    );
}

/// Die Messung ändert die Simulation nicht: dieselben Hashes wie ein Lauf in
/// ganzen Tagen.
#[test]
fn report_does_not_change_the_simulation() {
    let registry = registry();
    let report = run(&config(2, Vec::new()), &registry).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    for d in &report.days {
        sim.run_until(SimTime::at(d.day, 0, 0), true);
        assert_eq!(
            d.hash,
            format!("{:016x}", sim.state_hash()),
            "Tag {}",
            d.day
        );
    }
}

/// Minimum und Median der Haushaltskassen zählen weggezogene Haushalte nicht
/// mit, obwohl deren Konto mit Stand null im Kontenbuch stehen bleibt.
#[test]
fn money_metrics_skip_households_that_moved_away() {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let start = registry.balance.money.start_balance.household;
    let before = sim.ledger().clone();
    let metrics = money_metrics(&before, &before, sim.world().resource::<Households>(), None);
    assert_eq!(metrics.household_min, start);

    let (&gone, household) = sim
        .world()
        .resource::<Households>()
        .0
        .iter()
        .next()
        .unwrap();
    for id in household.members.clone() {
        assert!(sim.despawn_agent(id));
    }
    let after = sim.ledger().clone();
    assert_eq!(
        after.balance(&AccountId::Household(gone)),
        Some(Money::ZERO)
    );
    assert!(!sim.world().resource::<Households>().0.contains_key(&gone));
    let metrics = money_metrics(&before, &after, sim.world().resource::<Households>(), None);
    assert_eq!(metrics.household_min, start);
    assert_eq!(metrics.household_median, start);
    // Das Restguthaben ging mit der erstatteten Kaution (Issue #55) als Wegzug
    // an die Außenwelt.
    let deposit = Money::from_euros(288);
    assert_eq!(metrics.outflows["wegzug"], start + deposit);
}

#[test]
fn scenario_with_unknown_district_is_rejected() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::load(repo("scenarios/mini_7_tage.ron")).unwrap();
    scenario.district = "nirgendwo".into();
    assert!(scenario.apply(&mut registry).is_err());
}

/// Lasttest #17: Das Szenario legt zehn Exemplare des Mini-Viertels an
/// (300 Bewohner, 14 Tage). Seit #105 (E6) prüft es auch die Grenzen der
/// Hungerfalle: Hunger unter 5 höchstens 240 min, Energie unter 10 höchstens
/// 120 min am Stück.
/// `--nav grid` setzt wirklich eine Navigation: Nur damit lässt sich ein
/// Bewohner in LOD 0 heben.
#[test]
fn grid_nav_reaches_the_world() {
    let registry = registry();
    let raise = |nav| {
        let config = RunConfig {
            nav,
            ..config(1, Vec::new())
        };
        let (mut sim, residents) = build_world(&config, &registry).unwrap();
        assert_eq!(residents, 30);
        let id = first_retiree(&registry);
        sim.set_full_for_test(id)
    };
    assert_eq!(raise(NavMode::Off), Err(city_sim::LodError::NoNav));
    assert_eq!(raise(NavMode::Grid), Ok(()));
}

#[test]
fn load_scenario_has_ten_districts() {
    let (config, registry) = scenario("last_300.ron");
    assert_eq!(config.days, 14);
    assert_eq!(config.districts.len(), 10);
    assert_eq!(config.districts[9], "mini_10");
    for id in &config.districts {
        assert!(registry.district(id).is_some(), "{id}");
    }
    for (need, below, max_minutes) in [("hunger", 5.0, 240), ("energy", 10.0, 120)] {
        let expected = Expectation::CriticalNeeds {
            needs: vec![need.to_owned()],
            below,
            max_minutes,
        };
        assert!(config.expectations.contains(&expected), "{expected:?}");
    }
}

/// Szenario „Ohne Geld“ (Issue #52): Die Datei lädt und lässt sich anwenden,
/// auch im Debug-Build, in dem der Lauf selbst (`tests/ohne_geld.rs`)
/// ignoriert ist.
#[test]
fn ohne_geld_scenario_loads() {
    let scenario = ScenarioDef::load(repo("scenarios/ohne_geld_14_tage.ron")).unwrap();
    assert_eq!(scenario.days, 14);
    assert_eq!(
        scenario
            .households
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["a_flat_4", "c_flat_2"]
    );
    assert!(
        scenario
            .households
            .values()
            .all(|h| h.balance == Some(Money::ZERO))
    );
    assert_eq!(scenario.expectations.len(), 7);
    scenario.apply(&mut registry()).unwrap();
}

/// Lasttest #17: Kopien verdoppeln die Bewohner, und beide Messmodi
/// simulieren genau das, was der Report-Lauf simuliert.
#[test]
fn copies_and_measurement_keep_the_simulation() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.copies = 2;
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.residents, 60);
    assert_eq!(report.copies, 2);
    let budget = std::time::Duration::from_millis(8);
    for mode in [perf::TickMode::Days, perf::TickMode::Ticks] {
        let perf = perf::measure(&config, &registry, mode, budget).unwrap();
        assert_eq!(perf.residents, 60);
        let hashes: Vec<_> = perf
            .days
            .iter()
            .map(|d| (&d.hash, d.schedule_runs))
            .collect();
        let expected: Vec<_> = report
            .days
            .iter()
            .map(|d| (&d.hash, d.schedule_runs))
            .collect();
        assert_eq!(hashes, expected, "{mode:?}");
        assert_eq!(perf.days[0].ticks.is_some(), mode == perf::TickMode::Ticks);
    }
}

/// Profil #42 (Feature `profile`): Die Profil-Layer zählt Betreten und
/// Verlassen je Span, liest den Namen aus dem Feld `name` wie bei
/// `bevy_ecs`-Systemen und trennt die Eigenzeit von inneren Spans.
#[cfg(feature = "profile")]
#[test]
fn profile_layer_counts_spans() {
    use crate::profile::ProfileLayer;
    use tracing_subscriber::layer::SubscriberExt as _;

    let layer = ProfileLayer::default();
    let subscriber = tracing_subscriber::registry().with(layer.clone());
    tracing::subscriber::with_default(subscriber, || {
        for _ in 0..3 {
            let _outer = tracing::info_span!("outer").entered();
            let _inner = tracing::info_span!("system", name = "modul::innen").entered();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Einmal erzeugt, zweimal betreten (wie die System-Spans).
        let span = tracing::info_span!("again");
        span.in_scope(|| {});
        span.in_scope(|| {});
    });
    let stats = layer.snapshot();
    assert_eq!(stats.len(), 3, "{stats:?}");
    assert_eq!(stats["outer"].count, 3);
    assert_eq!(stats["system innen"].count, 3);
    assert_eq!(stats["again"].count, 2);
    let (outer, inner) = (stats["outer"], stats["system innen"]);
    assert!(inner.total >= std::time::Duration::from_millis(3));
    assert!(outer.total >= inner.total);
    assert!(outer.self_time <= outer.total - inner.total);
    assert_eq!(inner.self_time, inner.total);
    assert!(inner.max <= inner.total);
    let table = layer.table(outer.total);
    assert!(table.contains("system innen"), "{table}");
}

/// Wählbarer Einkauf nur über die Schlange der Bäckerei (Issue #48): Kein
/// Content-Task wählt den Baustein `shop.queue_at_counter`; seit 2.3 (#49)
/// stehen Frühstück und Imbiss an der Kasse an. Eine Schlange bedient nur
/// eine Interaktion zugleich, deshalb nutzen die Tests mit Personal die
/// echten Tasks und diesen Task nur ohne Personal.
const QUEUE_TASK: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.buy_at_bakery",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                SubTask(task: "shop.queue_at_counter", pass: { "shop": "$shop" }),
            ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

/// Report-Kennzahlen #48 (Abnahme „Kennzahlen im Report“): Ohne Personal
/// (Bäcker und Verkäufer arbeitslos) verlassen alle Wartenden die Schlange
/// nach ihrer Ungeduldsgrenze; mit Personal werden Wartende bedient, und der
/// Ruf „Kunde wartet“ (80) unterbricht die Arbeit.
#[test]
fn queue_metrics_from_a_run() {
    let rules = registry().balance.queues;
    let key = "mini/bakery_queue_1";
    // Ohne Personal: nur Ungeduld. Auch der Kiosk ohne Verkäufer, sonst
    // stünden dort Imbiss-Gäste an (#49), die bedient werden. Als Betriebe
    // wären beide ohne Personal „heute geschlossen“ (#51), und niemand käme
    // hinein; deshalb ohne Betriebstypen (alte Regel: offen nach
    // Öffnungszeiten).
    let mut registry = registry();
    let mut def = ScenarioDef::load(repo("scenarios").join("baeckerei_ohne_personal.ron")).unwrap();
    def.role_replacements
        .insert("shopkeeper".into(), "unemployed".into());
    def.apply(&mut registry).unwrap();
    registry.businesses.clear();
    let mut config = RunConfig::from_scenario(&def);
    registry.load_tasks_str(QUEUE_TASK).unwrap();
    config.days = 1;
    config.expectations.clear();
    let report = run(&config, &registry).unwrap();
    let d = &report.days[0];
    assert!(d.impatience >= 1, "{d:?}");
    assert_eq!(d.aborts.get("Ungeduld"), Some(&d.impatience));
    assert_eq!(d.queue_wait.keys().collect::<Vec<_>>(), vec![key]);
    let w = &d.queue_wait[key];
    // Wer beim Schließen um 13 Uhr noch vorn steht, geht, weil der Vertrag nicht mehr gilt.
    let closed = d.aborts.get("Bedingung nicht erfüllt").copied();
    let left = d.impatience + closed.unwrap_or(0);
    assert_eq!((w.served, w.left), (0, left), "{w:?} {:?}", d.aborts);
    // Jede Wartende ging genau an ihrer Grenze (auf die Minute gerundet).
    let (low, high) = (
        f64::from(rules.patience_min_minutes),
        f64::from(rules.patience_max_minutes) + 1.0,
    );
    assert!(w.max_minutes >= low && w.max_minutes <= high, "{w:?}");
    assert!(
        w.mean_minutes >= low && w.mean_minutes <= w.max_minutes,
        "{w:?}"
    );
    assert!(d.interruptions.is_empty(), "{d:?}");
    let csv = report.to_csv();
    assert!(csv.contains(&format!("\n1,ungeduld,,{}\n", d.impatience)));
    assert!(csv.contains(&format!("\n1,warten_max_min,{key},{:.1}\n", w.max_minutes)));
    assert!(csv.contains(&format!(
        "\n1,warten_mittel_min,{key},{:.1}\n",
        w.mean_minutes
    )));
    assert!(!csv.contains(",unterbrechungen,"));

    // Mit Personal: bedient, Unterbrechungen nach Priorität. Angestanden wird
    // mit den echten Tasks (Frühstück und Imbiss über die Kasse, #49).
    let (mut config, registry) = scenario("mini_7_tage.ron");
    config.days = 1;
    config.expectations.clear();
    let report = run(&config, &registry).unwrap();
    let d = &report.days[0];
    let w = &d.queue_wait[key];
    assert!(w.served >= 1, "{w:?}");
    assert!(w.mean_minutes <= w.max_minutes, "{w:?}");
    assert_eq!(d.aborts.get("Ungeduld").copied().unwrap_or(0), d.impatience);
    let left: u32 = d.queue_wait.values().map(|w| w.left).sum();
    assert_eq!(left, d.impatience, "nur Ungeduld verlässt eine Schlange");
    let interrupted: u32 = d.interruptions.values().sum();
    assert!(d.interruptions.get(&80).is_some_and(|&n| n >= 1), "{d:?}");
    assert_eq!(d.aborts.get("Unterbrochen"), Some(&interrupted));
    assert!(report.to_csv().contains(&format!(
        "\n1,unterbrechungen,80,{}\n",
        d.interruptions[&80]
    )));
}

/// Report-Kennzahlen #48 aus erfundenen Ereignissen, auf den Tick genau:
/// Wartezeit von `QueueJoined` bis `QueueLeft` (das nach einem Abbruch erst
/// nach `Aborted` kommt), Zuordnung zum Tag des Verlassens, Ungeduld und
/// Unterbrechungen nach Priorität. Wer nie `QueueLeft` meldet (Despawn,
/// Laufende), zählt nicht.
#[test]
fn wait_stats_count_events_exactly() {
    let queue = ObjectId(7);
    let other = ObjectId(8);
    let minute = SimTime::TICKS_PER_MINUTE;
    let t0 = SimTime::at(0, 23, 40);
    let ev = |agent: u32, at: SimTime, kind: TaskEventKind| TaskEvent {
        at,
        agent: AgentId(agent),
        task_id: "test".into(),
        step: 0,
        object_id: None,
        interaction_id: None,
        kind,
    };
    let joined = |q| TaskEventKind::QueueJoined {
        queue: q,
        position: 0,
        expected_wait_ticks: 0,
    };
    let left = |q, served| TaskEventKind::QueueLeft { queue: q, served };
    let interrupted = |priority| TaskEventKind::InterruptedBy {
        kind: city_sim::EventKind::CustomerWaiting,
        priority,
    };
    let mut stats = WaitStats::default();
    for e in [
        ev(1, t0, joined(queue)),
        ev(2, t0 + 2 * minute, joined(queue)),
        ev(3, t0 + 2 * minute, joined(other)),
        ev(4, t0 + 3 * minute, joined(queue)),
        ev(1, t0 + 3 * minute, left(queue, true)),
        ev(9, t0 + 4 * minute, interrupted(80)),
        ev(
            9,
            t0 + 4 * minute,
            TaskEventKind::Aborted(AbortReason::Interrupted),
        ),
        ev(
            2,
            t0 + 12 * minute,
            TaskEventKind::Aborted(AbortReason::Impatience),
        ),
        ev(2, t0 + 12 * minute, left(queue, false)),
        // Am nächsten Tag (00:05).
        ev(3, t0 + 25 * minute, left(other, true)),
        ev(8, t0 + 25 * minute, interrupted(80)),
        ev(8, t0 + 26 * minute, interrupted(95)),
        // Agent 4 verschwindet ohne `QueueLeft`.
    ] {
        stats.observe(&e);
    }
    let keys = BTreeMap::from([(queue, "mini/q".to_owned())]);
    let day0 = stats.queue_wait(0, &keys);
    assert_eq!(
        day0,
        BTreeMap::from([(
            "mini/q".to_owned(),
            QueueWait {
                mean_minutes: 6.5,
                max_minutes: 10.0,
                served: 1,
                left: 1,
            }
        )])
    );
    assert_eq!(stats.impatience, BTreeMap::from([(0, 1)]));
    assert_eq!(
        stats.interruptions,
        BTreeMap::from([
            (0, BTreeMap::from([(80, 1)])),
            (1, BTreeMap::from([(80, 1), (95, 1)])),
        ])
    );
    // Unbekannte Schlange unter ihrer ID; Agent 4 steht noch an.
    let day1 = stats.queue_wait(1, &keys);
    assert_eq!(day1.len(), 1);
    assert_eq!(day1[&other.to_string()].max_minutes, 23.0);
    assert_eq!(stats.queued.keys().collect::<Vec<_>>(), vec![&AgentId(4)]);
    assert!(stats.queue_wait(0, &keys).is_empty(), "einmal entnommen");
}

/// Ereignissprung gleich vollem Lauf auf Viertelebene (Review #48): mini aus
/// `mini_7_tage` mit den echten Einkäufen (#49: Frühstück und Imbiss über
/// die Kasse), also Schlangen, Rufe, Unterbrechungen, Bezahlen und die
/// Morgendusche (#64, Weckung zum `slot_free_at`) zusammen. Ungeduld zeigt
/// dieser Lauf nicht mehr; einen Einkaufsabbruch in der Schlange vergleicht
/// `fast_path_matches_with_purchase_abort` (city_sim). `--check-determinism` vergleicht zwei Läufe mit
/// Sprung, `fast_path_matches_full_run_with_queues` (city_sim) nur gebaute
/// Einzelobjekte. Hier: gleicher `state_hash` alle 5 Spielminuten über vier
/// Tage, gleiche Ereignisse, und der Sprung greift. Mindestens zwei Tage,
/// weil die Weckung zur frei werdenden Dusche bei Seed 1 erst am zweiten
/// Morgen greift (Stand Merge mit #83; in Ereignissen nicht sichtbar); vier,
/// weil der Kehraus bei Seed 1 seit #105 (1A, keine Werktagsaufgabe in
/// `b_flat_3`/`b_flat_6`) erst am Donnerstag Kundschaft hinausführt
/// (Bäckerei, 13:00).
#[test]
fn fast_path_matches_full_run_in_district_with_queues() {
    for leisure in [true, false] {
        fast_path_matches(leisure);
    }
}

/// `leisure`: Untätige gehen in ihrer Freizeit weg (Notiz 0067). Dann steht zum Ladenschluss
/// auf diesem Seed niemand mehr herum, den `shop.leave` hinausführt; den Kehraus zeigt der
/// Lauf ohne sie.
fn fast_path_matches(leisure: bool) {
    let (config, mut registry) = scenario("mini_7_tage.ron");
    if !leisure {
        registry.balance.pastime = Default::default();
    }
    let mut fast = SimWorld::new(config.seed, &registry);
    let mut full = SimWorld::new(config.seed, &registry);
    for sim in [&mut fast, &mut full] {
        for district in &config.districts {
            sim.populate_district(&registry, district).unwrap();
        }
    }
    let step = 5 * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(4, 0, 0);
    let (mut fast_events, mut full_events) = (Vec::new(), Vec::new());
    while fast.now() < end {
        let t = SimTime::from_ticks(fast.now().ticks() + step);
        fast.run_until(t, true);
        full.run_until(t, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "bei {t:?}");
        fast_events.extend(fast.drain_task_events());
        full_events.extend(full.drain_task_events());
    }
    assert_eq!(fast_events, full_events);
    // Der Lauf deckt ab, was er soll.
    let has = |f: &dyn Fn(&TaskEventKind) -> bool| fast_events.iter().any(|e| f(&e.kind));
    assert!(has(&|k| matches!(k, TaskEventKind::QueueJoined { .. })));
    assert!(has(&|k| matches!(
        k,
        TaskEventKind::QueueLeft { served: true, .. }
    )));
    assert!(has(&|k| matches!(k, TaskEventKind::InterruptedBy { .. })));
    assert!(has(&|k| matches!(k, TaskEventKind::GoodsPaid { .. })));
    // Betriebe (#51): Ladenschlüsse liegen im Vergleich, und der Kehraus
    // führt Kundschaft mit `shop.leave` hinaus.
    assert!(!fast.business_closings(3).is_empty());
    let starts = |id: &str| {
        let started = |k: &TaskEventKind| matches!(k, TaskEventKind::Started { .. });
        (fast_events.iter()).any(|e| e.task_id == id && started(&e.kind))
    };
    if leisure {
        for id in ["pastime.home", "pastime.shop", "pastime.walk"] {
            assert!(starts(id), "{id}");
        }
    } else {
        assert!(starts("shop.leave"), "kein `shop.leave` nach Ladenschluss");
    }
    assert!(
        fast.schedule_runs() < full.schedule_runs(),
        "{} gegen {}",
        fast.schedule_runs(),
        full.schedule_runs()
    );
}

/// Ereignissprung gleich vollem Lauf mit Mängeln (Issue #54, Entwurf 10.2):
/// `maengel_7_tage` Seed 1 über zwei Tage. Im Fenster liegen drei Ausfälle
/// ab Start, ihre Meldungen, die Fristen der Eigentümer (8 h und 20 h),
/// Zuteilung, Fahrt, Reparatur und Zahlung an die Außenwelt; Meldungen und
/// Reparaturen liegen zwischen den Vergleichspunkten. Gleich sind
/// `state_hash` alle 5 Spielminuten, die Task-Ereignisse, die Ereignisse der
/// Instandhaltung und die Buchungen. `--check-determinism` vergleicht
/// dagegen zwei Läufe mit Sprung.
#[test]
fn fast_path_matches_full_run_with_defects() {
    use city_sim::economy::BookingPurpose;
    use city_sim::maintenance::MaintenanceEventKind as K;
    let (config, registry) = scenario("maengel_7_tage.ron");
    assert_eq!(config.seed, 1);
    let mut fast = SimWorld::new(config.seed, &registry);
    let mut full = SimWorld::new(config.seed, &registry);
    for sim in [&mut fast, &mut full] {
        for district in &config.districts {
            sim.populate_district(&registry, district).unwrap();
        }
    }
    let step = 5 * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(2, 0, 0);
    let (mut fast_events, mut full_events) = (Vec::new(), Vec::new());
    let (mut fast_maint, mut full_maint) = (Vec::new(), Vec::new());
    let (mut fast_books, mut full_books) = (Vec::new(), Vec::new());
    while fast.now() < end {
        let t = SimTime::from_ticks(fast.now().ticks() + step);
        fast.run_until(t, true);
        full.run_until(t, false);
        assert_eq!(fast.state_hash(), full.state_hash(), "bei {t:?}");
        fast_events.extend(fast.drain_task_events());
        full_events.extend(full.drain_task_events());
        fast_maint.extend(fast.drain_maintenance_events());
        full_maint.extend(full.drain_maintenance_events());
        fast_books.extend(fast.drain_bookings());
        full_books.extend(full.drain_bookings());
    }
    assert_eq!(fast_events, full_events);
    assert_eq!(fast_maint, full_maint);
    assert_eq!(fast_books, full_books);
    // Der Lauf deckt ab, was er soll: alle drei Mängel bis zur Zahlung.
    let count = |f: &dyn Fn(&K) -> bool| fast_maint.iter().filter(|e| f(&e.kind)).count();
    assert_eq!(count(&|k| matches!(k, K::Failed { .. })), 3);
    assert_eq!(count(&|k| matches!(k, K::Reported { .. })), 3);
    assert_eq!(count(&|k| matches!(k, K::Ordered { .. })), 3);
    assert_eq!(count(&|k| matches!(k, K::Underway { .. })), 3);
    assert_eq!(count(&|k| matches!(k, K::Repaired { job: Some(_), .. })), 3);
    // Meldungen und Reparaturen fallen zwischen die Vergleichspunkte.
    let off_grid = |f: &dyn Fn(&K) -> bool| {
        fast_maint
            .iter()
            .any(|e| f(&e.kind) && e.at.ticks() % step != 0)
    };
    assert!(off_grid(&|k| matches!(k, K::Reported { .. })));
    assert!(off_grid(&|k| matches!(k, K::Repaired { .. })));
    let paid = fast_books
        .iter()
        .filter(|b| matches!(b.purpose, BookingPurpose::Repair { .. }) && b.result.is_ok())
        .count();
    assert_eq!(paid, 3);
    assert_eq!(fast.craft_jobs().counters.done, 3);
    assert!(
        fast.schedule_runs() < full.schedule_runs(),
        "{} gegen {}",
        fast.schedule_runs(),
        full.schedule_runs()
    );
}

/// Bezeichnung, Weg und Mahlzeiten nach Entwurf #49, 8.3, aus erfundenen
/// Ereignissen: Ein zusammengesetzter Task aus `tasks.ron` heißt nach seiner
/// ID und trägt die Tags aus `allowed_in`; der Weg ist die Summe aller
/// Schrittwege; eine Mahlzeit zählt nur bei einer Ankunft an einer
/// Interaktion mit Tag `eat`. Ein-Schritt-Tasks bleiben wie bisher.
#[test]
fn composite_task_rows_follow_the_task() {
    let registry = registry();
    let resident = Resident {
        since: SimTime::ZERO,
        role: None,
        duty_tags: vec!["hygiene".into()],
        household: None,
        workplace: BTreeSet::new(),
    };
    let ev = |at: SimTime, task: &str, interaction: Option<&str>, kind: TaskEventKind| TaskEvent {
        at,
        agent: AgentId(1),
        task_id: task.into(),
        step: 0,
        object_id: interaction.map(|_| ObjectId(3)),
        interaction_id: interaction.map(Into::into),
        kind,
    };
    let t = |minutes: u64| SimTime::at(0, 8, 0) + minutes * SimTime::TICKS_PER_MINUTE;
    let composite = "hygiene.wash_hands_at";
    let events = [
        // Zusammengesetzt: erster Schritt mit Weg 5, Ankunft an einer
        // Mahlzeit, zweiter Schritt mit Weg 3 ohne Interaktion.
        ev(
            t(0),
            composite,
            Some("stove.cook"),
            TaskEventKind::Started { route_ticks: 5 },
        ),
        ev(
            t(0),
            composite,
            Some("stove.cook"),
            TaskEventKind::StepStarted { route_ticks: 5 },
        ),
        ev(
            t(5),
            composite,
            Some("stove.cook"),
            TaskEventKind::Arrived { ends_at: t(20) },
        ),
        ev(
            t(20),
            composite,
            None,
            TaskEventKind::StepStarted { route_ticks: 3 },
        ),
        ev(t(23), composite, None, TaskEventKind::Finished),
        // Ein Schritt: Weg 4.
        ev(
            t(30),
            "stove.cook",
            Some("stove.cook"),
            TaskEventKind::Started { route_ticks: 4 },
        ),
        ev(
            t(30),
            "stove.cook",
            Some("stove.cook"),
            TaskEventKind::StepStarted { route_ticks: 4 },
        ),
        ev(
            t(34),
            "stove.cook",
            Some("stove.cook"),
            TaskEventKind::Arrived { ends_at: t(50) },
        ),
        ev(
            t(50),
            "stove.cook",
            Some("stove.cook"),
            TaskEventKind::Finished,
        ),
    ];
    let mut log = TaskLog::default();
    for e in &events {
        log.observe(&registry, &resident, None, e);
    }
    let (tasks, meals) = (&log.tasks, &log.meals);
    assert!(log.open.is_empty());
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].interaction, composite);
    assert!(tasks[0].duty, "Pflicht aus `allowed_in` des Tasks");
    assert_eq!(tasks[0].route, 8);
    assert_eq!(tasks[0].object, Some(ObjectId(3)));
    assert_eq!(tasks[1].interaction, "stove.cook");
    assert!(!tasks[1].duty);
    assert_eq!(tasks[1].route, 4);
    assert_eq!(meals.get(&0), Some(&2));
}

/// Entwurf 14.2 (Issue #52): Ein `food.cook` (Zutat nehmen, dann kochen)
/// ist genau eine Mahlzeit; `pantry.take` trägt kein `eat`.
#[test]
fn cooking_counts_one_meal() {
    let registry = registry();
    let resident = Resident {
        since: SimTime::ZERO,
        role: None,
        duty_tags: Vec::new(),
        household: None,
        workplace: BTreeSet::new(),
    };
    let ev = |at: SimTime, step: u16, interaction: Option<&str>, kind: TaskEventKind| TaskEvent {
        at,
        agent: AgentId(1),
        task_id: "food.cook".into(),
        step,
        object_id: interaction.map(|_| ObjectId(3)),
        interaction_id: interaction.map(Into::into),
        kind,
    };
    let t = |minutes: u64| SimTime::at(0, 18, 0) + minutes * SimTime::TICKS_PER_MINUTE;
    let events = [
        ev(
            t(0),
            0,
            Some("pantry.take"),
            TaskEventKind::Started { route_ticks: 2 },
        ),
        ev(
            t(0),
            0,
            Some("pantry.take"),
            TaskEventKind::StepStarted { route_ticks: 2 },
        ),
        ev(
            t(2),
            0,
            Some("pantry.take"),
            TaskEventKind::Arrived { ends_at: t(3) },
        ),
        ev(t(3), 0, Some("pantry.take"), TaskEventKind::StepFinished),
        ev(
            t(3),
            1,
            Some("stove.cook"),
            TaskEventKind::StepStarted { route_ticks: 1 },
        ),
        ev(
            t(4),
            1,
            Some("stove.cook"),
            TaskEventKind::Arrived { ends_at: t(25) },
        ),
        ev(t(25), 1, Some("stove.cook"), TaskEventKind::Finished),
    ];
    let mut log = TaskLog::default();
    for e in &events {
        log.observe(&registry, &resident, None, e);
    }
    let (tasks, meals) = (&log.tasks, &log.meals);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].interaction, "food.cook");
    assert_eq!(meals.get(&0), Some(&1));
}

// ---------------------------------------------------------------------------
// Betriebe und Ladenschluss (Issue #51)
// ---------------------------------------------------------------------------

/// Kleinster Rentner in `mini` (gleiche IDs wie im Lauf).
fn first_retiree(registry: &Registry) -> AgentId {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    residents_of(&sim, registry)
        .into_iter()
        .find(|(_, r)| r.role.as_deref() == Some("retiree"))
        .map(|(id, _)| id)
        .expect("Rentner im Viertel")
}

/// Hook: parkt `agent` nach dem ersten Ladenschluss des Kiosks an Tag 1 im
/// Kiosk bis `until`. Geparkt wird am ersten Messabschnitt **nach** dem
/// Schluss-Tick (`run_until` endet vor dem Ziel-Tick, und der Kehraus im
/// Schluss-Tick würde einen früher Geparkten hinausschicken). Liefert den
/// Ladenschluss, nach dem geparkt wurde.
fn park_after_kiosk_close(
    registry: &Registry,
    agent: AgentId,
    until: SimTime,
) -> (
    impl FnMut(&mut SimWorld),
    std::rc::Rc<std::cell::Cell<Option<SimTime>>>,
) {
    park_at_kiosk_close(registry, agent, until, true)
}

/// Wie [`park_after_kiosk_close`]; mit `after == false` wird am letzten
/// Messabschnitt **vor** dem Schluss geparkt (der Kehraus erfasst ihn).
fn park_at_kiosk_close(
    registry: &Registry,
    agent: AgentId,
    until: SimTime,
    after: bool,
) -> (
    impl FnMut(&mut SimWorld),
    std::rc::Rc<std::cell::Cell<Option<SimTime>>>,
) {
    let kiosk = AccountId::business("mini", "kiosk");
    let shop = registry.place_id("mini", "kiosk_shop").unwrap();
    let parked = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = std::rc::Rc::clone(&parked);
    let hook = move |sim: &mut SimWorld| {
        if seen.get().is_some() {
            return;
        }
        let closes = sim
            .business_closings(0)
            .into_iter()
            .find(|(a, _, _)| *a == kiosk)
            .map(|(_, _, c)| c);
        let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
        if let Some(closes) = closes
            && if after {
                sim.now() > closes
            } else {
                sim.now() < closes && sim.now() + step >= closes
            }
        {
            assert!(sim.park_agent_for_test(agent, shop, until));
            seen.set(Some(closes));
        }
    };
    (hook, parked)
}

/// Entwurf 8, 13.1: Ein Rentner sitzt nach Ladenschluss untätig im Kiosk.
/// Gemeldet werden genau zwei Verstöße: 15 Minuten nach dem Schluss (Tag 1)
/// und um 03:00 in der Nacht (Tag 2). Ohne ihn meldet die Erwartung nichts.
#[test]
fn closing_time_reports_agent_and_time() {
    let registry = registry();
    let expectations = vec![Expectation::ClosingTime {
        max_minutes_after_close: 15,
    }];
    let quiet = run(&config(2, expectations.clone()), &registry).unwrap();
    assert_eq!(quiet.violations, Vec::new(), "ohne Parken kein Verstoß");

    let retiree = first_retiree(&registry);
    let (hook, parked) = park_after_kiosk_close(&registry, retiree, SimTime::at(1, 4, 0));
    let report = run_with_hook(&config(2, expectations), &registry, hook).unwrap();
    let closes = parked.get().expect("nach dem Schluss geparkt");
    let check = closes + 15 * SimTime::TICKS_PER_MINUTE;
    let messages: Vec<String> = report.violations.iter().map(ToString::to_string).collect();
    assert_eq!(
        messages,
        vec![
            format!(
                "Tag 1, Regel „Ladenschluss“: 1 Kunde in `mini/kiosk` 15 min nach Schluss \
                 (Tag 1, {:02}:{:02}): {retiree} (Rentner)",
                check.hour(),
                check.minute()
            ),
            format!(
                "Tag 2, {retiree} (Rentner), Regel „Ladenschluss“: um 03:00 in \
                 `mini/kiosk` ohne Dienst (Tag 2)"
            ),
        ]
    );
    assert_eq!(report.violations[0].at, check);
    // `restkunden_max_min` misst bis zum ersten Haltepunkt ohne Kundschaft:
    // Direkt nach dem Schluss war der Kiosk leer, geparkt wurde danach.
    let kiosk = &report.days[0].businesses["mini/kiosk"];
    assert_eq!(kiosk.rest_max_minutes, 0, "{kiosk:?}");

    // Vor dem Schluss geparkt: Der Kehraus weckt ihn, er geht hinaus
    // (`shop.leave`), kein Verstoß; der Rest ist positiv und kürzer als die
    // Frist (Entwurf 7.4 auf echtem Content).
    let (hook, parked) = park_at_kiosk_close(&registry, retiree, SimTime::at(1, 4, 0), false);
    let report = run_with_hook(
        &config(
            1,
            vec![Expectation::ClosingTime {
                max_minutes_after_close: 15,
            }],
        ),
        &registry,
        hook,
    )
    .unwrap();
    assert!(parked.get().is_some(), "vor dem Schluss geparkt");
    assert_eq!(report.violations, Vec::new());
    let kiosk = &report.days[0].businesses["mini/kiosk"];
    assert!((1..=15).contains(&kiosk.rest_max_minutes), "{kiosk:?}");
    assert!(kiosk.swept >= 1, "Kehraus zählt ihn: {kiosk:?}");
}

/// Die Haltepunkte nach Ladenschlüssen ändern die Simulation nicht: Mit und
/// ohne Erwartung „Ladenschluss“ und gegenüber einem Lauf in ganzen Tagen
/// dieselben Hashes (Entwurf 8, F10).
#[test]
fn closing_breakpoints_do_not_change_the_simulation() {
    let registry = registry();
    let with = run(
        &config(
            2,
            vec![Expectation::ClosingTime {
                max_minutes_after_close: 15,
            }],
        ),
        &registry,
    )
    .unwrap();
    let without = run(&config(2, Vec::new()), &registry).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    for (a, b) in with.days.iter().zip(&without.days) {
        sim.run_until(SimTime::at(a.day, 0, 0), true);
        assert_eq!(a.hash, b.hash, "Tag {}", a.day);
        assert_eq!(
            a.hash,
            format!("{:016x}", sim.state_hash()),
            "Tag {}",
            a.day
        );
        assert_eq!(a.businesses, b.businesses, "Tag {}", a.day);
    }
}

/// Issue #100, Punkt 4: `restkunden_max_min` löst auf die Minute auf. Nach
/// einem Ladenschluss wird jede Minute gehalten, bis die Einheit leer ist,
/// auch ohne die Erwartung „Ladenschluss“; der gemessene Rest ist die Minute,
/// in der sie leer war.
#[test]
fn rest_after_closing_is_measured_by_the_minute() {
    let registry = registry();
    let (mut sim, _) = build_world(&config(1, Vec::new()), &registry).unwrap();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let (account, _, closes) = sim
        .business_closings(0)
        .into_iter()
        .filter(|(_, _, closes)| *closes > sim.now())
        .min_by_key(|(_, _, closes)| *closes)
        .expect("ein Ladenschluss am Nachmittag");
    let retiree = first_retiree(&registry);
    let unit = {
        let catalog = sim.world().resource::<BusinessCatalog>();
        *catalog.0[&account].sales.keys().next().unwrap()
    };
    sim.run_until(SimTime::from_ticks(closes.ticks() - 1), true);
    // Er steht bis gut vier Minuten nach dem Schluss im Laden.
    let minute = SimTime::TICKS_PER_MINUTE;
    let mut watch = ClosingWatch::new(&[]);
    let target = closes + 10 * minute;
    let stops = watch.plan(&sim, target);
    let mut expected: Vec<SimTime> = (0..10).map(|m| closes + 1 + m * minute).collect();
    expected.push(target);
    assert_eq!(stops, expected);
    let home = sim.world().resource::<AgentIndex>().0[&retiree];
    let home = sim.world().get::<city_sim::Location>(home).unwrap().place;
    for stop in stops {
        sim.run_until(stop, true);
        let place = if stop < closes + 4 * minute {
            unit
        } else {
            home
        };
        assert!(sim.park_agent_for_test(retiree, place, target + minute));
        watch.observe(&sim, &|id| id.to_string(), &mut Vec::new());
    }
    assert_eq!(watch.rest_max[&0][&account_key(&account)], 4);
}

/// Was im Pfandautomaten liegt, ist im Report kein Bestand (Issue #79).
#[test]
fn stock_leaves_out_the_deposit_machine() {
    let registry = registry();
    let config = config(1, Vec::new());
    let plain = run(&config, &registry).unwrap();
    let kiosk = AccountId::business("mini", "kiosk");
    let machine = city_sim::object_id("mini", "kiosk_deposit_machine");
    let mut item = None;
    let filled = run_with_hook(&config, &registry, |sim| {
        // Nach Ladenschluss leert keine Lieferung mehr.
        if item.is_none() && sim.now() >= SimTime::at(0, 23, 30) {
            item = Some(sim.inject_unbalanced_item("snack", 7, kiosk.clone(), machine));
        }
        if let Some(item) = item {
            let items = sim.world().resource::<Items>();
            assert_eq!(items.get(item).unwrap().qty, 7);
        }
    })
    .unwrap();
    assert!(item.is_some());
    let stock = |report: &Report| report.days[0].businesses["mini/kiosk"].stock.clone();
    assert_eq!(stock(&filled), stock(&plain));
}

/// Entwurf 9: Betriebs-Kennzahlen je Tag aus den Zählern und dem Bestand;
/// in der CSV nur für Betriebe (ohne Betriebstypen gibt es keine).
#[test]
fn business_metrics_per_day() {
    let shops = registry();
    let report = run(&config(1, Vec::new()), &shops).unwrap();
    let day = &report.days[0];
    let kiosk = &day.businesses["mini/kiosk"];
    let bakery = &day.businesses["mini/bakery"];
    // Jede Ware des Sortiments hat einen Bestand; geliefert nur, was
    // geliefert wird, gebacken nur, was gebacken wird.
    // `groceries` seit Issue #52, Ware mit Pfand seit #79 im Kiosk-Sortiment.
    assert_eq!(
        kiosk.stock.keys().collect::<Vec<_>>(),
        vec![
            "beer",
            "beer_crate_empty",
            "groceries",
            "lemonade",
            "snack",
            "spare_parts",
            "tools",
            "water"
        ]
    );
    assert_eq!(
        kiosk.delivered.keys().collect::<Vec<_>>(),
        vec![
            "beer",
            "beer_crate_empty",
            "groceries",
            "lemonade",
            "snack",
            "spare_parts",
            "tools",
            "water"
        ]
    );
    assert!(kiosk.produced.is_empty());
    assert_eq!(
        bakery.produced.keys().collect::<Vec<_>>(),
        vec!["bread", "breakfast"]
    );
    assert!(bakery.delivered.is_empty());
    // Montag: beide offen, nicht „heute geschlossen“.
    assert!(kiosk.open_minutes > 0 && bakery.open_minutes > 0, "{day:?}");
    assert!(!kiosk.closed_today && !bakery.closed_today);
    // Wareneinkauf des Kiosks = gelieferte Stück × Einkaufspreis.
    let cost: Money = kiosk
        .delivered
        .iter()
        .map(|(good, &n)| Money(shops.goods[good].purchase_price.cents() * n as i64))
        .sum();
    assert_eq!(kiosk.purchase_cost, cost);
    // Bestand am Tagesende = Startbestand (Ziel 20) + Lieferung − Verkauf −
    // Laufkundschaft (23:00).
    let sold = day
        .goods
        .purchases
        .get("mini/kiosk/snack")
        .copied()
        .unwrap_or(0);
    assert!(kiosk.sold_out_minutes["snack"] == 0, "{kiosk:?}");
    assert_eq!(
        kiosk.stock["snack"] + sold + kiosk.walk_in_units["snack"],
        20 + kiosk.delivered["snack"],
        "verkauft {sold}"
    );
    let csv = report.to_csv();
    assert!(csv.contains("1,geoeffnet_min,mini/kiosk,"), "{csv}");
    assert!(csv.contains("1,bestand_stueck,mini/bakery/bread,"));
    assert!(csv.contains("1,restkunden_max_min,mini/kiosk,"));

    // Ohne Betriebstypen: keine Betriebszeilen.
    let mini = run(&config(1, Vec::new()), &registry_without_businesses()).unwrap();
    assert!(mini.days[0].businesses.is_empty());
    let csv = mini.to_csv();
    for metric in [
        "laufkundschaft_cent",
        "wareneinkauf_cent",
        "bestand_stueck",
        "geoeffnet_min",
        "heute_geschlossen",
        "restkunden_max_min",
    ] {
        assert!(!csv.contains(&format!(",{metric},")), "{metric}");
    }
}

/// Entwurf 6.2, 9: Ohne Bäcker hat die Bäckerei keine Kundenfenster und ist
/// an jedem Öffnungstag „heute geschlossen“; der Kiosk mit Personal nicht.
/// Gelesen am Tagesende aus dem Öffnungsplan desselben Tages.
#[test]
fn closed_today_without_staff_in_metrics() {
    let mut shops = registry();
    shops
        .replace_household_role("mini", "baker", "unemployed")
        .unwrap();
    let report = run(&config(2, Vec::new()), &shops).unwrap();
    for day in &report.days {
        let bakery = &day.businesses["mini/bakery"];
        let kiosk = &day.businesses["mini/kiosk"];
        assert!(bakery.closed_today, "Tag {}: {bakery:?}", day.day);
        assert_eq!(bakery.open_minutes, 0, "Tag {}", day.day);
        assert!(!kiosk.closed_today, "Tag {}: {kiosk:?}", day.day);
        assert!(kiosk.open_minutes > 0, "Tag {}", day.day);
    }
    let csv = report.to_csv();
    for day in 1..=2 {
        assert!(csv.contains(&format!("{day},heute_geschlossen,mini/bakery,1\n")));
        assert!(csv.contains(&format!("{day},heute_geschlossen,mini/kiosk,0\n")));
    }
}

// ---------------------------------------------------------------------------
// Haushalte (Issue #52)
// ---------------------------------------------------------------------------

/// Entwurf 10: In `mini` gibt es seit Commit 7 nur die Haushaltsaufgabe
/// `groceries`; doppelt, Tafel, Bezieher und Notunterkunft bleiben 0 bzw.
/// leer. Bezieher, Vorrat je Haushalt und Notunterkunft stehen immer im
/// CSV, Aufgaben- und Tafelzeilen nur mit Werten.
#[test]
fn household_metrics_in_csv() {
    let registry = registry();
    // Vier Tage: Seit #105 (1A) entsteht bei Seed 1 die erste Aufgabe erst
    // am Donnerstag (vorher werktags in `b_flat_3`/`b_flat_6`).
    let report = run(&config(4, Vec::new()), &registry).unwrap();
    let csv = report.to_csv();
    for (index, day) in report.days.iter().enumerate() {
        let h = &day.household;
        let d = index + 1;
        for (metric, per_kind) in [
            ("aufgaben_verteilt", &h.chores_assigned),
            ("aufgaben_offen", &h.chores_opened),
            ("aufgaben_erledigt", &h.chores_done),
            ("aufgaben_neu_verteilt", &h.chores_reassigned),
            ("aufgaben_verfallen", &h.chores_expired),
        ] {
            for (kind, n) in per_kind {
                assert_eq!(kind, "groceries", "{metric}");
                assert!(
                    csv.contains(&format!("\n{d},{metric},{kind},{n}\n")),
                    "Tag {d}: {metric}"
                );
            }
        }
        assert!(h.chores_duplicate.is_empty());
        assert!(h.food_bank_portions.is_empty());
    }
    assert!(report.days.iter().any(|day| {
        !day.household.chores_assigned.is_empty() || !day.household.chores_opened.is_empty()
    }));
    let h = &report.days[0].household;
    assert_eq!((h.benefit_recipients, h.shelter_with_home), (0, 0));
    let flats: BTreeSet<String> = registry
        .district("mini")
        .unwrap()
        .buildings
        .iter()
        .flat_map(|b| &b.units)
        .filter(|u| matches!(u.occupancy, Some(city_content::Occupancy::Household { .. })))
        .map(|u| format!("mini/{}", u.id))
        .collect();
    assert_eq!(h.pantry.keys().cloned().collect::<BTreeSet<_>>(), flats);
    assert!(h.pantry.values().sum::<u64>() > 0, "Startvorrat");
    assert!(csv.contains("\n1,sozialleistung_bezieher,,0\n"), "{csv}");
    assert!(csv.contains("\n1,notunterkunft_mit_wohnung,,0\n"));
    for (flat, n) in &h.pantry {
        assert!(csv.contains(&format!("\n1,vorrat,{flat},{n}\n")));
    }
    for metric in ["aufgaben_doppelt", "tafel_ausgaben"] {
        assert!(!csv.contains(&format!(",{metric},")), "{metric}");
    }
}

/// Entwurf 10, 14.2: Verbrauch nach Quelle ist je Quelle die Summe des
/// Tagesverbrauchs der Waren mit dem Tag der Quelle. Seit Commit 7 kocht
/// `mini` mit Zutaten (Tag `ingredient`) und isst Gekauftes (Tag `food`);
/// eine Tafel gibt es noch nicht.
#[test]
fn consumed_by_source_matches_counters() {
    let registry = registry();
    let report = run(&config(2, Vec::new()), &registry).unwrap();
    let cooked: u64 = report
        .days
        .iter()
        .map(|d| {
            d.household
                .consumed_by_source
                .get("gekocht")
                .copied()
                .unwrap_or(0)
        })
        .sum();
    assert!(cooked > 0, "mit Startvorrat wird gekocht");
    for d in &report.days {
        let tagged = |tag: &str| -> u64 {
            d.goods
                .consumed
                .iter()
                .filter(|(good, _)| registry.goods[*good].tags.iter().any(|t| t == tag))
                .map(|(_, n)| n)
                .sum()
        };
        assert!(tagged("food") > 0, "Tag {}: {:?}", d.day, d.goods.consumed);
        let source = |s: &str| d.household.consumed_by_source.get(s).copied().unwrap_or(0);
        assert_eq!(source("gekauft"), tagged("food"), "Tag {}", d.day);
        assert_eq!(source("gekocht"), tagged("ingredient"), "Tag {}", d.day);
        assert_eq!(source("tafel"), 0);
        let csv = report.to_csv();
        assert!(csv.contains(&format!(
            "\n{},verbrauch_quelle,gekauft,{}\n",
            d.day,
            source("gekauft")
        )));
    }
}

/// Entwurf 10: Tagesdifferenzen der Aufgabenzähler je Art (verfallen über
/// alle Gründe) und Tafel-Portionen je Haushalt, nur Einträge > 0; ein
/// Haushalt ohne Schlüssel (nicht vom Start) erscheint mit roher ID.
#[test]
fn household_metrics_are_daily_differences() {
    use city_sim::household::ExpireReason;
    let a = HouseholdId::new(11);
    let b = HouseholdId::new(12);
    let keys = BTreeMap::from([(a, "mini/a_flat_1".to_owned())]);
    let mut before = ChoreCounters::default();
    before.assigned.insert(HouseholdKind::Groceries, 1);
    before.done.insert(HouseholdKind::Groceries, 4);
    before.food_bank_portions.insert(a, 2);
    let mut after = before.clone();
    after.assigned.insert(HouseholdKind::Groceries, 3);
    after.assigned.insert(HouseholdKind::FoodBank, 1);
    after
        .expired
        .insert((HouseholdKind::Groceries, ExpireReason::NoOneAvailable), 1);
    after
        .expired
        .insert((HouseholdKind::Groceries, ExpireReason::CannotAfford), 2);
    after.food_bank_portions.insert(a, 6);
    after.food_bank_portions.insert(b, 1);
    let m = chore_metrics(&before, &after, &keys);
    assert_eq!(
        m.chores_assigned,
        BTreeMap::from([("food_bank".to_owned(), 1), ("groceries".to_owned(), 2)])
    );
    assert_eq!(
        m.chores_expired,
        BTreeMap::from([("groceries".to_owned(), 3)])
    );
    assert!(m.chores_done.is_empty() && m.chores_opened.is_empty());
    assert_eq!(
        m.food_bank_portions,
        BTreeMap::from([
            ("household#12".to_owned(), 1),
            ("mini/a_flat_1".to_owned(), 4)
        ])
    );
}

/// Entwurf 10: `notunterkunft_mit_wohnung` zählt den Beginn eines Tasks an
/// einem Objekt der Notunterkunft nur bei Bewohnern mit Wohnung.
#[test]
fn shelter_with_home_counts_housed_starts_only() {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let shelter = shelter_places(&registry, &["mini".to_owned()]);
    let layout = registry.district_layout("mini").unwrap();
    assert_eq!(
        shelter,
        BTreeSet::from(["shelter_dorm", "shelter_bath"].map(|k| layout.place_id(k).unwrap()))
    );
    let housed = *sim
        .world()
        .resource::<Households>()
        .0
        .values()
        .next()
        .unwrap()
        .members
        .first()
        .unwrap();
    let ev = |agent: AgentId, object: &str, kind: TaskEventKind| TaskEvent {
        at: SimTime::at(0, 22, 0),
        agent,
        task_id: "bed.sleep".into(),
        step: 0,
        object_id: Some(city_sim::object_id("mini", object)),
        interaction_id: Some("bed.sleep".into()),
        kind,
    };
    let started = TaskEventKind::Started { route_ticks: 0 };
    assert!(uses_shelter_with_home(
        &sim,
        &shelter,
        &ev(housed, "shelter_bed_1", started.clone())
    ));
    // Andere Ereignisse, Betten außerhalb, Agenten ohne Wohnung zählen nicht.
    assert!(!uses_shelter_with_home(
        &sim,
        &shelter,
        &ev(housed, "shelter_bed_1", TaskEventKind::Finished)
    ));
    let own_bed = layout
        .placed_objects()
        .iter()
        .find(|o| o.object_type == "bed" && !o.key.starts_with("shelter"))
        .unwrap();
    assert!(!uses_shelter_with_home(
        &sim,
        &shelter,
        &ev(housed, &own_bed.key, started.clone())
    ));
    sim.spawn_agent(AgentId(7));
    assert!(!uses_shelter_with_home(
        &sim,
        &shelter,
        &ev(AgentId(7), "shelter_bed_1", started)
    ));
}

/// Entwurf 8.1, 10: Die Bezieher stehen am Tag des Zahltags (Tag 8 im
/// Report, Montag 08:00 der zweiten Woche) und gleich `BenefitStats` dieses
/// Tages; an den Tagen davor 0.
#[test]
fn benefit_recipients_on_payday() {
    let registry = registry();
    let mut on_payday = 0;
    let report = run_with_hook(&config(8, Vec::new()), &registry, |sim| {
        on_payday = sim.world().resource::<BenefitStats>().count_on(7);
    })
    .unwrap();
    assert!(on_payday > 0);
    for d in &report.days[..7] {
        assert_eq!(d.household.benefit_recipients, 0, "Tag {}", d.day);
    }
    assert_eq!(
        report.days[7].household.benefit_recipients as usize,
        on_payday
    );
    assert!(
        report
            .to_csv()
            .contains(&format!("\n8,sozialleistung_bezieher,,{on_payday}\n"))
    );
}

/// Seeds aus der Umgebungsvariable `var` (`1-36` oder `1,2,3`), sonst 1–3.
fn probe_seeds(var: &str) -> Vec<u64> {
    let Ok(text) = std::env::var(var) else {
        return vec![1, 2, 3];
    };
    if let Some((a, b)) = text.split_once('-') {
        (a.trim().parse().unwrap()..=b.trim().parse().unwrap()).collect()
    } else {
        text.split(',').map(|s| s.trim().parse().unwrap()).collect()
    }
}

/// Mahlzeiten (Task-IDs bzw. Interaktionen) für die Sonde #105.
const P105_MEALS: [&str; 6] = [
    "bakery.breakfast",
    "kiosk.snack",
    "food.cook",
    "food.eat_now",
    "food.eat",
    "staff.meal",
];
const P105_SLEEP: &str = "bed.sleep";
const P105_SHIFT: &str = "work.commuter_shift";
/// Schwelle des Weckreizes von `bed.sleep` (`interactions.ron`, `wake_below`).
const P105_WAKE: f32 = 15.0;
/// Letzter Einlass des Kiosks (Mo–Sa 08:00–18:00, 15 min vorher).
const P105_LAST_ENTRY_MIN: u64 = 17 * 60 + 45;

/// Strähne eines Bedürfnisses unter einer Schwelle (Sonde #105, c).
#[derive(Clone, Copy)]
struct Streak105 {
    start: SimTime,
    minutes: u64,
    /// Davon im Arbeitsblock des Tagesplans.
    in_work: u64,
    /// Davon untätig (kein Task).
    idle: u64,
    pantry_start: u32,
    kiosk_open_start: bool,
    min: f32,
}

/// Feierabend eines Pendlers aus `b_flat_3`/`b_flat_6` (Sonde #105, P7):
/// Ende der Schicht, Vorrat und Hunger danach, erstes Ergebnis bis zum
/// letzten Einlass.
struct Evening105 {
    shift_end: SimTime,
    pantry: Option<u32>,
    hunger: f32,
    energy: f32,
    outcome: Option<String>,
}

/// Morgen eines Pendlers (Sonde #105, P6).
#[derive(Default)]
struct Morning105 {
    meal: Option<String>,
    bakery_candidate: bool,
    departed: bool,
}

fn hhmm(t: SimTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

fn is_workday(t: SimTime) -> bool {
    !matches!(t.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// Bedürfniswert aus den Teilscores der protokollierten Kandidaten.
fn logged_need(d: &city_sim::Decision, need: &str) -> f32 {
    d.candidates
        .iter()
        .flat_map(|c| &c.need_terms)
        .find(|t| t.need == need)
        .map_or(f32::NAN, |t| t.value)
}

/// Sonde zu Issue #105 (Entwurf `d105`, Abschnitt 4.5, Commit 0): misst auf
/// dem Stand vor der Änderung die Kette der Hungerfalle in Haushalten, in
/// denen alle arbeiten (`b_flat_3`, `b_flat_6`). Ausgabe sind
/// maschinenlesbare Zeilen `R105 <Art> <Seed> …` (zum Zusammenfassen über
/// mehrere Läufe) und eine Kurzfassung:
/// - (a) `EMPTY`: Haushalt mit Vorrat 0 am Tagesende; `SUNDAY`: Vorrat
///   Sonntag 08:00;
/// - (b) `CHORE`: angelegt, jeder weitere Stand (Zuständige, Frist,
///   Ausschluss), erledigt (Menge ≈ Vorratssprung), verfallen
///   (Grund; `verdeckt`, wenn eine aktive Aufgabe ohne sichtbaren Verfall
///   ersetzt wurde), je Haushalt, Tag und Herkunft; `CHORECHECK` gleicht
///   mit den globalen Zählern ab;
/// - (c) `EPI`: Strähnen Hunger < 5 über 240 min und Energie < 10 über
///   120 min (5-Minuten-Raster), mit Minuten im Arbeitsblock, untätig,
///   Vorrat und Kiosk beim Beginn;
/// - (d) `IDLE` (P1, Rekonstruktion): untätig mit Hunger (bzw. Durst, Blase)
///   ≤ 15, nach Essens-Kandidat der letzten Entscheidung (keiner, in der
///   Auswahl, außerhalb), Vorrat 0 und Kiosk offen. Ob ein Bett frei war,
///   prüft die Sonde nicht;
/// - (e) `ONETICK` (P4): Schlafbeginn mit Ende im nächsten Tick;
/// - (f) `SLOTTAKEN` für den Einkauf; `SATDEC`: Entscheidungen der
///   Mitglieder von `b_flat_3`/`b_flat_6` samstags 07:00–17:45 außerhalb
///   des Arbeitsblocks mit Score
///   und Anteil des Einkaufs, ob der Imbiss Kandidat ist, und dem Andrang
///   (Bewohner, deren laufender Schritt beim Abholen in den Kiosk führt);
///   Ausverkauf steht im Report;
/// - (g) `MEAL` (P3): beendete Mahlzeiten je Haushalt, Wochentag und Task;
/// - (i) `DEPART` (P6): Hunger beim Aufbruch zur Pendelschicht (beim
///   Abholen danach; die Schicht hält ihn), Mahlzeit seit 04:00,
///   `bakery.breakfast` unter den protokollierten Kandidaten seit 04:00;
/// - (j) `P7DEC`, `EVENING`, `SLEEP` (P7): Entscheidungen der Pendler aus
///   `b_flat_3`/`b_flat_6` an Werktagen 16:00–17:45, das erste Ergebnis
///   nach Schichtende bis zum letzten Einlass (17:45) und Schlafbeginne
///   vor 17:45 mit Ende und geschätztem Hunger-Weckreiz;
/// - `EVE18` (P5): Pendler mit Vorrat des Haushalts um 18:00 an Werktagen;
/// - `HASH`: Zustands-Hash am Tagesende (gleich dem Report, sonst misst die
///   Sonde einen anderen Lauf).
///
/// Mit `PROBE105_TRACE=<agent>:<von>-<bis>` (Tage ab 1) kommt für diesen
/// Bewohner eine stündliche Tabelle und jede Kandidatentabelle dazu. Das
/// Protokoll wird alle 5 Minuten abgeholt; Überläufe werden gezählt
/// (`OVERFLOW`). Die Sonde misst nur und scheitert nicht. Läuft nur auf
/// Wunsch (Szenario `PROBE105_SCENARIO`, Standard `mini_7_tage.ron`; Tage
/// `PROBE105_DAYS`; Seeds `PROBE105_SEEDS`, Standard 1–3):
///   cargo test -p city_headless --release -- --ignored probe_hunger_trap_105 --nocapture
#[test]
#[ignore = "Sonde, Ergebnis in Notiz 0032"]
fn probe_hunger_trap_105() {
    use city_sim::household::{ChoreStatus, TaskOrigin};
    let file = std::env::var("PROBE105_SCENARIO").unwrap_or_else(|_| "mini_7_tage.ron".into());
    let (mut config, registry) = scenario(&file);
    if let Ok(days) = std::env::var("PROBE105_DAYS") {
        config.days = days.parse().unwrap();
    }
    let trace: Option<(u32, u64, u64)> = std::env::var("PROBE105_TRACE").ok().map(|t| {
        let (agent, days) = t.split_once(':').unwrap();
        let (from, to) = days.split_once('-').unwrap();
        (
            agent.parse().unwrap(),
            from.parse().unwrap(),
            to.parse().unwrap(),
        )
    });
    let minute = SimTime::TICKS_PER_MINUTE;
    let sleep_gain = registry
        .interactions
        .get(P105_SLEEP)
        .map(city_sim::objects::over_time_gains)
        .and_then(|g| g.get("hunger").copied())
        .unwrap_or(0.0);
    for seed in probe_seeds("PROBE105_SEEDS") {
        let mut sim = SimWorld::new(seed, &registry);
        for district in &config.districts {
            sim.populate_district(&registry, district).unwrap();
        }
        sim.set_decision_logging(true);
        let agents: Vec<_> = sim
            .world()
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .collect();
        let roles: BTreeMap<AgentId, String> = agents
            .iter()
            .filter_map(|&(id, e)| Some((id, sim.world().get::<Role>(e)?.role_id.clone())))
            .collect();
        let role = |id: AgentId| roles.get(&id).map_or("-", String::as_str);
        // Haushalte: Schlüssel, Ziel (`b_flat_3`/`b_flat_6`), Kiosk.
        let mut hh_of: BTreeMap<AgentId, HouseholdId> = BTreeMap::new();
        let mut hh_key: BTreeMap<HouseholdId, String> = BTreeMap::new();
        let mut hh_target: BTreeMap<HouseholdId, bool> = BTreeMap::new();
        let mut kiosk_of: BTreeMap<HouseholdId, PlaceId> = BTreeMap::new();
        for hh in sim.world().resource::<Households>().0.values() {
            for &m in &hh.members {
                hh_of.insert(m, hh.id);
            }
            let key = format!("{}/{}", hh.district, hh.unit);
            println!(
                "R105 HH {seed} {key} {} {}",
                hh.members.len(),
                hh.members
                    .iter()
                    .map(|&m| format!("{m}={}", role(m)))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            hh_key.insert(hh.id, key);
            hh_target.insert(hh.id, matches!(hh.unit.as_str(), "b_flat_3" | "b_flat_6"));
            let places = sim.world().resource::<PlaceIndex>();
            if let Some(&k) = places
                .places_of_kind(hh.home.unwrap(), &["kiosk".to_owned()])
                .first()
            {
                kiosk_of.insert(hh.id, k);
            }
        }
        let key_of = |id: AgentId| {
            hh_of
                .get(&id)
                .and_then(|h| hh_key.get(h))
                .map_or("-", String::as_str)
        };
        let target_of = |id: AgentId| {
            hh_of
                .get(&id)
                .is_some_and(|h| hh_target.get(h).copied().unwrap_or(false))
        };
        let kiosk_open = |sim: &SimWorld, hh: Option<&HouseholdId>, at: SimTime| {
            let Some(kiosk) = hh.and_then(|h| kiosk_of.get(h)) else {
                return false;
            };
            sim.world()
                .resource::<city_sim::CustomerHoursView>()
                .0
                .admits(*kiosk, at, None, city_content::AccessPurpose::Activity)
                == Some(true)
        };
        let traced = |id: AgentId, at: SimTime| {
            trace
                .is_some_and(|(a, from, to)| id.raw() == a && at.day() + 1 >= from && at.day() < to)
        };
        let mut pantry: BTreeMap<HouseholdId, u32> = BTreeMap::new();
        let mut seen: BTreeMap<AgentId, SimTime> = BTreeMap::new();
        let mut overflows = 0u64;
        let mut event_overflows = 0u64;
        let mut decisions = 0u64;
        // Letzte Entscheidung: Essens-Kandidat (0 keiner, 1 in der Auswahl,
        // 2 nur außerhalb).
        let mut last_food: BTreeMap<AgentId, u8> = BTreeMap::new();
        let mut streaks: BTreeMap<(AgentId, &str), Streak105> = BTreeMap::new();
        let mut idle: BTreeMap<(String, u8, bool, bool, bool), u64> = BTreeMap::new();
        let mut mornings: BTreeMap<(AgentId, u64), Morning105> = BTreeMap::new();
        let mut evenings: BTreeMap<(AgentId, u64), Evening105> = BTreeMap::new();
        // Schlafbeginne (P4, P7), beim nächsten Abholen ausgewertet.
        let mut sleep_starts: Vec<(AgentId, SimTime, SimTime)> = Vec::new();
        // Aufbrüche zur Pendelschicht (P6): Zeile ohne Hunger.
        let mut departures: Vec<(AgentId, String, String)> = Vec::new();
        let mut meals: BTreeMap<(String, Weekday, String), u64> = BTreeMap::new();
        // Haushaltsaufgaben: (Art, Herkunft, angelegt) → zuletzt gesehener
        // Stand und ob er schon gemeldet ist.
        type ChoreKey = (city_content::HouseholdKind, TaskOrigin, SimTime);
        let mut chore_prev: BTreeMap<HouseholdId, (ChoreKey, ChoreStatus)> = BTreeMap::new();
        let mut detected_expired = 0u64;
        let mut detected_done = 0u64;
        let counters_before = sim.world().resource::<HouseholdChores>().counters.clone();
        let mut trace_rows = String::new();
        let end = SimTime::at(config.days, 0, 0);
        while sim.now() < end {
            sim.run_until(sim.now() + 5 * minute, true);
            let now = sim.now();
            let day = now.day();
            // Vorrat aller Haushalte zu diesem Zeitpunkt.
            let pantry_before = std::mem::take(&mut pantry);
            for &hh in hh_key.keys() {
                pantry.insert(hh, pantry_stock(sim.world(), hh));
            }
            let pantry_of = |id: AgentId| {
                hh_of
                    .get(&id)
                    .and_then(|h| pantry.get(h))
                    .copied()
                    .unwrap_or(0)
            };
            // Entscheidungen.
            for &(id, e) in &agents {
                let log = sim.decision_log(e).unwrap();
                let since = seen.get(&id).copied();
                if let (Some(since), Some(first)) = (since, log.entries.front())
                    && first.at > since
                    && log.entries.len() == city_sim::ai::LOG_CAPACITY
                {
                    overflows += 1;
                }
                for d in log
                    .entries
                    .iter()
                    .filter(|d| since.is_none_or(|s| d.at > s))
                {
                    seen.insert(id, d.at);
                    decisions += 1;
                    let shares = d.selection_shares();
                    let food: Vec<usize> = (0..d.candidates.len())
                        .filter(|&i| {
                            d.candidates[i]
                                .need_terms
                                .iter()
                                .any(|t| t.need == "hunger" && t.gain > 0.0)
                                && d.candidates[i].total > 0.0
                        })
                        .collect();
                    let food_class = if food.is_empty() {
                        0
                    } else if food.iter().any(|&i| shares[i] > 0.0) {
                        1
                    } else {
                        2
                    };
                    last_food.insert(id, food_class);
                    let chosen = d
                        .chosen_candidate()
                        .filter(|_| began(&d.outcome))
                        .map(|c| c.task_id.as_str());
                    if d.outcome == city_sim::DecisionOutcome::SlotTaken
                        && let Some(c) = d.chosen_candidate()
                        && c.task_id.starts_with("household.")
                    {
                        println!(
                            "R105 SLOTTAKEN {seed} {} {:?} {} {} {}",
                            d.at.day() + 1,
                            d.at.weekday(),
                            hhmm(d.at),
                            key_of(id),
                            c.task_id
                        );
                    }
                    if traced(id, d.at) {
                        trace_rows += &candidate_table(&sim, d);
                    }
                    // P2: Samstag der Zielhaushalte, Einkauf unter den Kandidaten.
                    if target_of(id)
                        && d.at.weekday() == Weekday::Saturday
                        && (7 * 60..P105_LAST_ENTRY_MIN).contains(&(d.at.tick_of_day() / minute))
                        && d.block.is_none_or(|b| b.0 != BlockKind::Work)
                    {
                        let groceries = d
                            .candidates
                            .iter()
                            .zip(&shares)
                            .find(|(c, _)| c.task_id == "household.groceries")
                            .map_or("-".to_owned(), |(c, s)| format!("{:.2}/{:.2}", c.total, s));
                        // Andrang: Bewohner, deren laufender Schritt jetzt
                        // (beim Abholen) in den Kiosk führt.
                        let kiosk = hh_of.get(&id).and_then(|h| kiosk_of.get(h));
                        let crowd = agents
                            .iter()
                            .filter(|&&(_, e)| {
                                sim.world()
                                    .get::<CurrentTask>(e)
                                    .is_some_and(|t| Some(&t.place) == kiosk)
                            })
                            .count();
                        let snack = d.candidates.iter().any(|c| c.task_id == "kiosk.snack");
                        println!(
                            "R105 SATDEC {seed} {} {id} {} {} {} {:?} {} {groceries} {snack} {crowd} {}",
                            d.at.day() + 1,
                            role(id),
                            key_of(id),
                            hhmm(d.at),
                            d.block.map(|b| b.0),
                            chosen.unwrap_or("-"),
                            d.candidates.len(),
                        );
                    }
                    if role(id) != "commuter" || !is_workday(d.at) {
                        continue;
                    }
                    // P6: Morgen bis zum Aufbruch.
                    let minute_of_day = d.at.tick_of_day() / minute;
                    if minute_of_day >= 4 * 60 {
                        let m = mornings.entry((id, d.at.day())).or_default();
                        if !m.departed {
                            m.bakery_candidate |=
                                d.candidates.iter().any(|c| c.task_id == "bakery.breakfast");
                            if chosen == Some(P105_SHIFT) {
                                m.departed = true;
                                // Hunger erst nach dem Abholen: Die Kandidaten
                                // der Schicht tragen keinen Hunger-Term.
                                departures.push((
                                    id,
                                    format!(
                                        "{} {:?} {id} {} {} {}",
                                        d.at.day() + 1,
                                        d.at.weekday(),
                                        key_of(id),
                                        target_of(id),
                                        hhmm(d.at),
                                    ),
                                    format!(
                                        "{} {} {}",
                                        m.meal.as_deref().unwrap_or("-"),
                                        m.bakery_candidate,
                                        pantry_of(id),
                                    ),
                                ));
                            }
                        }
                    }
                    // P7: Entscheidungen 16:00–17:45.
                    if target_of(id) && (16 * 60..P105_LAST_ENTRY_MIN).contains(&minute_of_day) {
                        let in_pool = |task: &str| {
                            d.candidates
                                .iter()
                                .zip(&shares)
                                .any(|(c, &s)| c.task_id == task && s > 0.0)
                        };
                        println!(
                            "R105 P7DEC {seed} {} {:?} {id} {} {} {} {:.1} {:.1} {} {} {} {} {:?}",
                            d.at.day() + 1,
                            d.at.weekday(),
                            key_of(id),
                            hhmm(d.at),
                            pantry_of(id),
                            logged_need(d, "hunger"),
                            logged_need(d, "energy"),
                            chosen.unwrap_or("-"),
                            in_pool("kiosk.snack"),
                            in_pool(P105_SLEEP),
                            in_pool("household.groceries"),
                            d.outcome,
                        );
                    }
                }
            }
            for (id, head, tail) in std::mem::take(&mut departures) {
                let e = sim.world().resource::<AgentIndex>().0[&id];
                let hunger = sim
                    .needs_now(e)
                    .and_then(|n| n.values.get("hunger").copied())
                    .unwrap_or(f32::NAN);
                println!("R105 DEPART {seed} {head} {hunger:.1} {tail}");
            }
            // Task-Ereignisse des Abschnitts.
            let events = sim.drain_task_events();
            if events.len() >= city_sim::execution::TASK_EVENT_CAPACITY {
                event_overflows += 1;
            }
            for ev in events {
                let task = ev.task_id.as_str();
                match &ev.kind {
                    TaskEventKind::Finished if P105_MEALS.contains(&task) => {
                        *meals
                            .entry((
                                key_of(ev.agent).to_owned(),
                                ev.at.weekday(),
                                task.to_owned(),
                            ))
                            .or_default() += 1;
                        if let Some(m) = mornings.get_mut(&(ev.agent, ev.at.day()))
                            && !m.departed
                            && ev.at.tick_of_day() >= 4 * 60 * minute
                        {
                            m.meal.get_or_insert_with(|| task.to_owned());
                        } else if role(ev.agent) == "commuter"
                            && is_workday(ev.at)
                            && ev.at.tick_of_day() >= 4 * 60 * minute
                        {
                            mornings
                                .entry((ev.agent, ev.at.day()))
                                .or_default()
                                .meal
                                .get_or_insert_with(|| task.to_owned());
                        }
                    }
                    TaskEventKind::Finished if task == P105_SHIFT && target_of(ev.agent) => {
                        evenings.insert(
                            (ev.agent, ev.at.day()),
                            Evening105 {
                                shift_end: ev.at,
                                pantry: None,
                                hunger: f32::NAN,
                                energy: f32::NAN,
                                outcome: None,
                            },
                        );
                    }
                    TaskEventKind::Started { .. } => {
                        if let Some(eve) = evenings.get_mut(&(ev.agent, ev.at.day()))
                            && eve.outcome.is_none()
                            && ev.at.tick_of_day() < P105_LAST_ENTRY_MIN * minute
                            && (P105_MEALS.contains(&task) || task.starts_with("household."))
                        {
                            eve.outcome = Some(format!("{task}@{}", hhmm(ev.at)));
                        }
                    }
                    TaskEventKind::Arrived { ends_at } if task == P105_SLEEP => {
                        sleep_starts.push((ev.agent, ev.at, *ends_at));
                        if let Some(eve) = evenings.get_mut(&(ev.agent, ev.at.day()))
                            && eve.outcome.is_none()
                            && ev.at.tick_of_day() < P105_LAST_ENTRY_MIN * minute
                        {
                            eve.outcome = Some(format!("{P105_SLEEP}@{}", hhmm(ev.at)));
                        }
                    }
                    _ => {}
                }
            }
            // Schlafbeginne auswerten: Ende im nächsten Tick (P4); Pendler
            // der Zielhaushalte vor 17:45 (P7) mit geschätztem Weckreiz.
            for (id, at, ends_at) in std::mem::take(&mut sleep_starts) {
                let e = sim.world().resource::<AgentIndex>().0[&id];
                let hunger = sim
                    .needs_now(e)
                    .and_then(|n| n.values.get("hunger").copied())
                    .unwrap_or(f32::NAN);
                if ends_at <= at + 1 {
                    println!(
                        "R105 ONETICK {seed} {} {} {id} {} {} {:.1} {}",
                        at.day() + 1,
                        hhmm(at),
                        role(id),
                        key_of(id),
                        hunger,
                        pantry_of(id)
                    );
                }
                if target_of(id)
                    && role(id) == "commuter"
                    && is_workday(at)
                    && at.tick_of_day() < P105_LAST_ENTRY_MIN * minute
                {
                    // Hunger beim Einschlafen: Wert jetzt, zurückgerechnet
                    // mit dem Netto-Abbau im Schlaf (solange er schläft).
                    let rate = city_sim::needs::agent_rates(sim.world(), e)
                        .0
                        .get("hunger")
                        .copied()
                        .unwrap_or(0.0);
                    let net = rate - sleep_gain;
                    let sleeping = sim
                        .world()
                        .get::<city_sim::objects::ActiveInteraction>(e)
                        .is_some_and(|a| a.interaction_id == P105_SLEEP);
                    let elapsed_h =
                        (now.ticks() - at.ticks()) as f32 / SimTime::TICKS_PER_HOUR as f32;
                    let at_start = if sleeping {
                        hunger + net * elapsed_h
                    } else {
                        f32::NAN
                    };
                    let wake = (at_start > P105_WAKE && net > 0.0).then(|| {
                        at + ((at_start - P105_WAKE) / net * SimTime::TICKS_PER_HOUR as f32) as u64
                    });
                    println!(
                        "R105 SLEEP {seed} {} {:?} {id} {} {} {:.1} {} {} {} {}",
                        at.day() + 1,
                        at.weekday(),
                        key_of(id),
                        hhmm(at),
                        at_start,
                        if ends_at.day() == at.day() {
                            hhmm(ends_at)
                        } else {
                            format!("+{}", hhmm(ends_at))
                        },
                        wake.map_or("-".to_owned(), |w| if w.day() == at.day() {
                            hhmm(w)
                        } else {
                            format!("+{}", hhmm(w))
                        }),
                        wake.is_some_and(|w| w.ticks().abs_diff(ends_at.ticks()) <= 10 * minute),
                        pantry_of(id)
                    );
                }
            }
            // Feierabende: Vorrat und Bedürfnisse beim ersten Abholen nach
            // Schichtende; Ausgabe am letzten Einlass.
            for ((id, d), eve) in evenings.iter_mut() {
                if *d != day {
                    continue;
                }
                if eve.pantry.is_none() {
                    eve.pantry = Some(pantry_of(*id));
                    let e = sim.world().resource::<AgentIndex>().0[id];
                    if let Some(n) = sim.needs_now(e) {
                        eve.hunger = n.values.get("hunger").copied().unwrap_or(f32::NAN);
                        eve.energy = n.values.get("energy").copied().unwrap_or(f32::NAN);
                    }
                }
                if now.tick_of_day() == P105_LAST_ENTRY_MIN * minute {
                    println!(
                        "R105 EVENING {seed} {} {:?} {id} {} {} {} {:.1} {:.1} {}",
                        d + 1,
                        now.weekday(),
                        key_of(*id),
                        hhmm(eve.shift_end),
                        eve.pantry.unwrap_or(0),
                        eve.hunger,
                        eve.energy,
                        eve.outcome.as_deref().unwrap_or("nichts")
                    );
                }
            }
            // Bedürfnisse: Strähnen (c), untätig unter der Schwelle (d).
            for &(id, e) in &agents {
                let world = sim.world();
                let Some(needs) = sim.needs_now(e) else {
                    continue;
                };
                let hh = hh_of.get(&id);
                let task = world.get::<CurrentTask>(e);
                let in_work = world
                    .get::<DayPlans>(e)
                    .and_then(|p| p.block_at(now))
                    .is_some_and(|b| b.kind == BlockKind::Work);
                let open = kiosk_open(&sim, hh, now);
                for (need, below, max) in [("hunger", 5.0, 240), ("energy", 10.0, 120)] {
                    let value = needs.values.get(need).copied().unwrap_or(100.0);
                    if value < below {
                        let s = streaks.entry((id, need)).or_insert(Streak105 {
                            start: now,
                            minutes: 0,
                            in_work: 0,
                            idle: 0,
                            pantry_start: pantry_of(id),
                            kiosk_open_start: open,
                            min: value,
                        });
                        s.minutes += 5;
                        s.in_work += if in_work { 5 } else { 0 };
                        s.idle += if task.is_none() { 5 } else { 0 };
                        s.min = s.min.min(value);
                    }
                    let ended = value >= below || now + 5 * minute >= end;
                    if ended
                        && let Some(s) = streaks.remove(&(id, need))
                        && s.minutes > max
                    {
                        println!(
                            "R105 EPI {seed} {need} {id} {} {} {} {} {} {} {} {} {} {} {:.1}",
                            role(id),
                            key_of(id),
                            target_of(id),
                            s.start.day() + 1,
                            hhmm(s.start),
                            s.minutes,
                            s.in_work,
                            s.idle,
                            s.pantry_start,
                            s.kiosk_open_start,
                            s.min
                        );
                    }
                }
                if task.is_none() {
                    for need in ["hunger", "thirst", "bladder"] {
                        if needs.values.get(need).is_some_and(|&v| v <= P105_WAKE) {
                            *idle
                                .entry((
                                    need.to_owned(),
                                    last_food.get(&id).copied().unwrap_or(0),
                                    pantry_of(id) == 0,
                                    open,
                                    target_of(id),
                                ))
                                .or_default() += 5;
                        }
                    }
                }
                if traced(id, now) && now.minute() == 0 {
                    trace_rows += &format!(
                        "  {} Hunger {:5.1} Energie {:5.1} Vorrat {:>2} Kiosk {} Task {} Block {}\n",
                        now,
                        needs.values.get("hunger").copied().unwrap_or(f32::NAN),
                        needs.values.get("energy").copied().unwrap_or(f32::NAN),
                        pantry_of(id),
                        if open { "offen" } else { "zu" },
                        task.map_or("untätig", |t| t.task_id.as_str()),
                        world
                            .get::<DayPlans>(e)
                            .and_then(|p| p.block_at(now))
                            .map_or("-", |b| b.kind.as_str())
                    );
                }
            }
            // Haushaltsaufgaben (b).
            let describe = |status: ChoreStatus| match status {
                ChoreStatus::Open { until } => format!("offen bis {}", hhmm(until)),
                ChoreStatus::Assigned {
                    agent,
                    from,
                    deadline,
                } => format!(
                    "zugewiesen {agent} {} ab {} Frist {}",
                    role(agent),
                    hhmm(from),
                    hhmm(deadline)
                ),
                ChoreStatus::InProgress { agent, since } => {
                    format!("in_Arbeit {agent} {} seit {}", role(agent), hhmm(since))
                }
                other => format!("{other:?}"),
            };
            let chores = sim.world().resource::<HouseholdChores>();
            for (&hh, rec) in &chores.days {
                let key = hh_key.get(&hh).map_or("-", String::as_str);
                let now_chore = rec
                    .current
                    .as_ref()
                    .map(|c| ((c.kind, c.origin, c.since), c.status));
                let prev = chore_prev.get(&hh).copied();
                let same = matches!((&prev, &now_chore), (Some((a, _)), Some((b, _))) if a == b);
                let emit = |what: String, at: SimTime, k: &ChoreKey| {
                    println!(
                        "R105 CHORE {seed} {} {:?} {} {key} {:?} {:?} {what}",
                        at.day() + 1,
                        at.weekday(),
                        hhmm(at),
                        k.0,
                        k.1
                    );
                };
                if !same {
                    if let Some((k, status)) = prev
                        && status.is_active()
                    {
                        detected_expired += 1;
                        emit("verfallen verdeckt".into(), now, &k);
                    }
                    if let Some((k, status)) = now_chore {
                        emit(
                            format!(
                                "angelegt Ziel {} {}",
                                rec.current.as_ref().unwrap().target,
                                describe(status)
                            ),
                            k.2,
                            &k,
                        );
                    }
                }
                if let Some((k, status)) = now_chore {
                    let before = if same { prev.map(|p| p.1) } else { None };
                    let changed = before.is_none_or(|b| b != status);
                    if changed {
                        match status {
                            ChoreStatus::Done { agent, at } => {
                                detected_done += 1;
                                let jump = i64::from(pantry.get(&hh).copied().unwrap_or(0))
                                    - i64::from(pantry_before.get(&hh).copied().unwrap_or(0));
                                emit(
                                    format!("erledigt {agent} {} Sprung {jump}", role(agent)),
                                    at,
                                    &k,
                                );
                            }
                            ChoreStatus::Expired { at, reason } => {
                                detected_expired += 1;
                                emit(format!("verfallen {reason:?}"), at, &k);
                            }
                            _ if same => emit(
                                format!(
                                    "Stand {} neu verteilt {} ausgeschlossen {}",
                                    describe(status),
                                    rec.current.as_ref().unwrap().reassigned,
                                    rec.excluded.len()
                                ),
                                now,
                                &k,
                            ),
                            _ => {}
                        }
                    }
                    chore_prev.insert(hh, (k, status));
                } else {
                    chore_prev.remove(&hh);
                }
            }
            // Vorrat: Tagesende (a), Sonntag 08:00, Werktag 18:00 (P5).
            if now.tick_of_day() == 0 {
                for (hh, &n) in &pantry {
                    if n == 0 {
                        println!("R105 EMPTY {seed} {} {}", day, hh_key[hh]);
                    }
                }
                println!("R105 HASH {seed} {} {:016x}", day, sim.state_hash());
            }
            if now.weekday() == Weekday::Sunday && now.tick_of_day() == 8 * 60 * minute {
                for (hh, &n) in &pantry {
                    println!("R105 SUNDAY {seed} {} {} {n}", day + 1, hh_key[hh]);
                }
            }
            if is_workday(now) && now.tick_of_day() == 18 * 60 * minute {
                for (&id, r) in &roles {
                    if r == "commuter" {
                        println!(
                            "R105 EVE18 {seed} {} {:?} {id} {} {} {}",
                            day + 1,
                            now.weekday(),
                            key_of(id),
                            target_of(id),
                            pantry_of(id)
                        );
                    }
                }
            }
        }
        let after = &sim.world().resource::<HouseholdChores>().counters;
        println!(
            "R105 CHORECHECK {seed} verfallen {detected_expired}/{} erledigt {detected_done}/{}",
            after.expired.values().sum::<u64>() - counters_before.expired.values().sum::<u64>(),
            after.done.values().sum::<u64>() - counters_before.done.values().sum::<u64>(),
        );
        for ((key, weekday, task), n) in &meals {
            println!("R105 MEAL {seed} {key} {weekday:?} {task} {n}");
        }
        for ((need, food, empty, open, target), minutes) in &idle {
            println!("R105 IDLE {seed} {need} {food} {empty} {open} {target} {minutes}");
        }
        println!("R105 OVERFLOW {seed} {overflows} {event_overflows} {decisions}");
        if !trace_rows.is_empty() {
            println!("Verlauf {:?}, Seed {seed}:", trace);
            print!("{trace_rows}");
        }
    }
}

/// Issue #54 (Entwurf 2.1, 15.1): In `mini_7_tage` fällt ohne Startzustände
/// nichts aus. Gemessen am Ende des Laufs auf den Seeds 1–3: kein Defekt,
/// kein Objekt-RNG hat gezogen, jedes Objekt mit Verschleiß liegt über
/// seiner Ausfallschwelle. Der kleinste Zustand je Typ steht in der Ausgabe.
#[test]
fn mini_7_tage_has_no_failures() {
    use city_sim::maintenance::{Defects, WearCatalog};
    use city_sim::objects::{ObjectIndex, ObjectState, SmartObject};
    let (mut config, registry) = scenario("mini_7_tage.ron");
    let end = SimTime::at(config.days, 0, 0);
    for seed in 1..=3 {
        config.seed = seed;
        let mut seen: Option<BTreeMap<String, u32>> = None;
        run_with_hook(&config, &registry, |sim| {
            let world = sim.world();
            assert!(world.resource::<Defects>().open.is_empty(), "Seed {seed}");
            assert!(world.resource::<Defects>().next_id == 0, "Seed {seed}");
            if sim.now() + 60 * SimTime::TICKS_PER_MINUTE < end {
                return;
            }
            let wear = world.resource::<WearCatalog>();
            let mut min: BTreeMap<String, u32> = BTreeMap::new();
            for &entity in world.resource::<ObjectIndex>().0.values() {
                let (Some(obj), Some(state)) = (
                    world.get::<SmartObject>(entity),
                    world.get::<ObjectState>(entity),
                ) else {
                    continue;
                };
                assert!(
                    state
                        .wear_rng
                        .as_ref()
                        .is_none_or(|r| r.get_word_pos() == 0),
                    "Seed {seed}: {}",
                    obj.type_id
                );
                let Some(spec) = wear.0.get(&obj.type_id) else {
                    continue;
                };
                assert!(
                    state.condition_milli > spec.failure_below_milli,
                    "Seed {seed}: {} bei {}",
                    obj.type_id,
                    state.condition_milli
                );
                let m = min.entry(obj.type_id.clone()).or_insert(u32::MAX);
                *m = (*m).min(state.condition_milli);
            }
            seen = Some(min);
        })
        .unwrap();
        let min = seen.expect("Messung in der letzten Stunde");
        // Heizkörper, Wasserhahn, Herd und Bett, dazu Küchenspüle und Metallbett (#272).
        assert_eq!(min.len(), 6, "{min:?}");
        println!("Seed {seed}: kleinster Zustand je Typ (Tausendstel) {min:?}");
    }
}

/// Registry mit angewandtem Szenario aus `scenarios/`, vorher von `change`
/// angepasst (Issue #54).
fn scenario_with(file: &str, change: impl FnOnce(&mut ScenarioDef)) -> (RunConfig, Registry) {
    let mut registry = registry();
    let mut scenario = ScenarioDef::load(repo("scenarios").join(file)).unwrap();
    change(&mut scenario);
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Issue #54 (Entwurf 9.1, 13.0): Die Instandhaltung steht im Report und als
/// angehängte CSV-Zeilen. „Heizung Reparatur“: Der Ausfall ab Start ist am
/// ersten Tag gemeldet, beauftragt und behoben; der Eigentümer zahlt den
/// Festpreis an die Außenwelt (`handwerk`). In `mini_7_tage` stehen die
/// Zeilen mit 0, ohne Alter eines offenen Mangels.
#[test]
fn maintenance_metrics_in_csv() {
    let (config, registry) = scenario("heizung_reparatur.ron");
    let report = run(&config, &registry).unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let day1 = &report.days[0];
    let m = &day1.maintenance;
    assert_eq!(m.failures, BTreeMap::from([("radiator".to_owned(), 1)]));
    assert_eq!(m.reports, m.failures);
    assert_eq!(m.fixes, m.failures);
    assert_eq!(
        (m.open_defects, m.unreported_defects, m.open_jobs),
        (0, 0, 0)
    );
    assert_eq!(
        (m.jobs_ordered, m.jobs_done, m.oldest_open_minutes),
        (1, 1, None)
    );
    assert_eq!(m.repair_time_violations, 0);
    let price = m.cost_by_payer["mini/landlord_c"];
    // Anfahrt 35 €, 45 min zu 48 €/h, Ersatzteil (Entwurf 6.2, O4).
    assert_eq!(price, 3_500 + 3_600 + 800, "{m:?}");
    assert_eq!(day1.money.outflows["handwerk"].cents(), price);
    let start = registry.balance.money.start_balance.owner.cents();
    assert_eq!(day1.money.owners["mini/landlord_c"].cents(), start - price);
    assert_eq!(day1.money.owners["mini/landlord_a"].cents(), start);
    // Meldung → Behebung, Mittel und Maximum gleich bei einem Defekt.
    assert_eq!(m.reaction_mean_minutes, m.reaction_max_minutes);
    // Auslastung = Auftrag / (Auftrag + Bereitschaft): am ersten Tag ein
    // Auftrag in einer vollen Schicht (Seed 1: 187 ‰), am zweiten nur
    // Bereitschaft.
    assert!(
        (100..500).contains(&m.craftsman_utilization_permille),
        "{m:?}"
    );
    let day2 = &report.days[1];
    assert!(day2.work_hours["craftsman"] > 8.0, "{:?}", day2.work_hours);
    assert_eq!(day2.maintenance.craftsman_utilization_permille, 0);
    let csv = report.to_csv();
    for line in [
        "\n1,failures_total,,1\n",
        "\n1,open_defects,,0\n",
        "\n1,jobs_done,,1\n",
        &format!("\n1,eigentuemer_cent,mini/landlord_c,{}\n", start - price),
    ] {
        assert!(csv.contains(line), "{line:?}");
    }
    assert!(!csv.contains(",oldest_open_minutes,"));

    let (config, registry) = scenario("mini_7_tage.ron");
    let csv = run(&config, &registry).unwrap().to_csv();
    for day in 1..=7 {
        for metric in ["failures_total", "open_defects", "jobs_done"] {
            assert!(csv.contains(&format!("\n{day},{metric},,0\n")), "{metric}");
        }
    }
    assert!(!csv.contains(",oldest_open_minutes,"));
}

/// Issue #54 (Entwurf 9.1): Das Mittel Meldung → Behebung teilt durch die
/// Behebungen gemeldeter Defekte. Ungemeldete Behebungen (in den Szenarien
/// nicht erreichbar) zählen nicht; Typen ohne gemeldete Behebung fehlen.
#[test]
fn reaction_mean_counts_reported_fixes_only() {
    let minute = SimTime::TICKS_PER_MINUTE;
    let c = DefectCounters {
        fixes: BTreeMap::from([("faucet".to_owned(), 3), ("stove".to_owned(), 1)]),
        reported_fixes: BTreeMap::from([("faucet".to_owned(), 2)]),
        reaction_ticks: BTreeMap::from([
            ("faucet".to_owned(), 90 * minute),
            ("stove".to_owned(), 0),
        ]),
        ..DefectCounters::default()
    };
    assert_eq!(
        reaction_mean_minutes(&c),
        BTreeMap::from([("faucet".to_owned(), 45)])
    );
}

/// Issue #54 (Entwurf 9.2): „Reparaturzeit“ schlägt an, wenn die Behebung
/// zu spät kommt (geprüft am Tagesende) und wenn am Laufende ein gemeldeter
/// Mangel offen und zu alt ist. Die Meldung nennt Objekt, Typ, Eigentümer,
/// Meldezeit und den Auftrag.
#[test]
fn repair_time_flags_late_and_open_defects() {
    let (mut config, registry) = scenario("heizung_reparatur.ron");
    config.days = 1;
    config.expectations = vec![Expectation::RepairTime { max_hours: 1 }];
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
    let v = &report.violations[0];
    assert_eq!(
        (v.day, v.rule.as_str(), &v.agent),
        (1, "Reparaturzeit", &None)
    );
    for part in [
        "`mini/c_flat_1_radiator` (radiator, Eigentümer mini/landlord_c)",
        "gemeldet Tag 1 ",
        "behoben Tag 1",
        "erlaubt 1 h",
    ] {
        assert!(v.message.contains(part), "{part}: {v}");
    }
    assert_eq!(report.days[0].maintenance.repair_time_violations, 1);

    // Eigentümer „nie“: Am Laufende offen und älter als erlaubt, ohne Auftrag.
    let (mut config, registry) = scenario_with("heizung_reparatur.ron", |s| {
        s.owners.insert("landlord_c".into(), "nie".into());
    });
    config.days = 1;
    config.expectations = vec![Expectation::RepairTime { max_hours: 12 }];
    let report = run(&config, &registry).unwrap();
    assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
    let v = &report.violations[0];
    assert_eq!(v.day, 1);
    assert!(v.message.contains("offen, Auftrag keiner"), "{v}");
    let m = &report.days[0].maintenance;
    assert_eq!(
        (m.open_defects, m.jobs_ordered, m.repair_time_violations),
        (1, 0, 1)
    );
    // Gemeldet in der ersten Stunde (erste Aktionswahl nach Mitternacht).
    let oldest = m.oldest_open_minutes.unwrap();
    assert!((23 * 60..=24 * 60).contains(&oldest), "{oldest}");
    assert!(
        report
            .to_csv()
            .contains(&format!("\n1,oldest_open_minutes,,{oldest}\n"))
    );
}

/// Issue #54 (Entwurf 9.2): Ungemeldete Defekte zählen nicht. Der kaputte
/// Wasserhahn der Spielerwohnung `a_flat_2` wird nie gemeldet; selbst
/// „Reparaturzeit 0 h“ bleibt grün.
#[test]
fn repair_time_ignores_unreported_defects() {
    let (mut config, registry) = scenario_with("heizung_reparatur.ron", |s| {
        s.objects.clear();
        s.objects.insert(
            "a_flat_2_faucet".into(),
            city_content::ObjectOverride {
                condition: None,
                broken: Some(true),
            },
        );
    });
    config.days = 1;
    config.expectations = vec![Expectation::RepairTime { max_hours: 0 }];
    let report = run(&config, &registry).unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let m = &report.days[0].maintenance;
    assert_eq!((m.open_defects, m.unreported_defects), (1, 1));
    assert_eq!(m.oldest_open_minutes, None);
}

/// Issue #54 (Entwurf 9.2): Die Tagesprüfung nimmt Behebungen im Fenster
/// `(von, bis]`; eine Behebung genau um Mitternacht zählt genau einmal, am
/// Tag, der mit ihr endet. Ohne Meldung nie, mit Meldung genau ab mehr als
/// `max_hours`.
#[test]
fn repair_time_window_counts_each_fix_once() {
    use city_sim::maintenance::{Defect, DefectId, DefectReport, FailureOrigin};
    let midnight = SimTime::at(4, 0, 0);
    let defect = |id: u32, reported: Option<SimTime>, fixed: SimTime| Defect {
        id: DefectId(id),
        object: city_sim::object_id("mini", "b_flat_2_faucet"),
        type_id: "faucet".into(),
        place: PlaceId::new(1),
        unit: None,
        owner: Some(AccountId::owner("mini", "landlord_b")),
        origin: FailureOrigin::Test,
        failed_at: SimTime::at(0, 0, 0),
        report: reported.map(|at| DefectReport {
            reported_at: at,
            reporter: AgentId(7),
            household: None,
            deadline: None,
        }),
        fixed_at: Some(fixed),
        job: None,
        retry_at: None,
    };
    let mut defects = Defects::default();
    // Genau 72 h: erlaubt; 72 h und eine Minute: Verstoß; ohne Meldung nie.
    let exact = SimTime::from_ticks(midnight.ticks() - 72 * SimTime::TICKS_PER_HOUR);
    let late = SimTime::from_ticks(exact.ticks() - SimTime::TICKS_PER_MINUTE);
    for (id, reported) in [(0, Some(exact)), (1, Some(late)), (2, None)] {
        defects
            .closed
            .insert(DefectId(id), defect(id, reported, midnight));
    }
    let jobs = CraftJobs::default();
    let keys = BTreeMap::new();
    let day = |from: SimTime, to: SimTime| {
        check_repair_time(&defects, &jobs, &keys, 72, (from, to), None)
    };
    let before = day(SimTime::at(3, 0, 0), midnight);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(before[0].day, 4);
    assert!(
        before[0].message.contains("behoben Tag 5 00:00"),
        "{}",
        before[0]
    );
    assert!(day(midnight, SimTime::at(5, 0, 0)).is_empty());
}

/// Erster Eintrag eines Instandhaltungs-Ereignisses, das `pred` erfüllt.
fn first_event(
    events: &[city_sim::maintenance::MaintenanceEvent],
    pred: impl Fn(&city_sim::maintenance::MaintenanceEventKind) -> bool,
) -> Option<SimTime> {
    events.iter().find(|e| pred(&e.kind)).map(|e| e.at)
}

/// Issue #54, Akzeptanz 3 (Entwurf 13.1 Nr. 3, Kritik 2 K7): Kausalkette
/// Heizungsausfall bis zur Reparatur. Politik aus `heizung_reparatur.ron`
/// („gewissenhaft“), aber ohne Startausfall: Die Heizung in `c_flat_1` fällt
/// am Montag um 01:00 aus, wenn alle schlafen. Gelesen aus den Ereignissen
/// der Instandhaltung, den Task-Ereignissen und dem Raumklima nach jedem
/// Klimaschritt (5 min): Ausfall < Meldung; Ausfall < Raum unter 16 °C;
/// Meldung + 2 h ≤ Auftrag < unterwegs < Ankunft am Heizkörper < Reparatur
/// < Raum über 18 °C. Bis zur Reparatur steigt die Raumtemperatur nur, wenn
/// sie unter der Außentemperatur liegt: keine Wärme außer von außen.
#[test]
fn heating_failure_chain_until_repair() {
    use city_sim::maintenance::{FailureOrigin, MaintenanceEventKind as K};
    let (_, registry) = scenario_with("heizung_reparatur.ron", |s| s.objects.clear());
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let radiator = city_sim::object_id("mini", "c_flat_1_radiator");
    let room = place_of_object(&sim, radiator).unwrap();
    let step = 5 * SimTime::TICKS_PER_MINUTE;
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert!(sim.fail_object_for_test(radiator));
    let mut events = sim.drain_maintenance_events();
    // (Zeitpunkt, Raum, außen) nach jedem Klimaschritt.
    let mut temps: Vec<(SimTime, f32, f32)> = Vec::new();
    let mut arrived = None;
    let mut repaired = None;
    while sim.now() < SimTime::at(2, 0, 0) {
        sim.run_until(sim.now() + step, true);
        let climate = sim.room_climate();
        temps.push((
            sim.now(),
            climate.temperature(room).unwrap(),
            climate.outside(),
        ));
        events.extend(sim.drain_maintenance_events());
        for ev in sim.drain_task_events() {
            if arrived.is_none()
                && ev.task_id == CRAFT_JOB_TASK
                && ev.object_id == Some(radiator)
                && matches!(ev.kind, TaskEventKind::Arrived { .. })
            {
                arrived = Some(ev.at);
            }
        }
        repaired = repaired.or_else(|| {
            first_event(
                &events,
                |k| matches!(k, K::Repaired { object, .. } if *object == radiator),
            )
        });
        if repaired.is_some_and(|r| temps.last().is_some_and(|t| t.0 > r && t.1 > 18.0)) {
            break;
        }
    }
    let failed = first_event(&events, |k| {
        matches!(k, K::Failed { object, origin: FailureOrigin::Test, .. } if *object == radiator)
    })
    .unwrap();
    let reported = first_event(&events, |k| matches!(k, K::Reported { .. })).unwrap();
    let ordered = first_event(&events, |k| matches!(k, K::Ordered { .. })).unwrap();
    let underway = first_event(&events, |k| matches!(k, K::Underway { .. })).unwrap();
    let repaired = repaired.expect("repariert bis Dienstag");
    let arrived = arrived.expect("Handwerker am Heizkörper");
    let cold = temps
        .iter()
        .find(|t| t.1 < 16.0)
        .expect("Raum unter 16 °C")
        .0;
    let warm = temps
        .iter()
        .find(|t| t.0 > repaired && t.1 > 18.0)
        .expect("Raum über 18 °C")
        .0;
    let reaction = 120 * SimTime::TICKS_PER_MINUTE;
    let chain = [
        ("Ausfall", failed),
        ("Meldung", reported),
        ("Auftrag", ordered),
        ("unterwegs", underway),
        ("Ankunft", arrived),
        ("Reparatur", repaired),
        ("warm", warm),
    ];
    println!("Kette: {chain:?}, kalt ab {cold:?}");
    assert!(failed < reported && failed < cold, "{chain:?}");
    assert!(reported + reaction <= ordered, "{chain:?}");
    assert!(chain[2..].windows(2).all(|w| w[0].1 < w[1].1), "{chain:?}");
    for w in temps.windows(2).filter(|w| w[1].0 <= repaired) {
        let ((_, before, _), (at, after, outside)) = (w[0], w[1]);
        assert!(
            after <= before + 0.01 || before < outside + 0.01,
            "{at:?}: {before} → {after} bei außen {outside}"
        );
    }
}

/// Wie [`run_with_hook`], merkt sich dabei die Defekte jedes Halts (für
/// Tests, die Behebungen nach dem Lauf lesen, Issue #54).
fn run_failing(
    config: &RunConfig,
    registry: &Registry,
    at: SimTime,
    objects: &[&str],
) -> (Report, Defects) {
    let ids: Vec<ObjectId> = objects
        .iter()
        .map(|key| city_sim::object_id("mini", key))
        .collect();
    let mut last = Defects::default();
    let report = run_with_hook(config, registry, |sim| {
        if sim.now() == at {
            for &id in &ids {
                assert!(sim.fail_object_for_test(id));
            }
        }
        last = sim.defects().clone();
    })
    .unwrap();
    (report, last)
}

/// Issue #54, Akzeptanz 6 (Entwurf 13.1 Nr. 6, O8): Der Wasserhahn der
/// Rentnerin in `b_flat_2` (Eigentümer „normal“, 8 h) fällt am Freitag um
/// 17:00 aus. Gemeldet am Abend, Frist in der Nacht; der Handwerker
/// repariert ihn in der Samstags-Halbschicht. Bis dahin hält die
/// Notunterkunft `CriticalNeeds` (Wasser, 8.2), und „Reparaturzeit 72 h“
/// bleibt grün.
#[test]
fn weekend_faucet_failure_keeps_critical_needs() {
    let (config, registry) = scenario_with("maengel_7_tage.ron", |s| s.objects.clear());
    let friday = SimTime::at(4, 17, 0);
    let [own, public, shelter] = ["b_flat_2_faucet", "community_faucet", "shelter_faucet"]
        .map(|key| city_sim::object_id("mini", key));
    let (mut defects, mut fetched) = (Defects::default(), Vec::new());
    let report = run_with_hook(&config, &registry, |sim| {
        if sim.now() == friday {
            assert!(sim.fail_object_for_test(own));
        }
        defects = sim.defects().clone();
        // Wer holt sich Wasser am Waschraum für alle oder im Notbad?
        let world = sim.world();
        let homes = &world.resource::<Households>().0;
        let home = homes.values().find(|h| h.unit == "b_flat_2").unwrap();
        let events = world.resource::<city_sim::TaskEvents>().iter();
        fetched.extend(events.filter_map(|e| {
            let starts = matches!(e.kind, TaskEventKind::Started { .. });
            let there = [Some(public), Some(shelter)].contains(&e.object_id);
            (starts && there && home.members.contains(&e.agent)).then_some(e.at)
        }));
    })
    .unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let d = defects.closed.values().next().expect("behoben");
    let reported = d.report.as_ref().unwrap().reported_at;
    let fixed = d.fixed_at.unwrap();
    println!("gemeldet {reported:?}, behoben {fixed:?}, Wasser außer Haus {fetched:?}");
    // Wasser bis zur Reparatur kommt aus dem Gemeindezentrum: seit Notiz 0067 meist aus dem
    // Waschraum für alle, sonst aus dem Notbad (8.2).
    assert!(fetched.iter().any(|&at| at > friday && at < fixed));
    assert_eq!(reported.day(), 4, "Freitag gemeldet");
    assert_eq!(fixed.day(), 5, "Samstag repariert (O8)");
    assert!(fixed.hour() < 13, "in der Halbschicht bis 12:30: {fixed:?}");
}

/// Issue #54, Akzeptanz 6 (Entwurf 13.1 Nr. 6, 9.2, O8): Am Freitag um 08:00
/// fällt in jedem Haus ein Wasserhahn aus, je bei einer Politik:
/// „gewissenhaft“ (Haus A, 2 h, im Test gesetzt), „normal“ (Haus B, 8 h),
/// „sparsam“ (Haus C, 20 h). Gewissenhaft wird noch am Freitag repariert, die
/// beiden anderen in der Samstags-Halbschicht, alle in 72 h ab der Meldung
/// („Reparaturzeit“ im Lauf grün).
#[test]
fn friday_failure_repair_time_by_policy() {
    let (config, registry) = scenario_with("maengel_7_tage.ron", |s| {
        s.objects.clear();
        s.owners.insert("landlord_a".into(), "gewissenhaft".into());
    });
    let flats = ["a_flat_3_faucet", "b_flat_2_faucet", "c_flat_2_faucet"];
    let (report, defects) = run_failing(&config, &registry, SimTime::at(4, 8, 0), &flats);
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let mut hours = Vec::new();
    for key in flats {
        let id = city_sim::object_id("mini", key);
        let d = defects
            .closed
            .values()
            .find(|d| d.object == id)
            .unwrap_or_else(|| panic!("{key} behoben"));
        let reported = d.report.as_ref().unwrap().reported_at;
        let fixed = d.fixed_at.unwrap();
        let h = (fixed - reported) as f64 / SimTime::TICKS_PER_HOUR as f64;
        println!("{key}: gemeldet {reported:?}, behoben {fixed:?}, {h:.1} h");
        assert!(h <= 72.0, "{key}: {h:.1} h");
        hours.push((fixed.day(), h));
    }
    assert_eq!(hours[0].0, 4, "gewissenhaft: Freitag");
    assert_eq!((hours[1].0, hours[2].0), (5, 5), "normal, sparsam: Samstag");
    assert!(hours[0].1 < hours[1].1, "{hours:?}");
}

/// Issue #54: Report und Kennzahlen ändern die Simulation nicht, auch mit
/// Defekten und Aufträgen („Mängel, 7 Tage“, zwei Tage).
#[test]
fn report_with_defects_does_not_change_the_simulation() {
    let (mut config, registry) = scenario("maengel_7_tage.ron");
    config.days = 2;
    let report = run(&config, &registry).unwrap();
    assert!(report.days[1].maintenance.jobs_ordered > 0);
    let mut sim = SimWorld::new(config.seed, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    for d in &report.days {
        sim.run_until(SimTime::at(d.day, 0, 0), true);
        assert_eq!(
            d.hash,
            format!("{:016x}", sim.state_hash()),
            "Tag {}",
            d.day
        );
    }
}

/// Issue #54 (Entwurf 2.7): Die drei Mängel-Szenarien laden; die
/// Überschreibungen und die Politik stehen im Content.
#[test]
fn maengel_scenarios_load() {
    let (config, registry) = scenario("maengel_7_tage.ron");
    assert_eq!((config.days, config.seed), (7, 1));
    assert!(
        config
            .expectations
            .contains(&Expectation::RepairTime { max_hours: 72 })
    );
    // Was das Szenario anders setzt als das Viertel, in dem A2 und Haus C abgenutzt sind.
    let (_, shipped) = scenario("mini_7_tage.ron");
    let shipped = shipped.district_layout("mini").unwrap().placed_objects();
    let objects = |registry: &Registry| -> BTreeMap<String, (Option<u8>, Option<bool>)> {
        registry
            .district_layout("mini")
            .unwrap()
            .placed_objects()
            .iter()
            .zip(shipped)
            .filter(|(o, shipped)| {
                assert_eq!(o.key, shipped.key);
                (o.condition, o.broken) != (shipped.condition, shipped.broken)
            })
            .map(|(o, _)| (o.key.clone(), (o.condition, o.broken)))
            .collect()
    };
    assert_eq!(objects(&registry).len(), 3);
    let (config, registry) = scenario("maengel_14_tage.ron");
    assert_eq!(config.days, 14);
    let worn = objects(&registry);
    // Mit abgenutztem Herd, seit es „Kalt essen“ gibt (Issue #111).
    assert_eq!(worn.len(), 4, "{worn:?}");
    assert!(worn.contains_key("c_flat_2_stove"), "{worn:?}");
    assert!(worn.values().all(|(c, b)| c.is_some() && b.is_none()));
    let (config, registry) = scenario("heizung_reparatur.ron");
    assert_eq!(
        config.expectations,
        vec![Expectation::RepairTime { max_hours: 24 }]
    );
    assert_eq!(
        registry.balance.maintenance.owners["landlord_c"],
        "gewissenhaft"
    );
}

/// Issue #191: Der Handwerker fährt in der Schicht nicht zum Trinken oder zur
/// Toilette nach Hause. `maengel_14_tage` mit mindestens zwei Aufträgen, auf dem
/// einzigen der Seeds 1–72, auf dem er ohne Wasserhahn und Toilette in der
/// Werkstatt fuhr (Tag 2, 14:17, Trinken). Ändert sich der Tagesablauf, ist der Seed
/// neu zu suchen: Ohne die beiden Objekte muss der Test rot sein. Unabhängig vom
/// Seed prüft `craftsman_on_duty_uses_the_workshop_faucet_and_toilet` (`city_sim`)
/// beides einzeln.
#[test]
fn craftsman_does_not_go_home_to_drink_on_duty() {
    for seed in [55] {
        let (mut config, registry) = scenario("maengel_14_tage.ron");
        config.seed = seed;
        let (mut sim, _) = build_world(&config, &registry).unwrap();
        let shop = registry
            .district_layout("mini")
            .unwrap()
            .place_id("craft_shop")
            .unwrap();
        let (craftsman, entity) = {
            let world = sim.world();
            let mut agents = world.resource::<AgentIndex>().0.iter();
            let is_craftsman = |e| {
                world
                    .get::<Role>(e)
                    .is_some_and(|r| r.role_id == "craftsman")
            };
            let (&id, &e) = agents.find(|&(_, &e)| is_craftsman(e)).unwrap();
            (id, e)
        };
        let mut elsewhere = Vec::new();
        while sim.now() < SimTime::at(config.days, 0, 0) {
            let next = sim.now() + 10 * SimTime::TICKS_PER_MINUTE;
            sim.run_until(next, true);
            for ev in sim.drain_task_events() {
                let used = matches!(
                    ev.interaction_id.as_deref(),
                    Some("faucet.drink" | "toilet.use")
                );
                if ev.agent != craftsman
                    || !used
                    || !matches!(ev.kind, TaskEventKind::Arrived { .. })
                {
                    continue;
                }
                let plans = sim.world().get::<DayPlans>(entity).unwrap();
                let on_duty = plans
                    .block_at(ev.at)
                    .is_some_and(|b| b.kind == BlockKind::Work);
                let place = ev.object_id.and_then(|o| place_of_object(&sim, o));
                if on_duty && place != Some(shop) {
                    elsewhere.push((ev.at, ev.interaction_id));
                }
            }
        }
        let jobs = sim.craft_jobs().counters.done;
        assert!(jobs >= 2, "Seed {seed}: {jobs} Aufträge");
        assert_eq!(
            elsewhere,
            Vec::new(),
            "Seed {seed}: Heimfahrt in der Schicht"
        );
    }
}

/// Issue #54 (Entwurf 9.2, Kritik 2 W8, O8): schlimmster Fall über das
/// Wochenende bei „sparsam“ (Haus C, 20 h). Der Ausfall am Freitag liegt so,
/// dass die Frist am Samstag nach der letzten möglichen Zuteilung der
/// Halbschicht endet (Hahn: 30 min Arbeit plus 60 min Aufschlag, späteste
/// Zuteilung 11:00; Herd: 60 + 60 min, 10:30). Der Auftrag wartet bis
/// Montag 07:30, gerechnet etwa 66 h ab der Meldung; geprüft gegen
/// „Reparaturzeit 72 h“. Messwerte über die Seeds 1–36 in Notiz 0053. Zwei
/// Mängel am selben Tag prüft `two_stoves_on_one_friday_within_72_hours`.
///
/// Der Haushalt kommt über das Wochenende (Issue #111): `CriticalNeeds` bleibt
/// auch beim Herd grün, obwohl die Läden sonntags zu sind. Er isst kalt; ohne
/// `stove.eat_cold` lag hier bei beiden Bewohnern der Hunger am Sonntag unter
/// 10, bei der Rentnerin auch die Energie.
#[test]
fn weekend_worst_case_sparsam_within_72_hours() {
    let (mut config, registry) = scenario_with("maengel_7_tage.ron", |s| s.objects.clear());
    config.days = 8;
    for (key, at, latest) in [
        (
            "c_flat_2_faucet",
            SimTime::at(4, 15, 0),
            SimTime::at(5, 11, 0),
        ),
        (
            "c_flat_2_stove",
            SimTime::at(4, 14, 30),
            SimTime::at(5, 10, 30),
        ),
    ] {
        let (report, defects) = run_failing(&config, &registry, at, &[key]);
        let id = city_sim::object_id("mini", key);
        let d = defects
            .closed
            .values()
            .chain(defects.open.values())
            .find(|d| d.object == id)
            .unwrap();
        let r = d.report.as_ref().expect("gemeldet");
        let deadline = r.deadline.unwrap();
        println!(
            "{key}: Ausfall {:?}, gemeldet {:?}, Frist {deadline:?}, behoben {:?}, Verstöße {:?}",
            d.failed_at, r.reported_at, d.fixed_at, report.violations
        );
        // Vorbedingung: Meldung am Freitag, Frist am Samstag nach der
        // letzten Zuteilung der Halbschicht.
        assert_eq!(r.reported_at.day(), 4, "{key}");
        assert!(
            deadline > latest && deadline.day() == 5,
            "{key}: {deadline:?}"
        );
        let fixed = d.fixed_at.expect("bis Dienstag behoben");
        assert_eq!(fixed.day(), 7, "{key}: Montag");
        let h = (fixed - r.reported_at) as f64 / SimTime::TICKS_PER_HOUR as f64;
        println!("{key}: {h:.1} h ab Meldung");
        assert!(h <= 72.0, "{key}: {h:.1} h");
        assert!(report.violations.is_empty(), "{:?}", report.violations);
    }
}

/// Issue #132: In Haus C fallen am selben Freitag zwei Herde aus, der
/// Handwerker macht einen nach dem anderen. Ausfall um 10:30: Mit 20 h Reaktion
/// kommen beide am Samstag dran, mit 24 h kam der zweite am Montag und nach mehr
/// als 72 h. Ausfall um 14:30: Die Frist endet nach der letzten Zuteilung am
/// Samstag, und der Auftrag wartet bis Montag.
#[test]
fn two_stoves_on_one_friday_within_72_hours() {
    let (mut config, registry) = scenario_with("maengel_7_tage.ron", |s| s.objects.clear());
    config.days = 8;
    let stoves = ["c_flat_1_stove", "c_flat_2_stove"];
    for seed in 1..=3 {
        config.seed = seed;
        for at in [SimTime::at(4, 10, 30), SimTime::at(4, 14, 30)] {
            let (report, defects) = run_failing(&config, &registry, at, &stoves);
            for key in stoves {
                let ctx = format!("Seed {seed}, Ausfall {at:?}, {key}");
                let id = city_sim::object_id("mini", key);
                let d = defects.closed.values().find(|d| d.object == id);
                let d = d.unwrap_or_else(|| panic!("{ctx}: nicht behoben"));
                let reported = d.report.as_ref().expect("gemeldet").reported_at;
                let fixed = d.fixed_at.unwrap();
                let h = (fixed - reported) as f64 / SimTime::TICKS_PER_HOUR as f64;
                println!("{ctx}: gemeldet {reported:?}, behoben {fixed:?}, {h:.1} h");
                assert_eq!(reported.day(), 4, "{ctx}: Freitag gemeldet");
                assert!(h <= 72.0, "{ctx}: {h:.1} h");
            }
            assert!(report.violations.is_empty(), "{:?}", report.violations);
        }
    }
}

/// `--validate` (Issue #116): Content- und Geometrie-Befunde zusammen; der
/// ausgelieferte Content hat keinen Fehler.
#[test]
fn validation_report_of_content_has_no_errors() {
    let report = validation_report(repo("content"));
    let errors: Vec<String> = report.errors().map(ToString::to_string).collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// `--validate` sortiert Content- und Geometrie-Befunde gemeinsam nach
/// (Regel, Bereich, ID, Meldung). Fixture: Der Herd von `a_flat_1` hat einen
/// unbekannten Typ (Regel 6 aus `city_content`), der Kühlschrank steht vor
/// der Wohnungstür (Regeln 5 und 10 aus `city_graybox`). Aneinandergehängt
/// stünde Regel 6 vor Regel 5.
#[test]
fn validation_report_sorts_content_and_geometry_findings() {
    let dir =
        std::env::temp_dir().join(format!("kaltmiete-validation-sort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&repo("content"), &dir);
    let mini = dir.join("districts/mini.ron");
    let text = std::fs::read_to_string(&mini).unwrap();
    let edited = text
        .replacen(
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\"),",
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove_unbekannt\"),",
            1,
        )
        .replacen(
            "PlacedObjectDef(id: \"a_flat_1_fridge\", object_type: \"fridge\"),",
            "PlacedObjectDef(id: \"a_flat_1_fridge\", object_type: \"fridge\", pose: Some(PoseDef(x: 7.5, y: -8.5, rot: 270))),",
            1,
        );
    assert_ne!(edited, text);
    std::fs::write(&mini, edited).unwrap();

    let validator = city_content::ContentValidator::load_dir(&dir);
    let mut raw = validator.report().findings;
    raw.extend(city_graybox::validate(validator.registry()));
    let report = validation_report(&dir);
    let _ = std::fs::remove_dir_all(&dir);

    let key =
        |f: &city_content::Finding| (f.rule, f.scope.clone(), f.id.clone(), f.message.clone());
    let keys: Vec<_> = report.findings.iter().map(key).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    let rules: Vec<_> = keys.iter().map(|k| k.0).collect();
    for rule in [
        city_content::Rule::Slots,
        city_content::Rule::ObjectTypes,
        city_content::Rule::Placement,
    ] {
        assert!(rules.contains(&rule), "{rule:?} fehlt: {keys:#?}");
    }
    let raw_keys: Vec<_> = raw.iter().map(key).collect();
    assert_ne!(raw_keys, keys, "ohne Sortierung stünden die Befunde anders");
    assert_eq!(raw_keys.len(), keys.len());
}

/// Content, in dem schon an Tag 1 Miete fällig ist und die Mahnfristen je einen
/// Tag kurz sind: Mahnung Tag 2, zweite Mahnung 3, Kündigung 4, Räumung 5.
fn registry_with_early_rent() -> Registry {
    let mut registry = registry();
    registry.balance.money.wages.first_payment_week = 0;
    let rent = &mut registry.balance.rent;
    rent.reminder_after_days = 1;
    rent.second_reminder_after_days = 2;
    rent.termination_after_days = 3;
    rent.eviction_after_days = 1;
    registry
}

/// Issue #55: Zahlen alle, stehen am Zahltag 13 volle Mieten zu 168 € im Report,
/// je Eigentümer mit Nebenkosten, dazu Leerstand, Kautionen und die zwei
/// Haushalte mit Wohnkostenanteil.
#[test]
fn rent_metrics_in_csv() {
    let registry = registry_with_early_rent();
    let report = run(&config(1, vec![Expectation::RentOnTime]), &registry).unwrap();
    assert_eq!(report.violations, Vec::new());
    let r = &report.days[0].rent;
    assert_eq!((r.charges, r.on_time, r.late), (13, 13, 0));
    assert_eq!(r.arrears.len(), 13);
    assert!(!r.arrears.contains_key("mini/a_flat_2"), "Spielerwohnung");
    let csv = report.to_csv();
    let rows: Vec<&str> = csv
        .lines()
        .skip_while(|l| !l.starts_with("1,miete_faellig"))
        .filter(|l| !l.starts_with("1,rueckstand,") && !l.starts_with("1,mahnstufe,"))
        .collect();
    assert_eq!(
        rows,
        [
            "1,miete_faellig,,13",
            "1,miete_puenktlich,,13",
            "1,miete_verspaetet,,0",
            "1,miete_gezahlt,,218400",
            "1,mahnungen,,0",
            "1,zweite_mahnungen,,0",
            "1,kuendigungen,,0",
            "1,raeumungen,,0",
            "1,aufloesungen,,0",
            "1,saeumnisgebuehren,,0",
            "1,forderungsausfall,,0",
            "1,miete_brutto,mini/landlord_a,84000",
            "1,miete_brutto,mini/landlord_b,100800",
            "1,miete_brutto,mini/landlord_c,33600",
            "1,nebenkosten,mini/landlord_a,12000",
            "1,nebenkosten,mini/landlord_b,14400",
            "1,nebenkosten,mini/landlord_c,4800",
            "1,leerstand,,1",
            "1,kaution,,374400",
            "1,wohnkostenanteil_bezieher,,2",
            // Danach nur noch die Status-Kennzahlen.
            "1,lohnausfall_cent,,0",
        ]
    );
    for metric in ["rueckstand", "mahnstufe"] {
        assert!(csv.contains(&format!("\n1,{metric},mini/a_flat_1,0\n")));
    }
}

/// Issue #55: Über Rückstand, alle Mahnstufen, Räumungen und eine Auflösung
/// ergeben die Tageswerte zusammen genau die Summen und Zähler der Verträge. Der
/// Ereignispuffer ist dabei an jedem Messpunkt leer, die Kennzahlen lesen ihn
/// also nicht.
#[test]
fn rent_metrics_match_counters() {
    let mut registry = registry_with_early_rent();
    // Ohne Guthaben und Wohnkostenanteil bleiben einige die Miete schuldig.
    // Eine Kaution von einer Kaltmiete (144 €) deckt ihren Rückstand nicht.
    registry.balance.rent.deposit_weeks = 1;
    let money = &mut registry.balance.money;
    money.start_balance.household = Money::ZERO;
    money.social_benefit.housing_cap_per_household = Money::ZERO;
    let days = 9;
    let contracts_total = 13;
    let dissolved = SimTime::at(1, 12, 0);
    let mut end = None;
    let report = run_with_hook(&config(days, Vec::new()), &registry, |sim| {
        sim.drain_rent_events();
        if sim.now() == dissolved {
            let households = &sim.world().resource::<Households>().0;
            let gone = households.values().find(|h| h.unit == "b_flat_1").unwrap();
            for id in gone.members.clone() {
                assert!(sim.despawn_agent(id));
            }
        }
        if sim.now() == SimTime::at(days, 0, 0) {
            end = Some((sim.contracts().clone(), sim.ledger().clone()));
        }
    })
    .unwrap();
    let (contracts, ledger) = end.unwrap();
    let all = || contracts.active.values().chain(contracts.ended.values());
    let days = || report.days.iter().map(|d| &d.rent);
    let sum = |of: fn(&RentMetrics) -> u64| days().map(of).sum::<u64>();
    let cents = |of: fn(&RentMetrics) -> Money| days().map(of).sum::<Money>();
    let stats = |of: fn(&ContractStats) -> u32| all().map(|c| u64::from(of(&c.stats))).sum::<u64>();
    let stat_cents = |of: fn(&ContractStats) -> Money| all().map(|c| of(&c.stats)).sum::<Money>();

    let counters = &contracts.counters;
    assert_eq!(sum(|r| r.charges), stats(|s| s.charges));
    assert_eq!(sum(|r| r.on_time), stats(|s| s.on_time));
    assert_eq!(sum(|r| r.late), stats(|s| s.late));
    assert_eq!(sum(|r| r.reminders), counters.reminders);
    assert_eq!(sum(|r| r.second_reminders), counters.second_reminders);
    assert_eq!(sum(|r| r.terminations), counters.terminations);
    assert_eq!(cents(|r| r.paid), stat_cents(|s| s.paid));
    assert_eq!(cents(|r| r.fees), stat_cents(|s| s.fees));
    assert_eq!(cents(|r| r.written_off), stat_cents(|s| s.written_off));
    assert_eq!(
        cents(|r| r.gross_by_owner.values().sum()),
        cents(|r| r.paid)
    );
    let utilities = cents(|r| r.utilities_by_owner.values().sum());
    assert_eq!(utilities, stat_cents(|s| s.utilities_paid));
    assert_eq!(utilities, ledger.outflow(FlowCategory::Utilities));

    // Jede Art von Ende und jede Stufe kam vor, am richtigen Tag.
    let on = |of: fn(&RentMetrics) -> u64| -> Vec<u64> {
        let hit = report.days.iter().filter(|d| of(&d.rent) > 0);
        hit.map(|d| d.day).collect()
    };
    assert_eq!(on(|r| r.charges), [1, 8]);
    assert_eq!(on(|r| r.reminders)[0], 2);
    assert_eq!(on(|r| r.second_reminders)[0], 3);
    assert_eq!(on(|r| r.terminations)[0], 4);
    assert_eq!(on(|r| r.evictions)[0], 5);
    assert_eq!(on(|r| r.dissolutions), [2]);
    assert_eq!(sum(|r| r.dissolutions), 1);
    let ended = contracts.ended.len() as u64;
    assert_eq!(sum(|r| r.evictions) + 1, ended);
    assert!(cents(|r| r.fees).is_positive());
    assert!(cents(|r| r.written_off).is_positive());

    // Bestände am letzten Tag: `c_flat_3` stand schon vorher leer.
    let last = &report.days.last().unwrap().rent;
    assert_eq!(last.vacant, 1 + ended);
    let deposit = Money::from_euros(144);
    assert_eq!(last.deposits, deposit.times(contracts_total - ended as u32));
    assert_eq!(last.arrears.len(), contracts.active.len());
    for c in contracts.active.values() {
        assert_eq!(last.arrears[&c.unit.0], c.arrears);
        assert_eq!(last.dunning[&c.unit.0], c.dunning.level());
    }
}

/// Issue #55: Wer mitten im Lauf auszieht, fehlt danach nicht in der Schicht.
/// Die Schichten davor zählen. Bei der Auflösung des Haushalts zählt auch die laufende bis
/// dahin, am Tag der Räumung gibt es keine.
#[test]
fn departed_resident_skips_attendance() {
    let registry = registry();
    let contract = city_sim::contract_id("mini", "a_flat_5");
    let config = config(
        3,
        vec![Expectation::ShiftAttendance {
            min_share: 0.9,
            roles: BTreeMap::new(),
        }],
    );
    let (sim, _) = build_world(&config, &registry).unwrap();
    let residents = residents_of(&sim, &registry);
    let home = sim.contracts().active[&contract].tenant;
    let baker = |r: &Resident| r.household == Some(home) && r.role.as_deref() == Some("baker");
    let (&baker, _) = residents.iter().find(|(_, r)| baker(r)).unwrap();
    // Die Schicht am Dienstag läuft von 05:00 bis 13:00.
    for (cause, leaves) in [
        (EndCause::Eviction, SimTime::at(1, 8, 0)),
        (EndCause::Dissolved, SimTime::at(1, 10, 0)),
    ] {
        let mut contracts = Contracts::default();
        let report = run_with_hook(&config, &registry, |sim| {
            sim.drain_rent_events();
            let first = sim.now() == SimTime::at(0, 0, SAMPLE_MINUTES);
            if first && cause == EndCause::Eviction {
                assert!(sim.force_eviction_for_test(contract, leaves));
            }
            if sim.now() == leaves && cause == EndCause::Dissolved {
                let members = sim.world().resource::<Households>().0[&home]
                    .members
                    .clone();
                assert!(members.into_iter().all(|id| sim.despawn_agent(id)));
            }
            contracts = sim.contracts().clone();
        })
        .unwrap();
        assert_eq!(contracts.ended[&contract].ended, Some((leaves, cause)));
        assert_eq!(report.violations, Vec::new(), "{cause:?}");

        // Ohne einen einzigen Task fehlt der Bäcker nur an den Tagen, an denen er
        // noch da war. Am Tag der Räumung hat er keine Schicht mehr (Notiz 0080).
        let mut missing = Vec::new();
        check_attendance(
            &config,
            &registry,
            &residents,
            &SickDays::new(),
            &departures(&contracts),
            &[],
            0.9,
            &BTreeMap::new(),
            &|id: AgentId| id.to_string(),
            &|_| None,
            &mut missing,
        );
        let label = Some(baker.to_string());
        let missing = missing.iter().filter(|v| v.agent == label);
        let expected: &[u64] = match cause {
            EndCause::Eviction => &[1],
            _ => &[1, 2],
        };
        assert_eq!(missing.map(|v| v.day).collect::<Vec<_>>(), expected);
    }
}

/// Setzt der Flaschensammler aus (Notiz 0081), bleibt Leergut liegen, und die Stadtreinigung
/// räumt es nach drei vollen Tagen, wie im Report steht.
#[test]
fn street_cleaning_without_a_collector() {
    let (config, registry) = scenario_with("mini_7_tage.ron", |def| {
        let home = city_content::HouseholdOverride {
            member_roles: BTreeMap::from([(3, "unemployed".to_owned())]),
            ..Default::default()
        };
        def.households.insert("a_flat_1".into(), home);
    });
    let report = run(&config, &registry).unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    let csv = report.to_csv();
    assert!(csv.contains("\n5,entsorgt_stueck,beer_empty,"));
    for d in &report.days {
        let loose = &d.goods.loose;
        assert!(loose.max_per_public_room <= 40, "{d:?}");
        assert!(loose.disposed.keys().all(|good| good.ends_with("_empty")));
        let cleared: u64 = loose.disposed.values().sum();
        assert_eq!(d.deposit.fates.cleared, cleared);
    }
}

/// Issue #79: Eine Rolle ohne feste Arbeitszeit zählt nicht für `ShiftAttendance`,
/// dieselbe Rolle mit fester schon, je Schicht einmal.
#[test]
fn roles_without_fixed_hours_skip_attendance() {
    let mut registry = registry();
    let resident = Resident {
        since: SimTime::ZERO,
        role: Some("bottle_collector".into()),
        duty_tags: Vec::new(),
        household: None,
        workplace: BTreeSet::new(),
    };
    let residents = BTreeMap::from([(AgentId(1), resident)]);
    let missing = |registry: &Registry| {
        let mut missing = Vec::new();
        check_attendance(
            &config(7, Vec::new()),
            registry,
            &residents,
            &SickDays::new(),
            &BTreeMap::new(),
            &[],
            0.9,
            &BTreeMap::new(),
            &|id: AgentId| id.to_string(),
            &|_| None,
            &mut missing,
        );
        missing.len()
    };
    assert_eq!(missing(&registry), 0);
    let role = registry.roles.get_mut("bottle_collector").unwrap();
    role.fixed_hours = true;
    assert_eq!(missing(&registry), 6 * 2, "Montag bis Samstag");
}

/// Ein eigener Anteil für die Bäcker gilt nur für sie (Issue #167): Arbeitet niemand,
/// fallen alle anderen auf, und die Bäcker auch, sobald sie überhaupt etwas tun müssen.
#[test]
fn attendance_share_of_a_role() {
    let registry = registry();
    let config = config(3, Vec::new());
    let (sim, _) = build_world(&config, &registry).unwrap();
    let residents = residents_of(&sim, &registry);
    let missing = |baker: Option<f32>| {
        let mut missing = Vec::new();
        check_attendance(
            &config,
            &registry,
            &residents,
            &SickDays::new(),
            &BTreeMap::new(),
            &[],
            0.9,
            &baker
                .map(|share| ("baker".into(), share))
                .into_iter()
                .collect(),
            &|id: AgentId| residents[&id].role.clone().unwrap(),
            &|_| None,
            &mut missing,
        );
        let (bakers, others): (Vec<_>, Vec<_>) = missing
            .into_iter()
            .partition(|v| v.agent.as_deref() == Some("baker"));
        (bakers.len(), others.len())
    };
    let (bakers, others) = missing(None);
    assert!(bakers > 0 && others > 0);
    assert_eq!(missing(Some(0.0)), (0, others));
    assert_eq!(missing(Some(0.1)), (bakers, others));
}

/// Issue #55: „Miete pünktlich“ nennt Wohnung, Betrag, Fälligkeit und Mahnstufe,
/// einmal je Tag mit Rückstand. Eine zu teure Wohnung (2.000 € kalt) reicht dafür.
/// Löst sich der Haushalt am Zahltag auf, zählt der Rückstand davor.
#[test]
fn rent_on_time_reports_contract_and_amount() {
    let mut registry = registry_with_early_rent();
    let mut def = registry.district("mini").unwrap().clone();
    def.id = "mini_x".into();
    let units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.into_iter().find(|u| u.id == "b_flat_1").unwrap();
    flat.rent = Some(Money::from_euros(2_000));
    registry.insert_district(def).unwrap();
    let contract = city_sim::contract_id("mini_x", "b_flat_1");
    for dissolves in [false, true] {
        let mut config = config(2, vec![Expectation::RentOnTime]);
        config.districts = vec!["mini_x".into()];
        let mut arrears = BTreeMap::new();
        let report = run_with_hook(&config, &registry, |sim| {
            let Some(c) = sim.contracts().active.get(&contract) else {
                return;
            };
            arrears.insert(sim.now(), c.arrears);
            if dissolves && sim.now() == SimTime::at(0, 12, 0) {
                let members = sim.world().resource::<Households>().0[&c.tenant]
                    .members
                    .clone();
                assert!(members.into_iter().all(|id| sim.despawn_agent(id)));
            }
        })
        .unwrap();
        let message = |day: u64, stage: u32| {
            let owed = arrears[&SimTime::at(day - 1, 12, 0)];
            assert!(owed.is_positive());
            format!(
                "Tag {day}, Regel „Miete pünktlich“: `mini_x/b_flat_1` hat {owed} Rückstand \
                 seit Tag 1 08:00, Mahnstufe {stage}"
            )
        };
        let mut expected = vec![message(1, 0)];
        if !dissolves {
            expected.push(message(2, 1));
        }
        let found: Vec<String> = report.violations.iter().map(ToString::to_string).collect();
        assert_eq!(found, expected);
    }
}

/// „Miete pünktlich“ gilt für Bewohner: Kann der Spieler nicht zahlen, ist das kein
/// Verstoß, auch nicht an dem Tag, an dem er mit Rückstand geht. Die Buchungen im
/// Report enthalten ihn, der Leerstand nicht.
#[test]
fn rent_on_time_leaves_the_player_out() {
    let mut registry = registry_with_early_rent();
    let mut def = registry.district("mini").unwrap().clone();
    def.id = "mini_x".into();
    let units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.into_iter().find(|u| u.id == "a_flat_2").unwrap();
    flat.rent = Some(Money::from_euros(2_000));
    registry.insert_district(def).unwrap();
    let contract = city_sim::contract_id("mini_x", "a_flat_2");
    for leaves in [false, true] {
        let mut config = config(2, vec![Expectation::RentOnTime]);
        config.districts = vec!["mini_x".into()];
        config.player = Some(PlayerStartDef::default());
        let mut owed = Money::ZERO;
        let report = run_with_hook(&config, &registry, |sim| {
            if sim.now() != SimTime::at(0, 12, 0) {
                return;
            }
            owed = sim.contracts().active[&contract].arrears;
            if leaves {
                assert!(sim.despawn_agent(sim.player().unwrap()));
            }
        })
        .unwrap();
        assert!(owed.is_positive());
        assert_eq!(report.violations, Vec::new());
        let rent = &report.days[0].rent;
        assert_eq!((rent.charges, rent.on_time, rent.late), (14, 13, 1));
        assert_eq!(
            (rent.vacant, rent.arrears.len()),
            (1, 14 - usize::from(leaves))
        );
    }
}
