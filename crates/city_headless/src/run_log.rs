//! Die Sammler aller Bereiche: Sie messen im Lauf mit, am Tagesende entsteht daraus
//! [`DayMetrics`], am Laufende der [`Report`].

use crate::bands::{self, Limits};
use crate::business_report::{BusinessLog, ClosingWatch};
use crate::climate_report::ClimateLog;
use crate::collector_report::{self, CollectorLog};
use crate::context::{RunContext, place_of_object};
use crate::deposit_report::{self, DepositLog};
use crate::forage_report::{self, ForageLog};
use crate::goods_report::GoodsLog;
use crate::household_report::HouseholdLog;
use crate::lod_report::LodLog;
use crate::maintenance_report::MaintenanceLog;
use crate::money_report::MoneyLog;
use crate::needs_report::NeedsLog;
use crate::player_report::PlayerLog;
use crate::queue_report::WaitStats;
use crate::rent_report::RentLog;
use crate::satisfaction::SatisfactionMetrics;
use crate::status::{self, SickDays, StatusLog};
use crate::task_report::{
    Task, TaskLog, check_attendance, check_duration, check_opening, check_unreachable, departures,
};
use crate::{
    CollectorMetrics, CollectorWeek, DayMetrics, DepositMetrics, Report, RunConfig, SAMPLE_MINUTES,
    Violation,
};
use city_content::{BandMetric, Expectation, Registry};
use city_core::{AgentId, Money, SimTime};
use city_sim::SimWorld;

/// Ablauf: nach jedem Messabschnitt [`sample`](Self::sample), um Mitternacht danach
/// [`day_end`](Self::day_end), am Ende [`finish`](Self::finish). Verstöße vom selben
/// Zeitpunkt stehen im Report in der Reihenfolge, in der die Bereiche sie melden.
pub(crate) struct RunLog<'a> {
    ctx: RunContext<'a>,
    /// Bewohner im ganzen Viertel für den Kopf des Reports.
    resident_count: usize,
    /// Einzug des Spielers, wenn er später kommt als die Bewohner.
    entry: Option<SimTime>,
    /// Schedule-Läufe bis zum Ende des Vortags.
    schedule_runs: u64,
    tasks: TaskLog,
    waits: WaitStats,
    needs: NeedsLog,
    climate: ClimateLog,
    money: MoneyLog,
    goods: GoodsLog,
    deposit: DepositLog,
    businesses: BusinessLog,
    closings: ClosingWatch,
    households: HouseholdLog,
    maintenance: MaintenanceLog,
    rent: RentLog,
    status: StatusLog,
    collectors: CollectorLog,
    player: PlayerLog<'a>,
    foraging: ForageLog,
    lod: LodLog,
    days: Vec<DayMetrics>,
    violations: Vec<Violation>,
}

impl<'a> RunLog<'a> {
    /// `sim` ist die Welt beim Start mit `resident_count` Bewohnern.
    pub(crate) fn new(
        config: &'a RunConfig,
        registry: &'a Registry,
        sim: &SimWorld,
        resident_count: usize,
        entry: Option<SimTime>,
    ) -> Self {
        let ctx = RunContext::new(config, registry, sim);
        let expectations = &config.expectations;
        Self {
            resident_count,
            entry,
            schedule_runs: sim.schedule_runs(),
            tasks: TaskLog::default(),
            waits: WaitStats::default(),
            needs: NeedsLog::new(expectations),
            climate: ClimateLog::default(),
            money: MoneyLog::new(expectations, sim),
            goods: GoodsLog::new(expectations, sim),
            deposit: DepositLog::new(expectations),
            businesses: BusinessLog::new(sim),
            closings: ClosingWatch::new(expectations),
            households: HouseholdLog::new(&ctx, sim),
            maintenance: MaintenanceLog::new(expectations, sim),
            rent: RentLog::new(&ctx, sim),
            status: StatusLog::default(),
            collectors: CollectorLog::new(&ctx.residents),
            player: PlayerLog::new(registry, expectations),
            foraging: ForageLog::default(),
            lod: LodLog::new(expectations, sim),
            days: Vec::new(),
            violations: Vec::new(),
            ctx,
        }
    }

    /// Haltepunkte im Abschnitt bis `target`, der letzte ist `target`.
    pub(crate) fn stops(&mut self, sim: &SimWorld, target: SimTime) -> Vec<SimTime> {
        self.closings.plan(sim, target)
    }

    /// Ein Haltepunkt ist erreicht.
    pub(crate) fn at_stop(&mut self, sim: &SimWorld) {
        let label = |id| self.ctx.label(id);
        self.closings.observe(sim, &label, &mut self.violations);
    }

    /// Der Spieler ist eingezogen.
    pub(crate) fn player_moved_in(&mut self, sim: &SimWorld) {
        self.households.moved_in(sim);
    }

    /// Ist der Spieler des Szenarios schon eingezogen? Nach dem Szenario und nicht nach dem
    /// Agenten: Den gibt es nach einer Räumung nicht mehr, seine Nachrichten schon.
    fn has_player(&self, now: SimTime) -> bool {
        self.ctx.config.player.is_some() && self.entry.is_none_or(|at| at < now)
    }

    /// Misst am Ende eines Abschnitts. Seine Ereignisse liegen in ihm, die Messwerte
    /// zählen zum Tag davor.
    pub(crate) fn sample(&mut self, sim: &mut SimWorld) {
        let now = sim.now();
        if self.ctx.add_newcomers(sim) {
            self.households.moved_in(sim);
        }
        if self.has_player(now) {
            self.player
                .sample(sim, SAMPLE_MINUTES, &mut self.violations);
        }
        self.observe_tasks(sim);
        let events = sim.drain_status_events();
        self.status.observe(&self.ctx.residents, events);
        let empties = sim.drain_empties_events();
        let today = self.days.len() as u64;
        debug_assert!(empties.iter().all(|e| e.at.day() >= today));
        self.collectors.observe(sim, &empties);
        self.foraging.observe_empties(sim, &empties);
        self.deposit.observe(empties);
        self.climate.sample(self.ctx.registry, sim);
        self.needs.sample(&self.ctx, sim, &mut self.violations);
        if now.tick_of_day() == 3 * SimTime::TICKS_PER_HOUR {
            let label = |id| self.ctx.label(id);
            self.closings.night(sim, &label, &mut self.violations);
        }
    }

    fn observe_tasks(&mut self, sim: &mut SimWorld) {
        let ctx = &self.ctx;
        let expectations = &ctx.config.expectations;
        let no_unreachable = expectations.contains(&Expectation::NoUnreachable);
        let label = |id| ctx.label(id);
        let player = sim.player();
        let today = self.days.len() as u64;
        for ev in sim.drain_task_events() {
            debug_assert!(
                ev.at.day() >= today,
                "der Tag ist schon abgerechnet: {ev:?}"
            );
            self.foraging.observe_task(player, &ev);
            let Some(resident) = ctx.residents.get(&ev.agent) else {
                continue;
            };
            let substitute = sim.substitute_role(ev.agent);
            self.tasks.observe(ctx.registry, resident, substitute, &ev);
            self.waits.observe(&ev);
            if no_unreachable {
                let found = check_unreachable(&ev, &label, &ctx.object_keys);
                self.violations.extend(found);
            }
            self.households.observe(sim, &ev);
        }
    }

    /// Schließt den Spieltag ab, der gerade endet.
    pub(crate) fn day_end(&mut self, sim: &mut SimWorld) {
        let hash = format!("{:016x}", sim.state_hash());
        let sim = &*sim;
        let runs = sim.schedule_runs();
        let schedule_runs = runs - std::mem::replace(&mut self.schedule_runs, runs);
        let has_player = self.has_player(sim.now());
        let day = sim.now().day() - 1;
        let (ctx, found) = (&self.ctx, &mut self.violations);

        let tasks = self.tasks.day_end(ctx, day);
        let waits = self.waits.day_end(day, &ctx.object_keys);
        let (min_needs, stuck_agents) = self.needs.day_end();
        let money = self.money.day_end(sim, found);
        // Vor Waren und Betrieben: Das Pfand liest deren Zähler vom Vortag.
        let (goods, shops) = (&self.goods.before, &self.businesses.before);
        let deposit = self.deposit.day_end(goods, shops, sim, day, found);
        let goods = self.goods.day_end(ctx.registry, sim, found);
        let household = self.households.day_end(ctx.registry, sim, &goods, day);
        let businesses = self.businesses.day_end(sim, day);
        self.closings.forget_before(sim.now());
        let utilization = tasks.craftsman_utilization_permille;
        let maintenance = self.maintenance.day_end(ctx, sim, utilization, found);
        let rent = self.rent.day_end(ctx, sim, day, found);
        let active = status::active_cases(sim, &ctx.residents);
        let player = has_player.then(|| self.player.day_end(sim, found));
        let foraging = self.foraging.day_end(day);
        let lod = self.lod.day_end(ctx, sim, found);

        self.days.push(DayMetrics {
            day: day + 1,
            hash,
            schedule_runs,
            sleep_hours: tasks.sleep_hours,
            meals: tasks.meals,
            pub_visits: tasks.pub_visits,
            work_hours: tasks.work_hours,
            travel_minutes: tasks.travel_minutes,
            min_needs,
            aborts: tasks.aborts,
            stuck_agents,
            queue_wait: waits.queue_wait,
            impatience: waits.impatience,
            interruptions: waits.interruptions,
            money,
            climate: self.climate.day_end(ctx.registry, day),
            goods,
            businesses,
            household,
            maintenance,
            lod,
            satisfaction: SatisfactionMetrics::of(sim, day),
            rent,
            status: self.status.day_end(active, day),
            deposit,
            collectors: self.collectors.day_end(day, &tasks.collecting),
            player,
            foraging: ctx.config.player.is_some().then_some(foraging),
        });
    }

    /// Der Report nach dem letzten Tagesende. Zwei Kennzahlen stehen erst jetzt fest und
    /// kommen in die fertigen Tage: das Wochenwachstum und der Rest der Ladenschlüsse.
    pub(crate) fn finish(mut self, sim: &SimWorld) -> Report {
        let config = self.ctx.config;
        let end = SimTime::at(config.days, 0, 0);
        let last = self.days.last_mut().map(|day| &mut day.maintenance);
        self.maintenance
            .finish(&self.ctx, sim, last, &mut self.violations);
        self.player.finish(end, &mut self.violations);
        let foraging = self.foraging.finish();
        for rule in &config.expectations {
            let found = forage_report::check(rule, &foraging, end);
            self.violations.extend(found);
        }
        for (day, by_business) in self.closings.finish(end) {
            let Some(metrics) = self.days.get_mut(day as usize) else {
                continue;
            };
            for (business, minutes) in by_business {
                if let Some(business) = metrics.businesses.get_mut(&business) {
                    business.rest_max_minutes = minutes;
                }
            }
        }
        let totals: Vec<Money> = self.days.iter().map(|d| d.money.total).collect();
        let first_week = self.ctx.registry.balance.money.wages.first_payment_week;
        let weeks = bands::weekly_growth(&totals, first_week);
        for &(day, growth) in &weeks {
            self.days[day as usize - 1].money.week_growth = Some(growth);
        }

        let departed = departures(sim.contracts());
        let residents = &self.ctx.residents;
        let left = |agent| departed.get(&residents.get(&agent)?.household?).copied();
        let sick = self.status.sick;
        let collected: Vec<&CollectorMetrics> = self.days.iter().map(|d| &d.collectors).collect();
        let collector_weeks = self.collectors.weeks(&collected, left, &sick);
        let outcome = Outcome {
            ctx: &self.ctx,
            sim,
            days: &self.days,
            tasks: &self.tasks.finish(end),
            sick: &sick,
            money_weeks: &weeks,
            collector_weeks: &collector_weeks,
        };
        for expectation in &config.expectations {
            outcome.check(expectation, &mut self.violations);
        }
        // Stabil nach Zeitpunkt: Der erste Verstoß ist der früheste.
        self.violations.sort_by_key(|v| v.at);

        Report {
            scenario: config.name.clone(),
            district: config.districts.first().cloned().unwrap_or_default(),
            copies: config.districts.len(),
            seed: config.seed,
            residents: self.resident_count,
            days: self.days,
            collector_weeks,
            foraging: config.player.is_some().then_some(foraging),
            violations: self.violations,
        }
    }
}

/// Der fertige Lauf für die Erwartungen, die ihn als Ganzes prüfen.
struct Outcome<'a> {
    ctx: &'a RunContext<'a>,
    sim: &'a SimWorld,
    days: &'a [DayMetrics],
    tasks: &'a [Task],
    sick: &'a SickDays,
    /// Geldwachstum je Woche ([`bands::weekly_growth`]).
    money_weeks: &'a [(u64, Money)],
    collector_weeks: &'a [CollectorWeek],
}

impl Outcome<'_> {
    fn check(&self, expectation: &Expectation, violations: &mut Vec<Violation>) {
        let RunContext {
            config,
            registry,
            residents,
            ..
        } = self.ctx;
        let label = |id| self.ctx.label(id);
        // Verstoß am Ende eines Tages (1-basiert).
        let on_day = |day, agent: Option<AgentId>, message| Violation {
            day,
            at: SimTime::at(day, 0, 0),
            agent: agent.map(label),
            rule: expectation.rule().into(),
            message,
        };
        match expectation {
            Expectation::TaskDuration {
                max_minutes,
                allowed_tags,
            } => {
                let limits = (*max_minutes, allowed_tags.as_slice());
                check_duration(registry, self.tasks, limits, &label, violations);
            }
            Expectation::ShiftAttendance { min_share, roles } => check_attendance(
                config,
                registry,
                residents,
                self.sick,
                &departures(self.sim.contracts()),
                self.tasks,
                *min_share,
                roles,
                &label,
                &|object| place_of_object(self.sim, object),
                violations,
            ),
            Expectation::OpeningTime { max_delay_minutes } => check_opening(
                config,
                registry,
                self.sim,
                residents,
                self.sick,
                &departures(self.sim.contracts()),
                self.tasks,
                u64::from(*max_delay_minutes),
                violations,
            ),
            Expectation::NewEmpties {
                min_per_open_day,
                max_per_open_day,
                min_zones,
                min_resident_drinks,
            } => {
                let deposit: Vec<&DepositMetrics> = self.days.iter().map(|d| &d.deposit).collect();
                let per_day = u64::from(*min_per_open_day)..=u64::from(*max_per_open_day);
                let least = [*min_zones, *min_resident_drinks].map(u64::from);
                let found = deposit_report::check_new_empties(&deposit, &per_day, least);
                let found = found.into_iter();
                violations.extend(found.map(|(day, message)| on_day(day, None, message)));
            }
            Expectation::CollectorIncome { min, max } => {
                let weeks = self.collector_weeks;
                let found = collector_report::check_income(weeks, (*min, *max), config.days);
                let found = found.into_iter();
                violations.extend(found.map(|(day, agent, message)| on_day(day, agent, message)));
            }
            Expectation::Band { metric, min, max } => {
                let (min, max) = (*min, *max);
                let found = self.check_band(*metric, Limits { min, max });
                let found = found.into_iter();
                violations.extend(found.map(|(day, message)| on_day(day, None, message)));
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
        }
    }

    fn check_band(&self, metric: BandMetric, limits: Limits) -> Vec<(u64, String)> {
        let days = self.days.iter();
        match metric {
            BandMetric::MoneyGrowthPerWeek => {
                bands::check_growth(self.money_weeks, limits, self.ctx.config.days)
            }
            BandMetric::Evictions => {
                let per_day: Vec<u64> = days.map(|d| d.rent.evictions).collect();
                bands::check_total("Räumungen", &per_day, limits)
            }
            BandMetric::TenantMoveOuts => {
                let per_day: Vec<u64> = days.map(|d| d.satisfaction.move_outs).collect();
                bands::check_total("Auszüge nach Kündigung des Mieters", &per_day, limits)
            }
            BandMetric::BusinessDaysNegative => {
                let balances: Vec<_> = days.map(|d| &d.money.businesses).collect();
                bands::check_negative_days(&balances, limits)
            }
        }
    }
}
