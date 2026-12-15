//! Datenaufbereitung der Monitor-Ansichten, ohne Fenster testbar:
//! Gantt-Zeilen, Kandidatentabelle, Agentenliste mit Filter,
//! Bedürfnisverläufe und Sprung zu Uhrzeit.

use crate::history::{NeedSample, TaskBar};
use city_content::Registry;
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    BlockHardness, BlockKind, CandidateTier, CurrentTask, DayPlan, Decision, DecisionOutcome,
    DecisionTrigger, Identity, Location, ObjectIndex, PlaceIndex, Role, SimWorld, SmartObject,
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
    let minute = |t: SimTime| -> f32 {
        let rel = t.ticks() as f64 - day_start.ticks() as f64;
        (rel / SimTime::TICKS_PER_MINUTE as f64).clamp(0.0, f64::from(MINUTES_PER_DAY)) as f32
    };
    for (index, task) in tasks.iter().enumerate() {
        let end = task.end.unwrap_or(now);
        if end <= day_start || task.start >= SimTime::at(day + 1, 0, 0) {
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
        push(task.start, body_start, BarKind::Travel, "Weg".into());
        let (kind, label) = match (task.aborted, task.end) {
            (Some(reason), _) => (
                BarKind::Aborted,
                format!("ABBR. {} ({})", task.interaction, reason.as_str()),
            ),
            (None, None) => (BarKind::Running, task.interaction.clone()),
            (None, Some(_)) => (BarKind::Interaction, task.interaction.clone()),
        };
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
    pub total: f32,
    /// Anteil an der gewichteten Auswahl (0 außerhalb des Pools).
    pub share: f64,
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
    decision
        .candidates
        .iter()
        .enumerate()
        .map(|(i, c)| CandidateRow {
            rank: i + 1,
            interaction: c.interaction_id.clone(),
            object: object_name(c.object_id),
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
            total: c.total,
            share: shares.get(i).copied().unwrap_or(0.0),
            chosen: decision.chosen == Some(i),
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
    }
}

/// Kurztext des Ergebnisses einer Entscheidung.
pub fn outcome_text(decision: &Decision) -> String {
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
    }
}

/// Uhrzeit `HH:MM` einer Spielzeit.
pub fn clock(t: SimTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

// ---------------------------------------------------------------------------
// Agentenliste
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
            let task = world
                .get::<CurrentTask>(e)
                .map(|t| t.interaction_id.clone())
                .unwrap_or_else(|| "–".into());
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
                critical,
            }
        })
        .collect()
}

/// Filter der Agentenliste; leere Felder filtern nicht.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentFilter {
    pub role: Option<String>,
    pub building: Option<String>,
    /// Teiltext in Name, Rolle oder aktuellem Task (ohne Groß/Klein).
    pub text: String,
    pub critical_only: bool,
}

impl AgentFilter {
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
        let minute = ((s.at - from) / SimTime::TICKS_PER_MINUTE) as f32;
        for (need, &value) in &s.values {
            out.entry(need.clone()).or_default().push((minute, value));
        }
    }
    out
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

/// Lesbarer Name eines Orts (Schlüssel aus dem Viertel).
pub fn place_name(sim: &SimWorld, place: PlaceId) -> String {
    sim.world()
        .resource::<PlaceIndex>()
        .meta(place)
        .map_or_else(|| place.to_string(), |m| m.key.clone())
}
