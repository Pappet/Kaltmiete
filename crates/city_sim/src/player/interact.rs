//! Wahl, Abbruch und Mängelmeldung des Spielers (Notiz 0050).
//!
//! Eine gewählte Interaktion läuft als Task mit einem Schritt über denselben Weg
//! wie bei Bewohnern (`execution::begin_task`), nur im Modus `PlayerAuto`.
//! Belegung, Warten auf Mitakteure, Kompensationen und Abbruch kommen von dort.
//! Hier steht nur, was der Spieler zusätzlich braucht: Er muss im Raum des Objekts
//! stehen, und er bekommt auf jede Wahl eine Antwort.

use super::{PlayerActivity, by_hand, lives_at, place_of, shop};
use crate::ai::{PlaceIndex, agent_access, agent_is_staff_at};
use crate::components::{Agent, PlayerControlled};
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, TaskChoice, TaskEventKind, TaskPhase, abort_task,
    begin_task, reschedule_interaction_end,
};
use crate::goods::{GoodsCatalog, Items, ReturnCause};
use crate::intents::{PlayerCommand, SimInputs};
use crate::joint::Joints;
use crate::maintenance::{Defects, file_report, home_unit};
use crate::objects::{
    ActiveInteraction, InteractionContext, InteractionError, InteractionSchedule, ObjectCatalog,
    ObjectIndex, SmartObject, check_start,
};
use crate::queues::Queues;
use crate::scheduler::AgentIndex;
use crate::tasks::{ActorSide, Binding, OBJECT_BINDING, StepTarget, actor_slot};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, ExecutionMode, Interaction, SlotBinding};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, SimTime};
use std::collections::{BTreeMap, VecDeque};
use thiserror::Error;

/// Höchstzahl gepufferter [`PlayerEvent`]s; ältere fallen heraus.
const EVENT_CAPACITY: usize = 256;

/// Was aus einer Wahl des Spielers wurde. Jede Wahl bekommt genau eine erste
/// Antwort; eine begonnene endet mit `Finished` oder `Aborted`, außer der Spieler
/// wird entfernt (`SimWorld::despawn_agent`) oder der Autopilot übernimmt sie. Schaltet
/// der Spieler ihn aus, hört er umgekehrt auch, wie dessen letzter Schritt endet. Dazu
/// die Antwort auf eine Mängelmeldung.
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
    /// In der Schlange, vor ihm stehen `ahead`. Danach folgt `Started` oder
    /// `Aborted`.
    Queued {
        ahead: u16,
    },
    /// Unbezahlte Ware ging zurück in ihre Auslage. Bei einem Abbruch nennt
    /// `PlayerEvent::object`, was abbrach (auch die Schlange). Kommt sie für sich,
    /// nennt es die Auslage, und `PlayerEvent::interaction` ist leer.
    GoodsReturned {
        good: String,
        qty: u32,
        reason: AbortReason,
    },
    /// Der Mangel an `PlayerEvent::object` ist gemeldet; `PlayerEvent::interaction` ist
    /// leer. Der Vermieter beauftragt den Handwerker, sobald `deadline` abgelaufen
    /// ist; `None` heißt nie.
    DefectReported {
        deadline: Option<SimTime>,
    },
    /// Nicht gemeldet, mit Grund; `PlayerEvent::interaction` ist leer.
    ReportRejected(ReportError),
}

/// Warum eine Mängelmeldung nicht zählt.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ReportError {
    #[error("dort ist nichts kaputt")]
    NoDefect,
    #[error("nicht in der eigenen Wohnung")]
    NotYourHome,
    #[error("schon gemeldet")]
    AlreadyReported,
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
    pub(super) fn push(&mut self, event: PlayerEvent) {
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
    /// Was sie kostet: beim Nehmen der Preis des Stücks, an der Kasse der aller
    /// getragenen Ware des Betriebs.
    pub price: Money,
    /// Kürzeste und längste Dauer in Ticks, ohne Warten.
    pub ticks: (u64, u64),
    /// Nur für Personal, und er ist hier keins. Die Ansicht blendet sie aus.
    pub staff_only: bool,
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
    /// Dieselbe Prüfung wie beim Start. Ausgelassen ist, was nur für ihn da ist, um
    /// Übriges zu verbrauchen, solange er nichts davon hat ([`nothing_left`]). Leer ohne
    /// Spieler aus
    /// [`SimWorld::spawn_player`] oder ohne Objekt.
    pub fn player_options(&self, object: ObjectId) -> Vec<PlayerOption> {
        let world = self.world();
        let index = &world.resource::<AgentIndex>().0;
        let Some(&player) = self.player().and_then(|id| index.get(&id)) else {
            return Vec::new();
        };
        let catalog = world.resource::<ObjectCatalog>();
        let object_index = &world.resource::<ObjectIndex>().0;
        let found = object_index
            .get(&object)
            .and_then(|&e| world.get::<SmartObject>(e))
            .and_then(|o| Some((catalog.objects.get(&o.type_id)?, o.place)));
        let Some((object_type, place)) = found else {
            return Vec::new();
        };
        let is_staff = agent_is_staff_at(world, player, place);
        // Derselbe Akteur wie beim Start (`objects::prepare_start`).
        let staff_only = |i| {
            let slot = actor_slot(object_type, i, ActorSide::Auto { is_staff });
            !is_staff && slot.is_some_and(|s| s.binding == SlotBinding::Staff)
        };
        object_type
            .interactions
            .iter()
            .filter_map(|id| catalog.interactions.get(id))
            .filter(|i| i.modes.contains(&ExecutionMode::PlayerAuto))
            .filter(|i| !nothing_left(world, player, i))
            .map(|i| PlayerOption {
                interaction: i.id.clone(),
                price: shop::price(world, player, object, i),
                ticks: {
                    let extra = shop::extra_ticks(world, player, object, i);
                    (
                        i.duration.min_ticks() + extra,
                        i.duration.max_ticks() + extra,
                    )
                },
                staff_only: staff_only(i),
                blocked: check(world, player, object, &i.id).err(),
            })
            .collect()
    }
}

/// Verbraucht `interaction` etwas, das der Spieler nicht trägt, und gibt es sie nur für ihn?
/// Das ist `drink.finish`: Getränke kommen nur über den Autopilot in seine Tasche
/// (Notiz 0058), sonst stünde es immer gesperrt am Kühlschrank.
fn nothing_left(world: &World, player: Entity, interaction: &Interaction) -> bool {
    if interaction.modes.contains(&ExecutionMode::Npc) {
        return false;
    }
    let goods = &world.resource::<GoodsCatalog>().goods;
    let carries = |tag: &String| {
        let agent = world.get::<Agent>(player);
        let mut items =
            (agent.into_iter()).flat_map(|a| world.resource::<Items>().carried_by(a.id));
        items.any(|(_, i)| goods.get(&i.good).is_some_and(|g| g.tags.contains(tag)))
    };
    let mut effects = interaction.effects.iter();
    effects.any(|e| matches!(e, Effect::ConsumeTag(tag) if !carries(tag)))
}

/// Ausführungsmodus eines Agenten ohne aktive Eingaben.
pub(crate) fn auto_mode(world: &World, entity: Entity) -> ExecutionMode {
    if by_hand(world, entity) {
        ExecutionMode::PlayerAuto
    } else {
        ExecutionMode::Npc
    }
}

/// [`auto_mode`] nach ID.
pub(crate) fn auto_mode_of(world: &World, agent: AgentId) -> ExecutionMode {
    let index = &world.resource::<AgentIndex>().0;
    index
        .get(&agent)
        .map_or(ExecutionMode::Npc, |&e| auto_mode(world, e))
}

/// Ist das der Spieler-Agent?
pub(crate) fn is_player(world: &World, entity: Entity) -> bool {
    world.get::<PlayerControlled>(entity).is_some()
}

/// Darf der Spieler `interaction` an `object` jetzt beginnen? Liefert den Task.
/// Wo eine Schlange davor steht, ist das der Task mit dem Anstehen.
fn check(
    world: &World,
    player: Entity,
    object: ObjectId,
    interaction: &str,
) -> Result<TaskChoice, InteractionError> {
    let busy = || {
        let id = world.get::<Agent>(player).map(|a| a.id);
        id.map_or(InteractionError::AgentNotFound, InteractionError::AgentBusy)
    };
    // Im Autopilot wählt er nicht selbst. Eine Wahl schaltet ihn aus, hier kommt sie
    // nur an, wenn im selben Tick wieder eingeschaltet wurde.
    if !by_hand(world, player) {
        return Err(busy());
    }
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
    // Auch in der Schlange ist er beschäftigt.
    if world.get::<CurrentTask>(player).is_some() {
        return Err(busy());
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
    let started = check_start(world, player, object_entity, interaction, ctx);
    if let Some(queued) = shop::queued_task(world, player, (object, place), interaction, &started)?
    {
        return Ok(queued);
    }
    let target = StepTarget {
        object_id: object,
        object_entity,
        interaction_id: interaction.to_owned(),
        slot: started?,
        item: None,
    };
    Ok(TaskChoice {
        task_id: interaction.to_owned(),
        bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Object(object))]),
        first_target: Some(target),
    })
}

/// Der Spieler ist am Zug: Wer den Raum verlassen hat, bricht ab, danach folgen
/// Wahl, Abbruch und Meldungen in der Reihenfolge des Eingangs. Im Autopilot bleiben
/// davon nur Meldungen und die Absage an eine Wahl.
///
/// Läuft nach `advance_interactions` und vor `settle_queues`. Ohne Spieler
/// passiert nichts, und die Eingaben bleiben liegen.
pub(crate) fn act(world: &mut World) {
    let mut query = world.query_filtered::<(Entity, &Agent), With<PlayerControlled>>();
    let Some((player, id)) = query.iter(world).next().map(|(e, a)| (e, a.id)) else {
        return;
    };
    let by_hand = by_hand(world, player);
    let task = world.get::<CurrentTask>(player).filter(|_| by_hand);
    let left = task.is_some_and(|task| place_of(world, player) != Some(task.place));
    if left {
        abort(world, id, player, AbortReason::PlayerAborted);
    }
    let commands = std::mem::take(&mut world.resource_mut::<SimInputs>().pending_choices);
    let now = world.resource::<Clock>().now;
    if !commands.is_empty()
        && let Some(mut activity) = world.get_mut::<PlayerActivity>(player)
    {
        activity.last = now;
    }
    for command in commands {
        match command {
            PlayerCommand::Abort | PlayerCommand::Complete { .. } if !by_hand => {}
            PlayerCommand::Abort => {
                abort(world, id, player, AbortReason::PlayerAborted);
                // Auch ohne laufenden Task: Was er trägt, geht zurück.
                shop::return_goods(world, id, AbortReason::PlayerAborted);
            }
            PlayerCommand::Complete { quality, elapsed } => {
                complete(world, id, player, quality, elapsed);
            }
            PlayerCommand::Choose {
                object,
                interaction,
            } => choose(world, id, player, object, interaction),
            PlayerCommand::ReportDefect { object } => report(world, id, player, object),
        }
    }
    if by_hand {
        shop::enforce(world, id, player);
    }
}

pub(super) fn abort(world: &mut World, id: AgentId, player: Entity, reason: AbortReason) {
    if let Some(task) = world.get::<CurrentTask>(player).cloned() {
        abort_task(world, id, player, &task, reason);
    }
}

/// Der Spieler ist mit einer aktiv ausgeführten Interaktion fertig: Sie endet nach
/// `elapsed` Ticks in den Dauergrenzen des Vertrags, frühestens im nächsten Tick,
/// mit Qualität `quality` in Promille. Mit Mitakteuren endet sie höchstens früher
/// als vorgesehen, denn deren Grenzen (Feierabend) gelten weiter. Ohne laufende
/// Interaktion, die `PlayerActive` erlaubt, passiert nichts.
fn complete(world: &mut World, id: AgentId, player: Entity, quality: u16, elapsed: u64) {
    let now = world.resource::<Clock>().now;
    let Some(active) = world.get::<ActiveInteraction>(player).cloned() else {
        return;
    };
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let Some(range) = interactions
        .get(&active.interaction_id)
        .filter(|i| i.modes.contains(&ExecutionMode::PlayerActive))
        .map(|i| (i.duration.min_ticks(), i.duration.max_ticks()))
    else {
        return;
    };
    let mut ends_at = (active.started_at + elapsed.clamp(range.0, range.1)).max(now + 1);
    let joint = world
        .resource::<Joints>()
        .of_agent(id)
        .map(|(key, joint)| (key.clone(), joint.agents()));
    let members = match joint {
        Some((key, members)) => {
            ends_at = ends_at.min(active.ends_at);
            world.resource_mut::<Joints>().set_ends_at(&key, ends_at);
            members
        }
        None => vec![id],
    };
    for member in members {
        let Some(&entity) = world.resource::<AgentIndex>().0.get(&member) else {
            continue;
        };
        if let Some(mut active) = world.get_mut::<ActiveInteraction>(entity) {
            active.ends_at = ends_at;
            if member == id {
                active.quality = Some(quality);
            }
        }
        world
            .resource_mut::<InteractionSchedule>()
            .record(member, ends_at);
        reschedule_interaction_end(world, member, entity, ends_at);
    }
}

fn choose(world: &mut World, id: AgentId, player: Entity, object: ObjectId, interaction: String) {
    let rejected = match check(world, player, object, &interaction) {
        Err(error) => error,
        Ok(choice) => {
            let access = agent_access(world, player);
            match begin_task(world, id, player, choice, &access) {
                // Die Antwort kam mit dem Task-Ereignis (`note_task_event`).
                BeginOutcome::Interacting { .. }
                | BeginOutcome::AwaitingPartners { .. }
                | BeginOutcome::Queued { .. } => return,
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

/// Meldet den Mangel an `object` dem Vermieter, von wo auch immer der Spieler gerade
/// ist, und antwortet ihm. Was er gerade tut, läuft weiter.
fn report(world: &mut World, id: AgentId, player: Entity, object: ObjectId) {
    let now = world.resource::<Clock>().now;
    let kind = match file(world, id, player, object, now) {
        Ok(deadline) => PlayerEventKind::DefectReported { deadline },
        Err(error) => PlayerEventKind::ReportRejected(error),
    };
    world.resource_mut::<PlayerEvents>().push(PlayerEvent {
        at: now,
        object,
        interaction: String::new(),
        kind,
    });
}

/// Prüft und meldet; liefert die Frist des Vermieters.
fn file(
    world: &mut World,
    id: AgentId,
    player: Entity,
    object: ObjectId,
    now: SimTime,
) -> Result<Option<SimTime>, ReportError> {
    let defects = world.resource::<Defects>();
    let defect = defects.open_at(object).ok_or(ReportError::NoDefect)?;
    let (defect_id, place, reported) = (defect.id, defect.place, defect.report.is_some());
    if !lives_at(world, place) {
        return Err(ReportError::NotYourHome);
    }
    if reported {
        return Err(ReportError::AlreadyReported);
    }
    let household = home_unit(world, player).map(|(household, _)| household);
    file_report(world, defect_id, id, household, now);
    let filed = world.resource::<Defects>().open_at(object);
    Ok(filed
        .and_then(|d| d.report.as_ref())
        .and_then(|r| r.deadline))
}

/// Objekt und Interaktion, um die es im laufenden Schritt geht. In der Schlange: sie
/// selbst und was sie bedient.
pub(super) fn task_object(world: &World, task: &CurrentTask) -> Option<(ObjectId, String)> {
    match (&task.target, &task.phase) {
        (Some(target), _) => Some((target.object_id, target.interaction_id.clone())),
        (None, TaskPhase::Queued { queue, .. }) => {
            let serves = world.resource::<Queues>().serves(*queue);
            Some((*queue, serves.unwrap_or(&task.task_id).to_owned()))
        }
        (None, _) => None,
    }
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
        TaskEventKind::QueueJoined { position, .. } => PlayerEventKind::Queued { ahead: *position },
        TaskEventKind::GoodsReturned {
            good,
            qty,
            cause: ReturnCause::Aborted(reason),
            ..
        } => PlayerEventKind::GoodsReturned {
            good: good.clone(),
            qty: *qty,
            reason: *reason,
        },
        _ => return,
    };
    let index = &world.resource::<AgentIndex>().0;
    let controlled = index.get(&agent).is_some_and(|&e| by_hand(world, e));
    if !controlled {
        return;
    }
    let Some((object, interaction)) = task_object(world, task) else {
        return;
    };
    let event = PlayerEvent {
        at: world.resource::<Clock>().now,
        object,
        interaction,
        kind,
    };
    world.resource_mut::<PlayerEvents>().push(event);
}

#[cfg(test)]
mod tests;
