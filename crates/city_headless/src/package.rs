//! Fehlerpaket (Notiz 0071): Protokoll, Spielstand und Version in einem Ordner, damit
//! sich ein Fehler woanders nachrechnen lässt.
//!
//! Darin steht nichts über den Rechner: Die Dateien heißen immer gleich, und
//! `version.txt` nennt keinen Pfad.

use crate::replay::{check_save, read_save_beside};
use city_content::content_checksum;
use city_core::SimTime;
use city_save::SAVE_VERSION;
use city_save::file::save_beside;
use city_save::replay::{REPLAY_FORMAT, ReplayReader};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

/// Name des Protokolls im Paket; der Spielstand heißt wie immer genauso.
pub const PROTOCOL: &str = "fehler.jsonl";
/// Angaben zu Programm und Content.
pub const VERSION: &str = "version.txt";

/// Legt das Protokoll `protocol` mit seinem Spielstand und der Version in den neuen
/// Ordner `folder`. Kopiert wird unverändert, auch ein abgeschnittenes Protokoll. Passt
/// der geladene Content nicht mehr, entsteht das Paket trotzdem, `version.txt` nennt es.
///
/// # Errors
/// Unlesbarer Kopf, fehlender oder anderer Spielstand; oder den Ordner gibt es schon.
/// Dann entsteht keiner.
pub fn package(protocol: &Path, content: &Path, folder: &Path) -> Result<(), String> {
    let at = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let log = std::fs::read(protocol).map_err(|e| at(protocol, e))?;
    let (_, header) = ReplayReader::new(log.as_slice()).map_err(|e| e.to_string())?;
    let checksum = content_checksum(content).map_err(|e| at(content, e))?;

    let mut version = format!(
        "Programm beim Packen: {}, Revision {}\n",
        env!("CARGO_PKG_VERSION"),
        revision(content).as_deref().unwrap_or("unbekannt")
    );
    let start = SimTime::from_ticks(header.start_tick);
    let _ = writeln!(version, "Beginn: Tick {} ({start})", start.ticks());
    let _ = writeln!(version, "Protokoll: Format {REPLAY_FORMAT}");
    let save = match header.save {
        None => None,
        Some(expected) => {
            let file = read_save_beside(protocol)?;
            let (save, _) = check_save(&header, expected, &file)?;
            let _ = writeln!(
                version,
                "Spielstand: Format {SAVE_VERSION}, Programm {}",
                save.game_version
            );
            Some(file)
        }
    };
    let _ = writeln!(version, "Content: {:016x}", header.content_checksum);
    if checksum != header.content_checksum {
        let _ = writeln!(
            version,
            "Achtung: Beim Packen war der Content ein anderer ({checksum:016x})"
        );
    }
    let _ = writeln!(
        version,
        "Nachspielen: cargo run --release -p city_headless -- --replay {PROTOCOL}"
    );

    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent).map_err(|e| at(parent, e))?;
    }
    std::fs::create_dir(folder).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!(
            "{} gibt es schon und bleibt unverändert; bitte einen anderen Namen",
            folder.display()
        ),
        _ => at(folder, e),
    })?;
    let target = folder.join(PROTOCOL);
    let write = || {
        std::fs::write(&target, &log)?;
        if let Some(save) = &save {
            std::fs::write(save_beside(&target), save)?;
        }
        std::fs::write(folder.join(VERSION), &version)
    };
    write().map_err(|e| {
        // Den Ordner gibt es erst seit eben.
        let _ = std::fs::remove_dir_all(folder);
        at(folder, e)
    })
}

/// Commit des Arbeitsstands, aus dem der Content kommt; `None` ohne Git.
fn revision(content: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        let mut git = Command::new("git");
        let out = git.arg("-C").arg(content).args(args).output().ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        out.status.success().then(|| text.trim().to_owned())
    };
    let mut revision = git(&["rev-parse", "HEAD"])?;
    // Nur, ob es Änderungen gibt. Neue Dateien zählen allein im Content: Anderswo liegt
    // vielleicht nur das Protokoll selbst.
    let tracked = git(&["status", "--porcelain", "--untracked-files=no"])?;
    let content = git(&["status", "--porcelain", "--", "."])?;
    if !tracked.is_empty() || !content.is_empty() {
        revision.push_str(", mit Änderungen");
    }
    Some(revision)
}
