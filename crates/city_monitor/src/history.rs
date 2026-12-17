//! Aufzeichnung des Monitors: Tasks, Entscheidungen, Tagespläne und
//! Bedürfnisse jedes Bewohners über den ganzen Lauf.
//!
//! Die Simulation hält nur kurze Ringpuffer (`DecisionLog` mit 16 Einträgen,
//! Task-Ereignisse bis zum Abholen). Der Monitor rückt deshalb in Abschnitten
//! von höchstens [`SAMPLE_MINUTES`] Spielminuten vor und sammelt nach jedem
//! Abschnitt ein. Alles hier ist Debug-Datenhaltung des Monitors: nicht im
//! Hash, nicht im Speicherstand. Die Simulation wird nur gelesen.

use city_core::{AgentId, ObjectId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, DayPlan, DayPlans, Decision, GoodsCounters, Items, SimWorld, TaskEvent,
    TaskEventKind,
};
use std::collections::BTreeMap;

/// Raster der Bedürfnis-Abtastung und größter Vorlauf am Stück.
pub const SAMPLE_MINUTES: u64 = 10;

/// Art einer Phase innerhalb eines Task-Balkens (Issue #48 / #49).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskPhaseKind {
    /// Weg zum Ziel.
    Travel,
    /// Interaktion am Ziel.
    Interaction,
    /// In einer Warteschlange (`TaskPhase::Queued`).
    Queued,
    /// Wartet am Slot einer Mehrpersonen-Interaktion auf Mitakteure
    /// (`TaskPhase::AwaitingPartners`).
    AwaitingPartners,
    /// Wartet in einem `StepDef::Wait`-Schritt (`TaskPhase::Waiting`).
    Waiting,
}

/// Zeitabschnitt einer Phase innerhalb eines [`TaskBar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPhaseSpan {
    pub kind: TaskPhaseKind,
    /// Interaktions- oder Task-ID der Phase.
    pub label: String,
    /// Zugehöriges Objekt (Schlange bei `Queued`, sonst Zielobjekt).
    pub object: Option<ObjectId>,
    pub start: SimTime,
    /// Ende der Phase; `None`, solange sie läuft.
    pub end: Option<SimTime>,
    /// Bei `Queued`: Warteplatz beim Einreihen (ab 0) und geschätzte
    /// Wartezeit in Ticks.
    pub queue_info: Option<(u16, u64)>,
    /// Wurde der Task während dieser Phase abgebrochen?
    pub aborted: bool,
}

/// Ein Task eines Bewohners: Weg (Start bis Ankunft), Warten/Schlange und
/// Interaktion (Ankunft bis Ende). Bei mehrschrittigen Tasks (Notiz 0021)
/// beschreiben `interaction` und `object` das Ziel des ersten
/// `Interact`-Schritts wie `CandidateScore`; die Ankunft ist die erste am Ziel.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskBar {
    /// Task-ID (z. B. `shop.buy_bread` oder `oven.bake`).
    pub task_id: String,
    /// Interaktion des ersten `Interact`-Schritts; bis dahin die Task-ID.
    pub interaction: String,
    /// Objekt des ersten `Interact`-Schritts; `None`, solange der Task noch
    /// keins erreicht hat (erster Schritt `GoTo` oder `Wait`).
    pub object: Option<ObjectId>,
    pub start: SimTime,
    /// Ankunft am Objekt; `None`, solange (oder weil) der Agent unterwegs war.
    pub arrived: Option<SimTime>,
    /// Ende; `None`, solange der Task läuft.
    pub end: Option<SimTime>,
    pub aborted: Option<AbortReason>,
    /// Waren des Tasks als Textzeilen (Issue #49): „nimmt bread“, „zahlt
    /// 3,50 € an mini/bakery“, „gibt bread zurück (Ungeduld)“.
    pub goods: Vec<String>,
    /// Zeitliche Phasen des Tasks in Reihenfolge (Weg, Interaktion, Schlange,
    /// Warten auf Mitakteure).
    pub phases: Vec<TaskPhaseSpan>,
}

/// Bedürfniswerte zu einem Zeitpunkt.
#[derive(Clone, Debug, PartialEq)]
pub struct NeedSample {
    pub at: SimTime,
    pub values: BTreeMap<String, f32>,
}

/// Alles Aufgezeichnete eines Bewohners.
#[derive(Clone, Debug, Default)]
pub struct AgentHistory {
    pub tasks: Vec<TaskBar>,
    /// Alle Entscheidungen in zeitlicher Reihenfolge.
    pub decisions: Vec<Decision>,
    /// Entscheidungen, die verloren gingen, weil der Ringpuffer zwischen zwei
    /// Abschnitten übergelaufen ist (sollte 0 bleiben).
    pub lost_decisions: bool,
    /// Tagespläne nach Spieltag.
    pub plans: BTreeMap<u64, DayPlan>,
    pub needs: Vec<NeedSample>,
}

/// Aufzeichnung aller Bewohner und täglicher Zählerstände.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub agents: BTreeMap<AgentId, AgentHistory>,
    /// Stand der `GoodsCounters` zu Beginn jedes Spieltags (0-basiert), für
    /// Tagesdifferenzen im Warenzähler-Panel.
    pub goods_at_day_start: BTreeMap<u64, GoodsCounters>,
}

impl History {
    /// Beginnt die Aufzeichnung und schaltet das Entscheidungsprotokoll der
    /// Simulation ein (ändert keine Entscheidung).
    pub fn start(sim: &mut SimWorld) -> Self {
        sim.set_decision_logging(true);
        let mut history = Self::default();
        history.collect(sim);
        history
    }

    /// Simuliert bis `target` (exklusive) und sammelt unterwegs ein.
    pub fn advance(&mut self, sim: &mut SimWorld, target: SimTime) {
        let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
        while sim.now() < target {
            let next_sample = (sim.now().ticks() / step + 1) * step;
            let chunk = SimTime::from_ticks(next_sample.min(target.ticks()));
            sim.run_until(chunk, true);
            self.collect(sim);
        }
    }

    fn collect(&mut self, sim: &mut SimWorld) {
        for event in sim.drain_task_events() {
            self.apply_event(&event);
        }
        let now = sim.now();
        let sample = now
            .ticks()
            .is_multiple_of(SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE);
        let world = sim.world();
        self.goods_at_day_start
            .entry(now.day())
            .or_insert_with(|| world.resource::<Items>().counters().clone());
        for (&id, &entity) in &world.resource::<AgentIndex>().0 {
            let agent = self.agents.entry(id).or_default();
            if let Some(log) = sim.decision_log(entity) {
                let start = match agent.decisions.last() {
                    None => 0,
                    Some(last) => match log.entries.iter().rposition(|d| d == last) {
                        Some(i) => i + 1,
                        None => {
                            agent.lost_decisions |= !log.entries.is_empty();
                            0
                        }
                    },
                };
                agent
                    .decisions
                    .extend(log.entries.iter().skip(start).cloned());
            }
            if let Some(plans) = world.get::<DayPlans>(entity) {
                for plan in [&plans.current, &plans.next] {
                    if let Some(day) = plan.day {
                        agent.plans.insert(day, plan.clone());
                    }
                }
            }
            if sample
                && agent.needs.last().is_none_or(|s| s.at < now)
                && let Some(needs) = sim.needs_now(entity)
            {
                agent.needs.push(NeedSample {
                    at: now,
                    values: needs.values,
                });
            }
        }
    }

    pub(crate) fn apply_event(&mut self, event: &TaskEvent) {
        let tasks = &mut self.agents.entry(event.agent).or_default().tasks;
        let close_phase = |task: &mut TaskBar, at: SimTime| {
            if let Some(phase) = task.phases.last_mut().filter(|p| p.end.is_none()) {
                if phase.kind == TaskPhaseKind::Waiting && phase.start == at {
                    task.phases.pop();
                } else {
                    phase.end = Some(at);
                }
            }
        };
        let open = tasks.last_mut().filter(|t| t.end.is_none());
        match &event.kind {
            TaskEventKind::Started { .. } => {
                if let Some(previous) = open {
                    close_phase(previous, event.at);
                    previous.end = Some(event.at);
                }
                tasks.push(TaskBar {
                    task_id: event.task_id.clone(),
                    interaction: event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| event.task_id.clone()),
                    object: event.object_id,
                    start: event.at,
                    arrived: None,
                    end: None,
                    aborted: None,
                    goods: Vec::new(),
                    phases: Vec::new(),
                });
            }
            TaskEventKind::StepStarted { route_ticks } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    if *route_ticks > 0 {
                        let label = event
                            .interaction_id
                            .clone()
                            .unwrap_or_else(|| event.task_id.clone());
                        task.phases.push(TaskPhaseSpan {
                            kind: TaskPhaseKind::Travel,
                            label,
                            object: event.object_id,
                            start: event.at,
                            end: None,
                            queue_info: None,
                            aborted: false,
                        });
                    } else if event.interaction_id.is_none() && event.object_id.is_none() {
                        // `StepDef::Wait` (ohne Zielobjekt/Interaktion) öffnet eine
                        // Wartephase; ein sofort abgeschlossener 0-Tick-Schritt
                        // (`GoTo` am selben Ort, erfülltes `Wait`, direktes
                        // `QueueJoined`) räumt sie in `close_phase` wieder ab.
                        task.phases.push(TaskPhaseSpan {
                            kind: TaskPhaseKind::Waiting,
                            label: event.task_id.clone(),
                            object: None,
                            start: event.at,
                            end: None,
                            queue_info: None,
                            aborted: false,
                        });
                    }
                }
            }
            TaskEventKind::Arrived { .. } => {
                if let Some(task) = open {
                    if task.arrived.is_none() {
                        task.arrived = Some(event.at);
                        if task.object.is_none()
                            && let Some(interaction) = &event.interaction_id
                        {
                            task.interaction = interaction.clone();
                            task.object = event.object_id;
                        }
                    }
                    close_phase(task, event.at);
                    let label = event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| task.interaction.clone());
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::Interaction,
                        label,
                        object: event.object_id.or(task.object),
                        start: event.at,
                        end: None,
                        queue_info: None,
                        aborted: false,
                    });
                }
            }
            TaskEventKind::AwaitingPartners { .. } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    let label = event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| task.interaction.clone());
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::AwaitingPartners,
                        label,
                        object: event.object_id.or(task.object),
                        start: event.at,
                        end: None,
                        queue_info: None,
                        aborted: false,
                    });
                }
            }
            TaskEventKind::QueueJoined {
                queue,
                position,
                expected_wait_ticks,
            } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::Queued,
                        label: task.task_id.clone(),
                        object: Some(*queue),
                        start: event.at,
                        end: None,
                        queue_info: Some((*position, *expected_wait_ticks)),
                        aborted: false,
                    });
                }
            }
            TaskEventKind::QueueLeft { .. } | TaskEventKind::StepFinished => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                }
            }
            TaskEventKind::Finished => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    task.end = Some(event.at);
                }
            }
            TaskEventKind::Aborted(reason) => {
                if let Some(task) = open {
                    if let Some(phase) = task.phases.last_mut().filter(|p| p.end.is_none()) {
                        phase.end = Some(event.at);
                        phase.aborted = true;
                    }
                    task.end = Some(event.at);
                    task.aborted = Some(*reason);
                }
            }
            // Kompensationen und Unterbrechungen (Issue #48) ändern den Balken nicht.
            TaskEventKind::CompensationRan { .. } | TaskEventKind::InterruptedBy { .. } => {}
            TaskEventKind::GoodsTaken { .. }
            | TaskEventKind::GoodsPaid { .. }
            | TaskEventKind::GoodsReturned { .. } => {
                // `GoodsReturned` nach einem Abbruch folgt im selben Tick auf
                // `Aborted` (das `task.end` bereits setzt).
                let target = tasks.last_mut().filter(|t| {
                    t.end.is_none() || (t.end == Some(event.at) && t.task_id == event.task_id)
                });
                if let (Some(task), Some(line)) = (target, goods_line(&event.kind)) {
                    task.goods.push(line);
                }
            }
        }
    }
}

/// Textzeile eines Waren-Ereignisses (Issue #49, Entwurf 8.4).
pub fn goods_line(kind: &TaskEventKind) -> Option<String> {
    match kind {
        TaskEventKind::GoodsTaken { good, .. } => Some(format!("nimmt {good}")),
        TaskEventKind::GoodsPaid {
            business, amount, ..
        } => {
            let business = match business {
                city_sim::AccountId::Business(key) => key.clone(),
                other => other.to_string(),
            };
            Some(format!("zahlt {amount} an {business}"))
        }
        TaskEventKind::GoodsReturned { good, cause, .. } => {
            Some(format!("gibt {good} zurück ({})", cause.as_str()))
        }
        _ => None,
    }
}
