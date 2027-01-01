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

use city_content::{
    BandMetric, Expectation, PlayerStartDef, Registry, ScenarioDef, ScenarioIntent,
};
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime};
use city_run::{Arrival, Nav, Plan};
use city_sim::climate::outside_temperature;
use city_sim::household::HouseholdChores;
use city_sim::player::run_up_line;
use city_sim::scheduler::AgentIndex;
use city_sim::{AccountId, CurrentTask, DayPlans, Households, Items, SimWorld};
use std::collections::{BTreeMap, BTreeSet};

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
pub mod package;
pub mod perf;
pub mod player_report;
#[cfg(feature = "profile")]
pub mod profile;
mod queue_report;
mod rent_report;
pub mod replay;
mod report;
pub mod satisfaction;
pub mod save;
mod status;
mod task_report;

pub use business_report::{BusinessMetrics, check_deposit_backed};
pub use climate_report::{ApartmentClimate, ClimateMetrics};
pub use collector_report::{CollectorDay, CollectorMetrics, CollectorWeek};
pub use deposit_report::DepositMetrics;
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

use business_report::{ClosingWatch, business_counters, business_metrics};
use climate_report::ClimateSamples;
use context::{Resident, RunContext, place_of_object};
use goods_report::goods_metrics;
use household_report::{
    household_keys_of, household_metrics, shelter_places, uses_shelter_with_home,
};
use lod_report::check_stuck_bodies;
use maintenance_report::{check_repair_time, maintenance_metrics};
use money_report::money_metrics;
use player_report::PlayerLog;
use queue_report::WaitStats;
use rent_report::{check_rent_on_time, lettable_units, player_units, rent_metrics};
use satisfaction::SatisfactionMetrics;
use status::StatusLog;
use task_report::{
    TaskDay, TaskLog, check_attendance, check_duration, check_opening, check_unreachable,
    departures,
};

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

/// Wie [`run`], ruft aber nach jedem Messabschnitt (alle
/// [`SAMPLE_MINUTES`] Spielminuten, vor der Messung) `hook` auf. Für Tests,
/// die absichtlich in die Simulation eingreifen (z. B. eine Buchung ohne
/// Gegenbuchung für die Geld-Erhaltung).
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
    let ctx = RunContext::new(config, registry, &sim);
    let residents = &ctx.residents;
    let object_keys = &ctx.object_keys;
    let label = |id: AgentId| ctx.label(id);

    let mut task_log = TaskLog::default();
    let mut task_days: Vec<TaskDay> = Vec::new();
    let mut min_needs: BTreeMap<u64, BTreeMap<String, f32>> = BTreeMap::new();
    let mut stuck: BTreeMap<u64, BTreeSet<AgentId>> = BTreeMap::new();
    let mut wait_stats = WaitStats::default();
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
    let place_key = |place: PlaceId| ctx.place_key(place);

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
    let mut status_log = StatusLog::default();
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

    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    let mut runs_before = sim.schedule_runs();
    while sim.now() < end {
        let target = SimTime::from_ticks((sim.now().ticks() + step).min(end.ticks()));
        // Zusätzliche Haltepunkte nach den Ladenschlüssen im Abschnitt
        // (Entwurf 8, F10) und beim Einzug des Spielers; der letzte ist `target`.
        for stop in closings.plan(&sim, target) {
            let due = |a: &&Arrival| a.at >= sim.now() && a.at < stop;
            if let Some(arrival) = arrival.as_ref().filter(due) {
                let at = arrival.at;
                sim.run_until(at, true);
                arrival.move_in(&mut sim, registry)?;
                household_keys.extend(household_keys_of(&sim));
                eprintln!("{}", run_up_line(at, at));
            }
            sim.run_until(stop, true);
            closings.observe(&sim, &label, &mut violations);
        }
        hook(&mut sim);
        let now = sim.now();
        // Ereignisse liegen im abgelaufenen Abschnitt.
        let has_player = config.player.is_some() && entry.is_none_or(|at| at < now);
        if has_player {
            player_log.sample(&sim, SAMPLE_MINUTES, &mut violations);
        }
        let player = sim.player();
        for ev in sim.drain_task_events() {
            forage_log.observe_task(player, &ev);
            let Some(resident) = residents.get(&ev.agent) else {
                continue;
            };
            task_log.observe(registry, resident, &ev);
            wait_stats.observe(&ev);
            if no_unreachable {
                violations.extend(check_unreachable(&ev, &label, object_keys));
            }
            if uses_shelter_with_home(&sim, &shelter, &ev) {
                *shelter_with_home.entry(ev.at.day()).or_default() += 1;
            }
        }
        status_log.observe(residents, sim.drain_status_events());
        let empties_events = sim.drain_empties_events();
        collectors.observe(&sim, &empties_events);
        forage_log.observe_empties(&sim, &empties_events);
        empties.extend(empties_events);
        // Messung zum Ende des Abschnitts; sie zählt zum Tag davor.
        let day = SimTime::from_ticks(now.ticks() - 1).day();
        let climate = sim.room_climate();
        let flats = climate_samples.entry(day).or_default();
        for key in climate.apartments().keys() {
            let Some(temp) = climate.apartment_temperature(key) else {
                continue;
            };
            let s = flats.entry(key.clone()).or_insert(ClimateSamples {
                min: temp,
                ..Default::default()
            });
            s.min = s.min.min(temp);
            s.sum += f64::from(temp);
            s.count += 1;
            s.below += u32::from(temp < climate_rules.comfort.cold_below);
        }
        let world = sim.world();
        for (&id, &entity) in &world.resource::<AgentIndex>().0 {
            if !residents.contains_key(&id) {
                continue;
            }
            if let Some(task) = world.get::<CurrentTask>(entity)
                && task.expected_end < now
            {
                stuck.entry(day).or_default().insert(id);
            }
            let Some(needs) = sim.needs_now(entity) else {
                continue;
            };
            let mins = min_needs.entry(day).or_default();
            for (need, &value) in &needs.values {
                let m = mins.entry(need.clone()).or_insert(value);
                *m = m.min(value);
            }
            for (rule, (watched, below, max)) in critical.iter().enumerate() {
                for need in watched {
                    let Some(&value) = needs.values.get(need) else {
                        continue;
                    };
                    let streak = need_streaks.entry((rule, id, need.clone())).or_insert(0);
                    if value >= *below {
                        *streak = 0;
                        continue;
                    }
                    *streak += SAMPLE_MINUTES;
                    // Genau einmal je Strähne melden.
                    if *streak > *max && *streak - SAMPLE_MINUTES <= *max {
                        let doing = world
                            .get::<CurrentTask>(entity)
                            .map_or("untätig", |t| t.interaction_id().unwrap_or(&t.task_id));
                        let block = world
                            .get::<DayPlans>(entity)
                            .and_then(|p| p.block_at(now))
                            .map_or("-", |b| b.kind.as_str());
                        violations.push(Violation {
                            day: day + 1,
                            at: now,
                            agent: Some(label(id)),
                            rule: "kritische Bedürfnisse".into(),
                            message: format!(
                                "{need} seit mehr als {max} min unter {below} (bis {:02}:{:02}, \
                                 zuletzt `{doing}` im Block {block})",
                                now.hour(),
                                now.minute()
                            ),
                        });
                    }
                }
            }
        }
        if now.tick_of_day() == 3 * SimTime::TICKS_PER_HOUR {
            closings.night(&sim, &label, &mut violations);
        }
        if now.tick_of_day() == 0 {
            if let Some(at) = entry.filter(|&at| at > now) {
                eprintln!("{}", run_up_line(now, at));
            }
            let runs = sim.schedule_runs();
            hashes.push((format!("{:016x}", sim.state_hash()), runs - runs_before));
            runs_before = runs;
            let ledger = sim.ledger().clone();
            let day = now.day();
            task_days.push(task_log.day_end(&ctx, day - 1));
            if conserve && let Some(v) = check_money_conservation(&money_before, &ledger, day) {
                violations.push(Violation { at: now, ..v });
            }
            money_days.push(money_metrics(
                &money_before,
                &ledger,
                sim.world().resource::<Households>(),
                sim.player_household(),
            ));
            money_before = ledger;
            let goods = goods_metrics(&goods_before, &sim);
            if deposit_backed {
                let counters = business_counters(&sim);
                for message in check_deposit_backed(&counters) {
                    violations.push(Violation {
                        day,
                        at: now,
                        agent: None,
                        rule: Expectation::DepositBacked.rule().into(),
                        message,
                    });
                }
            }
            if conserve_items {
                for v in check_item_conservation(
                    registry,
                    &sim,
                    &goods_before,
                    &goods,
                    &mut item_gaps,
                    day,
                ) {
                    violations.push(Violation { at: now, ..v });
                }
            }
            deposit_days.push(DepositMetrics::measure(
                &goods_before,
                &business_before,
                &mut empties,
                &sim,
                day - 1,
            ));
            goods_before = sim.world().resource::<Items>().counters().clone();
            household_days.push(household_metrics(
                registry,
                &chores_before,
                &sim,
                &goods,
                &household_keys,
                day - 1,
            ));
            chores_before = sim.world().resource::<HouseholdChores>().counters.clone();
            goods_days.push(goods);
            business_days.push(business_metrics(&business_before, &sim, day - 1));
            business_before = business_counters(&sim);
            closings.forget_before(now);
            let mut maintenance = maintenance_metrics(&sim, now);
            for &max_hours in &repair_limits {
                let found = check_repair_time(
                    sim.defects(),
                    sim.craft_jobs(),
                    object_keys,
                    max_hours,
                    (repair_checked, now),
                    None,
                );
                maintenance.repair_time_violations += found.len() as u32;
                violations.extend(found);
            }
            repair_checked = now;
            maintenance_days.push(maintenance);
            satisfaction_days.push(SatisfactionMetrics::of(&sim, day - 1));
            rent_days.push(rent_metrics(&rent_before, &sim, &lettable, day - 1));
            if rent_on_time {
                violations.extend(check_rent_on_time(
                    &rent_before,
                    sim.contracts(),
                    &player_units,
                    now,
                ));
            }
            for &rates in &reduction_rates {
                violations.extend(satisfaction::check_rent_reduction(
                    sim.contracts(),
                    sim.defects(),
                    registry,
                    object_keys,
                    rates,
                    now,
                ));
            }
            rent_before = sim.contracts().clone();
            let active = status::active_cases(&sim, residents);
            status_days.push(status_log.day_end(active, day - 1));
            // Nach dem Szenario und nicht nach dem Agenten: Den gibt es nach einer
            // Räumung nicht mehr, ihre Nachricht schon.
            player_days.push(has_player.then(|| player_log.finish_day(&sim, &mut violations)));
            let lod_now = (sim.lod_stats(), sim.nav_stats());
            lod_days.push(LodMetrics::since(&lod_before, &lod_now));
            for &min in &min_walks {
                let (before, stats) = (&lod_before.1, &lod_now.1);
                let found = check_stuck_bodies(before, stats, min, now, &label, &place_key);
                violations.extend(found);
            }
            lod_before = lod_now;
        }
    }
    // „Reparaturzeit“ am Laufende: offene gemeldete Defekte (9.2).
    for &max_hours in &repair_limits {
        let found = check_repair_time(
            sim.defects(),
            sim.craft_jobs(),
            object_keys,
            max_hours,
            (repair_checked, sim.now()),
            Some(sim.now()),
        );
        if let Some(last) = maintenance_days.last_mut() {
            last.repair_time_violations += found.len() as u32;
        }
        violations.extend(found);
    }
    player_log.finish(end, &mut violations);
    let (forage_days, foraging) = forage_log.finish(end);
    for rule in &config.expectations {
        violations.extend(forage_report::check(rule, &foraging, end));
    }
    // Am Laufende noch nicht leer gesehene Einheiten zählen bis zum Ende.
    closings.flush(end);
    let tasks = task_log.finish(end);

    let mut days = Vec::new();
    for (day, ((hash, schedule_runs), done)) in hashes.into_iter().zip(task_days).enumerate() {
        let day = day as u64;
        let collected = |agent| done.collecting.get(&agent).copied().unwrap_or(0);
        days.push(DayMetrics {
            day: day + 1,
            hash,
            schedule_runs,
            sleep_hours: done.sleep_hours,
            meals: done.meals,
            work_hours: done.work_hours,
            travel_minutes: done.travel_minutes,
            min_needs: min_needs.remove(&day).unwrap_or_default(),
            aborts: done.aborts,
            stuck_agents: stuck.get(&day).map_or(0, |s| s.len() as u32),
            queue_wait: wait_stats.queue_wait(day, object_keys),
            impatience: wait_stats.impatience.get(&day).copied().unwrap_or(0),
            interruptions: wait_stats.interruptions.remove(&day).unwrap_or_default(),
            money: money_days.get(day as usize).cloned().unwrap_or_default(),
            deposit: deposit_days.get(day as usize).cloned().unwrap_or_default(),
            collectors: collectors.finish_day(day, collected),
            player: player_days.get(day as usize).cloned().flatten(),
            foraging: (config.player.is_some())
                .then(|| forage_days.get(&day).cloned().unwrap_or_default()),
            goods: goods_days.get(day as usize).cloned().unwrap_or_default(),
            household: HouseholdMetrics {
                shelter_with_home: shelter_with_home.get(&day).copied().unwrap_or(0),
                ..household_days
                    .get(day as usize)
                    .cloned()
                    .unwrap_or_default()
            },
            maintenance: MaintenanceMetrics {
                craftsman_utilization_permille: done.craftsman_utilization_permille,
                ..maintenance_days
                    .get(day as usize)
                    .cloned()
                    .unwrap_or_default()
            },
            businesses: {
                let mut b = business_days.get(day as usize).cloned().unwrap_or_default();
                for (key, minutes) in closings.rest_max.remove(&day).unwrap_or_default() {
                    if let Some(m) = b.get_mut(&key) {
                        m.rest_max_minutes = minutes;
                    }
                }
                b
            },
            climate: ClimateMetrics {
                apartments: climate_samples
                    .remove(&day)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(flat, s)| {
                        let c = ApartmentClimate {
                            min: s.min,
                            mean: (s.sum / f64::from(s.count.max(1))) as f32,
                            hours_below_cold: f64::from(s.below) * SAMPLE_MINUTES as f64 / 60.0,
                        };
                        (flat, c)
                    })
                    .collect(),
                outside_hourly: (0..24)
                    .map(|h| {
                        outside_temperature(&climate_rules.outside_curve, SimTime::at(day, h, 0))
                    })
                    .collect(),
            },
            lod: lod_days.get(day as usize).copied().unwrap_or_default(),
            satisfaction: satisfaction_days
                .get(day as usize)
                .cloned()
                .unwrap_or_default(),
            rent: rent_days.get(day as usize).cloned().unwrap_or_default(),
            status: status_days.get(day as usize).cloned().unwrap_or_default(),
        });
    }

    let totals: Vec<Money> = days.iter().map(|d| d.money.total).collect();
    let first_payment_week = registry.balance.money.wages.first_payment_week;
    let weeks = bands::weekly_growth(&totals, first_payment_week);
    for &(day, growth) in &weeks {
        days[day as usize - 1].money.week_growth = Some(growth);
    }
    let departed = departures(sim.contracts());
    let left = |agent| departed.get(&residents.get(&agent)?.household?).copied();
    let collector_days: Vec<&CollectorMetrics> = days.iter().map(|d| &d.collectors).collect();
    let sick = status_log.sick;
    let collector_weeks = collectors.weeks(&collector_days, left, &sick);
    for expectation in &config.expectations {
        match expectation {
            Expectation::TaskDuration {
                max_minutes,
                allowed_tags,
            } => {
                let limits = (*max_minutes, allowed_tags.as_slice());
                check_duration(registry, &tasks, limits, &label, &mut violations);
            }
            Expectation::ShiftAttendance { min_share, roles } => {
                let place_of = |object: ObjectId| place_of_object(&sim, object);
                check_attendance(
                    config,
                    registry,
                    residents,
                    &sick,
                    &departures(sim.contracts()),
                    &tasks,
                    *min_share,
                    roles,
                    &label,
                    &place_of,
                    &mut violations,
                );
            }
            Expectation::NewEmpties {
                min_per_open_day,
                max_per_open_day,
                min_zones,
                min_resident_drinks,
            } => {
                let deposit: Vec<&DepositMetrics> = days.iter().map(|d| &d.deposit).collect();
                let per_day = u64::from(*min_per_open_day)..=u64::from(*max_per_open_day);
                let least = [*min_zones, *min_resident_drinks].map(u64::from);
                for (day, message) in deposit_report::check_new_empties(&deposit, &per_day, least) {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: None,
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            Expectation::CollectorIncome { min, max } => {
                let found =
                    collector_report::check_income(&collector_weeks, (*min, *max), config.days);
                for (day, agent, message) in found {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: agent.map(label),
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            Expectation::Band { metric, min, max } => {
                let limits = bands::Limits {
                    min: *min,
                    max: *max,
                };
                let found = match metric {
                    BandMetric::MoneyGrowthPerWeek => {
                        bands::check_growth(&weeks, limits, config.days)
                    }
                    BandMetric::Evictions => {
                        let per_day: Vec<u64> = days.iter().map(|d| d.rent.evictions).collect();
                        bands::check_total("Räumungen", &per_day, limits)
                    }
                    BandMetric::TenantMoveOuts => {
                        let per_day = days.iter().map(|d| d.satisfaction.move_outs);
                        let per_day: Vec<u64> = per_day.collect();
                        bands::check_total("Auszüge nach Kündigung des Mieters", &per_day, limits)
                    }
                    BandMetric::BusinessDaysNegative => {
                        let balances: Vec<_> = days.iter().map(|d| &d.money.businesses).collect();
                        bands::check_negative_days(&balances, limits)
                    }
                };
                for (day, message) in found {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: None,
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            // während des Laufs geprüft
            Expectation::CriticalNeeds { .. }
            | Expectation::MoneyConservation
            | Expectation::ItemConservation
            | Expectation::ClosingTime { .. }
            | Expectation::RepairTime { .. }
            | Expectation::NoUnreachable
            | Expectation::NoStuckBodies { .. }
            | Expectation::RentOnTime
            | Expectation::RentReduction { .. }
            | Expectation::DepositBacked
            | Expectation::PlayerSurvives { .. }
            | Expectation::PlayerRentOnTime { .. }
            | Expectation::PlayerLivesOnWork { .. }
            | Expectation::PlayerForages { .. } => {}
            Expectation::OpeningTime { max_delay_minutes } => {
                check_opening(
                    config,
                    registry,
                    &sim,
                    residents,
                    &sick,
                    &departures(sim.contracts()),
                    &tasks,
                    u64::from(*max_delay_minutes),
                    &mut violations,
                );
            }
        }
    }
    // Stabil nach Zeitpunkt: Der erste Verstoß ist der früheste.
    violations.sort_by_key(|v| v.at);

    Ok(Report {
        scenario: config.name.clone(),
        district: config.districts.first().cloned().unwrap_or_default(),
        copies: config.districts.len(),
        seed: config.seed,
        residents: resident_count,
        days,
        collector_weeks,
        foraging: config.player.is_some().then_some(foraging),
        violations,
    })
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
