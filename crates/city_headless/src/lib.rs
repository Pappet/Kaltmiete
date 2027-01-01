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

<<<<<<< HEAD
use city_content::{
    AccessRule, BandMetric, Expectation, HouseholdKind, Occupancy, PlayerStartDef, Registry,
    ScenarioDef, ScenarioIntent, Supply, UnitKind,
};
use city_core::{AgentId, FlowCategory, HouseholdId, Money, ObjectId, PlaceId, SimTime, Weekday};
use city_run::{Arrival, Nav, Plan};
use city_sim::business::{
    BusinessCatalog, BusinessCounters, Businesses, DepositCounters, is_deposit_machine,
};
use city_sim::climate::outside_temperature;
use city_sim::components::PlayerControlled;
use city_sim::craft::{CRAFT_JOB_TASK, CraftJobs, JobStatus, STANDBY_TAG};
use city_sim::day_plan::generate_day_plan;
use city_sim::economy::CITY_OWNER;
use city_sim::household::{ChoreCounters, HouseholdChores, pantry_stock};
use city_sim::maintenance::{Defect, DefectCounters, Defects, UnitKey, WearCatalog};
use city_sim::objects::ObjectState;
use city_sim::player::run_up_line;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, AccountId, BenefitStats, BlockHardness, BlockKind, Contract, ContractStats,
    Contracts, CurrentTask, DayPlans, EndCause, GoodsCounters, HouseholdMember, Households,
    ItemLocation, ItemStatus, Items, KnownPlaces, Ledger, LodStats, NavStats, ObjectIndex,
    PlaceIndex, ReturnCause, Role, SimWorld, SmartObject, StatusEvent, StuckKind, TaskEvent,
    TaskEventKind,
};
use satisfaction::SatisfactionMetrics;
use serde::Serialize;
use status::SickDays;
pub use status::StatusMetrics;
use std::collections::{BTreeMap, BTreeSet};
=======
use city_content::{Expectation, PlayerStartDef, Registry, ScenarioDef, ScenarioIntent};
use city_core::SimTime;
use city_run::{Arrival, Nav, Plan};
use city_sim::player::run_up_line;
use city_sim::{AccountId, SimWorld};
>>>>>>> origin/main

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

<<<<<<< HEAD
/// Ein abgeschlossener (oder am Laufende noch offener) Task eines Agenten.
#[derive(Clone, Debug)]
struct Task {
    agent: AgentId,
    /// Task-ID eines zusammengesetzten Tasks aus `tasks.ron`, sonst die
    /// Interaktion des ersten `Interact`-Schritts (Entwurf #49, 8.3).
    interaction: String,
    /// Objekt der ersten Ankunft (Tasks, die mit `GoTo` beginnen, kennen es
    /// erst dann).
    object: Option<ObjectId>,
    start: SimTime,
    /// Geplante Reisezeit aller Schritte (Summe der `StepStarted`, auch der
    /// Heimweg eines Einkaufs).
    route: u64,
    arrived: Option<SimTime>,
    end: SimTime,
    duty: bool,
}

impl Task {
    /// Dauer ohne die geplante Reisezeit: Interaktion plus Verzögerungen
    /// unterwegs (Erwartung „Task-Dauer“).
    fn duration_without_route(&self) -> u64 {
        (self.end - self.start).saturating_sub(self.route)
    }
}

/// Agent mit Rolle und Pflicht-Tags.
struct Resident {
    role: Option<String>,
    duty_tags: Vec<String>,
    /// Haushalt beim Start; sein Abgang beendet die Schichten.
    household: Option<HouseholdId>,
    /// Orte der Einheit seines Arbeitsorts (Laden mit Personalraum bzw.
    /// Lager), leer ohne Arbeitsort im Viertel. Für die Schichtzeit: Das
    /// Personalessen zählt nur hier (Notiz 0025, E2).
    workplace: BTreeSet<PlaceId>,
}

/// Bewohner mit Ort (ohne Last-Agenten ohne `Location` und ohne Spieler, denn
/// der entscheidet nicht selbst), je mit Rolle,
/// Pflicht-Tags und den Orten der Einheit des Arbeitsorts.
fn residents_of(sim: &SimWorld, registry: &Registry) -> BTreeMap<AgentId, Resident> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .filter_map(|(&id, &e)| {
            world.get::<city_sim::Location>(e)?;
            if world.get::<PlayerControlled>(e).is_some() {
                return None;
            }
            let role_component = world.get::<Role>(e);
            let role = role_component.map(|r| r.role_id.clone());
            let duty_tags = role
                .as_ref()
                .and_then(|r| registry.roles.get(r))
                .map(|def| def.duty_tags.clone())
                .unwrap_or_default();
            let workplace = role_component
                .and_then(|r| r.workplace)
                .map(|w| places.places_in_unit(w).into_iter().collect())
                .unwrap_or_default();
            Some((
                id,
                Resident {
                    role,
                    duty_tags,
                    household: world.get::<HouseholdMember>(e).map(|m| m.0),
                    workplace,
                },
            ))
        })
        .collect()
}

/// Ort eines platzierten Objekts.
fn place_of_object(sim: &SimWorld, object: ObjectId) -> Option<PlaceId> {
    let world = sim.world();
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place)
}

=======
>>>>>>> origin/main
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

/// Wie [`run`], ruft aber nach jedem Messabschnitt (alle
/// [`SAMPLE_MINUTES`] Spielminuten, vor der Messung) `hook` auf. Damit schreibt
/// [`save`] die Spielstände, und Tests greifen absichtlich in die Simulation ein
/// (z. B. eine Buchung ohne Gegenbuchung für die Geld-Erhaltung).
pub(crate) fn run_with_hook(
    config: &RunConfig,
    registry: &Registry,
    mut hook: impl FnMut(&mut SimWorld),
) -> Result<Report, String> {
    // Der Report zählt ab Tag 1, auch wenn der Spieler später einzieht: So stehen die
    // Hashes des Viertels davor mit da und sind die eines Laufs ohne ihn (Notiz 0060).
    let arrival = config.arrival()?;
    let entry = arrival.as_ref().map(|a| a.at);
    let (mut sim, resident_count) = city_run::build(config.plan(), registry)?;
<<<<<<< HEAD
    let residents = residents_of(&sim, registry);

    let mut tasks: Vec<Task> = Vec::new();
    let mut open: BTreeMap<AgentId, Task> = BTreeMap::new();
    let mut meals: BTreeMap<u64, u32> = BTreeMap::new();
    let mut aborts: BTreeMap<u64, BTreeMap<String, u32>> = BTreeMap::new();
    let mut min_needs: BTreeMap<u64, BTreeMap<String, f32>> = BTreeMap::new();
    let mut stuck: BTreeMap<u64, BTreeSet<AgentId>> = BTreeMap::new();
    let mut wait_stats = WaitStats::default();
    // Schlüssel `<viertel>/<objekt>` je platziertem Objekt (für die
    // Warteschlangen), auch in Kopien des Viertels.
    let object_keys: BTreeMap<ObjectId, String> = config
        .districts
        .iter()
        .filter_map(|d| Some((d, registry.district_layout(d)?)))
        .flat_map(|(d, layout)| {
            layout
                .placed_objects()
                .iter()
                .map(move |o| (city_sim::object_id(d, &o.key), format!("{d}/{}", o.key)))
        })
        .collect();
    // Strähne je Erwartung, Agent und Bedürfnis: mehrere Erwartungen zum
    // selben Bedürfnis (z. B. verschiedene Schwellen) zählen unabhängig.
    let mut need_streaks: BTreeMap<(usize, AgentId, String), u64> = BTreeMap::new();
    let mut violations: Vec<Violation> = Vec::new();
    let mut hashes = Vec::new();
    let no_unreachable = config.expectations.contains(&Expectation::NoUnreachable);
    let min_walks: Vec<u32> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::NoStuckBodies { min_walks_per_day } => Some(*min_walks_per_day),
            _ => None,
        })
        .collect();
    let place_key = |place: PlaceId| -> String {
        let mut layouts = config.districts.iter();
        let key = layouts.find_map(|d| registry.district_layout(d)?.place_key(place));
        key.map_or_else(|| format!("{place:?}"), str::to_owned)
    };

    let critical: Vec<(Vec<String>, f32, u64)> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::CriticalNeeds {
                needs,
                below,
                max_minutes,
            } => Some((needs.clone(), *below, u64::from(*max_minutes))),
            _ => None,
        })
        .collect();
    let label = |id: AgentId| -> String {
        let role = residents.get(&id).and_then(|r| r.role.as_deref());
        match role.and_then(|r| registry.roles.get(r)) {
            Some(def) => format!("{id} ({})", def.name),
            None => id.to_string(),
        }
    };

    let conserve = config
        .expectations
        .contains(&Expectation::MoneyConservation);
    let mut money_days: Vec<MoneyMetrics> = Vec::new();
    let mut money_before = sim.ledger().clone();
    let conserve_items = config.expectations.contains(&Expectation::ItemConservation);
    let deposit_backed = config.expectations.contains(&Expectation::DepositBacked);
    let mut goods_days: Vec<GoodsMetrics> = Vec::new();
    let mut goods_before = sim.world().resource::<Items>().counters().clone();
    let mut item_gaps: BTreeMap<String, i64> = BTreeMap::new();
    let climate_rules = &registry.balance.climate;
    let mut climate_samples: BTreeMap<u64, BTreeMap<String, ClimateSamples>> = BTreeMap::new();
    // Betriebe (Issue #51): Kennzahlen je Tag und Ladenschluss-Haltepunkte.
    let mut business_days: Vec<BTreeMap<String, BusinessMetrics>> = Vec::new();
    let mut business_before = business_counters(&sim);
    let mut closings = ClosingWatch::new(&config.expectations);
    // Haushalte (Issue #52): Schlüssel aller Haushalte vom Start und des Spielers ab
    // seinem Einzug (auch nach einem Wegzug), Zähler für die Tagesdifferenzen, Orte der Notunterkunft.
    let mut household_keys = household_keys_of(&sim);
    let mut household_days: Vec<HouseholdMetrics> = Vec::new();
    let mut chores_before = sim.world().resource::<HouseholdChores>().counters.clone();
    let shelter = shelter_places(registry, &config.districts);
    let mut shelter_with_home: BTreeMap<u64, u64> = BTreeMap::new();
    // Instandhaltung (Issue #54): Kennzahlen je Tag und die Erwartung
    // „Reparaturzeit“, geprüft an jedem Tagesende für die seit der letzten
    // Prüfung behobenen Defekte (Entwurf 9.2, Kritik 1 I11).
    let mut maintenance_days: Vec<MaintenanceMetrics> = Vec::new();
    let repair_limits: Vec<u32> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::RepairTime { max_hours } => Some(*max_hours),
            _ => None,
        })
        .collect();
    let mut repair_checked = sim.now();
    let lettable = lettable_units(registry, &config.districts);
    let player_units = player_units(registry, &config.districts);
    let mut satisfaction_days: Vec<SatisfactionMetrics> = Vec::new();
    let mut rent_days: Vec<RentMetrics> = Vec::new();
    let mut rent_before = sim.contracts().clone();
    let rent_on_time = config.expectations.contains(&Expectation::RentOnTime);
    let reduction_rates: Vec<satisfaction::ReductionRates> = config
        .expectations
        .iter()
        .filter_map(|e| match *e {
            Expectation::RentReduction {
                heating_percent: heating,
                other_percent: other,
            } => Some(satisfaction::ReductionRates { heating, other }),
            _ => None,
        })
        .collect();
    // Status-Effekte (Issue #57): alle Ereignisse des Laufs.
    let mut status_events: Vec<StatusEvent> = Vec::new();
    let mut status_days: Vec<StatusMetrics> = Vec::new();
    let mut deposit_days: Vec<DepositMetrics> = Vec::new();
    let mut empties = deposit_report::EmptiesLog::default();
    let round = |r: &Resident| {
        r.duty_tags
            .iter()
            .any(|t| t == collector_report::ROUND_TASK)
    };
    let collectors = residents.iter().filter(|(_, r)| round(r));
    let mut collectors =
        collector_report::CollectorLog::new(collectors.map(|(&id, _)| id).collect());
    let mut player_days: Vec<Option<PlayerMetrics>> = Vec::new();
    let mut player_log = PlayerLog::new(registry, &config.expectations);
    let mut forage_log = forage_report::ForageLog::default();
    let mut lod_days: Vec<LodMetrics> = Vec::new();
    let mut lod_before = (sim.lod_stats(), sim.nav_stats());
=======
    let mut log = RunLog::new(config, registry, &sim, resident_count, entry);
>>>>>>> origin/main

    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        let target = SimTime::from_ticks((sim.now().ticks() + step).min(end.ticks()));
        // Zusätzliche Haltepunkte nach den Ladenschlüssen im Abschnitt
        // (Entwurf 8, F10) und beim Einzug des Spielers; der letzte ist `target`.
<<<<<<< HEAD
        for stop in closings.plan(&sim, target) {
=======
        for stop in log.stops(&sim, target) {
>>>>>>> origin/main
            let due = |a: &&Arrival| a.at >= sim.now() && a.at < stop;
            if let Some(arrival) = arrival.as_ref().filter(due) {
                let at = arrival.at;
                sim.run_until(at, true);
                arrival.move_in(&mut sim, registry)?;
<<<<<<< HEAD
                household_keys.extend(household_keys_of(&sim));
=======
                log.player_moved_in(&sim);
>>>>>>> origin/main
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
