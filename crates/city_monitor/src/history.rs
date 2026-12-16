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
use city_sim::{AbortReason, DayPlan, DayPlans, Decision, SimWorld, TaskEvent, TaskEventKind};
use std::collections::BTreeMap;

/// Raster der Bedürfnis-Abtastung und größter Vorlauf am Stück.
pub const SAMPLE_MINUTES: u64 = 10;

/// Ein Task eines Bewohners: Weg (Start bis Ankunft) und Interaktion
/// (Ankunft bis Ende). Bei mehrschrittigen Tasks (Notiz 0021) beschreiben
/// `interaction` und `object` das Ziel des ersten `Interact`-Schritts wie
/// `CandidateScore`; die Ankunft ist die erste am Ziel.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskBar {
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

/// Aufzeichnung aller Bewohner.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub agents: BTreeMap<AgentId, AgentHistory>,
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

    fn apply_event(&mut self, event: &TaskEvent) {
        let tasks = &mut self.agents.entry(event.agent).or_default().tasks;
        let open = tasks.last_mut().filter(|t| t.end.is_none());
        match &event.kind {
            TaskEventKind::Started { .. } => {
                if let Some(previous) = open {
                    previous.end = Some(event.at);
                }
                tasks.push(TaskBar {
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
                });
            }
            TaskEventKind::Arrived { .. } => {
                if let Some(task) = open
                    && task.arrived.is_none()
                {
                    task.arrived = Some(event.at);
                    if task.object.is_none()
                        && let Some(interaction) = &event.interaction_id
                    {
                        task.interaction = interaction.clone();
                        task.object = event.object_id;
                    }
                }
            }
            TaskEventKind::Finished => {
                if let Some(task) = open {
                    task.end = Some(event.at);
                }
            }
            TaskEventKind::Aborted(reason) => {
                if let Some(task) = open {
                    task.end = Some(event.at);
                    task.aborted = Some(*reason);
                }
            }
            // Einzelne Schritte, Kompensationen, Warteschlangen und
            // Unterbrechungen (Issue #48) ändern den Balken nicht.
            TaskEventKind::StepStarted { .. }
            | TaskEventKind::StepFinished
            | TaskEventKind::CompensationRan { .. }
            | TaskEventKind::QueueJoined { .. }
            | TaskEventKind::QueueLeft { .. }
            | TaskEventKind::InterruptedBy { .. }
            | TaskEventKind::AwaitingPartners { .. } => {}
            TaskEventKind::GoodsTaken { .. }
            | TaskEventKind::GoodsPaid { .. }
            | TaskEventKind::GoodsReturned { .. } => {
                if let (Some(task), Some(line)) = (open, goods_line(&event.kind)) {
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
