//! Datenaufbereitung der Monitor-Ansichten, ohne Fenster testbar:
//! Gantt-Zeilen, Kandidatentabelle, Agentenliste mit Filter,
//! Bedürfnisverläufe, Bewohner-Steckbrief und Sprung zu Uhrzeit.

use crate::history::{AgentHistory, NeedSample, TaskBar};
use city_content::{Registry, SHOP_LEAVE_TASK};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    BlockHardness, BlockKind, CandidateTier, CurrentTask, DayPlan, Decision, DecisionOutcome,
    DecisionTrigger, HouseholdMember, Households, Identity, KnownPlaces, Location, ObjectIndex,
    Personality, PlaceIndex, Role, SimLod, SimWorld, SmartObject, TaskPhase,
};
use std::collections::{BTreeMap, BTreeSet};

/// Bedürfniswert, unter dem ein Bewohner als kritisch gilt (Projektplan,
/// „Feste Szenario-Erwartungen“).
pub const CRITICAL_NEED: f32 = 10.0;

const MINUTES_PER_DAY: f32 = 1440.0;

// ---------------------------------------------------------------------------
// Gantt
// ---------------------------------------------------------------------------

/// Art eines Balkens im Gantt-Tagesablauf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Plan(BlockKind, BlockHardness),
    /// Weg zum Objekt.
    Travel,
    /// Interaktion am Objekt.
    Interaction,
    /// Task läuft noch (bis „jetzt“).
    Running,
    /// Abgebrochen: Rest des Tasks bis zum Abbruch.
    Aborted,
}

/// Ein Balken in Spielminuten seit Mitternacht des angezeigten Tages.
#[derive(Clone, Debug, PartialEq)]
pub struct GanttBar {
    pub start_minute: f32,
    pub end_minute: f32,
    pub kind: BarKind,
    pub label: String,
    /// Index des Tasks in der Historie (für Auswahl), bei Planblöcken `None`.
    pub task: Option<usize>,
}

/// Zwei Zeilen eines Tages: Plan oben, tatsächliche Tasks darunter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GanttDay {
    pub plan: Vec<GanttBar>,
    pub tasks: Vec<GanttBar>,
}

/// Baut die Gantt-Zeilen für Spieltag `day` (0-basiert). Tasks über
/// Mitternacht werden auf den Tag gekappt; laufende Tasks enden bei `now`.
pub fn gantt_day(plan: Option<&DayPlan>, tasks: &[TaskBar], day: u64, now: SimTime) -> GanttDay {
    let mut out = GanttDay::default();
    if let Some(plan) = plan.filter(|p| p.day == Some(day)) {
        out.plan = plan
            .blocks
            .iter()
            .map(|b| GanttBar {
                start_minute: f32::from(b.start_minute),
                end_minute: f32::from(b.end_minute),
                kind: BarKind::Plan(b.kind, b.hardness),
                label: format!("{} · {}", block_name(b.kind), hardness_name(b.hardness)),
                task: None,
            })
            .collect();
    }
    let day_start = SimTime::at(day, 0, 0);
    let day_end = SimTime::at(day + 1, 0, 0);
    let minute = |t: SimTime| -> f32 {
        let rel = t.ticks() as f64 - day_start.ticks() as f64;
        (rel / SimTime::TICKS_PER_MINUTE as f64).clamp(0.0, f64::from(MINUTES_PER_DAY)) as f32
    };
    for (index, task) in tasks.iter().enumerate() {
        let end = task.end.unwrap_or(now);
        let zero_tick_abort =
            task.aborted.is_some() && end == task.start && end >= day_start && end < day_end;
        if !zero_tick_abort && (end <= day_start || task.start >= day_end) {
            continue;
        }
        let mut push = |from: SimTime, to: SimTime, kind: BarKind, label: String| {
            let (a, b) = (minute(from), minute(to));
            if b > a {
                out.tasks.push(GanttBar {
                    start_minute: a,
                    end_minute: b,
                    kind,
                    label,
                    task: Some(index),
                });
            }
        };
        let body_start = task.arrived.unwrap_or(end).min(end);
        push(
            task.start,
            body_start,
            BarKind::Travel,
            format!("Weg → {}", task.interaction),
        );
        let (kind, label) = match (task.aborted, task.end) {
            (Some(reason), _) => (
                BarKind::Aborted,
                format!("ABBR. {} ({})", task.interaction, reason.as_str()),
            ),
            (None, None) => (BarKind::Running, task.interaction.clone()),
            (None, Some(_)) => (BarKind::Interaction, task.interaction.clone()),
        };
        if zero_tick_abort {
            let to = (end + SimTime::TICKS_PER_MINUTE).min(day_end);
            let from = if to > end {
                end
            } else {
                SimTime::from_ticks(end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE))
                    .max(day_start)
            };
            push(from, to, kind, label);
            continue;
        }
        // Ein abgebrochener Task ohne Ankunft ist ganz Weg, der Abbruch
        // bekommt trotzdem eine sichtbare Marke am Ende.
        let from = if task.aborted.is_some() && task.arrived.is_none() {
            SimTime::from_ticks(end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE))
                .max(task.start)
        } else {
            body_start
        };
        push(from, end, kind, label);
    }
    out
}

/// Hat die Entscheidung einen Task begonnen? Neben Start und Reise auch der
/// Beginn einer Mehrpersonen-Interaktion (Warten auf Partner, z. B. das
/// Personal auf den Ruf „Kunde wartet“ an der Kasse) und das Einreihen in
/// eine Schlange (Issue #48, sichtbar in mini seit #49).
fn begins_task(outcome: &DecisionOutcome) -> bool {
    matches!(
        outcome,
        DecisionOutcome::Started { .. }
            | DecisionOutcome::Travelling { .. }
            | DecisionOutcome::AwaitingPartners { .. }
            | DecisionOutcome::Queued { .. }
    )
}

/// Hat der Ladenschluss die Entscheidung erzwungen (Issue #51, Entwurf 7.3)?
/// `shop.leave` startet ohne Bewertung, also ohne gewählten Kandidaten; jede
/// andere Entscheidung ohne Wahl endet untätig und beginnt keinen Task.
pub fn is_forced_leave(decision: &Decision) -> bool {
    decision.chosen.is_none() && begins_task(&decision.outcome)
}

/// Gehört `task` zu einer erzwungenen Entscheidung ([`is_forced_leave`])?
/// `shop.leave` hat nur einen `GoTo`-Schritt, der Balken trägt daher die
/// Task-ID und kein Objekt.
fn is_leave_task(task: &TaskBar) -> bool {
    task.interaction == SHOP_LEAVE_TASK && task.object.is_none()
}

/// Findet die Entscheidung in `decisions`, die `task` gestartet hat.
///
/// Bevorzugt die exakte Übereinstimmung am Starttick des Tasks (`at == start`,
/// gewählte Interaktion und Objekt passen, beim Ladenschluss die erzwungene
/// Entscheidung zu `shop.leave`); fällt sonst auf die letzte passende
/// Entscheidung bis einschließlich `task.start` zurück.
pub fn decision_for_task(decisions: &[Decision], task: &TaskBar) -> Option<usize> {
    let matches_target = |d: &Decision| match d.chosen_candidate() {
        Some(c) => c.interaction_id == task.interaction && Some(c.object_id) == task.object,
        None => is_forced_leave(d) && is_leave_task(task),
    };
    let is_started = |d: &Decision| begins_task(&d.outcome);
    if let Some(i) = decisions
        .iter()
        .rposition(|d| d.at == task.start && is_started(d) && matches_target(d))
    {
        return Some(i);
    }
    decisions
        .iter()
        .rposition(|d| d.at <= task.start && is_started(d) && matches_target(d))
}

/// Findet den Task in `tasks`, der aus `decision` hervorging (für Hervorhebung
/// im Gantt).
pub fn task_for_decision(tasks: &[TaskBar], decision: &Decision) -> Option<usize> {
    if !begins_task(&decision.outcome) {
        return None;
    }
    if is_forced_leave(decision) {
        return tasks
            .iter()
            .rposition(|t| t.start == decision.at && is_leave_task(t));
    }
    let chosen = decision.chosen_candidate()?;
    tasks.iter().rposition(|t| {
        t.start == decision.at
            && t.interaction == chosen.interaction_id
            && t.object == Some(chosen.object_id)
    })
}

/// Detail-Tooltip für einen Task im Gantt (Interaktion, Objekt, Ort, Dauer,
/// Abbruchgrund).
pub fn task_tooltip(task: &TaskBar, sim: &SimWorld) -> String {
    let mut lines = Vec::new();
    match task.object {
        Some(object) => {
            let obj = object_name(sim, object);
            match object_place_name(sim, object) {
                Some(p) => lines.push(format!(
                    "{} · {} ({}) @ {}",
                    task.interaction, obj, object, p
                )),
                None => lines.push(format!("{} · {} ({})", task.interaction, obj, object)),
            }
        }
        None => lines.push(task.interaction.clone()),
    }
    let end = task.end.unwrap_or_else(|| sim.now());
    let body_start = task.arrived.unwrap_or(end).min(end);
    let travel_min =
        body_start.ticks().saturating_sub(task.start.ticks()) / SimTime::TICKS_PER_MINUTE;
    if travel_min > 0 {
        lines.push(format!(
            "Weg: {}–{} ({} min)",
            clock(task.start),
            clock(body_start),
            travel_min
        ));
    }
    if let Some(arrived) = task.arrived {
        let dur_min = end.ticks().saturating_sub(arrived.ticks()) / SimTime::TICKS_PER_MINUTE;
        let state = if task.end.is_none() {
            "läuft"
        } else {
            "Interaktion"
        };
        lines.push(format!(
            "{state}: {}–{} ({} min)",
            clock(arrived),
            clock(end),
            dur_min
        ));
    } else if task.end.is_none() {
        lines.push(format!("unterwegs seit {}", clock(task.start)));
    }
    lines.extend(task.goods.iter().cloned());
    if let Some(reason) = task.aborted {
        lines.push(format!(
            "Abgebrochen um {}: {}",
            clock(end),
            reason.as_str()
        ));
    }
    lines.push("Klick: zugehörige Entscheidung anzeigen".into());
    lines.join("\n")
}

pub fn block_name(kind: BlockKind) -> &'static str {
    kind.as_str()
}

pub fn hardness_name(hardness: BlockHardness) -> &'static str {
    match hardness {
        BlockHardness::Hard => "hart",
        BlockHardness::Soft => "weich",
        BlockHardness::Open => "offen",
    }
}

// ---------------------------------------------------------------------------
// Entscheidungen und Kandidaten
// ---------------------------------------------------------------------------

/// Eine Zeile der Kandidatentabelle mit allen Teilscores.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateRow {
    /// 1-basiert, absteigend nach Score.
    pub rank: usize,
    pub interaction: String,
    pub object: String,
    pub object_id: ObjectId,
    pub place: String,
    pub tier: &'static str,
    /// Teilscore je Bedürfnis: `Gewicht · Dringlichkeit · Gewinn`.
    pub needs: Vec<NeedCell>,
    pub duty: f32,
    pub route_cost: f32,
    pub route_minutes: u64,
    pub plan_penalty: f32,
    pub plan_bonus: f32,
    pub preference: f32,
    /// Geldkosten-Term (Preis gegen Kassenstand und Sparsamkeit); wird
    /// abgezogen.
    pub money_cost: f32,
    /// Malus nach einem Abbruch desselben Tasks (`city_sim::ABORT_PENALTY`);
    /// wird abgezogen.
    pub abort_penalty: f32,
    /// Bonus eines Ereignis-Kandidaten (Ruf „Kunde wartet“, Issue #48); wird
    /// addiert.
    pub event_bonus: f32,
    pub total: f32,
    /// Anteil an der gewichteten Auswahl (0 außerhalb des Pools).
    pub share: f64,
    /// Kumuliertes Intervall `[share_start, share_end)` für den Zufallswurf
    /// (beide `0.0` außerhalb des Pools).
    pub share_start: f64,
    pub share_end: f64,
    pub chosen: bool,
}

/// Teilscore eines Bedürfnisses in der Kandidatentabelle.
#[derive(Clone, Debug, PartialEq)]
pub struct NeedCell {
    pub need: String,
    pub value: f32,
    pub weight: f32,
    pub urgency: f32,
    pub gain: f32,
    pub score: f32,
}

impl CandidateRow {
    /// Summe der Teilscores, wie die Aktionswahl sie bildet.
    pub fn sum_of_parts(&self) -> f32 {
        self.needs.iter().map(|n| n.score).sum::<f32>() + self.duty
            - self.route_cost
            - self.plan_penalty
            + self.plan_bonus
            + self.preference
            - self.money_cost
            - self.abort_penalty
            + self.event_bonus
    }

    /// Liegt der Kandidat im Auswahlpool der gewichteten Zufallswahl?
    pub fn in_pool(&self) -> bool {
        self.share > 0.0
    }

    /// Prüft, ob der Zufallswurf `roll` in `[0, 1)` in das kumulierte Intervall
    /// dieses Kandidaten fällt.
    pub fn contains_roll(&self, roll: f64) -> bool {
        if !self.in_pool() {
            return false;
        }
        let end = if (self.share_end - 1.0).abs() < 1e-9 {
            1.0 + 1e-9
        } else {
            self.share_end
        };
        roll >= self.share_start - 1e-12 && roll < end
    }
}

/// Kandidatentabelle einer Entscheidung (die protokollierten besten
/// Kandidaten in ihrer Reihenfolge).
pub fn candidate_rows(
    decision: &Decision,
    object_name: impl Fn(ObjectId) -> String,
    place_name: impl Fn(PlaceId) -> String,
) -> Vec<CandidateRow> {
    let shares = decision.selection_shares();
    let mut cursor = 0.0_f64;
    decision
        .candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let share = shares.get(i).copied().unwrap_or(0.0);
            let (share_start, share_end) = if share > 0.0 {
                let start = cursor;
                cursor = (cursor + share).min(1.0);
                (start, cursor)
            } else {
                (0.0, 0.0)
            };
            CandidateRow {
                rank: i + 1,
                interaction: c.interaction_id.clone(),
                object: object_name(c.object_id),
                object_id: c.object_id,
                place: place_name(c.place),
                tier: tier_name(c.tier),
                needs: c
                    .need_terms
                    .iter()
                    .map(|t| NeedCell {
                        need: t.need.clone(),
                        value: t.value,
                        weight: t.weight,
                        urgency: t.urgency,
                        gain: t.gain,
                        score: t.score,
                    })
                    .collect(),
                duty: c.duty,
                route_cost: c.route_cost,
                route_minutes: c.route_ticks / SimTime::TICKS_PER_MINUTE,
                plan_penalty: c.plan_penalty,
                plan_bonus: c.plan_bonus,
                preference: c.preference,
                money_cost: c.money_cost,
                abort_penalty: c.abort_penalty,
                event_bonus: c.event_bonus,
                total: c.total,
                share,
                share_start,
                share_end,
                chosen: decision.chosen == Some(i),
            }
        })
        .collect()
}

pub fn tier_name(tier: CandidateTier) -> &'static str {
    match tier {
        CandidateTier::CurrentRoom => "hier",
        CandidateTier::Building => "Gebäude",
        CandidateTier::KnownPlace => "bekannt",
    }
}

pub fn trigger_name(trigger: DecisionTrigger) -> &'static str {
    match trigger {
        DecisionTrigger::Start => "Start",
        DecisionTrigger::TaskEnded => "Task beendet",
        DecisionTrigger::PlanBlockChanged => "Blockwechsel",
        DecisionTrigger::IdleTimeout => "Leerlauf",
        DecisionTrigger::TaskAborted => "Abbruch",
        DecisionTrigger::SlotTaken => "Slot vergeben",
        DecisionTrigger::ShiftDeparture => "Schichtbeginn",
        DecisionTrigger::Interrupted => "Unterbrochen",
        DecisionTrigger::EventReceived => "Ereignis",
    }
}

/// Text der erzwungenen Entscheidung beim Ladenschluss (Entwurf 7.3).
pub const LEAVE_TEXT: &str = "Laden schließt: verlassen";

/// Kurztext des Ergebnisses einer Entscheidung.
pub fn outcome_text(decision: &Decision) -> String {
    if is_forced_leave(decision) {
        return match decision.outcome {
            DecisionOutcome::Travelling { arrival } => {
                format!("{LEAVE_TEXT}, draußen {}", clock(arrival))
            }
            _ => LEAVE_TEXT.to_owned(),
        };
    }
    let chosen = decision
        .chosen_candidate()
        .map(|c| c.interaction_id.as_str())
        .unwrap_or("–");
    match decision.outcome {
        DecisionOutcome::Started { ends_at } => {
            format!("{chosen} bis {}", clock(ends_at))
        }
        DecisionOutcome::Travelling { arrival } => {
            format!("unterwegs zu {chosen}, an {}", clock(arrival))
        }
        DecisionOutcome::Unreachable => format!("{chosen}: kein Weg"),
        DecisionOutcome::SlotTaken => format!("{chosen}: Slot vergeben"),
        DecisionOutcome::Idle => "nichts zu tun".into(),
        DecisionOutcome::Waiting { until } => format!("{chosen}: wartet bis {}", clock(until)),
        DecisionOutcome::Completed => format!("{chosen}: sofort erledigt"),
        DecisionOutcome::Aborted(reason) => format!("{chosen}: {}", reason.as_str()),
        DecisionOutcome::AwaitingPartners { until } => {
            format!("{chosen}: wartet auf Mitakteur bis {}", clock(until))
        }
        DecisionOutcome::Queued { until } => {
            format!("{chosen}: steht an, höchstens bis {}", clock(until))
        }
    }
}

/// Uhrzeit `HH:MM` einer Spielzeit.
pub fn clock(t: SimTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

// ---------------------------------------------------------------------------
// Agentenliste und Bewohner-Steckbrief
// ---------------------------------------------------------------------------

/// Eine Zeile der Agentenliste.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentRow {
    pub id: AgentId,
    pub name: String,
    /// Rollen-ID (Filter) und Anzeigename.
    pub role: Option<String>,
    pub role_name: String,
    /// Gebäude des aktuellen Aufenthaltsorts (Filter).
    pub building: Option<String>,
    pub place: String,
    pub task: String,
    /// Ist der Bewohner gerade unterwegs zum Ziel seines Tasks?
    pub travelling: bool,
    /// Bedürfnisse unter [`CRITICAL_NEED`].
    pub critical: Vec<String>,
}

/// Liest die Agentenliste aus der Simulation, nach `AgentId` sortiert.
pub fn agent_rows(sim: &SimWorld, registry: &Registry) -> Vec<AgentRow> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .map(|(&id, &e)| {
            let role = world.get::<Role>(e).map(|r| r.role_id.clone());
            let role_name = role
                .as_ref()
                .map(|r| registry.roles.get(r).map_or(r.clone(), |d| d.name.clone()))
                .unwrap_or_else(|| "ohne Rolle".into());
            let place = world.get::<Location>(e).map(|l| l.place);
            let meta = place.and_then(|p| places.meta(p));
            let current_task = world.get::<CurrentTask>(e);
            let task = current_task
                .map(|t| t.interaction_id().unwrap_or(&t.task_id).to_owned())
                .unwrap_or_else(|| "–".into());
            let travelling = current_task.is_some_and(CurrentTask::is_travelling);
            let critical = sim
                .needs_now(e)
                .map(|n| {
                    n.values
                        .into_iter()
                        .filter(|&(_, v)| v < CRITICAL_NEED)
                        .map(|(k, _)| k)
                        .collect()
                })
                .unwrap_or_default();
            AgentRow {
                id,
                name: world
                    .get::<Identity>(e)
                    .map_or_else(|| id.to_string(), |i| i.full_name()),
                role,
                role_name,
                building: meta.and_then(|m| m.building_id.clone()),
                place: meta.map_or_else(|| "–".into(), |m| m.key.clone()),
                task,
                travelling,
                critical,
            }
        })
        .collect()
}

/// Steckbrief und Live-Zustand des ausgewählten Bewohners (rein lesend aus
/// `SimWorld`).
#[derive(Clone, Debug, PartialEq)]
pub struct AgentDetail {
    pub id: AgentId,
    pub name: String,
    pub age: Option<u8>,
    pub role_name: String,
    pub place: String,
    pub home: Option<String>,
    pub workplace: Option<String>,
    pub household_unit: Option<String>,
    pub household_size: usize,
    pub task_status: String,
    pub next_wake: Option<SimTime>,
    pub personality: Option<Personality>,
    pub known_permanent: Vec<String>,
    pub known_recent: Vec<String>,
}

/// Liest den Steckbrief eines Bewohners aus der Simulation.
pub fn agent_detail(sim: &SimWorld, registry: &Registry, id: AgentId) -> Option<AgentDetail> {
    let world = sim.world();
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    let identity = world.get::<Identity>(entity);
    let role = world.get::<Role>(entity);
    let role_name = role
        .map(|r| {
            registry
                .roles
                .get(&r.role_id)
                .map_or_else(|| r.role_id.clone(), |d| d.name.clone())
        })
        .unwrap_or_else(|| "ohne Rolle".into());
    let place = world
        .get::<Location>(entity)
        .map_or_else(|| "–".into(), |l| place_name(sim, l.place));
    let known = world.get::<KnownPlaces>(entity);
    let home = known.and_then(|k| k.home).map(|p| place_name(sim, p));
    let workplace = role.and_then(|r| r.workplace).map(|p| place_name(sim, p));
    let (household_unit, household_size) = world
        .get::<HouseholdMember>(entity)
        .and_then(|m| world.resource::<Households>().0.get(&m.0))
        .map_or((None, 0), |h| (Some(h.unit.clone()), h.members.len()));
    let task_status = match world.get::<CurrentTask>(entity) {
        Some(t) => {
            let target = place_name(sim, t.place);
            match t.phase {
                TaskPhase::Travelling { .. } => format!(
                    "unterwegs zu {} @ {} (an {})",
                    t.interaction_id().unwrap_or(&t.task_id),
                    target,
                    clock(t.expected_end)
                ),
                TaskPhase::Interacting { ends_at } => format!(
                    "{} @ {} (bis {})",
                    t.interaction_id().unwrap_or(&t.task_id),
                    target,
                    clock(ends_at)
                ),
                TaskPhase::Waiting { until } => {
                    format!("{} wartet @ {} (bis {})", t.task_id, target, clock(until))
                }
                TaskPhase::AwaitingPartners { until } => format!(
                    "{} wartet auf Mitakteur @ {} (bis {})",
                    t.interaction_id().unwrap_or(&t.task_id),
                    target,
                    clock(until)
                ),
                TaskPhase::Queued { until, .. } => {
                    format!("{} steht an @ {} (bis {})", t.task_id, target, clock(until))
                }
            }
        }
        None => "Leerlauf".into(),
    };
    let next_wake = world.get::<SimLod>(entity).map(|l| l.next_wake);
    let personality = world.get::<Personality>(entity).copied();
    let known_permanent = known
        .map(|k| k.permanent.iter().map(|&p| place_name(sim, p)).collect())
        .unwrap_or_default();
    let known_recent = known
        .map(|k| k.recent.iter().map(|&p| place_name(sim, p)).collect())
        .unwrap_or_default();

    Some(AgentDetail {
        id,
        name: identity.map_or_else(|| id.to_string(), Identity::full_name),
        age: identity.map(|i| i.age),
        role_name,
        place,
        home,
        workplace,
        household_unit,
        household_size,
        task_status,
        next_wake,
        personality,
        known_permanent,
        known_recent,
    })
}

/// Kennzahlen eines Bewohners für einen Spieltag (aus der Historie).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DaySummary {
    pub decisions: usize,
    pub aborts: usize,
    pub travel_minutes: f32,
    pub interaction_minutes: f32,
    pub sleep_minutes: f32,
    /// Bedürfnisse, die an diesem Tag unter [`CRITICAL_NEED`] fielen.
    pub critical_needs: Vec<String>,
}

/// Fasst Tasks, Entscheidungen und kritische Bedürfnisse eines Spieltags zusammen.
pub fn day_summary(agent: &AgentHistory, day: u64, now: SimTime) -> DaySummary {
    let from = SimTime::at(day, 0, 0);
    let to = SimTime::at(day + 1, 0, 0);
    let decisions = agent
        .decisions
        .iter()
        .filter(|d| (from..to).contains(&d.at))
        .count();
    let gantt = gantt_day(agent.plans.get(&day), &agent.tasks, day, now);
    let mut summary = DaySummary {
        decisions,
        ..DaySummary::default()
    };
    for bar in &gantt.tasks {
        let mins = (bar.end_minute - bar.start_minute).max(0.0);
        match bar.kind {
            BarKind::Travel => summary.travel_minutes += mins,
            BarKind::Interaction | BarKind::Running => {
                summary.interaction_minutes += mins;
                if bar
                    .task
                    .and_then(|idx| agent.tasks.get(idx))
                    .is_some_and(|t| t.interaction.contains("sleep"))
                {
                    summary.sleep_minutes += mins;
                }
            }
            BarKind::Aborted => summary.aborts += 1,
            BarKind::Plan(_, _) => {}
        }
    }
    let series = need_series(&agent.needs, day);
    summary.critical_needs = series
        .into_iter()
        .filter(|(_, pts)| pts.iter().any(|&(_, v)| v < CRITICAL_NEED))
        .map(|(need, _)| need)
        .collect();
    summary
}

/// Filter der Agentenliste; leere Felder filtern nicht.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentFilter {
    pub role: Option<String>,
    pub building: Option<String>,
    /// Teiltext in Name, Rolle, Ort oder aktuellem Task (ohne Groß/Klein).
    pub text: String,
    pub critical_only: bool,
}

impl AgentFilter {
    pub fn is_active(&self) -> bool {
        self.role.is_some()
            || self.building.is_some()
            || self.critical_only
            || !self.text.trim().is_empty()
    }

    pub fn matches(&self, row: &AgentRow) -> bool {
        let text = self.text.trim().to_lowercase();
        self.role
            .as_ref()
            .is_none_or(|r| row.role.as_ref() == Some(r))
            && self
                .building
                .as_ref()
                .is_none_or(|b| row.building.as_ref() == Some(b))
            && (!self.critical_only || !row.critical.is_empty())
            && (text.is_empty()
                || row.name.to_lowercase().contains(&text)
                || row.role_name.to_lowercase().contains(&text)
                || row.place.to_lowercase().contains(&text)
                || row.task.to_lowercase().contains(&text))
    }
}

/// Auswahlwerte eines Filters (sortiert, ohne Doppelte).
pub fn filter_options<'a>(values: impl Iterator<Item = Option<&'a String>>) -> Vec<String> {
    values
        .flatten()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// ---------------------------------------------------------------------------
// Bedürfnisverläufe und Zeit
// ---------------------------------------------------------------------------

/// Verlauf je Bedürfnis für Spieltag `day`: Punkte (Minute seit Mitternacht,
/// Wert), einschließlich der Abtastung um 24:00.
pub fn need_series(samples: &[NeedSample], day: u64) -> BTreeMap<String, Vec<(f32, f32)>> {
    let from = SimTime::at(day, 0, 0);
    let to = SimTime::at(day + 1, 0, 0);
    let mut out: BTreeMap<String, Vec<(f32, f32)>> = BTreeMap::new();
    for s in samples.iter().filter(|s| s.at >= from && s.at <= to) {
        let minute = (s.at - from) as f32 / SimTime::TICKS_PER_MINUTE as f32;
        for (need, &value) in &s.values {
            out.entry(need.clone()).or_default().push((minute, value));
        }
    }
    out
}

/// Wie [`need_series`], ergänzt für den laufenden Spieltag aber den aktuellen
/// Live-Wert bei `now`, falls `now` zwischen zwei 10-Minuten-Abtastungen liegt.
pub fn need_series_with_live(
    samples: &[NeedSample],
    day: u64,
    now: SimTime,
    live: Option<&BTreeMap<String, f32>>,
) -> BTreeMap<String, Vec<(f32, f32)>> {
    let mut out = need_series(samples, day);
    if day == now.day()
        && let Some(values) = live
    {
        let from = SimTime::at(day, 0, 0);
        let now_minute = (now - from) as f32 / SimTime::TICKS_PER_MINUTE as f32;
        for (need, &value) in values {
            let entry = out.entry(need.clone()).or_default();
            if entry.last().is_none_or(|&(m, _)| now_minute > m + 1e-4) {
                entry.push((now_minute, value));
            }
        }
    }
    out
}

/// Liest den (linear interpolierten) Bedürfniswert zu `minute` aus einer
/// sortierten Punktreihe; `None`, wenn `minute` außerhalb des aufgezeichneten
/// Bereichs liegt.
pub fn interpolate_need(points: &[(f32, f32)], minute: f32) -> Option<(f32, f32)> {
    let &(first_m, first_v) = points.first()?;
    let &(last_m, last_v) = points.last()?;
    if points.len() == 1 {
        return ((minute - first_m).abs() <= 5.0).then_some((first_m, first_v));
    }
    if minute < first_m || minute > last_m {
        return None;
    }
    for pair in points.windows(2) {
        let [(m0, v0), (m1, v1)] = [pair[0], pair[1]];
        if minute >= m0 && minute <= m1 {
            let span = m1 - m0;
            let t = if span > 0.0 {
                (minute - m0) / span
            } else {
                0.0
            };
            return Some((minute, v0 + (v1 - v0) * t));
        }
    }
    Some((last_m, last_v))
}

/// Liest `HH:MM` (Stunde 0–23, Minute 0–59).
pub fn parse_clock(text: &str) -> Option<(u64, u64)> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u64, u64) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Nächstes Vorkommen der Uhrzeit nach `now` (heute, sonst morgen).
pub fn next_occurrence(now: SimTime, hour: u64, minute: u64) -> SimTime {
    let today = SimTime::at(now.day(), hour, minute);
    if today > now {
        today
    } else {
        SimTime::at(now.day() + 1, hour, minute)
    }
}

/// Liest ein Sprungziel: entweder `HH:MM` (nächstes Vorkommen nach `now`) oder
/// `<Tag> HH:MM` bzw. `T<Tag> HH:MM` / `Tag <Tag> HH:MM` (1-basierter Spieltag,
/// muss strikt nach `now` liegen).
pub fn parse_jump(text: &str, now: SimTime) -> Option<SimTime> {
    let trimmed = text.trim();
    if let Some((h, m)) = parse_clock(trimmed) {
        return Some(next_occurrence(now, h, m));
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    let (day_part, clock_part) = match parts.as_slice() {
        [day, clock] => (*day, *clock),
        [prefix, day, clock] if prefix.eq_ignore_ascii_case("tag") => (*day, *clock),
        _ => return None,
    };
    let day_digits = day_part
        .strip_prefix('T')
        .or_else(|| day_part.strip_prefix('t'))
        .unwrap_or(day_part);
    let day: u64 = day_digits.parse().ok()?;
    if day == 0 {
        return None;
    }
    let (h, m) = parse_clock(clock_part)?;
    let target = SimTime::at(day - 1, h, m);
    (target > now).then_some(target)
}

/// Lesbarer Name eines Objekts: sein Typ (z. B. `stove`); ohne gefundenes
/// Objekt die ID.
pub fn object_name(sim: &SimWorld, object: ObjectId) -> String {
    let world = sim.world();
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map_or_else(|| object.to_string(), |o| o.type_id.clone())
}

/// Lesbarer Ortsname eines Objekts, falls das Objekt existiert.
pub fn object_place_name(sim: &SimWorld, object: ObjectId) -> Option<String> {
    let world = sim.world();
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let obj = world.get::<SmartObject>(entity)?;
    Some(place_name(sim, obj.place))
}

/// Lesbarer Name eines Orts (Schlüssel aus dem Viertel).
pub fn place_name(sim: &SimWorld, place: PlaceId) -> String {
    sim.world()
        .resource::<PlaceIndex>()
        .meta(place)
        .map_or_else(|| place.to_string(), |m| m.key.clone())
}
