//! Szenario-Runner als Bibliothek: Kennzahlen-Report und feste
//! Szenario-Erwartungen (Umsetzungsplan M1, Aufgabe 1.11; Issue #14).
//!
//! [`run`] simuliert ein Viertel Tag für Tag, liest dabei die Task-Ereignisse
//! (Debug-Daten, nicht im Hash) und misst alle 10 Spielminuten die
//! Bedürfnisse. Daraus entstehen Kennzahlen je Tag und die Verstöße gegen die
//! Erwartungen des Szenarios. Die Simulation selbst wird nur gelesen.
//!
//! Jeder Bereich hat sein Modul (`*_report`, [`satisfaction`], `status`, `bands`).
//! Dort stehen die Kennzahlen mit ihren CSV-Zeilen, die Messung und die Erwartungen.

use city_content::{Expectation, PlayerStartDef, Registry, ScenarioDef, ScenarioIntent};
use city_core::{Intent, SimTime};
use city_run::{Arrival, Nav, Plan};
use city_sim::player::run_up_line;
use city_sim::{AccountId, SimWorld};

mod bands;
mod business_report;
mod climate_report;
pub mod collector_report;
mod context;
pub mod deposit_report;
pub mod forage_report;
mod goods_report;
mod household_report;
mod items_report;
mod lod_report;
mod maintenance_report;
mod money_report;
mod needs_report;
pub mod package;
pub mod perf;
pub mod player_report;
#[cfg(feature = "profile")]
pub mod profile;
mod queue_report;
mod rent_report;
pub mod replay;
mod report;
mod run_log;
pub mod satisfaction;
pub mod save;
mod status;
mod task_report;

pub use business_report::BusinessMetrics;
pub use climate_report::{ApartmentClimate, ClimateMetrics};
pub use collector_report::{CollectorDay, CollectorMetrics, CollectorWeek};
pub use deposit_report::{DepositMetrics, check_deposit_backed};
pub use forage_report::ForageMetrics;
pub use goods_report::{GoodsMetrics, check_item_conservation};
pub use household_report::HouseholdMetrics;
pub use items_report::LooseMetrics;
pub use lod_report::LodMetrics;
pub use maintenance_report::MaintenanceMetrics;
pub use money_report::{MoneyMetrics, check_money_conservation};
pub use player_report::PlayerMetrics;
pub use queue_report::QueueWait;
pub use rent_report::RentMetrics;
pub use report::{DayMetrics, Report, Violation};
pub use status::StatusMetrics;

use run_log::RunLog;

/// Messraster für Bedürfnisse und steckende Agenten.
pub const SAMPLE_MINUTES: u64 = 10;

/// Was simuliert wird: Viertel, Seed, Dauer und Erwartungen.
#[derive(Clone, Debug)]
pub struct RunConfig {
    pub name: String,
    /// Viertel in Bevölkerungsreihenfolge; das erste ist das Original, die
    /// übrigen sind Kopien aus [`ScenarioDef::districts`].
    pub districts: Vec<String>,
    pub seed: u64,
    pub days: u64,
    /// Zusätzliche anonyme Last-Agenten ohne Ort.
    pub load_agents: u32,
    pub expectations: Vec<Expectation>,
    /// Lokale Navigation für Körper in LOD 0 (Issue #119).
    pub nav: NavMode,
    /// Eingaben zu festen Zeiten für das erste Viertel (Issue #120).
    pub intents: Vec<ScenarioIntent>,
    /// Spieler im ersten Viertel (Notiz 0050).
    pub player: Option<PlayerStartDef>,
    /// Wann er einzieht; `None`: mit den Bewohnern bei Tick 0 (Notiz 0060).
    pub start: Option<SimTime>,
}

/// Lokale Navigation eines Laufs. Ohne Agenten in LOD 0 ändert sie weder
/// Verlauf noch Hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavMode {
    #[default]
    Off,
    /// Raster je Ort (`city_nav_grid`). Nur für ein einzelnes Viertel.
    Grid,
}

impl NavMode {
    /// Name auf der Kommandozeile und im Protokollkopf.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Grid => "grid",
        }
    }

    /// Umkehrung von [`name`](Self::name); `None` für einen unbekannten Namen.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Off, Self::Grid]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

impl RunConfig {
    /// Lauf zu einem Szenario, das [`ScenarioDef::apply`] schon angenommen hat.
    pub fn from_scenario(scenario: &ScenarioDef) -> Self {
        Self {
            name: scenario.name.clone(),
            districts: scenario.districts(),
            seed: scenario.seed,
            days: scenario.days,
            load_agents: 0,
            expectations: scenario.expectations.clone(),
            nav: NavMode::Off,
            intents: scenario.intents.clone(),
            player: scenario.player.clone(),
            start: scenario.start_time().ok().flatten(),
        }
    }

    /// Was `city_run` daraus baut.
    fn plan(&self) -> Plan<'_> {
        Plan {
            seed: self.seed,
            districts: self.districts.clone(),
            player: self.player.as_ref(),
            start: self.start,
            load_agents: self.load_agents,
            nav: match self.nav {
                NavMode::Off => Nav::Off,
                NavMode::Grid => Nav::Grid,
            },
            intents: &self.intents,
        }
    }

    /// Ein Spieler, der erst im Lauf einzieht. Ein Lauf, der vor dem Einzug endet, hätte nie
    /// einen und sagt das lieber gleich.
    fn arrival(&self) -> Result<Option<Arrival<'_>>, String> {
        let arrival = self.plan().arrival();
        let at = arrival.as_ref().map(|a| a.at);
        match at.filter(|&at| at >= SimTime::at(self.days, 0, 0)) {
            Some(at) => Err(format!(
                "Der Spieler zieht erst an Tag {} ein, der Lauf endet nach Tag {}; `--days` \
                 verlängert ihn",
                at.day() + 1,
                self.days
            )),
            None => Ok(arrival),
        }
    }
}

/// Baut die Welt eines Laufs, wie sie der Spieler vorfindet ([`city_run::build`]): Zieht er
/// später ein, rechnet sie bis dahin vor. Liefert die Welt mit der Zahl der Bewohner.
pub fn build_world(config: &RunConfig, registry: &Registry) -> Result<(SimWorld, usize), String> {
    let plan = config.plan();
    let arrival = plan.arrival();
    let (mut sim, residents) = city_run::build(plan, registry)?;
    if let Some(arrival) = arrival {
        arrival.run_up(&mut sim, registry, |sim, to| sim.run_until(to, true))?;
    }
    Ok((sim, residents))
}

/// Simuliert das Viertel und erstellt den Report. Ein Fehler betrifft nur den
/// Aufbau (z. B. unbekanntes Viertel), nie verletzte Erwartungen.
pub fn run(config: &RunConfig, registry: &Registry) -> Result<Report, String> {
    run_with_hook(config, registry, |_| {})
}

/// Wie [`run`] mit fertigen Eingaben, etwa denen eines gespielten Laufs. Sie müssen nach dem
/// Einzug des Spielers liegen und nach der Zeit sortiert sein.
pub fn run_with_intents(
    config: &RunConfig,
    registry: &Registry,
    intents: &[(SimTime, Intent)],
) -> Result<Report, String> {
    run_all(config, registry, intents, |_| {})
}

/// Wie [`run`], ruft aber nach jedem Messabschnitt (alle
/// [`SAMPLE_MINUTES`] Spielminuten, vor der Messung) `hook` auf. Damit schreibt
/// [`save`] die Spielstände, und Tests greifen absichtlich in die Simulation ein
/// (z. B. eine Buchung ohne Gegenbuchung für die Geld-Erhaltung).
pub(crate) fn run_with_hook(
    config: &RunConfig,
    registry: &Registry,
    hook: impl FnMut(&mut SimWorld),
) -> Result<Report, String> {
    run_all(config, registry, &[], hook)
}

fn run_all(
    config: &RunConfig,
    registry: &Registry,
    intents: &[(SimTime, Intent)],
    mut hook: impl FnMut(&mut SimWorld),
) -> Result<Report, String> {
    // Der Report zählt ab Tag 1, auch wenn der Spieler später einzieht: So stehen die
    // Hashes des Viertels davor mit da und sind die eines Laufs ohne ihn (Notiz 0060).
    let arrival = config.arrival()?;
    let entry = arrival.as_ref().map(|a| a.at);
    let (mut sim, resident_count) = city_run::build(config.plan(), registry)?;
    for (tick, intent) in intents {
        sim.push_intent(*tick, intent.clone())
            .map_err(|e| format!("Intent für {tick}: {e}"))?;
    }
    let mut log = RunLog::new(config, registry, &sim, resident_count, entry);

    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        let target = SimTime::from_ticks((sim.now().ticks() + step).min(end.ticks()));
        // Zusätzliche Haltepunkte nach den Ladenschlüssen im Abschnitt
        // (Entwurf 8, F10) und beim Einzug des Spielers; der letzte ist `target`.
        for stop in log.stops(&sim, target) {
            let due = |a: &&Arrival| a.at >= sim.now() && a.at < stop;
            if let Some(arrival) = arrival.as_ref().filter(due) {
                let at = arrival.at;
                sim.run_until(at, true);
                arrival.move_in(&mut sim, registry)?;
                log.player_moved_in(&sim);
                eprintln!("{}", run_up_line(at, at));
            }
            sim.run_until(stop, true);
            log.at_stop(&sim);
        }
        hook(&mut sim);
        log.sample(&mut sim);
        let now = sim.now();
        if now.tick_of_day() == 0 {
            if let Some(at) = entry.filter(|&at| at > now) {
                eprintln!("{}", run_up_line(now, at));
            }
            log.day_end(&mut sim);
        }
    }
    Ok(log.finish(&sim))
}

/// Schlüssel eines Kontos im Report: `<viertel>/<einheit>` bei Betrieben.
fn account_key(account: &AccountId) -> String {
    match account {
        AccountId::Business(key) => key.clone(),
        other => other.to_string(),
    }
}

/// Schlüssel eines Zahlers in den Instandhaltungs-Kennzahlen (Issue #54):
/// `<viertel>/<eigentümer>` bzw. `<viertel>/<einheit>` ohne Kontoart, sonst
/// die Anzeige des Kontos (Haushalt).
fn payer_key(account: &AccountId) -> String {
    match account {
        AccountId::Owner(key) | AccountId::Business(key) => key.clone(),
        other => other.to_string(),
    }
}

/// Zeitpunkt für Meldungen: „Tag 3 14:05“ (Tag 1-basiert).
fn clock(t: SimTime) -> String {
    format!("Tag {} {:02}:{:02}", t.day() + 1, t.hour(), t.minute())
}

/// Vollständige Content-Validierung für `--validate` (Issue #59, #116):
/// Lade-, Schema- und Regel-Befunde des Content-Validators, dazu die
/// Geometrie-Befunde der Graubox (Möbel, Türen, Treppen; Regeln 2, 5 und 10).
/// Die Befunde sind stabil sortiert nach Regel, Bereich, ID und Meldung.
pub fn validation_report(content: impl AsRef<std::path::Path>) -> city_content::ValidationReport {
    let validator = city_content::ContentValidator::load_dir(content);
    let mut report = validator.report();
    report
        .findings
        .extend(city_graybox::validate(validator.registry()));
    report.findings.sort_by(|a, b| {
        (a.rule, &a.scope, &a.id, &a.message).cmp(&(b.rule, &b.scope, &b.id, &b.message))
    });
    report
}

#[cfg(test)]
mod tests;
