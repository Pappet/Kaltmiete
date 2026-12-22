//! `city_headless --nav` (Issue #119): Die Raster-Navigation ändert ohne
//! Agenten in LOD 0 keinen Hash; mehrere Viertel lehnt der Runner ab.

use std::path::Path;
use std::process::{Command, Output};

fn headless(args: &[&str]) -> Output {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Command::new(env!("CARGO_BIN_EXE_city_headless"))
        .arg("--content")
        .arg(content)
        .args(args)
        .output()
        .expect("city_headless startet")
}

#[test]
fn grid_nav_keeps_the_output() {
    let plain = headless(&["--days", "1"]);
    let grid = headless(&["--days", "1", "--nav", "grid"]);
    assert!(grid.status.success(), "{grid:?}");
    let stdout = String::from_utf8_lossy(&plain.stdout);
    assert!(stdout.contains("\"hash\""), "{stdout}");
    assert_eq!(String::from_utf8_lossy(&grid.stdout), stdout);
}

#[test]
fn several_districts_and_unknown_values_exit_with_two() {
    for (args, message) in [
        (vec!["--nav", "grid", "--copies", "2"], "nur ein Viertel"),
        (
            vec!["--nav", "grid", "--copies", "2", "--perf", "days"],
            "nur ein Viertel",
        ),
        (vec!["--nav", "quatsch"], "unbekannte Navigation `quatsch`"),
        (vec!["--nav"], "--nav erwartet einen Wert"),
    ] {
        let out = headless(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}
