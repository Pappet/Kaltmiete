//! Körper der Ausgezogenen in LOD 0 (Issue #206): dieselben Wege und Stufen wie bei
//! Agenten, nur liegt der Körper in [`Departures`] statt an einer Entity.
//!
//! Auch sie zählt [`FullCount`]: Solange ein Körper da ist, rechnet `run_until` jeden Tick.

use super::*;
use crate::departure::{Departure, Departures};

/// Führt `f` mit Navigation und Zählern aus. `None` ohne Navigation.
fn with_nav<R>(
    world: &mut World,
    f: impl FnOnce(&mut World, &Nav, &mut NavStats) -> R,
) -> Option<R> {
    if !world.contains_resource::<Nav>() {
        return None;
    }
    let mut stats = *world.resource::<NavStats>();
    let out = world.resource_scope(|world, nav: Mut<Nav>| f(world, &nav, &mut stats));
    *world.resource_mut::<NavStats>() = stats;
    Some(out)
}

/// Der Körper des Agenten geht auf den Ausgezogenen über. Der Agent ist schon entfernt und
/// hat ihn abgemeldet.
pub(crate) fn arrived(world: &mut World, departure: &Departure) {
    world.resource_mut::<FullCount>().0 += u32::from(departure.body.is_some());
}

/// Nimmt den Körper.
pub(crate) fn drop_body(world: &mut World, departure: &mut Departure) {
    if departure.body.take().is_some() {
        world.resource_mut::<FullCount>().0 -= 1;
    }
}

/// Wertet alle Körper zur Zeit `now` aus.
pub(crate) fn settle(world: &mut World, now: SimTime) {
    with_nav(world, |world, nav, _| {
        for departure in world.resource_mut::<Departures>().0.values_mut() {
            if let Some(body) = &mut departure.body {
                body.settle_body(now, slot_yaw(nav));
            }
        }
    });
}

/// Der Körper geht die eben begonnene Kante. Der alte Weg muss ausgewertet sein. Ohne Kante
/// bleibt er stehen, wo er ist: vor der Tür, die versperrt ist.
pub(crate) fn start_leg(world: &mut World, id: AgentId, departure: &mut Departure) {
    let now = world.resource::<Clock>().now;
    with_nav(world, |_, nav, stats| {
        let Some(body) = &mut departure.body else {
            return;
        };
        body.settle_body(now, slot_yaw(nav));
        body.leg = None;
        if let Some(leg) = departure.leg {
            let edge = (departure.place, leg.next);
            let last = leg.next == leg.exit;
            let end = LegEnd::Standpoint;
            nav.walk_edge(id, body, edge, end, leg.arrival, last, now, stats);
        }
    });
}

/// Körper eines Ausgezogenen in LOD 0.
pub(crate) fn body(world: &World, id: AgentId) -> Option<&Body> {
    world.resource::<Departures>().get(id)?.body.as_ref()
}
