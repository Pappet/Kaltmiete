use super::*;
use std::path::PathBuf;

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn registry() -> Registry {
    Registry::load_dir(repo("content")).unwrap()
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
    assert_eq!(config.expectations.len(), 4);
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

/// Jede Regel schlägt an, wenn ihre Schwelle unerreichbar ist.
#[test]
fn every_rule_can_fail() {
    let registry = registry();
    let report = run(
        &config(
            1,
            vec![
                Expectation::TaskDuration {
                    max_minutes: 10,
                    allowed_tags: vec!["sleep".into(), "work".into()],
                },
                Expectation::ShiftAttendance { min_share: 1.5 },
                Expectation::CriticalNeeds {
                    needs: vec!["fun".into()],
                    below: 101.0,
                    max_minutes: 60,
                },
            ],
        ),
        &registry,
    )
    .unwrap();
    assert_eq!(
        rules(&report),
        BTreeSet::from(["Task-Dauer", "Schichtzeit", "kritische Bedürfnisse"])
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

#[test]
fn scenario_with_unknown_district_is_rejected() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::load(repo("scenarios/mini_7_tage.ron")).unwrap();
    scenario.district = "nirgendwo".into();
    assert!(scenario.apply(&mut registry).is_err());
}

/// Lasttest #17: Das Szenario legt zehn Exemplare des Mini-Viertels an
/// (300 Bewohner, 14 Tage).
#[test]
fn load_scenario_has_ten_districts() {
    let (config, registry) = scenario("last_300.ron");
    assert_eq!(config.days, 14);
    assert_eq!(config.districts.len(), 10);
    assert_eq!(config.districts[9], "mini_10");
    for id in &config.districts {
        assert!(registry.district(id).is_some(), "{id}");
    }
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

/// Profil #42 (Feature `profile`): Mit Profil-Layer simuliert der Runner
/// bitgleich, und jedes System der Simulation erscheint einmal je
/// Schedule-Lauf im Profil.
#[cfg(feature = "profile")]
#[test]
fn profile_keeps_the_simulation() {
    use crate::profile::ProfileLayer;
    use tracing_subscriber::layer::SubscriberExt as _;

    let registry = registry();
    let config = config(2, Vec::new());
    let plain = run(&config, &registry).unwrap();
    let layer = ProfileLayer::default();
    let subscriber = tracing_subscriber::registry().with(layer.clone());
    // Die Welt entsteht im Gültigkeitsbereich des Subscribers, sonst blieben
    // die System-Spans stumm (`bevy_ecs` legt sie beim Hinzufügen der Systeme
    // an).
    let profiled =
        tracing::subscriber::with_default(subscriber, || run(&config, &registry).unwrap());
    assert_eq!(profiled, plain);
    let runs: u64 = plain.days.iter().map(|d| d.schedule_runs).sum();
    let stats = layer.snapshot();
    for key in [
        "schedule DefaultSchedule",
        "system apply_intents",
        "system wake_agents",
        "system decide_actions",
        "system advance_travel",
        "system advance_interactions",
        "system generate_day_plans_system",
    ] {
        assert_eq!(stats.get(key).map(|s| s.count), Some(runs), "{key}");
    }
    assert!(stats["decide_evaluate_agent"].count > 0);
    assert!(stats["decide_evaluate"].count <= runs);
}
