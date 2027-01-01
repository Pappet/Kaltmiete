//! Bedürfnisse und steckende Agenten im Messraster, dazu die Erwartung „kritische
//! Bedürfnisse“.

use crate::context::RunContext;
use crate::{SAMPLE_MINUTES, Violation};
use city_content::Expectation;
use city_core::{AgentId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, DayPlans, SimWorld};
use std::collections::{BTreeMap, BTreeSet};

/// Was eine Erwartung „kritische Bedürfnisse“ verlangt.
struct Critical {
    needs: Vec<String>,
    below: f32,
    max_minutes: u64,
}

/// Misst die Bewohner alle [`SAMPLE_MINUTES`].
pub(crate) struct NeedsLog {
    critical: Vec<Critical>,
    /// Minuten am Stück unter der Schwelle je Erwartung, Agent und Bedürfnis: Mehrere
    /// Erwartungen zum selben Bedürfnis (z. B. verschiedene Schwellen) zählen unabhängig.
    streaks: BTreeMap<(usize, AgentId, String), u64>,
    /// Niedrigster Wert des laufenden Tages je Bedürfnis.
    min: BTreeMap<String, f32>,
    /// Wessen Task am laufenden Tag überfällig war.
    stuck: BTreeSet<AgentId>,
}

impl NeedsLog {
    pub(crate) fn new(expectations: &[Expectation]) -> Self {
        let critical = expectations.iter().filter_map(|e| match e {
            Expectation::CriticalNeeds {
                needs,
                below,
                max_minutes,
            } => Some(Critical {
                needs: needs.clone(),
                below: *below,
                max_minutes: u64::from(*max_minutes),
            }),
            _ => None,
        });
        Self {
            critical: critical.collect(),
            streaks: BTreeMap::new(),
            min: BTreeMap::new(),
            stuck: BTreeSet::new(),
        }
    }

    /// Misst am Ende eines Abschnitts; er zählt zum Tag davor.
    pub(crate) fn sample(
        &mut self,
        ctx: &RunContext,
        sim: &SimWorld,
        violations: &mut Vec<Violation>,
    ) {
        let now = sim.now();
        let world = sim.world();
        for (&id, &entity) in &world.resource::<AgentIndex>().0 {
            if !ctx.residents.contains_key(&id) {
                continue;
            }
            let task = world.get::<CurrentTask>(entity);
            if task.is_some_and(|task| task.expected_end < now) {
                self.stuck.insert(id);
            }
            let Some(needs) = sim.needs_now(entity) else {
                continue;
            };
            for (need, &value) in &needs.values {
                let min = self.min.entry(need.clone()).or_insert(value);
                *min = min.min(value);
            }
            for (rule, critical) in self.critical.iter().enumerate() {
                let (below, max) = (critical.below, critical.max_minutes);
                for need in &critical.needs {
                    let Some(&value) = needs.values.get(need) else {
                        continue;
                    };
                    let streak = self.streaks.entry((rule, id, need.clone())).or_insert(0);
                    if value >= below {
                        *streak = 0;
                        continue;
                    }
                    *streak += SAMPLE_MINUTES;
                    // Genau einmal je Strähne melden.
                    if *streak > max && *streak - SAMPLE_MINUTES <= max {
                        let doing =
                            task.map_or("untätig", |t| t.interaction_id().unwrap_or(&t.task_id));
                        let block = world
                            .get::<DayPlans>(entity)
                            .and_then(|p| p.block_at(now))
                            .map_or("-", |b| b.kind.as_str());
                        violations.push(Violation {
                            day: SimTime::from_ticks(now.ticks() - 1).day() + 1,
                            at: now,
                            agent: Some(ctx.label(id)),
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
    }

    /// Niedrigster Wert je Bedürfnis und Zahl der steckenden Agenten am Tag, der endet.
    pub(crate) fn day_end(&mut self) -> (BTreeMap<String, f32>, u32) {
        let stuck = std::mem::take(&mut self.stuck);
        (std::mem::take(&mut self.min), stuck.len() as u32)
    }
}
