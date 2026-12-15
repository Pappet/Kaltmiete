//! `city_headless --validate` (Issue #59): Exit-Code 0 für den ausgelieferten
//! Content, ungleich 0 für ein kaputtes Fixture außerhalb von `content/`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn validate(content: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_city_headless"))
        .args(["--validate", "--content"])
        .arg(content)
        .output()
        .expect("city_headless startet")
}

fn copy_dir(from: &Path, to: &Path) {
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

#[test]
fn shipped_content_validates_with_exit_code_zero() {
    let out = validate(&content_dir());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("0 Fehler"), "{stdout}");
}

/// Kaputtes Fixture: Die Wohnung `a_flat_1` bekommt eine zweite Tür zum
/// Gehweg (Regel 3), der Herd fehlt (Regel 4). Beide Befunde erscheinen.
#[test]
fn broken_fixture_fails_with_all_findings() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("validate_cli_broken");
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&content_dir(), &dir);
    let mini = dir.join("districts/mini.ron");
    let text = std::fs::read_to_string(&mini).unwrap();
    let text = text
        .replacen(
            "    portals: [\n",
            "    portals: [\n        PortalDef(a: \"a_flat_1_bath\", b: \"sidewalk_a\", kind: Door(lockable: true)),\n",
            1,
        )
        .replacen(
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\"),",
            "",
            1,
        );
    std::fs::write(&mini, text).unwrap();

    let out = validate(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("Fehler [Regel 3] Viertel `mini` › a_flat_1"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Fehler [Regel 4] Viertel `mini` › a_flat_1"),
        "{stdout}"
    );
    assert!(stdout.contains("2 Fehler"), "{stdout}");
}
