//! Figuren der Bewohner aus `assets/figures/` (Issue #210, Notiz 0054).
//!
//! Je Geschlecht gibt es mehrere Outfits ([`OUTFITS`]) und eine Datei mit den Clips. Mit
//! `--figuren` liest [`FigureSet::load`] alle beim Start, bevor Bevy läuft, wie
//! [`crate::models`] die Möbel. Fehlt eine Datei oder ist sie defekt, bleiben nur die
//! Bewohner Kapseln ([`crate::agents`]), die sie brauchen, und der Start sagt, warum.
//!
//! Die GLBs baut `scripts/build-figures.sh`, sie liegen nicht im Repository. Was darin
//! stehen muss, prüft [`read`].
//!
//! Noch zeichnet die Ansicht die Figuren nicht: Alle Bewohner sind Kapseln.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Tätigkeiten zeigt die Ansicht noch nicht")
)]
mod acts;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Figuren in Bewegung zeichnet die Ansicht noch nicht"
    )
)]
mod pose;
mod read;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Figuren an Möbeln zeichnet die Ansicht noch nicht"
    )
)]
mod seats;

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use city_content::Gender;

use read::{Clips, Figure};

/// Verzeichnis unter `assets/`.
const DIR: &str = "figures";

/// Outfits je Geschlecht, zugleich Name der Datei. Nur anhängen: Welcher Bewohner welches
/// trägt, zählt nach dem Platz in der Liste. Deshalb rückt auch nichts nach, wenn eine
/// Datei fehlt.
pub const OUTFITS: [(Gender, &[&str]); 2] = [
    (
        Gender::Male,
        &[
            "man_casual",
            "man_casual_2",
            "man_suit",
            "man_worker",
            "man_farmer",
            "man_punk",
        ],
    ),
    (
        Gender::Female,
        &[
            "woman_casual",
            "woman_formal",
            "woman_suit",
            "woman_worker",
            "woman_punk",
        ],
    ),
];

/// Datei mit den Clips eines Geschlechts, dazu wie es in Meldungen heißt.
fn clips_of(gender: Gender) -> (&'static str, &'static str) {
    match gender {
        Gender::Male => ("man_clips", "Männer"),
        Gender::Female => ("woman_clips", "Frauen"),
    }
}

/// Alle Figuren, die sich zeigen lassen. Leer (ohne `--figuren`, Tests) sind alle Bewohner
/// Kapseln.
#[derive(Resource, Clone, Debug, Default)]
pub struct FigureSet {
    /// Nur Outfits, zu denen auch die Clips da sind.
    figures: BTreeMap<&'static str, (Gender, Figure)>,
    clips: BTreeMap<Gender, Clips>,
}

/// Was beim Lesen auffiel.
#[derive(Debug, Default, PartialEq)]
struct Report {
    /// Dateien, die es nicht gibt.
    missing: Vec<String>,
    /// Defekte Dateien mit Grund.
    broken: Vec<String>,
    /// Geschlechter, denen die Clips fehlen, obwohl Figuren da sind.
    still: Vec<Gender>,
}

fn path(name: &str) -> String {
    format!("{DIR}/{name}.glb")
}

impl FigureSet {
    /// Liest alle Figuren unter `assets` und meldet auf stderr, was fehlt. Das Log von
    /// Bevy gibt es hier noch nicht.
    pub fn load(assets: &Path) -> Self {
        let (set, report) = Self::read_dir(assets);
        for line in set.notes(&report, assets) {
            eprintln!("{line}");
        }
        set
    }

    /// Wie [`Self::load`], ohne etwas zu melden.
    fn read_dir(assets: &Path) -> (Self, Report) {
        Self::read(|path| match std::fs::read(assets.join(path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            other => other.map(Some).map_err(|e| e.to_string()),
        })
    }

    /// Alle Figuren; `file` liefert die Bytes zu einem Pfad, `None` ohne Datei.
    fn read(file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>) -> (Self, Report) {
        let (mut set, mut report) = (Self::default(), Report::default());
        for (gender, outfits) in OUTFITS {
            let clips = load(clips_of(gender).0, &file, Clips::read, &mut report);
            let mut idle = false;
            for &outfit in outfits {
                let read = |bytes: &[u8]| {
                    let figure = Figure::read(bytes)?;
                    clips.iter().try_for_each(|c| c.fits(&figure.skeleton))?;
                    Ok(figure)
                };
                match load(outfit, &file, read, &mut report) {
                    Some(figure) if clips.is_some() => {
                        set.figures.insert(outfit, (gender, figure));
                    }
                    figure => idle |= figure.is_some(),
                }
            }
            if idle {
                report.still.push(gender);
            }
            set.clips.extend(clips.map(|c| (gender, c)));
        }
        (set, report)
    }

    /// Was der Start dazu sagt.
    fn notes(&self, report: &Report, assets: &Path) -> Vec<String> {
        const SCRIPT: &str = "./scripts/build-figures.sh baut sie.";
        let all: usize = OUTFITS.iter().map(|(_, outfits)| outfits.len()).sum();
        if report.missing.len() == all + OUTFITS.len() {
            let dir = assets.join(DIR);
            return vec![format!(
                "Keine Figuren in {}, alle Bewohner bleiben Kapseln. {SCRIPT}",
                dir.display()
            )];
        }
        let broken = report.broken.iter().map(|line| format!("Figur {line}"));
        let mut out: Vec<String> = broken.collect();
        for &gender in &report.still {
            let (clips, people) = clips_of(gender);
            let clips = path(clips);
            out.push(format!(
                "Ohne die Clips aus {clips} bleiben alle {people} Kapseln"
            ));
        }
        if !report.missing.is_empty() {
            let (dir, files) = (assets.display(), report.missing.join(", "));
            out.push(format!("In {dir} fehlen: {files}. {SCRIPT}"));
        }
        out.push(format!(
            "Figuren: {} von {all} gelesen. Die Ansicht zeigt sie noch nicht, alle Bewohner \
             bleiben Kapseln.",
            self.figures.len()
        ));
        out
    }

    /// Figur und Clips zu einem Outfit; ohne bleibt der Bewohner eine Kapsel.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "das liest erst, was die Figuren zeichnet")
    )]
    pub fn of(&self, outfit: &str) -> Option<(&Figure, &Clips)> {
        let (gender, figure) = self.figures.get(outfit)?;
        Some((figure, self.clips.get(gender)?))
    }
}

/// Eine Datei; was daran nicht stimmt, steht danach in `report`.
fn load<T>(
    name: &str,
    file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    read: impl Fn(&[u8]) -> Result<T, String>,
    report: &mut Report,
) -> Option<T> {
    let path = path(name);
    let bytes = match file(&path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            report.missing.push(path);
            return None;
        }
        Err(e) => {
            report.broken.push(format!("{path}: {e}"));
            return None;
        }
    };
    let read = read(&bytes).map_err(|e| report.broken.push(format!("{path}: {e}")));
    read.ok()
}

#[cfg(test)]
mod tests;
