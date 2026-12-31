//! Modi, die sich nicht vertragen, melden das (Issue #254), statt einen still
//! auszulassen.

use std::process::Command;

fn refused(args: &[&str]) -> String {
    let content = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
    let mut command = Command::new(env!("CARGO_BIN_EXE_city_headless"));
    let out = command.args(["--content", content]).args(args).output();
    let out = out.expect("city_headless startet");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
    assert!(out.stdout.is_empty(), "{args:?}");
    stderr
}

#[test]
fn modi_schliessen_sich_nicht_still_aus() {
    for (args, named) in [
        (
            &["--perf", "days", "--check-determinism"][..],
            "--check-determinism",
        ),
        (&["--report", "csv", "--perf", "ticks"], "--report"),
        (
            &["--validate", "--check-determinism"],
            "--check-determinism",
        ),
        (&["--perf", "days", "--validate"], "--perf"),
        (&["--validate", "--days", "3"], "--days"),
        (&["--tick-budget-ms", "4"], "--perf ticks"),
        (&["--package", "paket"], "--replay"),
        (&["--package", "paket", "--validate"], "--replay"),
        (
            &["--replay", "x.jsonl", "--package", "paket", "--days", "3"],
            "--days",
        ),
        (&["--perf", "days", "--tick-budget-ms", "4"], "--perf ticks"),
    ] {
        let error = refused(args);
        assert!(error.contains(named), "{args:?}: {error}");
    }
}

#[test]
fn tick_budget_ist_eine_dauer() {
    for budget in ["-1", "nan", "inf", "1e300", "acht"] {
        let error = refused(&["--perf", "ticks", "--tick-budget-ms", budget]);
        assert!(error.contains("--tick-budget-ms"), "{budget}: {error}");
        assert!(!error.contains("panicked"), "{budget}: {error}");
    }
}
