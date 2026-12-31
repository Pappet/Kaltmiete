//! Türen, die der Spieler offen gelassen hat (Issue #247, Notiz 0068).
//!
//! Bewohner öffnen vor sich und schließen hinter sich. Das folgt aus ihrem Weg, zeigt nur
//! die Ansicht und steht nirgends. Hier steht, was der Spieler geöffnet hat, bis
//!
//! - er sie wieder schließt,
//! - ein Bewohner hindurchgeht und sie hinter sich zumacht ([`close_behind`]), oder
//! - er von seiner Seite nicht mehr hineindürfte: Dann fällt sie zu ([`settle`]).
//!
//! Eine offene Tür ändert keinen Weg, keinen Zugang und kein Raumklima. Ohne Spieler ist die
//! Liste leer, und kein Hash ändert sich. Ladentüren gehen von selbst auf und stehen nie
//! darin (`DistrictLayout::opens_itself`).

use super::lamp::standing;
use super::{Player, place_of};
use crate::access::{door_blocked, visitor_access};
use crate::ai::{PlaceIndex, agent_access};
use crate::determinism::StateHasher;
use crate::intents::SimInputs;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::AccessContext;
use city_core::PlaceId;
use city_nav::EdgeKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Offene Türen als (von, nach): Der Spieler stand beim Öffnen in „von“, das Blatt schwingt
/// nach „nach“. Jede Tür steht höchstens in einer Richtung darin. Zustand; leer nicht im
/// Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDoors(pub(crate) BTreeSet<(PlaceId, PlaceId)>);

/// Griffe an Türen in diesem Tick: von, nach, offen. [`operate`] leert sie.
#[derive(Resource, Clone, Debug, Default)]
pub struct DoorRequests(pub(crate) Vec<(String, String, bool)>);

impl OpenDoors {
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if self.0.is_empty() {
            return;
        }
        h.write_str("open_doors");
        h.write_u64(self.0.len() as u64);
        for (from, to) in &self.0 {
            h.write_u64(u64::from(from.raw()));
            h.write_u64(u64::from(to.raw()));
        }
    }

    /// Schließt die Tür, von welcher Seite sie auch aufging.
    fn close(&mut self, a: PlaceId, b: PlaceId) {
        self.0.remove(&(a, b));
        self.0.remove(&(b, a));
    }
}

/// Zugang des Spielers zur jetzigen Zeit, nach einer Räumung der ohne Wohnung.
fn access(world: &World) -> AccessContext {
    let player = world.get_resource::<Player>().map(|p| p.entity);
    match player.filter(|&e| place_of(world, e).is_some()) {
        Some(player) => AccessContext {
            time: Some(world.resource::<Clock>().now),
            ..agent_access(world, player)
        },
        None => visitor_access(world),
    }
}

/// Eine Tür zum Anfassen zwischen diesen Orten?
fn by_handle(world: &World, a: PlaceId, b: PlaceId) -> bool {
    let layout = world.resource::<PlaceIndex>().layout_of(a);
    layout.is_some_and(|l| {
        let mut ways = l.graph().neighbors(a).iter();
        ways.any(|e| e.to == b && e.kind == EdgeKind::Door) && !l.opens_itself(a, b)
    })
}

fn blocked(world: &World, from: PlaceId, to: PlaceId, access: &AccessContext) -> bool {
    let layout = world.resource::<PlaceIndex>().layout_of(from);
    layout.is_none_or(|l| door_blocked(l, from, to, access))
}

/// Führt die Griffe dieses Ticks aus. Der Spieler steht auf einer Seite der Tür, und öffnen
/// kann er nur, wenn er hindurchdarf. Alles andere verfällt.
pub(crate) fn operate(world: &mut World) {
    if world.resource::<DoorRequests>().0.is_empty() {
        return;
    }
    let requests = std::mem::take(&mut world.resource_mut::<DoorRequests>().0);
    let here = standing(world);
    let access = access(world);
    for (from, to, open) in requests {
        let places = world.resource::<PlaceIndex>();
        let (Some(from), Some(to)) = (places.place_id(&from), places.place_id(&to)) else {
            continue;
        };
        if ![Some(from), Some(to)].contains(&here) || !by_handle(world, from, to) {
            continue;
        }
        if !open {
            world.resource_mut::<OpenDoors>().close(from, to);
        } else if !blocked(world, from, to, &access) {
            let mut doors = world.resource_mut::<OpenDoors>();
            doors.close(from, to);
            doors.0.insert((from, to));
        }
    }
}

/// Ein Bewohner ist von `from` nach `to` gegangen und macht die Tür hinter sich zu.
pub(crate) fn close_behind(world: &mut World, from: Option<PlaceId>, to: PlaceId) {
    if let Some(from) = from
        && !world.resource::<OpenDoors>().0.is_empty()
    {
        world.resource_mut::<OpenDoors>().close(from, to);
    }
}

/// Lässt Türen zufallen, durch die der Spieler nicht zurückdürfte: Kommt er aus der
/// Backstube, steht sie danach nicht offen. Steht er an keiner Seite, zählen beide
/// Richtungen.
///
/// Geprüft wird in Ticks mit Eingabe. Die rechnet auch der Ereignissprung, und zu Fuß ist das
/// bei 1× jeder.
pub(crate) fn settle(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if world.resource::<OpenDoors>().0.is_empty()
        || world.resource::<SimInputs>().last_intent_tick != Some(now)
    {
        return;
    }
    let here = standing(world);
    let access = access(world);
    let mut doors = std::mem::take(&mut world.resource_mut::<OpenDoors>().0);
    doors.retain(|&(a, b)| {
        let shut = |from, to| here != Some(to) && blocked(world, from, to, &access);
        !shut(a, b) && !shut(b, a)
    });
    world.resource_mut::<OpenDoors>().0 = doors;
}

impl SimWorld {
    /// Hat der Spieler die Tür zwischen `a` und `b` offen gelassen? Dann der Ort, aus dem er
    /// sie geöffnet hat.
    pub fn door_opened_from(&self, a: PlaceId, b: PlaceId) -> Option<PlaceId> {
        let doors = &self.world().resource::<OpenDoors>().0;
        let mut ways = [(a, b), (b, a)].into_iter();
        ways.find(|way| doors.contains(way)).map(|(from, _)| from)
    }
}

#[cfg(test)]
mod tests;
