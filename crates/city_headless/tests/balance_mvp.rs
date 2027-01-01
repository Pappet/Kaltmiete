//! Das Balance-Profil `balance_mvp.ron` (M5, Notiz 0099) auf den Seeds 1–8: Der Testspieler kauft
//! das erste Haus an Tag 8, niemand im Viertel rutscht ab, und das Haus trägt sich auch in
//! schlechten Wochen.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test balance_mvp -- --nocapture

use city_content::{GIG_PALLET_TAG, HouseholdOverride, ObjectOverride, Registry, ScenarioDef};
use city_core::Money;
use city_headless::{PlayerMetrics, Report, RunConfig, run};
use std::path::PathBuf;

/// Vorher festgelegt, nicht ausgesucht.
const SEEDS: std::ops::RangeInclusive<u64> = 1..=8;
/// Montag, der erste Zahltag.
const BOUGHT: usize = 8;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scenario(seed: u64) -> ScenarioDef {
    let file = root().join("scenarios/balance_mvp_29_tage.ron");
    let mut scenario = ScenarioDef::load(file).unwrap();
    scenario.seed = seed;
    scenario
}

fn report(scenario: &ScenarioDef, change: impl Fn(&mut Registry)) -> Report {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    change(&mut registry);
    run(&RunConfig::from_scenario(scenario), &registry).unwrap()
}

fn days(report: &Report) -> Vec<&PlayerMetrics> {
    let days = report.days.iter();
    days.map(|d| d.player.as_ref().unwrap()).collect()
}

/// Erster Spieltag, auf den `found` passt.
fn first(days: &[&PlayerMetrics], found: impl Fn(&PlayerMetrics) -> bool) -> Option<usize> {
    days.iter().position(|d| found(d)).map(|i| i + 1)
}

fn offered(day: &PlayerMetrics) -> bool {
    day.messages.contains_key("hausangebot")
}

/// Kauf an Tag 8, danach drei Zahltage ohne offene Rate. Alle Erwartungen des Szenarios halten:
/// Kein Bewohner zahlt zu spät, zieht aus oder gerät in Not, und jeder Betrieb öffnet.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn erstes_haus_nach_sieben_tagen() {
    for seed in SEEDS {
        let report = report(&scenario(seed), |_| {});
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {}",
            report.violations[0]
        );
        let days = days(&report);
        let (offer, bought) = (first(&days, offered), first(&days, |d| d.house.is_some()));
        let funds = |day: usize| days[day - 1].funds.unwrap();
        println!(
            "Seed {seed}: Angebot an Tag {offer:?}, Kauf an Tag {bought:?}, Kasse Tag 7 {}, \
             nach dem Kauf {}, Tag 15 {}, Tag 29 {}",
            funds(7),
            funds(BOUGHT),
            funds(15),
            funds(29)
        );
        assert!(offer.is_some_and(|day| day <= BOUGHT), "Seed {seed}");
        assert_eq!(bought, Some(BOUGHT), "Seed {seed}");
        for day in BOUGHT..=days.len() {
            let house = days[day - 1].house.expect("er behält es");
            assert_eq!((house.open, house.tenants), (Money::ZERO, 2), "Tag {day}");
        }
        // Von Zahltag zu Zahltag wird er reicher.
        assert!(
            funds(15) < funds(22) && funds(22) < funds(29),
            "Seed {seed}"
        );
    }
}

/// Gegenprobe: Mit der normalen Balance hängt bis dahin kein Angebot, der Kauf scheitert.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn ohne_profil_kein_haus() {
    let mut scenario = scenario(1);
    scenario.balance = None;
    let report = report(&scenario, |_| {});
    let days = days(&report);
    assert_eq!(first(&days, offered), None);
    assert_eq!(first(&days, |d| d.house.is_some()), None);
}

/// Nur mit der Stelle, ohne Gelegenheitsjobs und Pfand, kommt das Angebot spätestens am
/// zweiten Zahltag.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn nur_mit_der_stelle() {
    for seed in SEEDS {
        let mut scenario = scenario(seed);
        scenario.days = 15;
        scenario.expectations.clear();
        scenario.player.as_mut().unwrap().no_foraging = true;
        let report = report(&scenario, |registry| {
            for object in registry.objects.values_mut() {
                object.tags.retain(|tag| tag != GIG_PALLET_TAG);
                object.interactions.retain(|id| !id.starts_with("gig."));
            }
        });
        let days = days(&report);
        assert_eq!(days.iter().map(|d| d.gigs).sum::<u64>(), 0);
        let offer = first(&days, offered);
        println!(
            "Seed {seed}: Angebot an Tag {offer:?}, Kasse Tag 8 {}",
            days[7].funds.unwrap()
        );
        assert!(offer.is_some(), "Seed {seed}");
    }
}

/// Alles auf einmal und fünf Zahltage lang: Er hat weder Stelle noch Sozialleistung, die Mieter in
/// C2 sind arbeitslos und im Rückstand, beide Heizungen und ein Herd sind fast verschlissen. Er lebt von Mieten,
/// Gelegenheitsjobs und Pfand, und keine Rate bleibt offen. Mit 500 € beginnt er, damit er
/// trotzdem an Tag 8 kaufen kann.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn haus_traegt_sich_in_schlechten_wochen() {
    for seed in SEEDS {
        let mut scenario = scenario(seed);
        scenario.days = 43;
        let player = scenario.player.as_mut().unwrap();
        player.balance = Some(Money::from_euros(500));
        (player.no_openings, player.no_benefit) = (true, true);
        let poor = HouseholdOverride {
            members: Some(vec!["unemployed".into(); 2]),
            balance: Some(Money::ZERO),
            housing_benefit: Some(false),
            ..HouseholdOverride::default()
        };
        scenario.households.insert("c_flat_2".into(), poor);
        for object in ["c_flat_1_radiator", "c_flat_2_radiator", "c_flat_1_stove"] {
            let worn = ObjectOverride {
                condition: Some(10),
                ..ObjectOverride::default()
            };
            scenario.objects.insert(object.into(), worn);
        }
        let report = report(&scenario, |_| {});
        // Nur die Mieter zahlen zu spät, er nicht.
        let other = report
            .violations
            .iter()
            .find(|v| v.rule != "Miete pünktlich");
        assert!(other.is_none(), "Seed {seed}: {}", other.unwrap());
        let days = days(&report);
        assert!(days.iter().all(|d| !d.income.contains_key("lohn")));
        let owned = &days[BOUGHT - 1..];
        for (day, d) in (BOUGHT..).zip(owned) {
            let house = d.house.expect("er behält es");
            assert_eq!(house.open, Money::ZERO, "Seed {seed}, Tag {day}");
        }
        assert!(owned[0].house.unwrap().rent_arrears.is_positive());
        let least = owned.iter().filter_map(|d| d.funds).min().unwrap();
        println!(
            "Seed {seed}: kleinste Kasse nach dem Kauf {least}, Tag 43 {}",
            days[42].funds.unwrap()
        );
    }
}
