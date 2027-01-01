//! Figuren der Bewohner aus `assets/figures/` (Issue #210, Notiz 0054).
//!
//! Je Geschlecht gibt es mehrere Outfits ([`OUTFITS`]) und eine Datei mit den Clips.
//! [`FigureSet::load`] liest alle beim Start, bevor Bevy läuft, wie [`crate::models`] die
//! Möbel; mit `--kapseln` liest niemand etwas. Fehlt eine Datei oder ist sie defekt,
//! bleiben nur die Bewohner Kapseln ([`crate::agents`]), die sie brauchen, und der Start
//! sagt, warum.
//!
//! Die GLBs baut `scripts/build-figures.sh`, sie liegen nicht im Repository. Was darin
//! stehen muss, prüft [`read`].
//!
//! Gezeichnet werden sie in [`show`], bewegt in [`motion`]. Weiter weg genügen gröbere
//! Formen ([`levels`]). Mützen und Werkzeug hängt [`gear`] an ihre Knochen.

mod acts;
pub mod cost;
mod gear;
mod levels;
pub mod motion;
mod pose;
mod read;
mod seats;
pub mod show;
mod sitting;

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use city_content::Gender;
use city_scene::{FIGURES_FEMALE, FIGURES_MALE};

use gear::Gear;
use read::{Clips, Figure};

/// Verzeichnis unter `assets/`.
const DIR: &str = "figures";

/// Outfits je Geschlecht, zugleich Name der Datei. Welcher Bewohner welches trägt,
/// entscheidet [`city_scene::figure()`] aus denselben Listen.
pub const OUTFITS: [(Gender, &[&str]); 2] = [
    (Gender::Male, &FIGURES_MALE),
    (Gender::Female, &FIGURES_FEMALE),
];

/// Datei mit den Clips eines Geschlechts, dazu wie es in Meldungen heißt.
fn clips_of(gender: Gender) -> (&'static str, &'static str) {
    match gender {
        Gender::Male => ("man_clips", "Männer"),
        Gender::Female => ("woman_clips", "Frauen"),
    }
}

/// Alle Figuren, die sich zeigen lassen. Ohne eine einzige sind alle Bewohner Kapseln, und
/// es gibt diese Ressource nicht.
#[derive(Resource, Clone, Debug, Default)]
pub struct FigureSet {
    /// Nur Outfits, zu denen auch die Clips da sind.
    figures: BTreeMap<&'static str, (Gender, Figure)>,
    clips: BTreeMap<Gender, Clips>,
    gear: Gear,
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
    /// Figuren, denen eine Entfernungsstufe fehlt.
    uneven: Vec<String>,
}

fn path(name: &str) -> String {
    format!("{DIR}/{name}.glb")
}

impl FigureSet {
    /// Liest alle Figuren unter `assets`, dazu die Zeilen, was gelesen ist und was fehlt.
    pub fn load(assets: &Path) -> (Self, Vec<String>) {
        let (mut set, report) = Self::read_dir(assets);
        let mut notes = set.notes(&report, assets);
        // Ohne Figur trägt es niemand.
        if set.count().0 > 0 {
            let (gear, more) = Gear::load(assets);
            set.gear = gear;
            notes.extend(more);
        }
        (set, notes)
    }

    /// Alle Figuren unter `assets` und was dabei auffiel.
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
                        for stage in figure.missing() {
                            let file = path(outfit);
                            report.uneven.push(format!("{file} ohne `{stage}`"));
                        }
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

    /// Was der Start dazu sagt. Stimmt etwas nicht, nennt genau eine Zeile den Bauaufruf.
    fn notes(&self, report: &Report, assets: &Path) -> Vec<String> {
        const SCRIPT: &str = "./scripts/build-figures.sh baut sie.";
        let (read, all) = self.count();
        if report.missing.len() == all as usize + OUTFITS.len() {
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
        let finer = "stattdessen gilt die nächstfeinere Stufe";
        let uneven = report.uneven.iter();
        out.extend(uneven.map(|line| format!("Figur {line}, {finer}")));
        if !report.missing.is_empty() {
            let (dir, files) = (assets.display(), report.missing.join(", "));
            out.push(format!("In {dir} fehlen: {files}. {SCRIPT}"));
        }
        for (gender, _) in OUTFITS {
            // Ohne Figur dazu fällt es niemandem auf.
            let clips = self.iter().find(|(_, g, ..)| *g == gender);
            let file = path(clips_of(gender).0);
            out.extend(clips.and_then(|(.., clips)| acts::missing(&clips.acts(), &file)));
        }
        let mut end = format!("Figuren: {read} von {all} gelesen.");
        if !out.is_empty() && report.missing.is_empty() {
            end = format!("{end} {SCRIPT}");
        }
        out.push(end);
        out
    }

    /// Outfits, die sich zeigen lassen, und wie viele es sein sollen.
    pub fn count(&self) -> (u32, u32) {
        let all: usize = OUTFITS.iter().map(|(_, outfits)| outfits.len()).sum();
        (self.figures.len() as u32, all as u32)
    }

    /// Alle Outfits, zu denen es Figur und Clips gibt, mit dem Geschlecht.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, Gender, &Figure, &Clips)> {
        let figures = self.figures.iter();
        figures.filter_map(|(outfit, (gender, figure))| {
            Some((*outfit, *gender, figure, self.clips.get(gender)?))
        })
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
pub(crate) mod tests;
