//! Was die Ansicht über den Spieler liest: Zugang, laufende Tätigkeit, Kasse,
//! Bedürfnisse, Getragenes, Postfach, Mängel und Miete. Alles nur lesend und ohne
//! Einfluss auf den Hash. Ohne Spieler gibt es nichts, nur das Postfach bleibt nach
//! einer Räumung lesbar.

use super::mailbox::{Mailbox, Message};
use super::{PlayerActivity, interact, lives_at, shop};
use crate::ai::agent_access;
use crate::components::Needs;
use crate::economy::{AccountId, Ledger};
use crate::execution::{CurrentTask, TaskPhase};
use crate::goods::{ItemStatus, Items};
use crate::maintenance::Defects;
use crate::objects::ActiveInteraction;
use crate::queues::Queues;
use crate::rent::{self, Charge, DunningStage};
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

/// Offener Mangel in seiner Wohnung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerDefect {
    pub object: ObjectId,
    /// Objekttyp.
    pub type_id: String,
    pub since: SimTime,
    /// `None`, solange ihn niemand gemeldet hat.
    pub reported_at: Option<SimTime>,
    /// Bis wann der Vermieter den Handwerker beauftragt. Nach einer Meldung heißt
    /// `None`: nie.
    pub deadline: Option<SimTime>,
}

/// Stand seines laufenden Mietvertrags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRent {
    /// Nächste Fälligkeit mit dem voraussichtlichen Betrag ([`Charge::total`]). Er
    /// kann noch steigen, wenn ein gemeldeter Mangel bis dahin behoben wird. `None`,
    /// wenn die Räumung vorher oder zugleich kommt.
    pub next: Option<Charge>,
    pub arrears: Money,
    pub dunning: DunningStage,
    /// Räumungstermin nach einer Kündigung.
    pub eviction_at: Option<SimTime>,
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

    /// Nachrichten im Postfach, älteste zuerst, auch nach einer Räumung.
    pub fn player_messages(
        &self,
    ) -> impl DoubleEndedIterator<Item = &Message> + ExactSizeIterator + '_ {
        self.world().resource::<Mailbox>().messages.iter()
    }

    /// Zahl der ungelesenen Nachrichten.
    pub fn player_unread(&self) -> usize {
        self.player_messages().filter(|m| !m.read).count()
    }

    /// Offene Mängel in seiner Wohnung, der älteste zuerst.
    pub fn player_defects(&self) -> Vec<PlayerDefect> {
        let world = self.world();
        let open = world.resource::<Defects>().open.values();
        open.filter(|d| lives_at(world, d.place))
            .map(|d| PlayerDefect {
                object: d.object,
                type_id: d.type_id.clone(),
                since: d.failed_at,
                reported_at: d.report.as_ref().map(|r| r.reported_at),
                deadline: d.report.as_ref().and_then(|r| r.deadline),
            })
            .collect()
    }

    /// Sein Mietvertrag; `None` ohne Spieler oder ohne Vertrag (Haus der Stadt).
    pub fn player_rent(&self) -> Option<PlayerRent> {
        let contract = self.contracts().of_tenant(self.player_household()?)?;
        Some(PlayerRent {
            next: rent::next_charge(self.world(), contract, self.now()),
            arrears: contract.arrears,
            dunning: contract.dunning,
            eviction_at: contract.status.moves_out_at(),
        })
    }
}

#[cfg(test)]
mod tests;
