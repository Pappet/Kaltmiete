//! Was die Bewohner tun, aus den Task-Ereignissen: Zeilen je Task, daraus die
//! Kennzahlen je Kopf und je Rolle und die Erwartungen „Task-Dauer“,
//! „Schichtzeit“, „Öffnungszeit“ und „Erreichbarkeit“.

use crate::context::{Resident, tags_of};
use crate::status::{self, SickDays};
use crate::{RunConfig, Violation};
use city_content::{Expectation, Registry};
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, SimTime, Weekday};
use city_sim::day_plan::generate_day_plan;
use city_sim::{
    AbortReason, BlockHardness, BlockKind, Contracts, ObjectIndex, PlaceIndex, SimWorld,
    SmartObject, TaskEvent, TaskEventKind,
};
use std::collections::{BTreeMap, BTreeSet};

/// Interaktion des Personalessens im Personalraum (Notiz 0025).
pub(crate) const STAFF_MEAL: &str = "staff.meal";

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

pub(crate) fn handle_event(
    registry: &Registry,
    resident: &Resident,
    ev: &TaskEvent,
    open: &mut BTreeMap<AgentId, Task>,
    tasks: &mut Vec<Task>,
    meals: &mut BTreeMap<u64, u32>,
    aborts: &mut BTreeMap<u64, BTreeMap<String, u32>>,
) {
    match &ev.kind {
        TaskEventKind::Started { .. } => {
            if let Some(mut previous) = open.remove(&ev.agent) {
                previous.end = ev.at;
                tasks.push(previous);
            }
            // Bezeichnung und Pflicht (Entwurf #49, 8.3): Ein zusammengesetzter
            // Task aus `tasks.ron` heißt nach seiner ID und trägt die Tags aus
            // `allowed_in`; sonst zählt die Interaktion des ersten Schritts.
            let label = task_label(registry, ev);
            let duty = tags_of(registry, &label)
                .iter()
                .any(|t| resident.duty_tags.contains(t));
            open.insert(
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
            if let Some(task) = open.get_mut(&ev.agent) {
                task.route += route_ticks;
            }
        }
        TaskEventKind::Arrived { .. } => {
            // Bei mehrschrittigen Tasks zählt die erste Ankunft.
            if let Some(task) = open.get_mut(&ev.agent)
                && task.arrived.is_none()
            {
                task.arrived = Some(ev.at);
                task.object = task.object.or(ev.object_id);
            }
            // Mahlzeit: nur eine Interaktion mit Tag `eat`, nie die Tags
            // eines Tasks (Nehmen und Bezahlen sind keine Mahlzeit).
            if ev
                .interaction_id
                .as_deref()
                .is_some_and(|i| tags_of(registry, i).iter().any(|t| t == "eat"))
            {
                *meals.entry(ev.at.day()).or_default() += 1;
            }
        }
        TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
            if let TaskEventKind::Aborted(reason) = ev.kind {
                *aborts
                    .entry(ev.at.day())
                    .or_default()
                    .entry(reason.as_str().to_owned())
                    .or_default() += 1;
            }
            if let Some(mut task) = open.remove(&ev.agent) {
                task.end = ev.at;
                tasks.push(task);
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

/// Bezeichnung einer Task-Zeile (Entwurf #49, 8.3): die Task-ID bei einem
/// zusammengesetzten Task aus `tasks.ron`, sonst die Interaktion des ersten
/// Schritts (bei Ein-Schritt-Tasks gleich der Task-ID).
pub(crate) fn task_label(registry: &Registry, ev: &TaskEvent) -> String {
    if registry.tasks.contains_key(&ev.task_id) {
        return ev.task_id.clone();
    }
    ev.interaction_id
        .clone()
        .unwrap_or_else(|| ev.task_id.clone())
}

/// Überlappung zweier halboffener Zeitintervalle in Ticks.
pub(crate) fn overlap((a0, a1): (SimTime, SimTime), (b0, b1): (SimTime, SimTime)) -> u64 {
    let start = a0.max(b0);
    let end = a1.min(b1);
    end.ticks().saturating_sub(start.ticks())
}

pub(crate) const fn weekday_name(day: Weekday) -> &'static str {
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

/// Wann ein Haushalt das Viertel verlassen hat: das Ende seines Mietvertrags,
/// gleich aus welchem Grund.
pub(crate) fn departures(contracts: &Contracts) -> BTreeMap<HouseholdId, SimTime> {
    let ended = contracts.ended.values();
    ended.filter_map(|c| Some((c.tenant, c.ended?.0))).collect()
}

/// Schichtzeit: Anteil des harten Arbeitsblocks, in dem der Agent einen
/// Pflicht-Task hatte (Weg dorthin eingeschlossen) oder am eigenen
/// Arbeitsort Personalessen hatte (Notiz 0025, E2: Pause im Laden). Das
/// Personalessen zählt ab der Ankunft am Tisch und nur, wenn der Tisch in
/// der Einheit des Arbeitsorts steht; Essen anderswo zählt nicht. Tage mit
/// Krankmeldung (`sick`) zählen nicht mit. Nach dem Abgang des Haushalts
/// (`departures`) gibt es keine Schicht mehr, eine laufende zählt bis dahin.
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
    for (&id, resident) in residents {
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
                if let Some(&departure) = departure {
                    if window.0 >= departure {
                        continue;
                    }
                    window.1 = window.1.min(departure);
                }
                let worked: u64 = tasks
                    .iter()
                    .filter(|t| t.agent == id)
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
/// Schicht hätten ([`status::all_staff_sick`]).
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
    let objects = world.resource::<ObjectIndex>();
    let unit_of = |place: PlaceId| places.meta(place).and_then(|m| m.unit_id.clone());
    let place_of = |object: ObjectId| {
        objects
            .0
            .get(&object)
            .and_then(|&e| world.get::<SmartObject>(e))
            .map(|o| o.place)
    };
    let workplace_kinds: BTreeSet<&str> = registry
        .roles
        .values()
        .filter_map(|r| r.workplace_kind.as_deref())
        .collect();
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
                    if !hours.days.contains(&weekday)
                        || status::all_staff_sick(registry, residents, sick, departures, place, day)
                    {
                        continue;
                    }
                    let open_at = SimTime::at(day, 0, 0)
                        + u64::from(hours.open_minute) * SimTime::TICKS_PER_MINUTE;
                    let first = tasks
                        .iter()
                        .filter(|t| t.duty)
                        .filter_map(|t| t.arrived.zip(t.object))
                        .filter(|&(a, _)| a.day() == day)
                        .filter(|&(_, o)| place_of(o).and_then(unit_of).as_ref() == Some(&unit_id))
                        .map(|(a, _)| a)
                        .min();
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
