//! Haken für Tests (Feature `test-hooks`), siehe `SimWorld::set_full_for_test`.

use super::*;
use crate::scheduler::AgentIndex;
use std::collections::BTreeSet;

/// Setzt den Körper ohne Weg an den Standpunkt in `place` (Parken).
pub(crate) fn park_body(world: &mut World, id: AgentId, entity: Entity, place: PlaceId) {
    with_body(world, entity, |nav, body, _, _| nav.put(id, body, place));
}

/// Agenten, die ein Test selbst in LOD 0 gehoben hat. Die Zuweisung stuft sie
/// nie ab und zählt sie nicht ins Budget. Nicht im Hash.
#[derive(Resource, Debug, Default)]
pub(crate) struct LodPins(pub BTreeSet<AgentId>);

/// Hebt den Agenten und hält ihn in LOD 0. Reisende lehnt der Haken ab: Die
/// Läufe damit prüfen Körper, die von Anfang an mitgehen.
pub(crate) fn pin(world: &mut World, id: AgentId) -> Result<(), LodError> {
    let &entity = world
        .resource::<AgentIndex>()
        .0
        .get(&id)
        .ok_or(LodError::UnknownAgent(id))?;
    if world.get_resource::<Nav>().is_none() {
        return Err(LodError::NoNav);
    }
    let travelling = world
        .get::<CurrentTask>(entity)
        .is_some_and(CurrentTask::is_travelling);
    if travelling && world.get::<Body>(entity).is_none() {
        return Err(LodError::Travelling);
    }
    lod::promote(world, id, entity)?;
    world.get_resource_or_init::<LodPins>().0.insert(id);
    Ok(())
}

/// Weg `from → to` ab dem Standpunkt in `from`, ohne Tempo-Klemme (Messung).
/// `None` ohne Körperweg; dazu die Zahl der Ersatzstrecken und der versetzten
/// Enden.
pub(crate) fn measured_leg(
    world: &World,
    id: AgentId,
    (from, to): (PlaceId, PlaceId),
    end: LegEnd,
    ticks: u64,
) -> Option<(LegPath, u64, u64)> {
    let nav = world.get_resource::<Nav>()?;
    let place = nav.geometry.place(from)?;
    let body = Body::standing(nav.standpoint(id, place), 0, Some(place.tile));
    let now = world.resource::<Clock>().now;
    let built = nav.build_leg(id, &body, (from, to), end, now, |_| ticks)?;
    Some((built.leg, built.fallbacks, built.displaced))
}

/// Alle Ruhepunkte des Agenten in `place`, in der Reihenfolge der Suche.
pub(crate) fn rest_points(world: &World, id: AgentId, place: PlaceId) -> Option<Vec<[i32; 3]>> {
    let nav = world.get_resource::<Nav>()?;
    let place = nav.geometry.place(place)?;
    let home = nav.standpoint(id, place);
    Some(nav.rest_points(place, home, |_| true).collect())
}
