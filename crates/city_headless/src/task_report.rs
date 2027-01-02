//! Was die Bewohner tun, aus den Task-Ereignissen: Zeilen je Task, daraus die
//! Kennzahlen je Kopf und je Rolle und die Erwartungen „Task-Dauer“,
//! „Schichtzeit“, „Öffnungszeit“ und „Erreichbarkeit“.

use crate::collector_report::{RETURN_TASK, ROUND_TASK};
use crate::context::{Resident, RunContext, place_of_object, tags_of};
use crate::maintenance_report::permille;
use crate::status::{self, SickDays};
use crate::{RunConfig, Violation};
use city_content::{Expectation, Registry};
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, SimTime, Weekday};
use city_sim::craft::{CRAFT_JOB_TASK, STANDBY_TAG};
use city_sim::day_plan::generate_day_plan;
use city_sim::{
    AbortReason, BlockHardness, BlockKind, Contracts, PlaceIndex, SimWorld, TaskEvent,
    TaskEventKind,
};
use std::collections::{BTreeMap, BTreeSet};

/// Interaktion des Personalessens im Personalraum (Notiz 0025).
const STAFF_MEAL: &str = "staff.meal";

/// Ein abgeschlossener (oder am Laufende noch offener) Task eines Agenten.
#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub(crate) agent: AgentId,
    /// Task-ID eines zusammengesetzten Tasks aus `tasks.ron`, sonst die
    /// Interaktion des ersten `Interact`-Schritts (Entwurf #49, 8.3).
    pub(crate) interaction: String,
    /// Objekt der ersten Ankunft (Tasks, die mit `GoTo` beginnen, kennen es
    /// erst dann).
    pub(crate) object: Option<ObjectId>,
    pub(crate) start: SimTime,
    /// Geplante Reisezeit aller Schritte (Summe der `StepStarted`, auch der
    /// Heimweg eines Einkaufs).
    pub(crate) route: u64,
    pub(crate) arrived: Option<SimTime>,
    pub(crate) end: SimTime,
    pub(crate) duty: bool,
}

impl Task {
    /// Dauer ohne die geplante Reisezeit: Interaktion plus Verzögerungen
    /// unterwegs (Erwartung „Task-Dauer“).
    pub(crate) fn duration_without_route(&self) -> u64 {
        (self.end - self.start).saturating_sub(self.route)
    }
}

/// Erreichbarkeit: Bricht der Task eines Bewohners mit „Ziel unerreichbar“ ab,
/// ist das ein Verstoß; das Objekt am Ziel nennt er, soweit das Ereignis es
/// kennt. Andere Ereignisse und Gründe zählen nicht.
pub(crate) fn check_unreachable(
    ev: &TaskEvent,
    label: &impl Fn(AgentId) -> String,
    object_keys: &BTreeMap<ObjectId, String>,
) -> Option<Violation> {
    let hit = ev.kind == TaskEventKind::Aborted(AbortReason::Unreachable);
    let target = ev.object_id.and_then(|object| object_keys.get(&object));
    let target = target.map_or_else(String::new, |key| format!(": `{key}`"));
    hit.then(|| Violation {
        day: ev.at.day() + 1,
        at: ev.at,
        agent: Some(label(ev.agent)),
        rule: Expectation::NoUnreachable.rule().into(),
        message: format!("`{}` bricht ab, Ziel unerreichbar{target}", ev.task_id),
    })
}

/// Zeichnet die Tasks der Bewohner auf und rechnet sie am Tagesende ab.
#[derive(Default)]
pub(crate) struct TaskLog {
    /// Laufende Tasks.
    pub(crate) open: BTreeMap<AgentId, Task>,
    /// Beendete Tasks des ganzen Laufs in der Reihenfolge ihres Endes.
    pub(crate) tasks: Vec<Task>,
    /// So viele davon waren beim letzten Tagesende schon beendet.
    settled: usize,
    /// Mahlzeiten und Abbrüche (nach Grund) je Tag.
    pub(crate) meals: BTreeMap<u64, u32>,
    /// Besuche in der Kneipe je Tag (Tag `pub.sit`, Notiz 0107).
    pub_visits: BTreeMap<u64, u32>,
    aborts: BTreeMap<u64, BTreeMap<String, u32>>,
}

/// Was die Bewohner an einem Spieltag taten.
pub(crate) struct TaskDay {
    /// Wie die gleichnamigen Felder in [`crate::DayMetrics`].
    pub(crate) sleep_hours: f64,
    pub(crate) meals: f64,
    pub(crate) pub_visits: u32,
    pub(crate) work_hours: BTreeMap<String, f64>,
    pub(crate) travel_minutes: f64,
    pub(crate) aborts: BTreeMap<String, u32>,
    /// Zeit der Handwerker im Auftrag an der in Auftrag und Bereitschaft, Promille.
    pub(crate) craftsman_utilization_permille: u32,
    /// Ticks je Agent mit Sammeln und Einlösen von Leergut.
    pub(crate) collecting: BTreeMap<AgentId, u64>,
}

impl TaskLog {
    /// `substitute`: Rolle, die er gerade vertritt (Notiz 0094). Ihre Pflichten sind dann seine.
    pub(crate) fn observe(
        &mut self,
        registry: &Registry,
        resident: &Resident,
        substitute: Option<&str>,
        ev: &TaskEvent,
    ) {
        match &ev.kind {
            TaskEventKind::Started { .. } => {
                if let Some(mut previous) = self.open.remove(&ev.agent) {
                    previous.end = ev.at;
                    self.tasks.push(previous);
                }
                // Bezeichnung und Pflicht (Entwurf #49, 8.3): Ein zusammengesetzter
                // Task aus `tasks.ron` heißt nach seiner ID und trägt die Tags aus
                // `allowed_in`; sonst zählt die Interaktion des ersten Schritts.
                let label = task_label(registry, ev);
                let substitute = substitute.and_then(|role| registry.roles.get(role));
                let duty_tags = substitute.map_or(&resident.duty_tags, |role| &role.duty_tags);
                let duty = tags_of(registry, &label)
                    .iter()
                    .any(|t| duty_tags.contains(t));
                self.open.insert(
                    ev.agent,
                    Task {
                        agent: ev.agent,
                        interaction: label,
                        object: ev.object_id,
                        start: ev.at,
                        // Summe aller Schrittwege (`StepStarted`, auch der des
                        // ersten Schritts).
                        route: 0,
                        arrived: None,
                        end: ev.at,
                        duty,
                    },
                );
            }
            TaskEventKind::StepStarted { route_ticks } => {
                if let Some(task) = self.open.get_mut(&ev.agent) {
                    task.route += route_ticks;
                }
            }
            TaskEventKind::Arrived { .. } => {
                // Bei mehrschrittigen Tasks zählt die erste Ankunft.
                if let Some(task) = self.open.get_mut(&ev.agent)
                    && task.arrived.is_none()
                {
                    task.arrived = Some(ev.at);
                    task.object = task.object.or(ev.object_id);
                }
                // Mahlzeit: nur eine Interaktion mit Tag `eat`, nie die Tags
                // eines Tasks (Nehmen und Bezahlen sind keine Mahlzeit).
                let interaction = ev.interaction_id.as_deref();
                let tagged = |tag: &str| {
                    interaction.is_some_and(|i| tags_of(registry, i).iter().any(|t| t == tag))
                };
                if tagged("eat") {
                    *self.meals.entry(ev.at.day()).or_default() += 1;
                }
                if tagged("pub.sit") {
                    *self.pub_visits.entry(ev.at.day()).or_default() += 1;
                }
            }
            TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
                if let TaskEventKind::Aborted(reason) = ev.kind {
                    *self
                        .aborts
                        .entry(ev.at.day())
                        .or_default()
                        .entry(reason.as_str().to_owned())
                        .or_default() += 1;
                }
                if let Some(mut task) = self.open.remove(&ev.agent) {
                    task.end = ev.at;
                    self.tasks.push(task);
                }
            }
            // Schritt- und Kompensationsereignisse (Notiz 0021) zählt der Report
            // nicht; ein Task bleibt eine Zeile von Beginn bis Ende.
            TaskEventKind::StepFinished | TaskEventKind::CompensationRan { .. } => {}
            // Waren (Issue #49): Kennzahlen lesen die Zähler im Zustand
            // (`GoodsCounters`), nicht diese Ereignisse.
            TaskEventKind::GoodsTaken { .. }
            | TaskEventKind::GoodsPaid { .. }
            | TaskEventKind::GoodsReturned { .. } => {}
            // Warteschlangen und Unterbrechungen (Issue #48) zählt `WaitStats`;
            // eine Task-Zeile endet erst mit `Finished` oder `Aborted`.
            // `AwaitingPartners` zählt nie als Ankunft; `Arrived` kommt beim
            // gemeinsamen Start genau einmal.
            TaskEventKind::QueueJoined { .. }
            | TaskEventKind::QueueLeft { .. }
            | TaskEventKind::InterruptedBy { .. }
            | TaskEventKind::AwaitingPartners { .. } => {}
        }
    }

    /// Rechnet den Spieltag `day` (0-basiert) ab, der gerade endet. Was vor ihm endete,
    /// ist schon abgerechnet; laufende Tasks zählen bis Mitternacht.
    pub(crate) fn day_end(&mut self, ctx: &RunContext, day: u64) -> TaskDay {
        let window = (SimTime::at(day, 0, 0), SimTime::at(day + 1, 0, 0));
        let ended = self.tasks[self.settled..].iter().map(|t| (t, t.end));
        let running = self.open.values().map(|t| (t, window.1));
        let (mut sleep, mut travel, mut craft_job, mut craft_standby) = (0, 0, 0, 0);
        let mut work: BTreeMap<&str, u64> = BTreeMap::new();
        let mut collecting: BTreeMap<AgentId, u64> = BTreeMap::new();
        for (t, end) in ended.chain(running) {
            let tags = tags_of(ctx.registry, &t.interaction);
            let has = |tag: &str| tags.iter().any(|t| t == tag);
            let whole = overlap((t.start, end), window);
            // Handwerker (Issue #54): Zeit im Auftrag und in Bereitschaft.
            if t.interaction == CRAFT_JOB_TASK {
                craft_job += whole;
            } else if has(STANDBY_TAG) {
                craft_standby += whole;
            }
            if has("sleep")
                && let Some(arrived) = t.arrived
            {
                sleep += overlap((arrived, end), window);
            }
            // Ohne Ankunft (abgebrochen oder ersetzt) zählt der Weg bis
            // zum Ende des Tasks.
            travel += overlap((t.start, t.arrived.unwrap_or(end)), window);
            if t.duty
                && let Some(resident) = ctx.residents.get(&t.agent)
                && let Some(role) = &resident.role
            {
                *work.entry(role).or_default() += whole;
            }
            if [ROUND_TASK, RETURN_TASK].contains(&t.interaction.as_str()) {
                *collecting.entry(t.agent).or_default() += whole;
            }
        }
        self.settled = self.tasks.len();

        // Je Kopf und je Rolle geteilt durch den Stand vom Start, auch nach einem Auszug.
        let residents = ctx.residents.len().max(1) as f64;
        let hours = |ticks: u64| ticks as f64 / SimTime::TICKS_PER_HOUR as f64;
        let roles = ctx.shift_roles.iter();
        TaskDay {
            sleep_hours: hours(sleep) / residents,
            meals: f64::from(self.meals.remove(&day).unwrap_or(0)) / residents,
            pub_visits: self.pub_visits.remove(&day).unwrap_or(0),
            work_hours: roles
                .map(|(role, &n)| {
                    let worked = work.get(role.as_str()).copied().unwrap_or(0);
                    (role.clone(), hours(worked) / n as f64)
                })
                .collect(),
            travel_minutes: travel as f64 / SimTime::TICKS_PER_MINUTE as f64 / residents,
            aborts: self.aborts.remove(&day).unwrap_or_default(),
            craftsman_utilization_permille: permille(craft_job, craft_job + craft_standby),
            collecting,
        }
    }

    /// Alle Tasks des Laufs; am Laufende offene zählen bis `end`.
    pub(crate) fn finish(mut self, end: SimTime) -> Vec<Task> {
        for (_, mut task) in self.open {
            task.end = end;
            self.tasks.push(task);
        }
        self.tasks
    }
}

/// Bezeichnung einer Task-Zeile (Entwurf #49, 8.3): die Task-ID bei einem
/// zusammengesetzten Task aus `tasks.ron`, sonst die Interaktion des ersten
/// Schritts (bei Ein-Schritt-Tasks gleich der Task-ID).
fn task_label(registry: &Registry, ev: &TaskEvent) -> String {
    if registry.tasks.contains_key(&ev.task_id) {
        return ev.task_id.clone();
    }
    ev.interaction_id
        .clone()
        .unwrap_or_else(|| ev.task_id.clone())
}

/// Überlappung zweier halboffener Zeitintervalle in Ticks.
fn overlap((a0, a1): (SimTime, SimTime), (b0, b1): (SimTime, SimTime)) -> u64 {
    let start = a0.max(b0);
    let end = a1.min(b1);
    end.ticks().saturating_sub(start.ticks())
}

const fn weekday_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Montag",
        Weekday::Tuesday => "Dienstag",
        Weekday::Wednesday => "Mittwoch",
        Weekday::Thursday => "Donnerstag",
        Weekday::Friday => "Freitag",
        Weekday::Saturday => "Samstag",
        Weekday::Sunday => "Sonntag",
    }
}

/// Ab wann ein Haushalt keine Schicht mehr hat: ab dem Ende seines Mietvertrags, gleich aus
/// welchem Grund. Stand der Auszug vorher fest, schon ab Mitternacht, denn an dem Morgen
/// bleibt er zu Hause (Notiz 0080).
pub(crate) fn departures(contracts: &Contracts) -> BTreeMap<HouseholdId, SimTime> {
    let ended = contracts.ended.values();
    ended
        .filter_map(|c| {
            let left = c.ended?.0;
            let moving_day = c.status.moving_day() == Some(left.day());
            let from = if moving_day {
                SimTime::at(left.day(), 0, 0)
            } else {
                left
            };
            Some((c.tenant, from))
        })
        .collect()
}

/// Task-Dauer: Ohne den Weg dauert kein Task länger als `max_minutes`, außer er trägt
/// einen Tag aus `allowed`.
pub(crate) fn check_duration(
    registry: &Registry,
    tasks: &[Task],
    (max_minutes, allowed): (u32, &[String]),
    label: &dyn Fn(AgentId) -> String,
    violations: &mut Vec<Violation>,
) {
    let max = u64::from(max_minutes) * SimTime::TICKS_PER_MINUTE;
    for t in tasks {
        let duration = t.duration_without_route();
        if duration <= max
            || tags_of(registry, &t.interaction)
                .iter()
                .any(|tag| allowed.contains(tag))
        {
            continue;
        }
        violations.push(Violation {
            day: t.start.day() + 1,
            at: t.start,
            agent: Some(label(t.agent)),
            rule: "Task-Dauer".into(),
            message: format!(
                "`{}` dauert ohne Weg {} min (ab {:02}:{:02}, erlaubt {max_minutes} min)",
                t.interaction,
                duration / SimTime::TICKS_PER_MINUTE,
                t.start.hour(),
                t.start.minute()
            ),
        });
    }
}

/// Schichtzeit: Anteil des harten Arbeitsblocks, in dem der Agent einen
/// Pflicht-Task hatte (Weg dorthin eingeschlossen) oder am eigenen
/// Arbeitsort Personalessen hatte (Notiz 0025, E2: Pause im Laden). Das
/// Personalessen zählt ab der Ankunft am Tisch und nur, wenn der Tisch in
/// der Einheit des Arbeitsorts steht; Essen anderswo zählt nicht. Tage mit
/// Krankmeldung (`sick`) zählen nicht mit. Nach dem Abgang des Haushalts
/// (`departures`) gibt es keine Schicht mehr, eine laufende zählt bis dahin. Vor dem Einzug
/// (`Resident::since`) gab es noch keine.
/// Verlangt ist `min_share`, für die Rollen in `role_shares` deren Wert.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_attendance(
    config: &RunConfig,
    registry: &Registry,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    departures: &BTreeMap<HouseholdId, SimTime>,
    tasks: &[Task],
    min_share: f32,
    role_shares: &BTreeMap<String, f32>,
    label: &dyn Fn(AgentId) -> String,
    place_of: &dyn Fn(ObjectId) -> Option<PlaceId>,
    violations: &mut Vec<Violation>,
) {
    // Je Agent nach der Zeit sortiert: Niemand hat zwei Tasks zugleich.
    let mut by_agent: BTreeMap<AgentId, Vec<&Task>> = BTreeMap::new();
    for task in tasks {
        by_agent.entry(task.agent).or_default().push(task);
    }
    for (&id, resident) in residents {
        let own = by_agent.get(&id).map_or(&[][..], Vec::as_slice);
        let Some(role) = &resident.role else {
            continue;
        };
        let Some(def) = registry.roles.get(role) else {
            continue;
        };
        let min_share = role_shares.get(role).copied().unwrap_or(min_share);
        if !def.fixed_hours {
            continue; // niemand wartet auf ihn (Issue #79)
        }
        let departure = resident.household.and_then(|h| departures.get(&h));
        for day in (0..config.days).filter(|&day| !sick.contains(&(id, day))) {
            let plan = generate_day_plan(config.seed, id, day, def);
            let minute = SimTime::TICKS_PER_MINUTE;
            let base = SimTime::at(day, 0, 0).ticks();
            for block in plan
                .blocks
                .iter()
                .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
            {
                let mut window = (
                    SimTime::from_ticks(base + u64::from(block.start_minute) * minute),
                    SimTime::from_ticks(base + u64::from(block.end_minute) * minute),
                );
                if window.0 < resident.since {
                    continue;
                }
                if let Some(&departure) = departure {
                    if window.0 >= departure {
                        continue;
                    }
                    window.1 = window.1.min(departure);
                }
                let first = own.partition_point(|t| t.end <= window.0);
                let worked: u64 = own[first..]
                    .iter()
                    .take_while(|t| t.start < window.1)
                    .filter_map(|t| {
                        if t.duty {
                            Some((t.start, t.end))
                        } else if t.interaction == STAFF_MEAL
                            && t.object
                                .and_then(place_of)
                                .is_some_and(|p| resident.workplace.contains(&p))
                        {
                            t.arrived.map(|a| (a, t.end))
                        } else {
                            None
                        }
                    })
                    .map(|interval| overlap(interval, window))
                    .sum();
                let length = window.1 - window.0;
                let share = worked as f64 / length as f64;
                if share < f64::from(min_share) {
                    violations.push(Violation {
                        day: day + 1,
                        at: window.0,
                        agent: Some(label(id)),
                        rule: "Schichtzeit".into(),
                        message: format!(
                            "{}: {:.0} % der Schicht {:02}:{:02}–{:02}:{:02} gearbeitet, \
                             verlangt {:.0} %",
                            weekday_name(Weekday::from_day_index(day)),
                            share * 100.0,
                            block.start_minute / 60,
                            block.start_minute % 60,
                            block.end_minute / 60,
                            block.end_minute % 60,
                            f64::from(min_share) * 100.0
                        ),
                    });
                }
            }
        }
    }
}

/// Öffnungszeit: Jeder Raum mit Öffnungszeiten, dessen Art Arbeitsplatz einer
/// Rolle ist, hat an jedem Öffnungstag spätestens `max_delay` Minuten nach
/// Öffnung Personal im Dienst (erste Ankunft an einer Pflicht in derselben
/// Einheit). Ein Tag entfällt nur, wenn alle krankgemeldet sind, die dort
/// Schicht hätten ([`status::all_staff_sick`]), und auch niemand einspringt.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_opening(
    config: &RunConfig,
    registry: &Registry,
    sim: &SimWorld,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    departures: &BTreeMap<HouseholdId, SimTime>,
    tasks: &[Task],
    max_delay: u64,
    violations: &mut Vec<Violation>,
) {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    let unit_of = |place: PlaceId| places.meta(place).and_then(|m| m.unit_id.clone());
    let place_of = |object: ObjectId| place_of_object(sim, object);
    let workplace_kinds: BTreeSet<&str> = registry
        .roles
        .values()
        .filter_map(|r| r.workplace_kind.as_deref())
        .collect();
    // Erste Ankunft an einer Pflicht je Tag und Einheit.
    let mut first_on_duty: BTreeMap<(u64, String), SimTime> = BTreeMap::new();
    for task in tasks.iter().filter(|t| t.duty) {
        if let Some((at, object)) = task.arrived.zip(task.object)
            && let Some(unit) = place_of(object).and_then(unit_of)
        {
            let first = first_on_duty.entry((at.day(), unit)).or_insert(at);
            *first = at.min(*first);
        }
    }
    let copies = config.districts.len() > 1;
    for district in &config.districts {
        let (Some(def), Some(layout)) = (
            registry.district(district),
            registry.district_layout(district),
        ) else {
            continue;
        };
        for unit in def.buildings.iter().flat_map(|b| &b.units) {
            for room in &unit.rooms {
                let Some(hours) = &room.opening_hours else {
                    continue;
                };
                if !workplace_kinds.contains(room.kind.as_str()) {
                    continue; // Betrieb ohne Personal-Rolle (z. B. Tafel)
                }
                let Some((place, unit_id)) = layout
                    .place_id(&room.id)
                    .and_then(|place| Some((place, unit_of(place)?)))
                else {
                    continue;
                };
                for day in 0..config.days {
                    let weekday = Weekday::from_day_index(day);
                    let first = first_on_duty.get(&(day, unit_id.clone())).copied();
                    let all_sick = || {
                        status::all_staff_sick(registry, residents, sick, departures, place, day)
                    };
                    if !hours.days.contains(&weekday) || first.is_none() && all_sick() {
                        continue;
                    }
                    let open_at = SimTime::at(day, 0, 0)
                        + u64::from(hours.open_minute) * SimTime::TICKS_PER_MINUTE;
                    let deadline = open_at + max_delay * SimTime::TICKS_PER_MINUTE;
                    let opens = format!(
                        "{}{} ({}) öffnet am {} um {:02}:{:02}",
                        if copies {
                            format!("{district}: ")
                        } else {
                            String::new()
                        },
                        unit.name,
                        room.id,
                        weekday_name(weekday),
                        hours.open_minute / 60,
                        hours.open_minute % 60
                    );
                    let message = match first {
                        None => Some(format!("{opens}, aber den ganzen Tag kommt kein Personal")),
                        Some(at) if at > deadline => Some(format!(
                            "{opens}, Personal kommt erst {:02}:{:02}",
                            at.hour(),
                            at.minute()
                        )),
                        Some(_) => None,
                    };
                    if let Some(message) = message {
                        violations.push(Violation {
                            day: day + 1,
                            at: deadline,
                            agent: None,
                            rule: "Öffnungszeit".into(),
                            message,
                        });
                    }
                }
            }
        }
    }
}
