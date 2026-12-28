//! Profil #42 in einem eigenen Test-Binary (eigener Prozess): Das Interesse
//! eines `tracing`-Callsites ist prozessweit. Erzeugt ein paralleler Test die
//! System-Spans von `bevy_ecs` ohne Subscriber, bleiben sie hier stumm, und
//! das Profil zählt nichts (zuerst sichtbar mit den Geld-Tests aus #50).
#![cfg(feature = "profile")]

use city_content::Registry;
use city_headless::profile::ProfileLayer;
use city_headless::{NavMode, RunConfig, run};
use std::path::PathBuf;
use tracing_subscriber::layer::SubscriberExt as _;

fn registry() -> Registry {
    Registry::load_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn config(days: u64) -> RunConfig {
    RunConfig {
        name: "Test".into(),
        districts: vec!["mini".into()],
        seed: 1,
        days,
        load_agents: 0,
        expectations: Vec::new(),
        nav: NavMode::Off,
        intents: Vec::new(),
        player: None,
        start: None,
    }
}

/// Profil #42 (Feature `profile`): Mit Profil-Layer simuliert der Runner
/// bitgleich, und jedes System der Simulation erscheint einmal je
/// Schedule-Lauf im Profil.
#[test]
fn profile_keeps_the_simulation() {
    let registry = registry();
    let config = config(2);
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
        "system advance_tasks",
        "system advance_interactions",
        "system generate_day_plans_system",
        // Periodische Systeme seit 2.4 bis 2.6 (Issue #88).
        "system weekly_payments",
        "system rent_tick",
        "system business_tick",
        "system household_tick",
        "system satisfaction_tick",
    ] {
        assert_eq!(stats.get(key).map(|s| s.count), Some(runs), "{key}");
    }
    assert!(stats["decide_evaluate_agent"].count > 0);
    assert!(stats["decide_evaluate"].count <= runs);
}
