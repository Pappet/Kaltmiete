//! Spielstände im Runner (Notiz 0051): `--save`, `--autosave` und `--load`.
//!
//! Ein geladener Lauf gibt je Spieltag dieselbe Zeile aus wie der Lauf, aus dem
//! er stammt. Einen Report gibt es nicht: Er zählt ab dem ersten Tag.

use crate::{NavMode, Report, RunConfig, SAMPLE_MINUTES, grid_nav, run_with_hook};
use city_content::{Registry, ScenarioDef};
use city_core::SimTime;
use city_save::file::{Autosaves, write_atomic};
use city_save::game::{SavedGame, Setup};
use city_save::{SaveError, SaveHeader};
use city_sim::{LoadReport, SimWorld, autosave_tick};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Wohin ein Lauf seine Stände schreibt.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    /// Stand am Laufende.
    pub save: Option<PathBuf>,
    /// Ordner für einen Stand je Spieltag.
    pub autosave: Option<PathBuf>,
}

/// Aufbau für den Speicherstand: `scenario` mit den Werten der Kommandozeile.
pub fn setup(scenario: &ScenarioDef, nav: NavMode) -> Setup {
    let scenario = ScenarioDef {
        intents: Vec::new(),
        ..scenario.clone()
    };
    Setup {
        scenario: serde_json::to_value(scenario).expect("ein Szenario ist serialisierbar"),
        nav: nav.name().to_owned(),
    }
}

impl Targets {
    /// Fehlt der Ordner, soll das vor dem Lauf auffallen und nicht danach.
    fn check(&self) -> Result<(), String> {
        let Some(path) = &self.save else {
            return Ok(());
        };
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
        if folder.is_none_or(Path::is_dir) && !path.is_dir() {
            Ok(())
        } else {
            Err(format!("{}: kein beschreibbares Ziel", path.display()))
        }
    }
}

/// Schreibt die Stände eines Laufs. Wird nach jedem Messabschnitt gefragt.
struct Saver {
    targets: Targets,
    setup: Setup,
    content_checksum: u64,
    end: SimTime,
    next_autosave: SimTime,
    failed: Option<String>,
}

impl Saver {
    fn new(
        targets: Targets,
        setup: Setup,
        content_checksum: u64,
        start: SimTime,
        end: SimTime,
    ) -> Self {
        Self {
            targets,
            setup,
            content_checksum,
            end,
            next_autosave: next_autosave(start),
            failed: None,
        }
    }

    fn after_step(&mut self, sim: &mut SimWorld) {
        let now = sim.now();
        if now >= self.next_autosave {
            self.next_autosave = next_autosave(now);
            if let Some(dir) = self.targets.autosave.clone() {
                let (header, game) = self.capture(sim);
                let saves = Autosaves::new(dir);
                // Ein Autosave darf scheitern, ohne den Lauf zu beenden.
                if let Err(e) = saves.write(|out| game.write(&header, out)) {
                    eprintln!("Warnung: Autosave um {now}: {e}");
                }
            }
        }
        if now == self.end
            && let Some(path) = self.targets.save.clone()
        {
            let (header, game) = self.capture(sim);
            let written: Result<(), SaveError> =
                write_atomic(&path, |out| game.write(&header, out));
            self.failed = written.err().map(|e| format!("{}: {e}", path.display()));
        }
    }

    fn capture(&self, sim: &mut SimWorld) -> (SaveHeader, SavedGame) {
        SavedGame::capture(sim, self.setup.clone(), self.content_checksum)
    }

    fn finish(self) -> Result<(), String> {
        self.failed.map_or(Ok(()), Err)
    }
}

/// Erster Autosave nach `now`.
fn next_autosave(now: SimTime) -> SimTime {
    let today = autosave_tick(now.day());
    if now < today {
        today
    } else {
        autosave_tick(now.day() + 1)
    }
}

/// Wie [`crate::run`], schreibt aber Stände. Am Ergebnis ändert das nichts.
pub fn run_saving(
    config: &RunConfig,
    registry: &Registry,
    setup: Setup,
    content_checksum: u64,
    targets: Targets,
) -> Result<Report, String> {
    if config.days == 0 {
        return Err("ohne Spieltag gibt es keinen Stand zu schreiben".into());
    }
    targets.check()?;
    let end = SimTime::at(config.days, 0, 0);
    let mut saver = Saver::new(targets, setup, content_checksum, SimTime::ZERO, end);
    let report = run_with_hook(config, registry, |sim| saver.after_step(sim))?;
    saver.finish()?;
    Ok(report)
}

/// Ein geladener Spielstand.
pub struct Loaded {
    pub sim: SimWorld,
    pub report: LoadReport,
    pub header: SaveHeader,
    pub setup: Setup,
    pub scenario: ScenarioDef,
    /// Der Content ist noch derselbe wie beim Speichern.
    pub same_content: bool,
    /// Der Zustands-Hash ist noch derselbe wie beim Speichern.
    pub same_hash: bool,
}

impl Loaded {
    /// Ohne Änderung und ohne Korrektur ein anderer Hash: Das Laden hat Zustand
    /// verloren.
    pub fn is_broken(&self) -> bool {
        self.same_content && self.report.corrections.is_empty() && !self.same_hash
    }
}

/// Baut die Welt aus einem Spielstand. `registry` ist der frisch geladene
/// Content, `content_checksum` seine Prüfsumme; das Szenario aus dem Stand wird
/// hier angewendet.
pub fn load(
    header: SaveHeader,
    game: SavedGame,
    registry: &mut Registry,
    content_checksum: u64,
) -> Result<Loaded, String> {
    let SavedGame { setup, state } = game;
    let nav = NavMode::from_name(&setup.nav)
        .ok_or_else(|| format!("unbekannte Navigation `{}`", setup.nav))?;
    let scenario: ScenarioDef = serde_json::from_value(setup.scenario.clone())
        .map_err(|e| format!("Szenario unlesbar: {e}"))?;
    without_missing_objects(&scenario, registry)
        .apply(registry)
        .map_err(|e| e.to_string())?;
    let nav = match nav {
        NavMode::Off => None,
        NavMode::Grid => Some(grid_nav(registry, &scenario.districts())?),
    };
    let (mut sim, report) = SimWorld::restore(state, registry, nav).map_err(|e| e.to_string())?;
    Ok(Loaded {
        same_content: header.content_checksum == content_checksum,
        same_hash: sim.state_hash() == header.state_hash,
        sim,
        report,
        header,
        setup,
        scenario,
    })
}

/// Das Szenario ohne Startwerte für Objekte, die es nicht mehr gibt.
/// [`ScenarioDef::apply`] lehnte sie ab, bevor das Laden sie berichtigen kann.
fn without_missing_objects(scenario: &ScenarioDef, registry: &Registry) -> ScenarioDef {
    let mut scenario = scenario.clone();
    if let Some(layout) = registry.district_layout(&scenario.district) {
        let present: BTreeSet<&str> = layout.placed_objects().iter().map(|o| &*o.key).collect();
        scenario
            .objects
            .retain(|object, _| present.contains(object.as_str()));
    }
    scenario
}

/// Ende eines Spieltags in einem geladenen Lauf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    /// Ab 1.
    pub day: u64,
    pub hash: String,
    /// Schedule-Läufe, am ersten Tag erst ab dem Laden.
    pub schedule_runs: u64,
}

/// Setzt einen geladenen Lauf bis zum Ende des Spieltags `days` fort.
///
/// # Errors
/// Der Stand liegt nicht vor diesem Ende, oder `targets.save` lässt sich nicht
/// schreiben.
pub fn continue_run(
    loaded: Loaded,
    days: u64,
    content_checksum: u64,
    targets: Targets,
) -> Result<Vec<Day>, String> {
    let Loaded { mut sim, setup, .. } = loaded;
    let end = SimTime::at(days, 0, 0);
    if sim.now() >= end {
        return Err(format!(
            "der Stand ist von {}, der Lauf endet nach Spieltag {days}; `--days` verlängert ihn",
            sim.now()
        ));
    }
    targets.check()?;
    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let mut saver = Saver::new(targets, setup, content_checksum, sim.now(), end);
    let mut finished = Vec::new();
    let mut runs_before = sim.schedule_runs();
    while sim.now() < end {
        let next = SimTime::from_ticks((sim.now().ticks() / step + 1) * step);
        sim.run_until(next.min(end), true);
        saver.after_step(&mut sim);
        if sim.now().tick_of_day() == 0 {
            let runs = sim.schedule_runs();
            finished.push(Day {
                day: sim.now().day(),
                hash: format!("{:016x}", sim.state_hash()),
                schedule_runs: runs - runs_before,
            });
            runs_before = runs;
        }
    }
    saver.finish()?;
    Ok(finished)
}
