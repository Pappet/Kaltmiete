//! Spielstände im Runner (Notiz 0051): `--save`, `--autosave` und `--load`.
//!
//! Ein geladener Lauf gibt je Spieltag dieselbe Zeile aus wie der Lauf, aus dem
//! er stammt. Einen Report gibt es nicht: Er zählt ab dem ersten Tag.

use crate::{NavMode, Report, RunConfig, SAMPLE_MINUTES, grid_nav, run_with_hook};
use city_content::{Registry, ScenarioDef};
use city_core::SimTime;
use city_save::file::{Autosaves, write_atomic};
use city_save::game::{SavedGame, Setup};
use city_save::session::SessionLog;
use city_save::{SaveError, SaveHeader};
use city_sim::{LoadReport, SimWorld, autosave_tick};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Wohin ein Lauf seine Stände schreibt.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    /// Stand am Laufende.
    pub save: Option<PathBuf>,
    /// Ordner für einen Stand je Spieltag, mit einem Protokoll daneben (Notiz 0071).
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
    save: Option<PathBuf>,
    session: Option<SessionLog>,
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
        let Targets { save, autosave } = targets;
        Self {
            save,
            session: autosave.map(|dir| SessionLog::new(Autosaves::new(dir))),
            setup,
            content_checksum,
            end,
            next_autosave: next_autosave(start),
            failed: None,
        }
    }

    fn after_step(&mut self, sim: &mut SimWorld) {
        let now = sim.now();
        let due = now >= self.next_autosave;
        if due {
            self.next_autosave = next_autosave(now);
        }
        if let Some(session) = &mut self.session {
            // Ein Autosave darf scheitern, ohne den Lauf zu beenden.
            if due && let Err(e) = session.autosave(sim, self.setup.clone(), self.content_checksum)
            {
                eprintln!("Warnung: Autosave um {now}: {e}");
            }
            // Eingaben kommen im Lauf keine dazu: Die des Szenarios stehen im Stand.
            session.checkpoint(sim);
            if now == self.end {
                session.finish(sim);
            }
            if let Some(e) = session.take_error() {
                eprintln!("Warnung: Protokoll zum Autosave um {now}: {e}");
            }
        }
        if now == self.end
            && let Some(path) = self.save.clone()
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

/// Wie [`crate::run`], schreibt aber Stände. Am Ergebnis ändert das nichts. Der
/// zweite Wert ist der Fehler beim Schreiben am Laufende: Der fertige Report soll
/// daran nicht verloren gehen.
pub fn run_saving(
    config: &RunConfig,
    registry: &Registry,
    setup: Setup,
    content_checksum: u64,
    targets: Targets,
) -> Result<(Report, Option<String>), String> {
    if config.days == 0 {
        return Err("ohne Spieltag gibt es keinen Stand zu schreiben".into());
    }
    targets.check()?;
    let end = SimTime::at(config.days, 0, 0);
    // Vor dem Einzug gibt es keinen Stand: Das Laden legt keinen Spieler an.
    let start = config.entry()?.unwrap_or(SimTime::ZERO);
    let mut saver = Saver::new(targets, setup, content_checksum, start, end);
    let report = run_with_hook(config, registry, |sim| saver.after_step(sim))?;
    Ok((report, saver.failed))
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
    // Startwerte einzelner Objekte und des Spielers stecken längst im Zustand. `apply`
    // lehnte sie ab, wenn der Content Objekt, Ort oder Wert nicht mehr kennt. Erwartungen
    // prüft nur der Report, den ein geladener Lauf nicht hat; die an den Spieler scheiterten
    // hier an `player: None`.
    let applied = ScenarioDef {
        objects: BTreeMap::new(),
        player: None,
        start: None,
        expectations: Vec::new(),
        ..scenario.clone()
    };
    applied.apply(registry).map_err(|e| e.to_string())?;
    scenario.limit_player(registry);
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
/// Der Stand liegt nicht vor diesem Ende, oder das Ziel fehlt. Ein Fehler beim
/// Schreiben am Laufende steht wie in [`run_saving`] neben dem Ergebnis.
pub fn continue_run(
    loaded: Loaded,
    days: u64,
    content_checksum: u64,
    targets: Targets,
) -> Result<(Vec<Day>, Option<String>), String> {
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
    Ok((finished, saver.failed))
}
