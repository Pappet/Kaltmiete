//! Laufzeitmessung für den Lasttest (Umsetzungsplan M1, Aufgabe 1.14;
//! Issue #17).
//!
//! Die Wanduhr steht nur hier im Runner, nie in der Simulation. Gemessen wird
//! ohne Kennzahlen-Report, damit die Zahlen nur die Simulation enthalten:
//!
//! - [`TickMode::Days`]: ein `run_until` je Spieltag mit Ereignissprung, wie
//!   im Spiel. Liefert die Echtzeit pro Spieltag.
//! - [`TickMode::Ticks`]: der Runner geht Tick für Tick vor
//!   (`run_until(now + 1)`) und misst jeden Tick, in dem der Schedule
//!   tatsächlich läuft. Liefert Tick-Spitzen; die Gesamtzeit ist durch die
//!   vielen Aufrufe etwas höher und taugt nicht als Tageswert.
//!
//! Beide Modi ergeben dieselben Tages-Hashes wie [`crate::run`].

use crate::RunConfig;
use city_content::Registry;
use city_core::SimTime;
use city_sim::SimWorld;
use serde::Serialize;
use std::time::{Duration, Instant};

/// Wie fein gemessen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickMode {
    /// Nur Echtzeit pro Spieltag.
    Days,
    /// Zusätzlich jeder ausgeführte Tick.
    Ticks,
}

/// Messwerte eines Spieltags.
#[derive(Clone, Debug, Serialize)]
pub struct PerfDay {
    /// Spieltag, 1-basiert.
    pub day: u64,
    pub hash: String,
    pub schedule_runs: u64,
    /// Echtzeit für den Spieltag in Millisekunden.
    pub wall_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none", flatten)]
    pub ticks: Option<TickStats>,
}

/// Verteilung der Tick-Dauern eines Spieltags.
#[derive(Clone, Debug, Serialize)]
pub struct TickStats {
    pub tick_p50_us: f64,
    pub tick_p99_us: f64,
    pub tick_max_us: f64,
    /// Spielzeit des längsten Ticks (`HH:MM:SS`).
    pub tick_max_at: String,
    /// Ticks über dem Budget.
    pub ticks_over_budget: usize,
    /// Längster Tick je Spielstunde (Index = Stunde) in Mikrosekunden.
    pub hour_max_us: Vec<f64>,
}

/// Ergebnis einer Messung.
#[derive(Clone, Debug, Serialize)]
pub struct PerfReport {
    pub residents: usize,
    /// Aufbau der Welt (Content kompilieren ausgenommen) in Millisekunden.
    pub setup_ms: f64,
    /// Vorlauf bis zum Einzug des Spielers in Millisekunden (Notiz 0060); steckt auch in
    /// den Tagen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_up_ms: Option<f64>,
    pub days: Vec<PerfDay>,
}

/// Simuliert wie [`crate::run`], misst aber nur die Laufzeit.
pub fn measure(
    config: &RunConfig,
    registry: &Registry,
    mode: TickMode,
    budget: Duration,
) -> Result<PerfReport, String> {
    let arrival = config.arrival()?;
    let setup = Instant::now();
    let (mut sim, residents) = city_run::build(config.plan(), registry)?;
    let setup_ms = ms(setup.elapsed());

    let mut days = Vec::new();
    let begin = Instant::now();
    let mut run_up_ms = None;
    for day in 0..config.days {
        let end = SimTime::at(day + 1, 0, 0);
        let runs_before = sim.schedule_runs();
        let start = Instant::now();
        let mut ticks = (mode == TickMode::Ticks).then(TickLog::default);
        let mut advance = |sim: &mut SimWorld, to: SimTime| match &mut ticks {
            Some(log) => log.run_until(sim, to),
            None => sim.run_until(to, true),
        };
        if let Some(arrival) = arrival.as_ref().filter(|a| a.at.day() == day) {
            advance(&mut sim, arrival.at);
            arrival.move_in(&mut sim, registry)?;
            run_up_ms = Some(ms(begin.elapsed()));
        }
        advance(&mut sim, end);
        let ticks = ticks.map(|log| log.stats(end, budget));
        let wall_ms = ms(start.elapsed());
        days.push(PerfDay {
            day: day + 1,
            hash: format!("{:016x}", sim.state_hash()),
            schedule_runs: sim.schedule_runs() - runs_before,
            wall_ms,
            ticks,
        });
    }
    Ok(PerfReport {
        residents,
        setup_ms,
        run_up_ms,
        days,
    })
}

/// Die ausgeführten Ticks eines Spieltags mit ihrer Dauer.
#[derive(Default)]
struct TickLog(Vec<(Duration, SimTime)>);

impl TickLog {
    fn run_until(&mut self, sim: &mut SimWorld, end: SimTime) {
        while sim.now() < end {
            let now = sim.now();
            let runs = sim.schedule_runs();
            let start = Instant::now();
            // Mit Ereignissprung: Ticks ohne Ereignis werden übersprungen wie im
            // normalen Lauf; ein Aufruf führt höchstens einen Tick aus.
            sim.run_until(now + 1, true);
            let took = start.elapsed();
            if sim.schedule_runs() > runs {
                self.0.push((took, now));
            }
        }
    }

    fn stats(self, end: SimTime, budget: Duration) -> TickStats {
        let samples = self.0;
        let mut hour_max = [Duration::ZERO; 24];
        for &(took, at) in &samples {
            let hour = &mut hour_max[at.hour() as usize];
            *hour = took.max(*hour);
        }
        let over = samples.iter().filter(|(d, _)| *d > budget).count();
        let (max, max_at) = samples
            .iter()
            .copied()
            .max_by_key(|&(d, at)| (d, std::cmp::Reverse(at)))
            .unwrap_or((Duration::ZERO, end));
        let mut sorted: Vec<Duration> = samples.iter().map(|&(d, _)| d).collect();
        sorted.sort_unstable();
        TickStats {
            tick_p50_us: us(percentile(&sorted, 0.50)),
            tick_p99_us: us(percentile(&sorted, 0.99)),
            tick_max_us: us(max),
            tick_max_at: format!(
                "{:02}:{:02}:{:02}",
                max_at.hour(),
                max_at.minute(),
                (max_at.ticks() % SimTime::TICKS_PER_MINUTE) / SimTime::TICKS_PER_SECOND
            ),
            ticks_over_budget: over,
            hour_max_us: hour_max.iter().map(|&d| us(d)).collect(),
        }
    }
}

fn percentile(sorted: &[Duration], q: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let index = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[index]
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e4).round() / 10.0
}

fn us(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e7).round() / 10.0
}
