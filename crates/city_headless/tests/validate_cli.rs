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
    assert!(stdout.contains("0 Fehler, 0 Warnungen"), "{stdout}");
}

/// Kopie von `content/` unter `name`, in der Datei `file` verändert.
fn fixture_in(name: &str, file: &str, edit: impl FnOnce(String) -> String) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&content_dir(), &dir);
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = edit(text.clone());
    assert_ne!(edited, text, "Fixture `{name}` ändert nichts");
    std::fs::write(&path, edited).unwrap();
    dir
}

/// Kopie von `content/` unter `name`, in `districts/mini.ron` verändert.
fn fixture(name: &str, edit: impl FnOnce(String) -> String) -> PathBuf {
    fixture_in(name, "districts/mini.ron", edit)
}

/// Kaputtes Fixture: Die Wohnung `a_flat_1` bekommt eine zweite Tür zum
/// Gehweg (Regel 3), der Herd fehlt (Regel 4). Beide Befunde erscheinen.
/// Die Tür hat eine Position auf der gemeinsamen Kante Bad ↔ Gehweg, sonst
/// käme Regel 2 dazu (Issue #116).
#[test]
fn broken_fixture_fails_with_all_findings() {
    let dir = fixture("validate_cli_broken", |text| {
        text.replacen(
            "    portals: [\n",
            "    portals: [\n        PortalDef(a: \"a_flat_1_bath\", b: \"sidewalk_a\", kind: Door(lockable: true), position: Some((6.5, 0.0))),\n",
            1,
        )
        .replacen(
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\"),",
            "",
            1,
        )
    });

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

/// Möbel in der Tür (Issue #116): Der Herd steht direkt vor der Wohnungstür
/// `a_flat_1_living ↔ a_stairs_0` (8 | −8,5). Gemeldet wird nur der
/// Verursacher (Issue #137, Peter 2026-12-21): Regel 10 für den Herd und
/// Regel 5 für das gesperrte Portal, keine Folgebefunde „kein gültiger
/// Platz“ für die übrigen Objekte der Wohnung. Exit-Code 1.
#[test]
fn furniture_in_the_door_fails() {
    let dir = fixture("validate_cli_door_blocked", |text| {
        text.replacen(
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\"),",
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\", pose: Some(PoseDef(x: 7.5, y: -8.5, rot: 270))),",
            1,
        )
    });

    let out = validate(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains(
            "Fehler [Regel 10] Viertel `mini` › a_flat_1_stove: Grundfläche von \
             `a_flat_1_stove` liegt in der Vorzone der Tür `a_flat_1_living ↔ a_stairs_0`"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "Fehler [Regel 5] Viertel `mini` › a_flat_1_living: Portal \
             `a_flat_1_living ↔ a_stairs_0`: Zugangspunkt im Ort nicht begehbar"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("kein gültiger Platz"), "{stdout}");
    assert!(stdout.contains("2 Fehler, 0 Warnungen"), "{stdout}");
}

/// Tür ohne Position (Issue #116, Entscheidung Peter): Die Badtür der Wohnung
/// `a_flat_1` verliert ihre Position. Genau ein Fehler, Regel 2.
#[test]
fn door_without_position_fails_with_rule_2() {
    let dir = fixture("validate_cli_door_without_position", |text| {
        text.replacen(
            "b: \"a_flat_1_bath\", kind: Door(lockable: false), position: Some((6.5, -5.0))),",
            "b: \"a_flat_1_bath\", kind: Door(lockable: false)),",
            1,
        )
    });

    let out = validate(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("Fehler [Regel 2] Viertel `mini`"),
        "{stdout}"
    );
    assert!(
        stdout.lines().any(|l| l.starts_with("1 Fehler,")),
        "{stdout}"
    );
}

/// Eine ungültige Grundfläche meldet die Ladeprüfung (Schema). Die Platzierung
/// überspringt den Typ: kein Absturz, keine Folgebefunde (genau 1 Fehler).
/// Genau 0,1 m ist zu schmal (Issue #140).
#[test]
fn invalid_footprint_is_one_schema_error() {
    for (name, width) in [
        ("validate_cli_footprint_negative", "-0.6"),
        ("validate_cli_footprint_huge", "1e9"),
        ("validate_cli_footprint_nav_cell", "0.1"),
    ] {
        let dir = fixture_in(name, "objects.ron", |text| {
            text.replacen(
                "Footprint(width: 0.6, depth: 0.66, height: 0.91,",
                &format!("Footprint(width: {width}, depth: 0.66, height: 0.91,"),
                1,
            )
        });

        let out = validate(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{width}: {stdout}{stderr}");
        assert!(stdout.contains("Fehler [Schema]"), "{width}: {stdout}");
        assert!(
            stdout.lines().any(|l| l.starts_with("1 Fehler,")),
            "{width}: {stdout}"
        );
    }
}

/// Eine Pose mit schiefer Drehung meldet die Ladeprüfung (Schema); das Objekt
/// wird nicht platziert und erzeugt keine Folgebefunde.
#[test]
fn pose_with_odd_rotation_is_one_schema_error() {
    let dir = fixture("validate_cli_pose_rot_45", |text| {
        text.replacen(
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\"),",
            "PlacedObjectDef(id: \"a_flat_1_stove\", object_type: \"stove\", pose: Some(PoseDef(x: 7.5, y: -8.5, rot: 45))),",
            1,
        )
    });

    let out = validate(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("Fehler [Schema]"), "{stdout}");
    assert!(
        stdout.lines().any(|l| l.starts_with("1 Fehler,")),
        "{stdout}"
    );
}
