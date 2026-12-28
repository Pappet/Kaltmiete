//! Replay eines Intent-Protokolls (Issue #120; Format in
//! `city_save::replay`): Welt nach dem Kopf bauen, dieselben Intents zu
//! denselben Ticks einreihen, Zustands-Hashes vergleichen.
//!
//! Der Lauf nutzt den Ereignissprung und beginnt bei Tick 0, auch wenn die
//! Aufzeichnung später begann. Zieht der Spieler laut Kopf später ein (Notiz 0060),
//! rechnet `build_world` das vor; eine Zeile von davor passt dann nicht zum Kopf. Die letzte Zeile ist sein Ende.

use crate::{NavMode, RunConfig, build_world};
use city_content::{Registry, ScenarioDef};
use city_core::SimTime;
use city_save::replay::{ReplayEntry, ReplayLine, ReplayReader};
use std::io::BufRead;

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
/// das nicht zum Content passt, oder ein Protokoll ohne Hash: Es prüft nichts.
pub fn replay(
    input: impl BufRead,
    mut registry: Registry,
    content_checksum: u64,
) -> Result<ReplayReport, String> {
    let (lines, header) = ReplayReader::new(input).map_err(|e| e.to_string())?;
    if header.content_checksum != content_checksum {
        return Err(format!(
            "anderer Content: Prüfsumme im Protokoll {:016x}, geladen {content_checksum:016x}",
            header.content_checksum
        ));
    }
    let nav = NavMode::from_name(&header.nav)
        .ok_or_else(|| format!("Protokollkopf: unbekannte Navigation `{}`", header.nav))?;
    let scenario: ScenarioDef = serde_json::from_value(header.scenario)
        .map_err(|e| format!("Protokollkopf: Szenario unlesbar: {e}"))?;
    scenario.apply(&mut registry).map_err(|e| e.to_string())?;
    let config = RunConfig {
        load_agents: header.load_agents,
        nav,
        ..RunConfig::from_scenario(&scenario)
    };
    let (mut sim, _) = build_world(&config, &registry)?;

    let mut report = ReplayReport::default();
    for line in lines {
        let ReplayLine { tick, entry } = line.map_err(|e| e.to_string())?;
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
            }
        }
    }
    if report.hashes == 0 {
        return Err("das Protokoll enthält keinen Hash, es prüft nichts".into());
    }
    Ok(report)
}
