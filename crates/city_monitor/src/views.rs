//! Datenaufbereitung der Monitor-Ansichten, ohne Fenster testbar:
//! Gantt-Zeilen, Kandidatentabelle, Agentenliste mit Filter,
//! Verläufe der Bedürfnisse und Status-Effekte, Bewohner-Steckbrief und Sprung
//! zu Uhrzeit.

use crate::history::{AgentHistory, History, NeedSample, TaskBar, TaskPhaseKind};
use city_content::{PASTIME_SHOP_TASK, PASTIME_WALK_TASK, Registry, SHOP_LEAVE_TASK, taken_good};
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, SimTime};
use city_sim::economy::AccountDirectory;
use city_sim::maintenance::UnitKey;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AccountId, BlockHardness, BlockKind, CandidateTier, CarrySlot, CurrentTask, DayPlan, Decision,
    DecisionOutcome, DecisionTrigger, GoodsCounters, HouseholdMember, Households, Identity, Item,
    ItemLocation, ItemStatus, Items, KnownPlaces, Location, LodLevel, NavStats, ObjectIndex,
    Personality, PlaceIndex, ReturnCause, Role, SickLeave, SimLod, SimWorld, SmartObject,
    StatusEffects, StuckKind, TaskPhase,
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
    /// In einer Warteschlange (`TaskPhase::Queued`).
    Queued,
    /// Wartet am Slot einer Mehrpersonen-Interaktion auf Mitakteure
    /// (`TaskPhase::AwaitingPartners`).
    AwaitingPartners,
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
/// Mitternacht werden auf den Tag gekappt; laufende Tasks enden bei `now`. Nach
/// dem Tag von `now` gibt es keinen Plan: Wer wegzieht, hat den für morgen schon.
pub fn gantt_day(plan: Option<&DayPlan>, tasks: &[TaskBar], day: u64, now: SimTime) -> GanttDay {
    let mut out = GanttDay::default();
    if let Some(plan) = plan.filter(|p| p.day == Some(day) && day <= now.day()) {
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
        let mut push = |from: SimTime, to: SimTime, kind: BarKind, label: String| -> bool {
            let (a, b) = (minute(from), minute(to));
            if b > a {
                out.tasks.push(GanttBar {
                    start_minute: a,
                    end_minute: b,
                    kind,
                    label,
                    task: Some(index),
                });
                true
            } else {
                false
            }
        };
        if !task.phases.is_empty() {
            let any_nonzero = task
                .phases
                .iter()
                .any(|p| p.end.unwrap_or(end).min(end) > p.start);
            if zero_tick_abort
                && !any_nonzero
                && let Some(reason) = task.aborted
            {
                let to = (end + SimTime::TICKS_PER_MINUTE).min(day_end);
                let from = if to > end {
                    end
                } else {
                    SimTime::from_ticks(end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE))
                        .max(day_start)
                };
                push(
                    from,
                    to,
                    BarKind::Aborted,
                    format!("ABBR. {} ({})", task.interaction, reason.as_str()),
                );
                continue;
            }
            let mut abort_marked = false;
            for phase in &task.phases {
                let p_end = phase.end.unwrap_or(end).min(end);
                if phase.aborted
                    && phase.kind == TaskPhaseKind::Interaction
                    && let Some(reason) = task.aborted
                {
                    let from = if p_end == phase.start {
                        SimTime::from_ticks(p_end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE))
                            .max(day_start)
                    } else {
                        phase.start
                    };
                    abort_marked |= push(
                        from,
                        p_end,
                        BarKind::Aborted,
                        format!("ABBR. {} ({})", phase.label, reason.as_str()),
                    );
                    continue;
                }
                let (kind, label) = match phase.kind {
                    TaskPhaseKind::Travel => (BarKind::Travel, format!("Weg → {}", phase.label)),
                    TaskPhaseKind::Queued => (BarKind::Queued, "in der Schlange".to_owned()),
                    TaskPhaseKind::AwaitingPartners | TaskPhaseKind::Waiting => {
                        (BarKind::AwaitingPartners, "wartet".to_owned())
                    }
                    TaskPhaseKind::Interaction => {
                        let kind = if phase.end.is_none() && task.end.is_none() {
                            BarKind::Running
                        } else {
                            BarKind::Interaction
                        };
                        (kind, phase.label.clone())
                    }
                };
                push(phase.start, p_end, kind, label);
                if phase.aborted
                    && let Some(reason) = task.aborted
                {
                    let from = SimTime::from_ticks(
                        p_end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE),
                    )
                    .max(phase.start);
                    abort_marked |= push(
                        from,
                        p_end,
                        BarKind::Aborted,
                        format!("ABBR. {} ({})", task.interaction, reason.as_str()),
                    );
                }
            }
            if !abort_marked
                && let Some(reason) = task.aborted
                && end > day_start
                && end <= day_end
            {
                let from =
                    SimTime::from_ticks(end.ticks().saturating_sub(SimTime::TICKS_PER_MINUTE))
                        .max(task.start)
                        .max(day_start);
                push(
                    from,
                    end,
                    BarKind::Aborted,
                    format!("ABBR. {} ({})", task.interaction, reason.as_str()),
                );
            }
            continue;
        }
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

/// Task, den die Simulation in dieser Entscheidung ohne Bewertung begonnen hat, also ohne
/// gewählten Kandidaten: `shop.leave` (Issue #51, Entwurf 7.3) oder ein Gang in der Freizeit
/// (`pastime.*`, Notiz 0067). Beide haben nur `GoTo`-Schritte, der Balken trägt daher die
/// Task-ID und kein Objekt.
pub fn forced_task(decision: &Decision) -> Option<&str> {
    let forced = decision.forced.as_deref();
    forced.filter(|_| begins_task(&decision.outcome))
}

/// Findet die Entscheidung in `decisions`, die `task` gestartet hat.
///
/// Bevorzugt die exakte Übereinstimmung am Starttick des Tasks (`at == start`,
/// gleiche Task-ID, auch ohne Bewertung); fällt sonst auf die letzte passende
/// Entscheidung bis einschließlich `task.start` zurück. Das erste Objekt taugt
/// nicht zum Vergleich: `FirstOf` und `WeightedOf` legen sich erst unterwegs
/// fest.
pub fn decision_for_task(decisions: &[Decision], task: &TaskBar) -> Option<usize> {
    let matches_target = |d: &Decision| match d.chosen_candidate() {
        Some(c) => c.task_id == task.task_id,
        None => forced_task(d) == Some(&*task.task_id),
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
    let chosen = decision.chosen_candidate().map(|c| &*c.task_id);
    let task_id = chosen.or_else(|| forced_task(decision))?;
    tasks
        .iter()
        .rposition(|t| t.start == decision.at && t.task_id == task_id)
}

fn format_duration(ticks: u64) -> String {
    if ticks >= SimTime::TICKS_PER_MINUTE {
        format!("{} min", ticks / SimTime::TICKS_PER_MINUTE)
    } else if ticks.is_multiple_of(SimTime::TICKS_PER_SECOND) {
        format!("{} s", ticks / SimTime::TICKS_PER_SECOND)
    } else {
        format!("{:.1} s", ticks as f32 / SimTime::TICKS_PER_SECOND as f32).replace('.', ",")
    }
}

/// Detail-Tooltip für einen Task im Gantt (Interaktion, Phasen, Objekt, Ort,
/// Dauer, Waren, Abbruchgrund). Ein offener Task reicht bis `now`, bei
/// Weggezogenen also bis zum Wegzug ([`AgentHistory::until`]).
pub fn task_tooltip(task: &TaskBar, sim: &SimWorld, now: SimTime) -> String {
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
    if !task.task_id.is_empty() && task.task_id != task.interaction {
        lines.push(format!("Task: {}", task.task_id));
    }
    let end = task.end.unwrap_or(now);
    if !task.phases.is_empty() {
        for phase in &task.phases {
            let p_end = phase.end.unwrap_or(end).min(end);
            let dur = format_duration(p_end.ticks().saturating_sub(phase.start.ticks()));
            let span = format!("{}–{} ({dur})", clock(phase.start), clock(p_end));
            match phase.kind {
                TaskPhaseKind::Travel => {
                    lines.push(format!("Weg → {}: {span}", phase.label));
                }
                TaskPhaseKind::Queued => {
                    let queue = phase
                        .object
                        .map(|o| object_name(sim, o))
                        .unwrap_or_else(|| "Schlange".into());
                    let pos = phase
                        .queue_info
                        .map(|(p, _)| format!(", Platz {}", p + 1))
                        .unwrap_or_default();
                    lines.push(format!("in der Schlange ({queue}{pos}): {span}"));
                }
                TaskPhaseKind::AwaitingPartners => {
                    lines.push(format!("wartet auf Mitakteur ({}): {span}", phase.label));
                }
                TaskPhaseKind::Waiting => {
                    lines.push(format!("wartet ({}): {span}", phase.label));
                }
                TaskPhaseKind::Interaction => {
                    let state = if phase.end.is_none() && task.end.is_none() {
                        " (läuft)"
                    } else {
                        ""
                    };
                    lines.push(format!("{}: {span}{state}", phase.label));
                }
            }
        }
    } else {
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
    /// `None` bei einem losen Gegenstand.
    pub object_id: Option<ObjectId>,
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
    /// Zuschlag der Status-Effekte auf den Bedürfnisanteil (Issue #57); wird
    /// addiert.
    pub status_bonus: f32,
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
            + self.status_bonus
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
                object: c.object().map_or_else(|| "–".to_owned(), &object_name),
                object_id: c.object(),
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
                status_bonus: c.status_bonus,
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

/// Text eines Gangs in der Freizeit (Notiz 0067).
fn pastime_text(task: &str) -> &'static str {
    match task {
        PASTIME_WALK_TASK => "Freizeit: spazieren",
        PASTIME_SHOP_TASK => "Freizeit: in den Laden",
        _ => "Freizeit: nach Hause",
    }
}

/// Kurztext des Ergebnisses einer Entscheidung.
pub fn outcome_text(decision: &Decision) -> String {
    if let Some(task) = forced_task(decision) {
        let (text, there) = if task == SHOP_LEAVE_TASK {
            (LEAVE_TEXT, "draußen")
        } else {
            (pastime_text(task), "dort")
        };
        return match decision.outcome {
            DecisionOutcome::Travelling { arrival } => {
                format!("{text}, {there} {}", clock(arrival))
            }
            _ => text.to_owned(),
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
        DecisionOutcome::Idle => match decision.awaited_candidate() {
            Some(c) => format!(
                "{}: belegt, wartet bis {}",
                c.interaction_id,
                clock(decision.next_wake)
            ),
            None => "nichts zu tun".into(),
        },
        DecisionOutcome::Waiting { until } => format!("{chosen}: wartet bis {}", clock(until)),
        DecisionOutcome::Completed => format!("{chosen}: sofort erledigt"),
        DecisionOutcome::Aborted(reason) => format!("{chosen}: {}", reason.as_str()),
        DecisionOutcome::AwaitingPartners { until } => {
            format!("{chosen}: wartet auf Mitakteur bis {}", clock(until))
        }
        DecisionOutcome::Queued { until } => {
            format!("{chosen}: steht an, höchstens bis {}", clock(until))
        }
        DecisionOutcome::ChoreTaken => format!("{chosen}: Aufgabe vergeben"),
    }
}

/// Uhrzeit `HH:MM` einer Spielzeit.
pub fn clock(t: SimTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Spieltag ab 1 und Uhrzeit, z. B. „Tag 2 07:30“.
pub fn day_clock(t: SimTime) -> String {
    format!("Tag {} {}", t.day() + 1, clock(t))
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
    /// Laufende Status-Effekte.
    pub status: Vec<StatusCell>,
    /// Krankgemeldet ([`is_sick`]).
    pub sick: bool,
    /// Gesamtzahl getragener Stücke in der Tasche.
    pub bag_qty: u32,
    /// Anzahl unbezahlter Stücke in der Tasche.
    pub unpaid_qty: u32,
    /// Kurztext unbezahlter Ware für die Anzeige (z. B. `1× Brot`).
    pub unpaid_summary: Option<String>,
    /// Detailstufe der Simulation.
    pub lod: LodLevel,
}

/// Ein laufender Status-Effekt in der Agentenliste.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusCell {
    /// Effekt-ID (Filter) und Anzeigename.
    pub id: String,
    pub name: String,
    /// 0–1.
    pub intensity: f32,
}

/// So heißt eine Krankmeldung in Liste und Suche.
pub const SICK_LABEL: &str = "krankgemeldet";

/// Krankgemeldet ab der Krankmeldung bis zur Genesung, mindestens bis zum Ende
/// des Tages, dessen Schicht ausfällt. Aus der Intensität folgt das nicht: Über
/// die Meldung entscheidet die Simulation vor der Schicht, und sie gilt weiter,
/// wenn die Intensität sinkt.
pub fn is_sick(effects: Option<&StatusEffects>, leave: Option<&SickLeave>, today: u64) -> bool {
    effects.is_some_and(|e| e.active.values().any(|a| a.sick_note))
        || leave.is_some_and(|l| l.days.range(today..).next().is_some())
}

/// Anzeigename eines Status-Effekts; ohne Definition seine ID.
pub fn status_name(registry: &Registry, id: &str) -> String {
    let def = registry.status_effects.get(id);
    def.map_or_else(|| id.to_owned(), |d| d.name.clone())
}

/// Anzeigename einer Detailstufe.
pub const fn lod_label(level: LodLevel) -> &'static str {
    match level {
        LodLevel::Full => "LOD 0",
        LodLevel::Abstract => "LOD 2",
    }
}

/// Summenzeile der Detailstufen, z. B. `LOD 0: 4 · LOD 2: 26`.
pub fn lod_summary(rows: &[AgentRow]) -> String {
    [LodLevel::Full, LodLevel::Abstract]
        .map(|level| {
            let count = rows.iter().filter(|r| r.lod == level).count();
            format!("{}: {count}", lod_label(level))
        })
        .join(" · ")
}

/// Festhänger seit dem Start und wie viele Wege Körper gingen, z. B.
/// `Festhänger: 0 · Wege 120`; gibt es welche, mit Bewohner, Ort, Zeit und
/// Grund des letzten. Ging niemand, steht dort `–`: Dann ist nichts geprüft.
pub fn stuck_summary(sim: &SimWorld, stats: &NavStats) -> String {
    let walks = stats.edges + stats.inner;
    if walks == 0 && stats.stuck() == 0 {
        return "Festhänger: –".into();
    }
    let count = format!("Festhänger: {} · Wege {walks}", stats.stuck());
    let Some(last) = stats.last_stuck else {
        return count;
    };
    let world = sim.world();
    let name = (world.resource::<AgentIndex>().0.get(&last.agent))
        .and_then(|&e| world.get::<Identity>(e))
        .map_or_else(|| last.agent.to_string(), Identity::full_name);
    let place = place_name(sim, last.place);
    let why = match last.kind {
        StuckKind::Fallback => "kein Weg",
        StuckKind::Resync => "umgesetzt",
        StuckKind::Late => "zu spät",
    };
    format!("{count} · zuletzt {name} in {place}, {}: {why}", last.at)
}

/// Liest die Agentenliste aus der Simulation, nach `AgentId` sortiert.
pub fn agent_rows(sim: &SimWorld, registry: &Registry) -> Vec<AgentRow> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    let items = world.resource::<Items>();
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
            let mut bag_qty = 0_u32;
            let mut unpaid_qty = 0_u32;
            let mut unpaid_parts = Vec::new();
            for (_, item) in items.carried_by(id) {
                bag_qty += item.qty;
                if matches!(item.status, ItemStatus::Unpaid { .. }) {
                    unpaid_qty += item.qty;
                    let name = registry
                        .goods
                        .get(&item.good)
                        .map_or(item.good.as_str(), |d| d.name.as_str());
                    unpaid_parts.push(format!("{}× {name}", item.qty));
                }
            }
            let unpaid_summary = (!unpaid_parts.is_empty()).then(|| unpaid_parts.join(", "));
            let effects = world.get::<StatusEffects>(e);
            let status = effects
                .into_iter()
                .flat_map(|e| &e.active)
                .map(|(id, active)| StatusCell {
                    id: id.clone(),
                    name: status_name(registry, id),
                    intensity: active.intensity,
                })
                .collect();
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
                status,
                sick: is_sick(effects, world.get::<SickLeave>(e), sim.now().day()),
                bag_qty,
                unpaid_qty,
                unpaid_summary,
                lod: world
                    .get::<SimLod>(e)
                    .map_or(LodLevel::Abstract, |lod| lod.level),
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
    /// Detailstufe der Simulation.
    pub lod: LodLevel,
    pub personality: Option<Personality>,
    pub known_permanent: Vec<String>,
    pub known_recent: Vec<String>,
    /// Getragene Posten des Bewohners (`Items::carried_by`).
    pub bag: Vec<ItemRow>,
}

/// Wer den Spieler gerade steuert, für den Kopf seines Steckbriefs; `None` bei
/// Bewohnern.
pub fn control_note(sim: &SimWorld, id: AgentId) -> Option<String> {
    (sim.player() == Some(id)).then(|| match sim.autopilot_since() {
        Some(since) => format!("Autopilot seit {}", day_clock(since)),
        None => "von Hand gesteuert".into(),
    })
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
    let sim_lod = world.get::<SimLod>(entity);
    let next_wake = sim_lod.map(|l| l.next_wake);
    let lod = sim_lod.map_or(LodLevel::Abstract, |l| l.level);
    let personality = world.get::<Personality>(entity).copied();
    let known_permanent = known
        .map(|k| k.permanent.iter().map(|&p| place_name(sim, p)).collect())
        .unwrap_or_default();
    let known_recent = known
        .map(|k| k.recent.iter().map(|&p| place_name(sim, p)).collect())
        .unwrap_or_default();
    let keys = placed_object_keys(sim, registry);
    let bag = agent_bag_with_keys(sim, registry, &keys, id);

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
        lod,
        personality,
        known_permanent,
        known_recent,
        bag,
    })
}

/// Kopf der Ansicht eines weggezogenen Bewohners. Alles Weitere steht in seiner
/// [`AgentHistory`], mit [`AgentHistory::until`] statt „jetzt“.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Departed {
    pub name: String,
    /// Letzte Wohnung.
    pub unit: Option<UnitKey>,
    pub left: SimTime,
}

/// Der Bewohner, wenn er weggezogen ist; sonst `None`.
pub fn departed(history: &History, id: AgentId) -> Option<Departed> {
    let agent = history.agents.get(&id)?;
    Some(Departed {
        name: match agent.name.as_str() {
            "" => id.to_string(),
            name => name.to_owned(),
        },
        unit: agent.home.as_ref().map(|h| h.unit.clone()),
        left: agent.left?,
    })
}

/// Welchen Tag das Fenster nach dem Klick auf einen Bewohner zeigt, wenn vorher
/// `shown` gewählt war (`None`: der laufende). Ein weggezogener hat nur bis zum
/// Wegzug etwas zu zeigen, deshalb springt der Tag dorthin.
pub fn day_for_agent(history: &History, id: AgentId, shown: Option<u64>) -> Option<u64> {
    departed(history, id).map_or(shown, |gone| Some(gone.left.day()))
}

/// Kennzahlen eines Bewohners für einen Spieltag (aus der Historie).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DaySummary {
    pub decisions: usize,
    pub aborts: usize,
    pub travel_minutes: f32,
    pub interaction_minutes: f32,
    pub queued_minutes: f32,
    pub waiting_minutes: f32,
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
            BarKind::Queued => summary.queued_minutes += mins,
            BarKind::AwaitingPartners => summary.waiting_minutes += mins,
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
    /// Effekt-ID eines laufenden Status-Effekts.
    pub status: Option<String>,
    /// Teiltext in Name, Rolle, Ort, aktuellem Task, Status-Effekt oder
    /// [`SICK_LABEL`] (ohne Groß/Klein).
    pub text: String,
    pub critical_only: bool,
    pub unpaid_only: bool,
    /// Nur Krankgemeldete.
    pub sick_only: bool,
}

impl AgentFilter {
    pub fn is_active(&self) -> bool {
        self.role.is_some()
            || self.building.is_some()
            || self.status.is_some()
            || self.critical_only
            || self.unpaid_only
            || self.sick_only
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
            && self
                .status
                .as_ref()
                .is_none_or(|s| row.status.iter().any(|cell| cell.id == *s))
            && (!self.critical_only || !row.critical.is_empty())
            && (!self.unpaid_only || row.unpaid_qty > 0)
            && (!self.sick_only || row.sick)
            && (text.is_empty()
                || row.name.to_lowercase().contains(&text)
                || row.role_name.to_lowercase().contains(&text)
                || row.place.to_lowercase().contains(&text)
                || row.task.to_lowercase().contains(&text)
                || row
                    .status
                    .iter()
                    .any(|s| s.name.to_lowercase().contains(&text))
                || (row.sick && SICK_LABEL.contains(&text))
                || row
                    .unpaid_summary
                    .as_ref()
                    .is_some_and(|u| u.to_lowercase().contains(&text)))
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
// Inventar und Warenzähler (Issue #49)
// ---------------------------------------------------------------------------

/// Herkunft eines noch unbezahlten Warenpostens (`ItemStatus::Unpaid`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnpaidSource {
    pub display_id: ObjectId,
    pub display_name: String,
    pub display_place: Option<String>,
}

/// Ein aufbereiteter Warenposten für Inventar-Ansichten und Tasche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    pub id: ItemId,
    pub good: String,
    pub good_name: String,
    pub qty: u32,
    pub unit_price: Money,
    pub total_price: Money,
    pub owner: String,
    /// Status-Beschriftung: „unbezahlt“, „Bestand“ (Betrieb), „bezahlt“
    /// (Haushalt), „eigen“ oder „herrenlos“.
    pub status_label: &'static str,
    pub unpaid: Option<UnpaidSource>,
    pub location: String,
}

/// Getragenes Inventar eines Bewohners (`Items::carried_by`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentInventory {
    pub agent: AgentId,
    pub name: String,
    pub role_name: String,
    pub place: String,
    pub task: String,
    pub items: Vec<ItemRow>,
    pub total_qty: u32,
    pub unpaid_qty: u32,
    pub unpaid_value: Money,
}

/// Inventar eines Objekts (`Items::in_object`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectInventory {
    pub object: ObjectId,
    pub key: String,
    pub type_id: String,
    pub type_name: String,
    pub place: String,
    pub business: Option<String>,
    pub is_display: bool,
    pub items: Vec<ItemRow>,
    pub total_qty: u32,
}

/// Auslagenbestand eines Betriebs (`AccountId::Business`) samt aktuell
/// unbezahlter Ware in Kundentaschen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessStock {
    pub business: String,
    pub displays: Vec<ObjectInventory>,
    /// Bestand nach Warentyp-ID in allen Auslagen dieses Betriebs.
    pub stock_by_good: BTreeMap<String, u32>,
    pub total_in_displays: u32,
    /// Unbezahlte Ware dieses Betriebs, die Kunden gerade tragen.
    pub unpaid_carried_by_good: BTreeMap<String, u32>,
    pub total_unpaid_carried: u32,
}

/// Gesamtsicht auf die Waren im Viertel (Inventar-Ansicht).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InventoryOverview {
    /// Auslagenbestand je Betrieb (`mini/bakery`, `mini/kiosk`, ...).
    pub businesses: Vec<BusinessStock>,
    /// Bewohner mit mindestens einem Posten in der Tasche (`Items::carried_by`),
    /// mit unbezahlter Ware zuerst, sonst nach `AgentId`.
    pub agents: Vec<AgentInventory>,
    /// Nicht-Auslagen-Objekte mit Bestand (z. B. Kühlschränke mit Vorrat).
    pub objects: Vec<ObjectInventory>,
    pub total_fridges: usize,
    /// Alle Posten im Viertel nach `ItemId` (`Items::iter`).
    pub all_items: Vec<ItemRow>,
    pub total_items: usize,
    pub total_qty: u32,
    pub unpaid_posts: usize,
    pub unpaid_qty: u32,
    pub unpaid_value: Money,
}

/// Getragene Waren eines Bewohners (`Items::carried_by`).
pub fn agent_bag(sim: &SimWorld, registry: &Registry, agent: AgentId) -> Vec<ItemRow> {
    let keys = placed_object_keys(sim, registry);
    agent_bag_with_keys(sim, registry, &keys, agent)
}

fn agent_bag_with_keys(
    sim: &SimWorld,
    registry: &Registry,
    keys: &BTreeMap<ObjectId, String>,
    agent: AgentId,
) -> Vec<ItemRow> {
    sim.world()
        .resource::<Items>()
        .carried_by(agent)
        .map(|(id, item)| item_row(id, item, sim, registry, keys))
        .collect()
}

/// Baut die vollständige Inventar-Ansicht über `Items::iter`,
/// `Items::carried_by`, `Items::in_object` und die Auslagen je Betrieb.
pub fn inventory_overview(sim: &SimWorld, registry: &Registry) -> InventoryOverview {
    let world = sim.world();
    let items = world.resource::<Items>();
    let places = world.resource::<PlaceIndex>();
    let directory = world.resource::<AccountDirectory>();
    let keys = placed_object_keys(sim, registry);

    let all_items: Vec<ItemRow> = items
        .iter()
        .map(|(id, item)| item_row(id, item, sim, registry, &keys))
        .collect();
    let total_items = all_items.len();
    let total_qty: u32 = all_items.iter().map(|r| r.qty).sum();
    let unpaid_posts = all_items.iter().filter(|r| r.unpaid.is_some()).count();
    let unpaid_qty: u32 = all_items
        .iter()
        .filter(|r| r.unpaid.is_some())
        .map(|r| r.qty)
        .sum();
    let unpaid_value: Money = all_items
        .iter()
        .filter(|r| r.unpaid.is_some())
        .map(|r| r.total_price)
        .sum();

    let mut agents = Vec::new();
    for (&id, &entity) in &world.resource::<AgentIndex>().0 {
        let bag: Vec<ItemRow> = items
            .carried_by(id)
            .map(|(item_id, item)| item_row(item_id, item, sim, registry, &keys))
            .collect();
        if bag.is_empty() {
            continue;
        }
        let bag_qty: u32 = bag.iter().map(|r| r.qty).sum();
        let unpaid_qty_agent: u32 = bag
            .iter()
            .filter(|r| r.unpaid.is_some())
            .map(|r| r.qty)
            .sum();
        let unpaid_value_agent: Money = bag
            .iter()
            .filter(|r| r.unpaid.is_some())
            .map(|r| r.total_price)
            .sum();
        let name = world
            .get::<Identity>(entity)
            .map_or_else(|| id.to_string(), Identity::full_name);
        let role_name = world
            .get::<Role>(entity)
            .map(|r| {
                registry
                    .roles
                    .get(&r.role_id)
                    .map_or_else(|| r.role_id.clone(), |d| d.name.clone())
            })
            .unwrap_or_else(|| "ohne Rolle".into());
        let place = world
            .get::<Location>(entity)
            .and_then(|l| places.meta(l.place))
            .map_or_else(|| "–".into(), |m| m.key.clone());
        let task = world
            .get::<CurrentTask>(entity)
            .map(|t| t.interaction_id().unwrap_or(&t.task_id).to_owned())
            .unwrap_or_else(|| "–".into());
        agents.push(AgentInventory {
            agent: id,
            name,
            role_name,
            place,
            task,
            items: bag,
            total_qty: bag_qty,
            unpaid_qty: unpaid_qty_agent,
            unpaid_value: unpaid_value_agent,
        });
    }
    agents.sort_by_key(|a| (a.unpaid_qty == 0, a.agent));

    #[derive(Default)]
    struct BusinessAcc {
        displays: Vec<ObjectInventory>,
        stock_by_good: BTreeMap<String, u32>,
        total_in_displays: u32,
        unpaid_carried_by_good: BTreeMap<String, u32>,
        total_unpaid_carried: u32,
    }
    let mut by_business: BTreeMap<String, BusinessAcc> = BTreeMap::new();
    for account in directory.business_by_place.values() {
        if let AccountId::Business(key) = account {
            by_business.entry(key.clone()).or_default();
        }
    }

    let mut objects = Vec::new();
    let mut total_fridges = 0_usize;
    for (&obj_id, &entity) in &world.resource::<ObjectIndex>().0 {
        let Some(smart) = world.get::<SmartObject>(entity) else {
            continue;
        };
        if smart.type_id == "fridge" {
            total_fridges += 1;
        }
        let obj_def = registry.objects.get(&smart.type_id);
        let is_display = obj_def.is_some_and(|d| {
            d.tags.iter().any(|t| t == "goods_display")
                || d.interactions.iter().any(|id| {
                    registry
                        .interactions
                        .get(id)
                        .is_some_and(|i| i.effects.iter().any(|e| taken_good(e).is_some()))
                })
        });
        let obj_items: Vec<ItemRow> = items
            .in_object(obj_id)
            .map(|(item_id, item)| item_row(item_id, item, sim, registry, &keys))
            .collect();
        let obj_total_qty: u32 = obj_items.iter().map(|r| r.qty).sum();
        let business = directory
            .business_by_place
            .get(&smart.place)
            .and_then(|acc| match acc {
                AccountId::Business(key) => Some(key.clone()),
                _ => None,
            });
        let inv = ObjectInventory {
            object: obj_id,
            key: keys
                .get(&obj_id)
                .cloned()
                .unwrap_or_else(|| obj_id.to_string()),
            type_id: smart.type_id.clone(),
            type_name: obj_def.map_or_else(|| smart.type_id.clone(), |d| d.name.clone()),
            place: place_name(sim, smart.place),
            business: business.clone(),
            is_display,
            items: obj_items,
            total_qty: obj_total_qty,
        };
        if is_display && let Some(biz_key) = business {
            let entry = by_business.entry(biz_key).or_default();
            for row in &inv.items {
                *entry.stock_by_good.entry(row.good.clone()).or_default() += row.qty;
                entry.total_in_displays += row.qty;
            }
            entry.displays.push(inv);
        } else if inv.total_qty > 0 {
            objects.push(inv);
        }
    }

    for (_, item) in items.iter() {
        if matches!(item.status, ItemStatus::Unpaid { .. })
            && let Some(AccountId::Business(biz_key)) = &item.owner
        {
            let entry = by_business.entry(biz_key.clone()).or_default();
            *entry
                .unpaid_carried_by_good
                .entry(item.good.clone())
                .or_default() += item.qty;
            entry.total_unpaid_carried += item.qty;
        }
    }

    let businesses = by_business
        .into_iter()
        .map(|(business, acc)| BusinessStock {
            business,
            displays: acc.displays,
            stock_by_good: acc.stock_by_good,
            total_in_displays: acc.total_in_displays,
            unpaid_carried_by_good: acc.unpaid_carried_by_good,
            total_unpaid_carried: acc.total_unpaid_carried,
        })
        .collect();

    InventoryOverview {
        businesses,
        agents,
        objects,
        total_fridges,
        all_items,
        total_items,
        total_qty,
        unpaid_posts,
        unpaid_qty,
        unpaid_value,
    }
}

/// Schlüssel aller platzierten Objekte; bei mehreren Vierteln mit Viertel.
pub(crate) fn placed_object_keys(
    sim: &SimWorld,
    registry: &Registry,
) -> BTreeMap<ObjectId, String> {
    let index = &sim.world().resource::<ObjectIndex>().0;
    let mut matched_districts = Vec::new();
    for district in registry.districts().keys() {
        let Some(layout) = registry.district_layout(district) else {
            continue;
        };
        let any_present = layout
            .placed_objects()
            .iter()
            .any(|o| index.contains_key(&city_sim::object_id(district, &o.key)));
        if any_present {
            matched_districts.push((district, layout));
        }
    }
    let multi = matched_districts.len() > 1;
    let mut out = BTreeMap::new();
    for (district, layout) in matched_districts {
        for o in layout.placed_objects() {
            let id = city_sim::object_id(district, &o.key);
            if index.contains_key(&id) {
                let label = if multi {
                    format!("{district}/{}", o.key)
                } else {
                    o.key.clone()
                };
                out.insert(id, label);
            }
        }
    }
    out
}

/// Typname und Schlüssel eines Objekts, z. B. „Heizkörper (c_flat_1_radiator)“.
pub(crate) fn object_label(
    sim: &SimWorld,
    registry: &Registry,
    keys: &BTreeMap<ObjectId, String>,
    object: ObjectId,
) -> String {
    if let Some(key) = keys.get(&object) {
        let type_id = object_name(sim, object);
        let type_name = registry
            .objects
            .get(&type_id)
            .map_or(type_id.as_str(), |d| d.name.as_str());
        return format!("{type_name} ({key})");
    }
    let type_id = object_name(sim, object);
    let type_name = registry
        .objects
        .get(&type_id)
        .map_or(type_id.as_str(), |d| d.name.as_str());
    format!("{type_name} ({object})")
}

fn owner_label(owner: Option<&AccountId>, sim: &SimWorld) -> String {
    let Some(account) = owner else {
        return "herrenlos".into();
    };
    match account {
        AccountId::Business(key) => key.clone(),
        AccountId::Household(hh) => sim.world().resource::<Households>().0.get(hh).map_or_else(
            || account.to_string(),
            |h| format!("{}/{}", h.district, h.unit),
        ),
        other => other.to_string(),
    }
}

fn item_row(
    id: ItemId,
    item: &Item,
    sim: &SimWorld,
    registry: &Registry,
    keys: &BTreeMap<ObjectId, String>,
) -> ItemRow {
    let def = registry.goods.get(&item.good);
    let good_name = def.map_or_else(|| item.good.clone(), |d| d.name.clone());
    // Mit Pfand, sonst stünde Leergut mit 0 € da.
    let deposit = city_content::unit_deposit(&registry.goods, &item.good);
    let unit_price = def.map_or(Money::ZERO, |d| d.price) + deposit;
    let total_price = Money::from_cents(unit_price.cents() * i64::from(item.qty));
    let owner = owner_label(item.owner.as_ref(), sim);
    let (status_label, unpaid) = match item.status {
        ItemStatus::Owned => {
            let label = match item.owner.as_ref() {
                Some(AccountId::Business(_)) => "Bestand",
                Some(AccountId::Household(_)) => "bezahlt",
                Some(_) => "eigen",
                None => "herrenlos",
            };
            (label, None)
        }
        ItemStatus::Unpaid { display } => (
            "unbezahlt",
            Some(UnpaidSource {
                display_id: display,
                display_name: object_label(sim, registry, keys, display),
                display_place: object_place_name(sim, display),
            }),
        ),
    };
    let location = match item.location {
        ItemLocation::Carried { agent, slot } => {
            let world = sim.world();
            let name = world
                .resource::<AgentIndex>()
                .0
                .get(&agent)
                .and_then(|&e| world.get::<Identity>(e))
                .map_or_else(|| agent.to_string(), Identity::full_name);
            let slot_name = match slot {
                CarrySlot::Bag => "Tasche",
                CarrySlot::LeftHand => "linke Hand",
                CarrySlot::RightHand => "rechte Hand",
                CarrySlot::BothHands => "beide Hände",
            };
            format!("{name} ({slot_name})")
        }
        ItemLocation::InObject { object } => {
            let label = object_label(sim, registry, keys, object);
            match object_place_name(sim, object) {
                Some(place) => format!("{label} @ {place}"),
                None => label,
            }
        }
        ItemLocation::Loose { room, .. } => format!("{} (lose)", place_name(sim, room)),
    };
    ItemRow {
        id,
        good: item.good.clone(),
        good_name,
        qty: item.qty,
        unit_price,
        total_price,
        owner,
        status_label,
        unpaid,
        location,
    }
}

/// Eine Zeile der Verkaufszähler (`GoodsCounters::sold`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoodsSaleRow {
    pub business: String,
    pub good: String,
    pub good_name: String,
    pub qty: u64,
}

/// Eine Zeile der Umsatzzähler (`GoodsCounters::revenue`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoodsRevenueRow {
    pub business: String,
    pub amount: Money,
}

/// Eine Zeile der Rückgabezähler (`GoodsCounters::returned`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoodsReturnRow {
    pub cause: String,
    pub good: String,
    pub good_name: String,
    pub qty: u64,
    /// Rückgabe durch das Sicherheitsnetz (`ReturnCause::TaskEnded`).
    pub safety_net: bool,
}

/// Zählerzeile je Warentyp (Verzehr, Erzeugung, Abgang).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoodsCountRow {
    pub good: String,
    pub good_name: String,
    pub qty: u64,
}

/// Aufbereitete `GoodsCounters` für einen Tag oder den Gesamtlauf.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoodsCounterSummary {
    pub sales: Vec<GoodsSaleRow>,
    pub total_sold: u64,
    pub revenues: Vec<GoodsRevenueRow>,
    pub total_revenue: Money,
    pub returns: Vec<GoodsReturnRow>,
    pub returns_by_cause: BTreeMap<String, u64>,
    pub total_returned: u64,
    pub consumed: Vec<GoodsCountRow>,
    pub total_consumed: u64,
    pub created: Vec<GoodsCountRow>,
    pub total_created: u64,
    pub departed: Vec<GoodsCountRow>,
    pub total_departed: u64,
    /// Waren-Erhaltung: Warentypen mit Lücke ≠ 0.
    pub conservation_gaps: Vec<(String, i64)>,
    /// Herrenlos, wo es nicht hingehört (weder lose noch im öffentlichen
    /// Behälter).
    pub ownerless: usize,
}

/// Berechnet die Differenz zweier `GoodsCounters`-Stände inklusive aktueller
/// Erhaltungsprüfung.
pub fn goods_counters_diff(
    before: &GoodsCounters,
    after: &GoodsCounters,
    sim: &SimWorld,
    registry: &Registry,
) -> GoodsCounterSummary {
    fn diff_u64<K: Ord + Clone>(now: &BTreeMap<K, u64>, then: &BTreeMap<K, u64>) -> Vec<(K, u64)> {
        now.iter()
            .filter_map(|(k, n)| {
                let d = n.saturating_sub(then.get(k).copied().unwrap_or(0));
                (d > 0).then(|| (k.clone(), d))
            })
            .collect()
    }
    let good_name = |good: &str| {
        registry
            .goods
            .get(good)
            .map_or_else(|| good.to_owned(), |d| d.name.clone())
    };
    let account_key = |account: &AccountId| match account {
        AccountId::Business(key) => key.clone(),
        other => other.to_string(),
    };

    let mut out = GoodsCounterSummary::default();
    for ((business, good), qty) in diff_u64(&after.sold, &before.sold) {
        out.total_sold += qty;
        out.sales.push(GoodsSaleRow {
            business: account_key(&business),
            good_name: good_name(&good),
            good,
            qty,
        });
    }
    for (business, sum) in &after.revenue {
        let d = *sum - before.revenue.get(business).copied().unwrap_or_default();
        if d != Money::ZERO {
            out.total_revenue += d;
            out.revenues.push(GoodsRevenueRow {
                business: account_key(business),
                amount: d,
            });
        }
    }
    for ((good, cause), qty) in diff_u64(&after.returned, &before.returned) {
        let cause_label = cause.as_str().to_owned();
        *out.returns_by_cause.entry(cause_label.clone()).or_default() += qty;
        out.total_returned += qty;
        out.returns.push(GoodsReturnRow {
            cause: cause_label,
            good_name: good_name(&good),
            good,
            qty,
            safety_net: cause == ReturnCause::TaskEnded,
        });
    }
    for (good, qty) in diff_u64(&after.consumed, &before.consumed) {
        out.total_consumed += qty;
        out.consumed.push(GoodsCountRow {
            good_name: good_name(&good),
            good,
            qty,
        });
    }
    let mut created_by_good: BTreeMap<String, u64> = BTreeMap::new();
    for ((good, _), qty) in diff_u64(&after.created, &before.created) {
        *created_by_good.entry(good).or_default() += qty;
    }
    for (good, qty) in created_by_good {
        out.total_created += qty;
        out.created.push(GoodsCountRow {
            good_name: good_name(&good),
            good,
            qty,
        });
    }
    let mut departed_by_good: BTreeMap<String, u64> = BTreeMap::new();
    for ((good, _), qty) in diff_u64(&after.departed, &before.departed) {
        *departed_by_good.entry(good).or_default() += qty;
    }
    for (good, qty) in departed_by_good {
        out.total_departed += qty;
        out.departed.push(GoodsCountRow {
            good_name: good_name(&good),
            good,
            qty,
        });
    }

    let items = sim.world().resource::<Items>();
    let mut goods: BTreeSet<String> = registry.goods.keys().cloned().collect();
    goods.extend(items.iter().map(|(_, item)| item.good.clone()));
    for good in goods {
        let gap = items.conservation_gap(&good);
        if gap != 0 {
            out.conservation_gaps.push((good, gap));
        }
    }
    out.ownerless = city_sim::goods::loose::ownerless_misplaced(sim.world());
    out
}

/// `GoodsCounters` des Spieltags `day` (0-basiert) aus der Monitor-Historie.
pub fn goods_counters_for_day(
    history: &History,
    sim: &SimWorld,
    registry: &Registry,
    day: u64,
) -> GoodsCounterSummary {
    let Some(before) = history.goods_at_day_start.get(&day) else {
        return GoodsCounterSummary::default();
    };
    let live = sim.world().resource::<Items>().counters();
    let after = if day < sim.now().day() {
        history.goods_at_day_start.get(&(day + 1)).unwrap_or(live)
    } else if day == sim.now().day() {
        live
    } else {
        before
    };
    goods_counters_diff(before, after, sim, registry)
}

/// Kumulierte `GoodsCounters` seit Simulationsbeginn.
pub fn goods_counters_total(sim: &SimWorld, registry: &Registry) -> GoodsCounterSummary {
    let zero = GoodsCounters::default();
    let live = sim.world().resource::<Items>().counters();
    goods_counters_diff(&zero, live, sim, registry)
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

/// Verlauf eines Status-Effekts an einem Spieltag.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusSeries {
    /// Effekt-ID und Anzeigename.
    pub status: String,
    pub name: String,
    /// Ab dieser Intensität (0–100) meldet sich ein Bewohner vor der Schicht
    /// krank; `None`: nie.
    pub sick_from: Option<f32>,
    /// Eine Strecke je Erkrankung: Punkte (Minute seit Mitternacht, 0–100).
    pub runs: Vec<Vec<(f32, f32)>>,
}

/// Verlauf je Status-Effekt für Spieltag `day`, nur Effekte mit Werten an diesem
/// Tag. Eine beendete Strecke reicht mit ihrem letzten Wert bis zum Ende, auch
/// zwischen zwei Rasterpunkten; eine laufende bis `now`, wenn `live` die jetzigen
/// Effekte nennt.
pub fn status_series(
    agent: &AgentHistory,
    registry: &Registry,
    day: u64,
    now: SimTime,
    live: Option<&StatusEffects>,
) -> Vec<StatusSeries> {
    let from = SimTime::at(day, 0, 0);
    let to = SimTime::at(day + 1, 0, 0);
    let mut out: BTreeMap<&str, Vec<Vec<(f32, f32)>>> = BTreeMap::new();
    for span in &agent.status {
        // Was um Mitternacht endet oder beginnt, gehört nur zu einem der Tage.
        if span.since >= to || span.end.is_some_and(|end| end <= from) {
            continue;
        }
        let mut samples = span.samples.clone();
        let last = match span.end {
            Some(end) => samples.last().map(|&(_, value)| (end, value)),
            None => live
                .and_then(|l| l.active.get(&span.status))
                .filter(|active| active.since == span.since)
                .map(|active| (now, active.intensity)),
        };
        samples.extend(last.filter(|(at, _)| samples.last().is_some_and(|(t, _)| t < at)));
        let points: Vec<(f32, f32)> = samples
            .into_iter()
            .filter(|&(at, _)| at >= from && at <= to)
            .map(|(at, value)| {
                let minute = (at - from) as f32 / SimTime::TICKS_PER_MINUTE as f32;
                (minute, value * 100.0)
            })
            .collect();
        if !points.is_empty() {
            out.entry(&span.status).or_default().push(points);
        }
    }
    out.into_iter()
        .map(|(status, runs)| StatusSeries {
            status: status.to_owned(),
            name: status_name(registry, status),
            sick_from: registry
                .status_effects
                .get(status)
                .and_then(|d| d.sick_leave_from)
                .map(|from| from * 100.0),
            runs,
        })
        .collect()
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

/// Voller Name eines Bewohners; nach einem Wegzug seine ID.
pub fn agent_name(sim: &SimWorld, agent: AgentId) -> String {
    let world = sim.world();
    world
        .resource::<AgentIndex>()
        .0
        .get(&agent)
        .and_then(|&e| world.get::<Identity>(e))
        .map_or_else(|| agent.to_string(), Identity::full_name)
}

/// Voller Name eines Bewohners, nach einem Wegzug der aufgezeichnete; die ID
/// nur, wenn die Aufzeichnung ihn nie gesehen hat.
pub fn known_name(sim: &SimWorld, history: &History, agent: AgentId) -> String {
    if !sim.world().resource::<AgentIndex>().0.contains_key(&agent)
        && let Some(recorded) = history.agents.get(&agent)
        && !recorded.name.is_empty()
    {
        return recorded.name.clone();
    }
    agent_name(sim, agent)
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
