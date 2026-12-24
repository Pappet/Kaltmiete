//! Wahl und Abbruch des Spielers (Notiz 0050).
//!
//! Eine gewählte Interaktion läuft als Task mit einem Schritt über denselben Weg
//! wie bei Bewohnern (`execution::begin_task`), nur im Modus `PlayerAuto`.
//! Belegung, Warten auf Mitakteure, Kompensationen und Abbruch kommen von dort.
//! Hier steht nur, was der Spieler zusätzlich braucht: Er muss im Raum des Objekts
//! stehen, und er bekommt auf jede Wahl eine Antwort.

use super::place_of;
use crate::ai::{PlaceIndex, agent_access, agent_is_staff_at};
use crate::components::{Agent, PlayerControlled};
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, TaskChoice, TaskEventKind, abort_task, begin_task,
};
use crate::intents::{PlayerCommand, SimInputs};
use crate::objects::{
    InteractionContext, InteractionError, ObjectCatalog, ObjectIndex, SmartObject, check_start,
};
use crate::scheduler::AgentIndex;
use crate::tasks::{Binding, OBJECT_BINDING, StepTarget};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, ExecutionMode};
use city_core::{AgentId, ObjectId, SimTime};
use std::collections::{BTreeMap, VecDeque};

/// Höchstzahl gepufferter [`PlayerEvent`]s; ältere fallen heraus.
const EVENT_CAPACITY: usize = 256;

/// Was aus einer Wahl des Spielers wurde. Jede Wahl bekommt genau eine erste
/// Antwort; eine begonnene endet mit `Finished` oder `Aborted`, außer der Spieler
/// wird entfernt (`SimWorld::despawn_agent`).
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEventKind {
    /// Die Interaktion läuft bis `ends_at`.
    Started {
        ends_at: SimTime,
    },
    /// Am Slot, die übrigen Akteure fehlen noch. Danach folgt `Started` oder
    /// `Aborted`, spätestens bei `until`.
    AwaitingPartners {
        until: SimTime,
    },
    /// Nicht begonnen, mit Grund.
    Rejected(InteractionError),
    Finished,
    Aborted(AbortReason),
}

/// Antwort an den Spieler (Anzeige, Protokoll).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerEvent {
    pub at: SimTime,
    pub object: ObjectId,
    pub interaction: String,
    pub kind: PlayerEventKind,
}

/// Ringpuffer der Antworten. Wie `TaskEvents` weder im Hash noch im
/// Speicherstand. Abnehmer leeren ihn mit [`SimWorld::drain_player_events`].
#[derive(Resource, Debug, Default)]
pub struct PlayerEvents(VecDeque<PlayerEvent>);

impl PlayerEvents {
    fn push(&mut self, event: PlayerEvent) {
        if self.0.len() == EVENT_CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back(event);
    }
}

/// Interaktion eines Objekts aus Sicht des Spielers.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerOption {
    pub interaction: String,
    /// Warum sie gerade nicht geht; `None`, wenn sie geht.
    pub blocked: Option<InteractionError>,
}

impl SimWorld {
    /// Entnimmt alle Antworten seit dem letzten Aufruf. Ändert den
    /// Zustands-Hash nicht.
    pub fn drain_player_events(&mut self) -> Vec<PlayerEvent> {
        let mut events = self.world_mut().resource_mut::<PlayerEvents>();
        events.0.drain(..).collect()
    }

    /// Alle Interaktionen von `object`, die es für den Spieler gibt, in der
    /// Reihenfolge des Objekttyps, je mit dem Grund, falls sie gerade nicht geht.
    /// Dieselbe Prüfung wie beim Start. Leer ohne Spieler aus
    /// [`SimWorld::spawn_player`] oder ohne Objekt.
    pub fn player_options(&self, object: ObjectId) -> Vec<PlayerOption> {
        let world = self.world();
        let index = &world.resource::<AgentIndex>().0;
        let Some(&player) = self.player().and_then(|id| index.get(&id)) else {
            return Vec::new();
        };
        let catalog = world.resource::<ObjectCatalog>();
        let object_type = world
            .resource::<ObjectIndex>()
            .0
            .get(&object)
            .and_then(|&e| world.get::<SmartObject>(e))
            .and_then(|o| catalog.objects.get(&o.type_id));
        let Some(object_type) = object_type else {
            return Vec::new();
        };
        object_type
            .interactions
            .iter()
            .filter(|id| {
                catalog
                    .interactions
                    .get(*id)
                    .is_some_and(|i| i.modes.contains(&ExecutionMode::PlayerAuto))
            })
            .map(|id| PlayerOption {
                interaction: id.clone(),
                blocked: check(world, player, object, id).err(),
            })
            .collect()
    }
}

/// Ausführungsmodus eines Agenten ohne aktive Eingaben.
pub(crate) fn auto_mode(world: &World, entity: Entity) -> ExecutionMode {
    if world.get::<PlayerControlled>(entity).is_some() {
        ExecutionMode::PlayerAuto
    } else {
        ExecutionMode::Npc
    }
}

/// Darf der Spieler `interaction` an `object` jetzt beginnen? Liefert das Ziel.
fn check(
    world: &World,
    player: Entity,
    object: ObjectId,
    interaction: &str,
) -> Result<StepTarget, InteractionError> {
    let index = &world.resource::<ObjectIndex>().0;
    let &object_entity = index.get(&object).ok_or(InteractionError::ObjectNotFound)?;
    let place = world
        .get::<SmartObject>(object_entity)
        .ok_or(InteractionError::ObjectNotFound)?
        .place;
    // Die Simulation schickt den Spieler nirgends hin.
    if place_of(world, player) != Some(place) {
        return Err(InteractionError::OutOfReach);
    }
    // Neues beginnen, wie in der Aktionswahl der Bewohner (`ai::score_agent`).
    let access = AccessContext {
        time: Some(world.resource::<Clock>().now),
        purpose: AccessPurpose::Activity,
        ..agent_access(world, player)
    };
    let ctx = InteractionContext {
        mode: ExecutionMode::PlayerAuto,
        ..InteractionContext::npc(
            world.resource::<PlaceIndex>().can_enter(place, &access),
            agent_is_staff_at(world, player, place),
        )
    };
    let slot = check_start(world, player, object_entity, interaction, ctx)?;
    Ok(StepTarget {
        object_id: object,
        object_entity,
        interaction_id: interaction.to_owned(),
        slot,
        item: None,
    })
}

/// Der Spieler ist am Zug: Wer den Raum verlassen hat, bricht ab, danach folgen
/// Wahl und Abbruch in der Reihenfolge des Eingangs.
///
/// Läuft nach `advance_interactions` und vor `settle_queues`. Ohne Spieler
/// passiert nichts, und die Eingaben bleiben liegen.
pub(crate) fn act(world: &mut World) {
    let mut query = world.query_filtered::<(Entity, &Agent), With<PlayerControlled>>();
    let Some((player, id)) = query.iter(world).next().map(|(e, a)| (e, a.id)) else {
        return;
    };
    let left = world
        .get::<CurrentTask>(player)
        .is_some_and(|task| place_of(world, player) != Some(task.place));
    if left {
        abort(world, id, player);
    }
    if world.resource::<SimInputs>().pending_choices.is_empty() {
        return;
    }
    let commands = std::mem::take(&mut world.resource_mut::<SimInputs>().pending_choices);
    for command in commands {
        match command {
            PlayerCommand::Abort => abort(world, id, player),
            PlayerCommand::Choose {
                object,
                interaction,
            } => choose(world, id, player, object, interaction),
        }
    }
}

fn abort(world: &mut World, id: AgentId, player: Entity) {
    if let Some(task) = world.get::<CurrentTask>(player).cloned() {
        abort_task(world, id, player, &task, AbortReason::PlayerAborted);
    }
}

fn choose(world: &mut World, id: AgentId, player: Entity, object: ObjectId, interaction: String) {
    let rejected = match check(world, player, object, &interaction) {
        Err(error) => error,
        Ok(target) => {
            let choice = TaskChoice {
                task_id: interaction.clone(),
                bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Object(object))]),
                first_target: Some(target),
            };
            let access = agent_access(world, player);
            match begin_task(world, id, player, choice, &access) {
                // Die Antwort kam mit dem Task-Ereignis (`note_task_event`).
                BeginOutcome::Interacting { .. } | BeginOutcome::AwaitingPartners { .. } => return,
                _ => {
                    debug_assert!(false, "`{interaction}` nach bestandener Prüfung abgelehnt");
                    InteractionError::ObjectNotFound
                }
            }
        }
    };
    let at = world.resource::<Clock>().now;
    world.resource_mut::<PlayerEvents>().push(PlayerEvent {
        at,
        object,
        interaction,
        kind: PlayerEventKind::Rejected(rejected),
    });
}

/// Übersetzt die Task-Ereignisse des Spielers in Antworten, auch die, die ein
/// Mitakteur oder eine Frist auslöst.
pub(crate) fn note_task_event(
    world: &mut World,
    agent: AgentId,
    task: &CurrentTask,
    kind: &TaskEventKind,
) {
    let kind = match kind {
        TaskEventKind::Arrived { ends_at } => PlayerEventKind::Started { ends_at: *ends_at },
        TaskEventKind::AwaitingPartners { until } => {
            PlayerEventKind::AwaitingPartners { until: *until }
        }
        TaskEventKind::Finished => PlayerEventKind::Finished,
        TaskEventKind::Aborted(reason) => PlayerEventKind::Aborted(*reason),
        _ => return,
    };
    let is_player = world
        .resource::<AgentIndex>()
        .0
        .get(&agent)
        .is_some_and(|&e| world.get::<PlayerControlled>(e).is_some());
    let Some(target) = task.target.as_ref().filter(|_| is_player) else {
        return;
    };
    let event = PlayerEvent {
        at: world.resource::<Clock>().now,
        object: target.object_id,
        interaction: target.interaction_id.clone(),
        kind,
    };
    world.resource_mut::<PlayerEvents>().push(event);
}

#[cfg(test)]
mod tests;
