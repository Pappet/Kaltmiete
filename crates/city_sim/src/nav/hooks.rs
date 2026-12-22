//! Haken für Tests (Feature `test-hooks`), siehe `SimWorld::set_full_for_test`.

use super::*;
use crate::objects::ActiveInteraction;
use crate::scheduler::AgentIndex;

/// Setzt den Körper ohne Weg an den Standpunkt in `place` (Parken).
pub(crate) fn park_body(world: &mut World, id: AgentId, entity: Entity, place: PlaceId) {
    with_body(world, entity, |nav, body, _, _| nav.put(id, body, place));
}

/// Slot, an dem der Agent laut Simulation gerade ist: der laufenden
/// Interaktion, der Warteplatz oder des Wartens auf Mitakteure.
fn current_slot(world: &World, id: AgentId, entity: Entity, place: PlaceId) -> Option<u32> {
    let nav = world.resource::<Nav>();
    if let Some(active) = world.get::<ActiveInteraction>(entity) {
        return nav.slot_at(active.object_id, &active.slot, place);
    }
    if let Some((queue, slot)) = waiting_place(world, id, entity) {
        return nav.slot_at(queue, &slot, place);
    }
    let task = world.get::<CurrentTask>(entity)?;
    let target = task.target.as_ref()?;
    matches!(task.phase, TaskPhase::AwaitingPartners { .. })
        .then(|| nav.slot_at(target.object_id, &target.slot, place))
        .flatten()
}

/// Körper für einen Agenten, der in LOD 0 wechselt.
pub(crate) fn initial_body(world: &World, id: AgentId) -> Result<(Entity, Body), LodError> {
    let &entity = world
        .resource::<AgentIndex>()
        .0
        .get(&id)
        .ok_or(LodError::UnknownAgent(id))?;
    let nav = world.get_resource::<Nav>().ok_or(LodError::NoNav)?;
    if world
        .get::<CurrentTask>(entity)
        .is_some_and(CurrentTask::is_travelling)
    {
        return Err(LodError::Travelling);
    }
    let place = world
        .get::<Location>(entity)
        .and_then(|l| nav.geometry.place(l.place))
        .ok_or(LodError::NoTile)?;
    let body = match current_slot(world, id, entity, place.place) {
        Some(index) => {
            let slot = nav.slot(index);
            Body {
                at_slot: Some(index),
                ..Body::standing(slot.point_mm, slot.yaw_cdeg, Some(place.tile))
            }
        }
        None => Body::standing(nav.standpoint(id, place), 0, Some(place.tile)),
    };
    Ok((entity, body))
}

/// Weg `from → to` ab dem Standpunkt in `from`, ohne Tempo-Klemme (Messung).
/// `None` ohne Körperweg; dazu die Zahl der Ersatzstrecken.
pub(crate) fn measured_leg(
    world: &World,
    id: AgentId,
    (from, to): (PlaceId, PlaceId),
    end: LegEnd,
    ticks: u64,
) -> Option<(LegPath, u64)> {
    let nav = world.get_resource::<Nav>()?;
    let place = nav.geometry.place(from)?;
    let body = Body::standing(nav.standpoint(id, place), 0, Some(place.tile));
    let now = world.resource::<Clock>().now;
    let built = nav.build_leg(id, &body, (from, to), end, now, |_| ticks)?;
    Some((built.leg, built.fallbacks))
}
