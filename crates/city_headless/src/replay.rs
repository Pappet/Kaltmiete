//! Replay eines Intent-Protokolls (Issue #120; Format in
//! `city_save::replay`): Welt nach dem Kopf bauen, dieselben Intents zu
//! denselben Ticks einreihen, Zustands-Hashes vergleichen.
//!
//! Der Lauf nutzt den Ereignissprung. Nennt der Kopf einen Spielstand (Notiz 0071),
//! beginnt er dort; [`replay_file`] findet ihn neben dem Protokoll. Sonst beginnt er
//! bei Tick 0, auch wenn die Aufzeichnung später begann. Zieht der Spieler laut Kopf
//! später ein (Notiz 0060), rechnet `build_world` das vor; eine Zeile von davor passt
//! dann nicht zum Kopf. Die letzte Zeile ist sein Ende. Fehlt ihr nach einem Absturz
//! der Zeilenumbruch, endet der Lauf mit der davor.

use crate::save::load;
use crate::{NavMode, RunConfig, build_world};
use city_content::{Registry, ScenarioDef};
use city_core::SimTime;
use city_save::SaveHeader;
use city_save::file::save_beside;
use city_save::game::SavedGame;
use city_save::replay::{
    ReplayEntry, ReplayError, ReplayHeader, ReplayLine, ReplayLineError, ReplayReader, SaveRef,
    save_checksum,
};
use city_sim::SimWorld;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Ergebnis eines Replays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplayReport {
    /// Eingereihte Intents.
    pub intents: u64,
    /// Gleiche Hashes.
    pub hashes: u64,
    /// Tick des letzten gleichen Hashes.
    pub last_equal: Option<SimTime>,
    /// Erster ungleicher Hash; dort endet das Replay.
    pub divergence: Option<Divergence>,
    /// Intents nach dem letzten gleichen Hash und der Tick des ersten: Bei einer
    /// Abweichung liegt es an ihnen oder am Programm, sonst sind sie ungeprüft.
    pub unchecked: Option<(u64, SimTime)>,
    /// Die letzte Zeile war unvollständig und zählt nicht.
    pub truncated: bool,
}

/// Abweichung zwischen Protokoll und Replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub tick: SimTime,
    /// Hash im Protokoll.
    pub expected: u64,
    /// Hash des Replays.
    pub actual: u64,
}

/// Rechnet das Protokoll nach. `registry` ist der frisch geladene Content, der
/// Kopf bringt das Szenario mit und verändert ihn; `content_checksum` ist
/// dessen Prüfsumme (`city_content::content_checksum`).
///
/// # Errors
/// Unlesbares Protokoll, anderer Content, unbekannte Navigation, ein Szenario,
/// das nicht zum Content passt, ein Protokoll ohne Hash (es prüft nichts) oder eines,
/// das an einem Spielstand beginnt ([`replay_file`]).
pub fn replay(
    input: impl BufRead,
    registry: Registry,
    content_checksum: u64,
) -> Result<ReplayReport, String> {
    let no_save = || Err("das Protokoll beginnt an einem Spielstand, und der fehlt".into());
    run(input, no_save, registry, content_checksum)
}

/// [`replay`] für eine Datei. Beginnt sie an einem Spielstand, liegt der daneben
/// ([`save_beside`]).
///
/// # Errors
/// Wie [`replay`], dazu ein fehlender, unlesbarer oder anderer Spielstand. Alles, was
/// nicht zusammenpasst, fällt vor dem ersten gerechneten Tick auf.
pub fn replay_file(
    path: &Path,
    registry: Registry,
    content_checksum: u64,
) -> Result<ReplayReport, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let save = || read_save_beside(path);
    run(BufReader::new(file), save, registry, content_checksum)
}

pub(crate) fn read_save_beside(protocol: &Path) -> Result<Vec<u8>, String> {
    let path = save_beside(protocol);
    std::fs::read(&path).map_err(|e| format!("Spielstand zum Protokoll, {}: {e}", path.display()))
}

fn run(
    input: impl BufRead,
    save: impl FnOnce() -> Result<Vec<u8>, String>,
    registry: Registry,
    content_checksum: u64,
) -> Result<ReplayReport, String> {
    let (lines, header) = ReplayReader::new(input).map_err(|e| e.to_string())?;
    if header.content_checksum != content_checksum {
        return Err(format!(
            "anderer Content: Prüfsumme im Protokoll {:016x}, geladen {content_checksum:016x}",
            header.content_checksum
        ));
    }
    let mut sim = match header.save {
        None => build(&header, registry)?,
        Some(expected) => start_from_save(&header, expected, &save()?, registry)?,
    };

    let mut report = ReplayReport::default();
    for line in lines {
        let ReplayLine { tick, entry } = match line {
            Ok(line) => line,
            Err(ReplayError::Line {
                source: ReplayLineError::Truncated,
                ..
            }) => {
                report.truncated = true;
                break;
            }
            Err(e) => return Err(e.to_string()),
        };
        if tick < sim.now() {
            return Err(format!(
                "Zeile für {tick} liegt vor dem Beginn des Laufs um {}",
                sim.now()
            ));
        }
        sim.run_until(tick, true);
        match entry {
            ReplayEntry::Intent(intent) => {
                sim.push_intent(tick, intent)
                    .map_err(|e| format!("Intent für Tick {}: {e}", tick.ticks()))?;
                report.intents += 1;
                report.unchecked.get_or_insert((0, tick)).0 += 1;
            }
            ReplayEntry::Hash(expected) => {
                let actual = sim.state_hash();
                if actual != expected {
                    report.divergence = Some(Divergence {
                        tick,
                        expected,
                        actual,
                    });
                    return Ok(report);
                }
                report.hashes += 1;
                report.last_equal = Some(tick);
                report.unchecked = None;
            }
        }
    }
    if report.hashes == 0 {
        return Err("das Protokoll enthält keinen Hash, es prüft nichts".into());
    }
    if report.unchecked.is_some() {
        // Auch der letzte Tick mit Eingaben soll laufen: Vielleicht endete das Spiel in ihm.
        sim.run_until(sim.now() + 1, true);
    }
    Ok(report)
}

/// Welt ab Tick 0 nach dem Kopf.
fn build(header: &ReplayHeader, mut registry: Registry) -> Result<SimWorld, String> {
    let nav = NavMode::from_name(&header.nav)
        .ok_or_else(|| format!("Protokollkopf: unbekannte Navigation `{}`", header.nav))?;
    let scenario = scenario(header)?;
    scenario.apply(&mut registry).map_err(|e| e.to_string())?;
    let config = RunConfig {
        load_agents: header.load_agents,
        nav,
        ..RunConfig::from_scenario(&scenario)
    };
    Ok(build_world(&config, &registry)?.0)
}

fn scenario(header: &ReplayHeader) -> Result<ScenarioDef, String> {
    serde_json::from_value(header.scenario.clone())
        .map_err(|e| format!("Protokollkopf: Szenario unlesbar: {e}"))
}

/// Welt aus dem Spielstand `file`, wenn es der aus dem Kopf ist.
fn start_from_save(
    header: &ReplayHeader,
    expected: SaveRef,
    file: &[u8],
    mut registry: Registry,
) -> Result<SimWorld, String> {
    let (save, game) = check_save(header, expected, file)?;
    // Der Stand legt den Lauf fest. Steht im Kopf etwas anderes, hat ihn jemand geändert.
    if header.load_agents != 0
        || header.nav != game.setup.nav
        || scenario(header)?
            != serde_json::from_value(game.setup.scenario.clone())
                .map_err(|e| format!("Spielstand: Szenario unlesbar: {e}"))?
    {
        return Err(
            "Protokollkopf: Szenario, Navigation oder Last-Agenten sind nicht die des Spielstands"
                .into(),
        );
    }
    let loaded = load(save, game, &mut registry, header.content_checksum)?;
    if !loaded.same_hash {
        return Err(format!(
            "der Zustands-Hash ist nach dem Laden nicht der gespeicherte {:016x}: \
             ein anderer Programmstand",
            expected.state_hash
        ));
    }
    Ok(loaded.sim)
}

/// Liest den Spielstand `file` und vergleicht ihn mit dem Kopf des Protokolls.
pub(crate) fn check_save(
    header: &ReplayHeader,
    expected: SaveRef,
    file: &[u8],
) -> Result<(SaveHeader, SavedGame), String> {
    let (save, game) = SavedGame::read(file).map_err(|e| format!("Spielstand: {e}"))?;
    let start = SimTime::from_ticks(header.start_tick);
    let found = SaveRef {
        checksum: save_checksum(file),
        state_hash: save.state_hash,
    };
    if found != expected || save.sim_time != start {
        return Err(format!(
            "anderer Spielstand: Das Protokoll beginnt um {start} mit Hash {:016x} \
             (Datei {:016x}), daneben liegt einer von {} mit Hash {:016x} (Datei {:016x})",
            expected.state_hash, expected.checksum, save.sim_time, found.state_hash, found.checksum
        ));
    }
    Ok((save, game))
}
