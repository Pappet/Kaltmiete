//! Der Testspieler (Issue #167, Notiz 0065): `testspieler.ron`, 15 Tage im Autopilot ohne
//! Stelle zu Beginn, auf den Seeds 1–3. Was er schaffen muss, steht als Erwartung im
//! Szenario; hier stehen die Rechnung dazu, die Zusage, die Defekte und die Gegenproben.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test testspieler -- --nocapture

use city_content::{GIG_PALLET_TAG, ObjectOverride, Registry, ScenarioDef};
use city_core::{Money, SimTime};
use city_headless::{PlayerMetrics, Report, RunConfig, build_world, run};
use city_sim::SimWorld;
use city_sim::maintenance::MaintenanceEventKind as Repair;
use city_sim::object_id;
use city_sim::player::MessageKind;
use std::path::PathBuf;

fn scenario(seed: u64) -> (ScenarioDef, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/testspieler.ron")).unwrap();
    scenario.seed = seed;
    (scenario, registry)
}

fn config(scenario: &ScenarioDef, registry: &mut Registry) -> RunConfig {
    scenario.apply(registry).unwrap();
    RunConfig::from_scenario(scenario)
}

/// `extras`: Verdient er neben der Stelle etwas, mit Gelegenheitsjobs und Pfand?
fn report(scenario: &ScenarioDef, mut registry: Registry, extras: bool) -> Report {
    let config = config(scenario, &mut registry);
    if !extras {
        registry.tasks.remove(city_content::FORAGE_TASK).unwrap();
        for object in registry.objects.values_mut() {
            object.tags.retain(|tag| tag != GIG_PALLET_TAG);
            object.interactions.retain(|id| !id.starts_with("gig."));
        }
    }
    run(&config, &registry).unwrap()
}

fn days(report: &Report) -> Vec<&PlayerMetrics> {
    let days = report.days.iter();
    days.map(|d| d.player.as_ref().unwrap()).collect()
}

/// Die Regeln, gegen die ein Lauf verstößt, je einmal.
fn broken_rules(report: &Report) -> Vec<&str> {
    let mut rules: Vec<&str> = report.violations.iter().map(|v| v.rule.as_str()).collect();
    rules.sort_unstable();
    rules.dedup();
    rules
}

/// Er bewirbt sich am ersten Tag, arbeitet jede Schicht und zahlt beide Mieten, mit
/// Gelegenheitsjobs und auch allein vom Lohn der Stelle. Jede Einnahme und Ausgabe des Reports
/// steckt in der Kasse.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn lebt_von_seiner_arbeit() {
    for (seed, gigs) in (1..=3).flat_map(|seed| [(seed, true), (seed, false)]) {
        let (scenario, registry) = scenario(seed);
        let start = registry.balance.player.balance;
        let report = report(&scenario, registry, gigs);
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        let days = days(&report);
        let mut funds = start;
        for (day, m) in (1..).zip(&days) {
            let sum = |sums: &std::collections::BTreeMap<_, Money>| sums.values().copied().sum();
            let (income, expenses): (Money, Money) = (sum(&m.income), sum(&m.expenses));
            funds += income - expenses;
            assert_eq!(m.funds, Some(funds), "Seed {seed}, Tag {day}");
            println!(
                "Seed {seed}, Tag {day}: {funds}, ein {:?}, aus {:?}, {} min im Betrieb, \
                 kritisch {:?}",
                m.income, m.expenses, m.shift_minutes, m.critical_hours
            );
        }
        assert_eq!(days[0].messages.get("zusage"), Some(&1));
        // Tag 1 ist ein Montag, die erste Schicht am Dienstag.
        let shifts: Vec<u64> = days.iter().map(|m| m.shifts).collect();
        assert_eq!(shifts, [0, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 1, 0, 0, 1]);
        let jobs: u64 = days.iter().map(|m| m.gigs).sum();
        println!("Seed {seed}: {jobs} Gelegenheitsjobs");
        assert_eq!(jobs > 0, gigs, "Seed {seed}: {jobs} Jobs");
        for (day, wage) in [(8, 21_200), (15, 26_500)] {
            let paid = &days[day - 1];
            assert_eq!(paid.income.get("lohn"), Some(&Money(wage)));
            assert_eq!(paid.expenses.get("miete"), Some(&Money(12_425)));
            // Vor der Miete lag mehr da, als sie und der Grundbedarf brauchen.
            let before = days[day - 2].funds.unwrap() + Money(wage);
            println!("Seed {seed}, Tag {day}: {before} vor der Miete");
            assert!(before > Money(12_425 + 15_000));
        }
    }
}

/// Ohne offene Stelle ist das nicht zu schaffen: Er lebt von der Sozialleistung, und ohne
/// Gelegenheitsjobs und Pfand reicht sie nicht für die zweite Miete. Er beginnt mit 30 € weniger, denn
/// mit dem vollen Startgeld zahlt er sie auf einzelnen Seeds gerade noch (Notiz 0067). Ohne
/// Autopilot versorgt er sich nicht. Beides melden die Erwartungen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn erwartungen_schlagen_an() {
    let without_opening = |seed, extras| {
        let (mut scenario, mut registry) = scenario(seed);
        let less = registry.balance.player.balance - Money(3_000);
        scenario.player.as_mut().unwrap().balance = Some(less);
        let bakery = registry.businesses.get_mut("bakery").unwrap();
        bakery.openings.clear();
        report(&scenario, registry, extras)
    };
    for seed in 1..=3 {
        let found = without_opening(seed, false);
        let rules = ["Spieler lebt von Arbeit", "Spieler zahlt Miete"];
        assert_eq!(broken_rules(&found), rules, "Seed {seed}");
        let first = &found.violations[0];
        assert_eq!(first.message, "Einnahme `sozialleistung`: 150,00 €");
        assert_eq!((first.day, first.at), (8, SimTime::at(7, 8, 10)));

        let found = without_opening(seed, true);
        assert_eq!(broken_rules(&found), ["Spieler lebt von Arbeit"]);
    }

    let (mut scenario, registry) = scenario(1);
    scenario.player.as_mut().unwrap().autopilot = false;
    let found = report(&scenario, registry, true);
    let rules = ["Spieler lebt von Arbeit", "Spieler überlebt"];
    assert_eq!(broken_rules(&found), rules);
}

/// Geht der Heizkörper mitten im Lauf kaputt, meldet er ihn, auch mit Stelle, und jeden
/// anderen Defekt seiner Wohnung auch.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn meldet_defekte() {
    for seed in 1..=3 {
        let (mut scenario, mut registry) = scenario(seed);
        let worn = ObjectOverride {
            condition: Some(0),
            ..ObjectOverride::default()
        };
        scenario.objects.insert("a_flat_2_radiator".into(), worn);
        let config = config(&scenario, &mut registry);
        let (mut sim, _) = build_world(&config, &registry).unwrap();
        let id = sim.player().unwrap();
        let (mut failed, mut reported) = (Vec::new(), Vec::new());
        let end = SimTime::at(config.days, 0, 0);
        while sim.now() < end {
            sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
            for event in sim.drain_maintenance_events() {
                match event.kind {
                    Repair::Reported {
                        defect, reporter, ..
                    } if reporter == id => reported.push((defect, event.at)),
                    Repair::Failed { object, defect, .. } => {
                        failed.push((object, defect, event.at));
                    }
                    _ => {}
                }
            }
        }
        let radiator = object_id("mini", "a_flat_2_radiator");
        let (_, defect, at) = *failed.iter().find(|f| f.0 == radiator).expect("nie kaputt");
        let (_, seen) = *reported
            .iter()
            .find(|r| r.0 == defect)
            .expect("nie gemeldet");
        println!("Seed {seed}: Heizkörper kaputt {at}, gemeldet {seen}");
        assert!(sim.player_job().is_some());
        assert!(seen - at <= SimTime::TICKS_PER_DAY, "{at} bis {seen}");
    }
}

/// Voller Lauf gleich Ereignissprung über Bewerbung, Schichten und beide Zahltage.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_sprung() {
    let (scenario, mut registry) = scenario(1);
    let config = config(&scenario, &mut registry);
    let [mut full, mut fast] = [(); 2].map(|()| build_world(&config, &registry).unwrap().0);
    let from = full.now().ticks() / SimTime::TICKS_PER_HOUR;
    for hour in from + 1..=config.days * 24 {
        let at = SimTime(hour * SimTime::TICKS_PER_HOUR);
        full.run_until(at, false);
        fast.run_until(at, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{at}");
    }
    let hired = |sim: &SimWorld| {
        let kinds = sim.player_messages().map(|m| &m.kind);
        kinds
            .filter(|k| matches!(k, MessageKind::Hired { .. }))
            .count()
    };
    assert_eq!((hired(&full), hired(&fast)), (1, 1));
}
