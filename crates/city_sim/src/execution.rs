//! Abstrakte Ausführung, Ebene 3 des NPC-Modells in LOD 2 (Umsetzungsplan M1,
//! Aufgabe 1.8; Projektplan „Ebene 3: Ausführung“, „Ebene A: Ortsgraph“).
//!
//! Ein gewählter Task ([`CurrentTask`]) läuft in zwei Phasen:
//!
//! 0. **Reservieren** des Slots vor dem Losgehen (`reservations`); bei Ankunft
//!    geht die Reservierung in die Belegung über.
//! 1. **Reisen** über den Ortsgraph, Kante für Kante. Jede Ankunft ist ein
//!    Ereignis (`next_wake`); erst dann wechselt [`Location`]. Die Ankunftszeit
//!    ist Abfahrt plus Summe der Kantenkosten, genau wie bei der Bewertung.
//!    Zugang (inklusive Sperren und Öffnungszeiten) wird beim Betreten jedes
//!    Orts zur Ankunftszeit geprüft. Ist der nächste Ort gesperrt, wird ab dem
//!    aktuellen Ort neu geroutet; gibt es keinen Weg mehr, bricht der Task mit
//!    „Ziel unerreichbar“ ab und der Agent wählt im Folgetick neu.
//! 2. **Interagieren** am Ziel über den Interaktionsvertrag
//!    (`objects::start_interaction_in_world`). Dauer aus dem `Range` des
//!    Vertrags (Zufall über `AgentRng`), Effekte über die Zeit bzw. bei
//!    Abschluss (`objects::advance_interactions`).
//!
//! [`TaskEvents`] protokolliert Beginn, Abschluss und Abbruch für Monitor und
//! Report; die Ereignisse gehen nicht in Hash und Speicherstand.

use crate::ai::{DecisionLog, DecisionTrigger, KnownPlaces, Location, PlaceIndex};
use crate::determinism::StateHasher;
use crate::objects::{InteractionContext, InteractionError, start_interaction_in_world};
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::{AgentIndex, DueAgents, SimLod, WakeQueue};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::AccessContext;
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use std::collections::{BTreeSet, VecDeque};

/// Höchstzahl gepufferter [`TaskEvent`]s; ältere fallen heraus.
pub const TASK_EVENT_CAPACITY: usize = 4096;

/// Phase des laufenden Tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskPhase {
    /// Unterwegs: `next` wird bei `leg_arrival` erreicht, danach folgen die
    /// Orte in `remaining` bis zum Ziel.
    Travelling {
        next: PlaceId,
        leg_arrival: SimTime,
        remaining: Vec<PlaceId>,
    },
    /// Am Ziel; die Interaktion endet bei `ends_at`.
    Interacting { ends_at: SimTime },
}

/// Gewählter Task eines Agenten. Gehört zum Zustand und geht in den Hash.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CurrentTask {
    pub object_id: ObjectId,
    pub object_entity: Entity,
    pub interaction_id: String,
    /// Slot der Interaktion; während der Reise reserviert.
    pub slot: String,
    /// Ort des Objekts.
    pub place: PlaceId,
    /// Schritt innerhalb des Tasks (in M1 immer 0: Ein-Schritt-Interaktionen).
    pub step: u16,
    pub phase: TaskPhase,
    pub started_at: SimTime,
    /// Erwartetes Ende: Ankunft während der Reise, danach Ende der Interaktion.
    pub expected_end: SimTime,
    /// Reisezeit bei Abfahrt (für die Erwartung „Task nicht zu lang“).
    pub planned_route_ticks: u64,
    pub is_staff: bool,
    /// Orte, die auf dieser Reise nicht betreten werden konnten. Sie bleiben
    /// für den Rest der Reise gemieden, damit Umwege nicht zwischen zwei
    /// geschlossenen Durchgangsorten hin und her pendeln.
    pub avoided: BTreeSet<PlaceId>,
}

impl CurrentTask {
    pub fn is_travelling(&self) -> bool {
        matches!(self.phase, TaskPhase::Travelling { .. })
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.object_id.raw()));
        h.write_str(&self.interaction_id);
        h.write_str(&self.slot);
        h.write_u64(u64::from(self.place.raw()));
        h.write_u64(u64::from(self.step));
        match &self.phase {
            TaskPhase::Travelling {
                next,
                leg_arrival,
                remaining,
            } => {
                h.write_u64(0);
                h.write_u64(u64::from(next.raw()));
                h.write_u64(leg_arrival.ticks());
                h.write_u64(remaining.len() as u64);
                for p in remaining {
                    h.write_u64(u64::from(p.raw()));
                }
            }
            TaskPhase::Interacting { ends_at } => {
                h.write_u64(1);
                h.write_u64(ends_at.ticks());
            }
        }
        h.write_u64(self.started_at.ticks());
        h.write_u64(self.expected_end.ticks());
        h.write_u64(self.planned_route_ticks);
        h.write_u64(u64::from(self.is_staff));
        h.write_u64(self.avoided.len() as u64);
        for p in &self.avoided {
            h.write_u64(u64::from(p.raw()));
        }
    }
}

/// Dynamisch gesperrte Orte (z. B. abgeschlossene Türen). Gehört zum Zustand.
/// Einen Intent zum Auf- und Abschließen gibt es noch nicht; bis dahin setzen
/// nur Tests Sperren.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceLocks(pub BTreeSet<PlaceId>);

impl PlaceLocks {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for p in &self.0 {
            h.write_u64(u64::from(p.raw()));
        }
    }
}

/// Grund eines Abbruchs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortReason {
    /// Kein Weg mehr zum Ziel (z. B. Tür verschlossen, Laden geschlossen).
    Unreachable,
    /// Der Slot war bei Ankunft belegt.
    SlotTaken,
    /// Der Interaktionsvertrag ist bei Ankunft nicht mehr erfüllt (z. B. `broken`).
    ContractFailed,
    /// Die Reservierung ist vor der Ankunft verfallen.
    ReservationExpired,
}

impl AbortReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            AbortReason::Unreachable => "Ziel unerreichbar",
            AbortReason::SlotTaken => "Slot belegt",
            AbortReason::ContractFailed => "Bedingung nicht erfüllt",
            AbortReason::ReservationExpired => "Reservierung verfallen",
        }
    }
}

/// Art eines [`TaskEvent`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskEventKind {
    /// Task gewählt und begonnen (Reise oder direkt Interaktion).
    Started {
        route_ticks: u64,
    },
    /// Ziel erreicht, Interaktion läuft bis `ends_at`.
    Arrived {
        ends_at: SimTime,
    },
    /// Interaktion abgeschlossen.
    Finished,
    Aborted(AbortReason),
}

/// Ereignis eines Tasks (Grundlage für Monitor und Report).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskEvent {
    pub at: SimTime,
    pub agent: AgentId,
    pub object_id: ObjectId,
    pub interaction_id: String,
    pub kind: TaskEventKind,
}

/// Ringpuffer der Task-Ereignisse. Debug-Daten: nicht im Hash, nicht im
/// Speicherstand. Abnehmer leeren ihn mit `SimWorld::drain_task_events`.
#[derive(Resource, Debug, Default)]
pub struct TaskEvents {
    events: VecDeque<TaskEvent>,
}

impl TaskEvents {
    pub fn push(&mut self, event: TaskEvent) {
        if self.events.len() == TASK_EVENT_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn iter(&self) -> impl Iterator<Item = &TaskEvent> {
        self.events.iter()
    }

    pub fn drain(&mut self) -> Vec<TaskEvent> {
        self.events.drain(..).collect()
    }
}

fn emit(world: &mut World, agent: AgentId, task: &CurrentTask, kind: TaskEventKind) {
    let at = world.resource::<Clock>().now;
    world.resource_mut::<TaskEvents>().push(TaskEvent {
        at,
        agent,
        object_id: task.object_id,
        interaction_id: task.interaction_id.clone(),
        kind,
    });
}

pub(crate) fn schedule_wake(world: &mut World, id: AgentId, entity: Entity, at: SimTime) {
    if let Some(mut lod) = world.get_mut::<SimLod>(entity) {
        lod.next_wake = at;
    }
    world.resource_mut::<WakeQueue>().schedule(id, at);
}

/// Die laufende Interaktion endet früher als geplant (Weckreiz nach einer
/// Ratenänderung, `objects::rewake_after_rate_change`): Task und Weckzeit
/// folgen dem neuen Ende.
pub(crate) fn reschedule_interaction_end(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    ends_at: SimTime,
) {
    if let Some(mut task) = world.get_mut::<CurrentTask>(entity)
        && matches!(task.phase, TaskPhase::Interacting { .. })
    {
        task.phase = TaskPhase::Interacting { ends_at };
        task.expected_end = ends_at;
    }
    let now = world.resource::<Clock>().now;
    schedule_wake(world, id, entity, (ends_at + 1).max(now + 1));
}

/// Was ein neuer Task braucht (aus dem gewählten Kandidaten).
pub(crate) struct TaskChoice {
    pub object_id: ObjectId,
    pub object_entity: Entity,
    pub interaction_id: String,
    /// Slot der Interaktion (erster Akteur).
    pub slot: String,
    pub place: PlaceId,
    pub is_staff: bool,
}

/// Ergebnis von [`begin_task`].
pub(crate) enum BeginOutcome {
    /// Interaktion läuft bis `ends_at` (Ziel im aktuellen Raum).
    Interacting { ends_at: SimTime },
    /// Unterwegs; erste Ankunft bei `leg_arrival`, Ziel bei `arrival`.
    Travelling {
        leg_arrival: SimTime,
        arrival: SimTime,
    },
    /// Slot belegt oder von einem anderen Agenten reserviert.
    SlotTaken,
    /// Kein Weg zum Ziel (sollte die Bewertung bereits ausgeschlossen haben).
    Unreachable,
}

/// Beginnt einen gewählten Task: im aktuellen Raum sofort die Interaktion,
/// sonst Reservierung des Slots und die erste Kante der Reise. Plant die
/// nächste Weckung.
pub(crate) fn begin_task(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    choice: TaskChoice,
    access: &AccessContext,
) -> BeginOutcome {
    let now = world.resource::<Clock>().now;
    let here = world.get::<Location>(entity).map(|l| l.place);
    if here == Some(choice.place) {
        return match start_at_target(world, entity, &choice) {
            Ok(ends_at) => {
                let task = CurrentTask {
                    object_id: choice.object_id,
                    object_entity: choice.object_entity,
                    interaction_id: choice.interaction_id,
                    slot: choice.slot,
                    place: choice.place,
                    step: 0,
                    phase: TaskPhase::Interacting { ends_at },
                    started_at: now,
                    expected_end: ends_at,
                    planned_route_ticks: 0,
                    is_staff: choice.is_staff,
                    avoided: BTreeSet::new(),
                };
                remember_place(world, entity, choice.place);
                emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                emit(world, id, &task, TaskEventKind::Arrived { ends_at });
                world.entity_mut(entity).insert(task);
                schedule_wake(world, id, entity, (ends_at + 1).max(now + 1));
                BeginOutcome::Interacting { ends_at }
            }
            Err(_) => {
                drop_task(world, id, entity);
                schedule_wake(world, id, entity, now + 1);
                BeginOutcome::SlotTaken
            }
        };
    }

    let places = world.resource::<PlaceIndex>();
    let route = here.and_then(|h| places.route(h, choice.place, access));
    let Some(route) = route else {
        drop_task(world, id, entity);
        schedule_wake(world, id, entity, now + 1);
        return BeginOutcome::Unreachable;
    };
    let Some((next, leg_ticks, remaining)) = first_leg(places, &route.places, access) else {
        drop_task(world, id, entity);
        schedule_wake(world, id, entity, now + 1);
        return BeginOutcome::Unreachable;
    };
    let leg_arrival = now + leg_ticks.max(1);
    let arrival = now + route.cost_ticks.max(1);
    let key = SlotKey::new(choice.object_id, choice.slot.clone());
    if world
        .resource_mut::<Reservations>()
        .reserve(id, key, arrival)
        .is_err()
    {
        drop_task(world, id, entity);
        schedule_wake(world, id, entity, now + 1);
        return BeginOutcome::SlotTaken;
    }
    let task = CurrentTask {
        object_id: choice.object_id,
        object_entity: choice.object_entity,
        interaction_id: choice.interaction_id,
        slot: choice.slot,
        place: choice.place,
        step: 0,
        phase: TaskPhase::Travelling {
            next,
            leg_arrival,
            remaining,
        },
        started_at: now,
        expected_end: arrival,
        planned_route_ticks: route.cost_ticks,
        is_staff: choice.is_staff,
        avoided: BTreeSet::new(),
    };
    emit(
        world,
        id,
        &task,
        TaskEventKind::Started {
            route_ticks: route.cost_ticks,
        },
    );
    world.entity_mut(entity).insert(task);
    schedule_wake(world, id, entity, leg_arrival);
    BeginOutcome::Travelling {
        leg_arrival,
        arrival,
    }
}

/// Erste Kante einer Route `[here, a, b, …, ziel]`: `(a, kosten, [b, …, ziel])`.
fn first_leg(
    places: &PlaceIndex,
    route: &[PlaceId],
    access: &AccessContext,
) -> Option<(PlaceId, u64, Vec<PlaceId>)> {
    let (&from, rest) = route.split_first()?;
    let (&next, remaining) = rest.split_first()?;
    let cost = places.leg_ticks(from, next, access)?;
    Some((next, cost, remaining.to_vec()))
}

/// Entfernt den Task und gibt die Reservierung frei (einziger Weg, auf dem ein
/// Task endet, damit keine Reservierung zurückbleibt).
pub(crate) fn drop_task(world: &mut World, id: AgentId, entity: Entity) {
    world.entity_mut(entity).remove::<CurrentTask>();
    world.resource_mut::<Reservations>().release(id);
}

/// Merkt sich den Ort einer begonnenen Interaktion in [`KnownPlaces`].
fn remember_place(world: &mut World, entity: Entity, place: PlaceId) {
    if let Some(mut known) = world.get_mut::<KnownPlaces>(entity) {
        known.remember(place);
    }
}

/// Startet die Interaktion am Ziel über den Vertrag.
fn start_at_target(
    world: &mut World,
    entity: Entity,
    task: &TaskChoice,
) -> Result<SimTime, InteractionError> {
    // Prüft auch die Reservierung; die eigene geht dabei in die Belegung über.
    start_interaction_in_world(
        world,
        entity,
        task.object_entity,
        &task.interaction_id,
        InteractionContext::npc(true, task.is_staff),
        None,
    )
}

/// Bricht den Task ab und lässt den Agenten im Folgetick neu wählen.
fn abort(world: &mut World, id: AgentId, entity: Entity, task: &CurrentTask, reason: AbortReason) {
    let now = world.resource::<Clock>().now;
    emit(world, id, task, TaskEventKind::Aborted(reason));
    drop_task(world, id, entity);
    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        log.next_trigger = DecisionTrigger::TaskAborted;
    }
    schedule_wake(world, id, entity, now + 1);
}

/// Verfall von Reservierungen (zu Beginn von [`advance_travel`]), nach
/// `AgentId`. Ein noch reisender Inhaber bricht mit „Reservierung verfallen“ ab
/// und wählt im Folgetick neu. Der Verfallszeitpunkt ist ein Ereignis für den
/// Ereignissprung (`Reservations::next_expiry`).
fn expire_reservations(world: &mut World, now: SimTime) {
    if world
        .resource::<Reservations>()
        .next_expiry()
        .is_none_or(|t| t > now)
    {
        return;
    }
    let expired = world.resource::<Reservations>().expired(now);
    for id in expired {
        let entity = world.resource::<AgentIndex>().0.get(&id).copied();
        let task = entity.and_then(|e| world.get::<CurrentTask>(e).cloned());
        match (entity, task) {
            (Some(entity), Some(task)) if task.is_travelling() => {
                abort(world, id, entity, &task, AbortReason::ReservationExpired);
            }
            _ => {
                world.resource_mut::<Reservations>().release(id);
            }
        }
    }
}

/// Reisen in `SimSet::Execute`: zuerst verfallene Reservierungen, dann für
/// alle in diesem Tick geweckten Agenten mit fälliger Ankunft, sequentiell
/// nach `AgentId`.
pub fn advance_travel(world: &mut World) {
    let now = world.resource::<Clock>().now;
    {
        crate::trace_span!("travel_expire_reservations");
        expire_reservations(world, now);
    }
    crate::trace_span!("travel_arrivals");
    let due: Vec<(AgentId, Entity)> = {
        let index = &world.resource::<AgentIndex>().0;
        world
            .resource::<DueAgents>()
            .0
            .iter()
            .filter_map(|id| index.get(id).map(|&e| (*id, e)))
            .collect()
    };
    for (id, entity) in due {
        let Some(task) = world.get::<CurrentTask>(entity).cloned() else {
            continue;
        };
        let TaskPhase::Travelling {
            next,
            leg_arrival,
            remaining,
        } = task.phase.clone()
        else {
            continue;
        };
        if now < leg_arrival {
            // Zu früh geweckt: Ankunft bleibt das nächste Ereignis.
            schedule_wake(world, id, entity, leg_arrival);
            continue;
        }
        let mut access = crate::ai::agent_access(world, entity);
        access.locked_places.extend(task.avoided.iter().copied());
        arrive_at(world, id, entity, task, next, remaining, &access);
    }
}

/// Der Agent erreicht `next` (oder steht vor der Tür, wenn er nicht hinein darf).
fn arrive_at(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    next: PlaceId,
    remaining: Vec<PlaceId>,
    access: &AccessContext,
) {
    let now = world.resource::<Clock>().now;
    let at_now = AccessContext {
        time: Some(now),
        ..access.clone()
    };
    let places = world.resource::<PlaceIndex>();
    if places.can_enter(next, &at_now) {
        world.entity_mut(entity).insert(Location { place: next });
        // Raumklima (Notiz 0023): Die Abbauraten des neuen Raums gelten ab
        // diesem Tick.
        crate::climate::refresh_agent(world, entity);
        if remaining.is_empty() {
            // Am Ziel: Interaktion über den Vertrag starten.
            let choice = TaskChoice {
                object_id: task.object_id,
                object_entity: task.object_entity,
                interaction_id: task.interaction_id.clone(),
                slot: task.slot.clone(),
                place: task.place,
                is_staff: task.is_staff,
            };
            match start_at_target(world, entity, &choice) {
                Ok(ends_at) => {
                    remember_place(world, entity, task.place);
                    task.phase = TaskPhase::Interacting { ends_at };
                    task.expected_end = ends_at;
                    emit(world, id, &task, TaskEventKind::Arrived { ends_at });
                    world.entity_mut(entity).insert(task);
                    schedule_wake(world, id, entity, (ends_at + 1).max(now + 1));
                }
                Err(
                    InteractionError::SlotOccupied { .. } | InteractionError::SlotReserved { .. },
                ) => {
                    abort(world, id, entity, &task, AbortReason::SlotTaken);
                }
                Err(_) => abort(world, id, entity, &task, AbortReason::ContractFailed),
            }
            return;
        }
        let mut route = vec![next];
        route.extend(remaining);
        continue_or_reroute(world, id, entity, task, &route, access);
        return;
    }
    // Nicht hineingekommen: vom aktuellen Ort aus Umweg ohne `next`.
    reroute(world, id, entity, task, next, access);
}

/// Sucht vom aktuellen Ort einen Weg zum Ziel, der `avoid` und alle zuvor auf
/// dieser Reise blockierten Orte meidet, und setzt die Reise fort; ohne Weg
/// bricht der Task mit „Ziel unerreichbar“ ab. Weil jeder blockierte Ort nur
/// einmal verworfen wird, endet jede Reise nach endlich vielen Umwegen.
/// Erwartetes Ende und geplante Wegzeit folgen dem neuen Weg.
fn reroute(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    avoid: PlaceId,
    access: &AccessContext,
) {
    let now = world.resource::<Clock>().now;
    let here = world.get::<Location>(entity).map(|l| l.place);
    task.avoided.insert(avoid);
    let mut avoiding = access.clone();
    avoiding.locked_places.extend(task.avoided.iter().copied());
    let route = here.and_then(|h| {
        world
            .resource::<PlaceIndex>()
            .route(h, task.place, &avoiding)
    });
    match route {
        Some(route) if route.places.len() > 1 => {
            task.expected_end = now + route.cost_ticks;
            task.planned_route_ticks = (now - task.started_at) + route.cost_ticks;
            world
                .resource_mut::<Reservations>()
                .renew(id, task.expected_end);
            if !continue_from(world, id, entity, task.clone(), &route.places, &avoiding) {
                abort(world, id, entity, &task, AbortReason::Unreachable);
            }
        }
        _ => abort(world, id, entity, &task, AbortReason::Unreachable),
    }
}

/// Setzt die Reise ab `route[0]` (aktueller Ort) mit der nächsten Kante fort.
/// Ist die nächste Kante gesperrt, wird einmal ein Umweg gesucht.
fn continue_or_reroute(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    task: CurrentTask,
    route: &[PlaceId],
    access: &AccessContext,
) {
    if !continue_from(world, id, entity, task.clone(), route, access) {
        match route.get(1) {
            Some(&blocked) => reroute(world, id, entity, task, blocked, access),
            None => abort(world, id, entity, &task, AbortReason::Unreachable),
        }
    }
}

/// Plant die nächste Kante ab `route[0]`; `false`, wenn sie nicht begehbar ist.
fn continue_from(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    route: &[PlaceId],
    access: &AccessContext,
) -> bool {
    let now = world.resource::<Clock>().now;
    let leg = first_leg(world.resource::<PlaceIndex>(), route, access);
    let Some((next, leg_ticks, remaining)) = leg else {
        return false;
    };
    let leg_arrival = now + leg_ticks.max(1);
    task.phase = TaskPhase::Travelling {
        next,
        leg_arrival,
        remaining,
    };
    world.entity_mut(entity).insert(task);
    schedule_wake(world, id, entity, leg_arrival);
    true
}

/// Abschluss einer Interaktion (aus `advance_interactions`): Ereignis, Task
/// entfernen, im Folgetick neu wählen.
pub(crate) fn finish_task(world: &mut World, id: AgentId, entity: Entity, now: SimTime) {
    if let Some(task) = world.get::<CurrentTask>(entity).cloned() {
        emit(world, id, &task, TaskEventKind::Finished);
    }
    drop_task(world, id, entity);
    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        log.next_trigger = DecisionTrigger::TaskEnded;
    }
    schedule_wake(world, id, entity, now + 1);
}

#[cfg(test)]
mod tests;
