//! Was die Ansicht über den Spieler liest: Zugang, laufende Tätigkeit, Kasse,
//! Bedürfnisse und Getragenes. Alles nur lesend und ohne Einfluss auf den Hash;
//! ohne Spieler gibt es nichts.

use super::{PlayerActivity, interact, shop};
use crate::ai::agent_access;
use crate::components::Needs;
use crate::economy::{AccountId, Ledger};
use crate::execution::{CurrentTask, TaskPhase};
use crate::goods::{ItemStatus, Items};
use crate::objects::ActiveInteraction;
use crate::queues::Queues;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use bevy_ecs::entity::Entity;
use city_content::AccessContext;
use city_core::{Money, ObjectId, SimTime};

/// Was der Spieler gerade tut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerTask {
    /// Objekt der Interaktion; beim Anstehen das der Schlange.
    pub object: ObjectId,
    /// Interaktion; beim Anstehen die, für die er ansteht.
    pub interaction: String,
    pub phase: PlayerPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerPhase {
    Running {
        started_at: SimTime,
        ends_at: SimTime,
    },
    /// Am Slot, die übrigen Akteure fehlen noch. Spätestens bei `until` bricht es ab.
    AwaitingPartners { until: SimTime },
    /// In der Schlange stehen `ahead` vor ihm. Tut er nichts, verliert er den Platz
    /// bei `idle_at`.
    Queued { ahead: usize, idle_at: SimTime },
}

/// Ware, die er bei sich trägt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carried {
    /// Warentyp aus `goods.ron`.
    pub good: String,
    pub qty: u32,
    pub unpaid: bool,
}

impl SimWorld {
    fn player_entity(&self) -> Option<Entity> {
        let id = self.player()?;
        self.world().resource::<AgentIndex>().0.get(&id).copied()
    }

    /// Zugang des Spielers zur jetzigen Zeit, wie für jeden Bewohner. Ohne Spieler
    /// gilt [`crate::access::visitor_access`].
    pub fn player_access(&self) -> Option<AccessContext> {
        let world = self.world();
        Some(AccessContext {
            time: Some(world.resource::<Clock>().now),
            ..agent_access(world, self.player_entity()?)
        })
    }

    /// Laufende Tätigkeit des Spielers, `None`, wenn er nichts tut.
    pub fn player_task(&self) -> Option<PlayerTask> {
        let world = self.world();
        let player = self.player_entity()?;
        let task = world.get::<CurrentTask>(player)?;
        let (object, interaction) = interact::task_object(world, task)?;
        let phase = match &task.phase {
            // Die Kasse hat mehrere Schritte: Es zählt der laufende, nicht der Task.
            TaskPhase::Interacting { ends_at } => {
                let active = world.get::<ActiveInteraction>(player);
                PlayerPhase::Running {
                    started_at: active.map_or(task.started_at, |a| a.started_at),
                    ends_at: active.map_or(*ends_at, |a| a.ends_at),
                }
            }
            TaskPhase::Queued { .. } => PlayerPhase::Queued {
                ahead: world.resource::<Queues>().position(self.player()?)?,
                idle_at: world.get::<PlayerActivity>(player)?.last + shop::idle_ticks(),
            },
            TaskPhase::AwaitingPartners { until } | TaskPhase::Waiting { until } => {
                PlayerPhase::AwaitingPartners { until: *until }
            }
            // Die Simulation schickt ihn nirgends hin; ein Weg im selben Raum dauert
            // keinen Tick.
            TaskPhase::Travelling { .. } => PlayerPhase::AwaitingPartners {
                until: task.expected_end,
            },
        };
        Some(PlayerTask {
            object,
            interaction,
            phase,
        })
    }

    /// Stand seiner Haushaltskasse.
    pub fn player_funds(&self) -> Option<Money> {
        let account = AccountId::Household(self.player_household()?);
        self.world().resource::<Ledger>().balance(&account)
    }

    /// Bedürfnisse des Spielers jetzt.
    pub fn player_needs(&self) -> Option<Needs> {
        self.needs_now(self.player_entity()?)
    }

    /// Was der Spieler trägt, nach Posten.
    pub fn player_carried(&self) -> Vec<Carried> {
        let Some(id) = self.player() else {
            return Vec::new();
        };
        let items = self.world().resource::<Items>().carried_by(id);
        items
            .map(|(_, item)| Carried {
                good: item.good.clone(),
                qty: item.qty,
                unpaid: matches!(item.status, ItemStatus::Unpaid { .. }),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
