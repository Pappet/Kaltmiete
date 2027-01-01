//! Der Weg der Ausgezogenen zur Tram (Issue #206, Notiz 0080).
//!
//! Der Auszug selbst ist mit `rent::move_out` fertig: Vertrag, Kaution, Kasse, Ware
//! und Agent sind weg, die Wohnung ist frei. Hier steht nur, wer danach noch zu sehen
//! ist, mit dem Koffer unterwegs zum Rand des Viertels. Ein [`Departure`] ist kein
//! Agent: Er entscheidet nichts, hat keinen Haushalt, belegt nichts und steht in keinem
//! Index. Deshalb kann sein Weg nichts am Auszug ändern, auch wenn er scheitert.
//!
//! - **Weg:** Kante für Kante wie bei allen (Notiz 0008), nach jeder Ankunft neu gesucht,
//!   mit dem Zugang eines Besuchers ([`visitor_access`]). Er endet am letzten Ort vor der
//!   Außenwelt.
//! - **Versperrt:** Er wartet und sucht im 5-Minuten-Takt neu.
//! - **Frist:** Bei [`Departure::until`] ist er fort, wo immer er steht.
//! - **Körper:** In der Nähe eines Fokus geht er in LOD 0 (`nav::departing`), nach denselben
//!   Regeln wie Agenten. Weg und Zeiten hängen davon nicht ab.

use crate::access::visitor_access;
use crate::ai::{Location, PlaceIndex};
use crate::body::{Body, hash_body};
use crate::components::PlayerControlled;
use crate::day_plan::Role;
use crate::determinism::StateHasher;
use crate::population::Identity;
use crate::rent::RentRules;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::PlaceCategory;
use city_core::{AgentId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Wer ausgezogen und noch auf dem Weg ist, nach seiner früheren [`AgentId`]. Gehört zum
/// Zustand; leer schreibt es nichts in den Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departures(pub(crate) BTreeMap<AgentId, Departure>);

/// Ein Ausgezogener mit Koffer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departure {
    /// Name und Aussehen, nur für die Ansicht.
    pub identity: Option<Identity>,
    pub role_id: Option<String>,
    /// Ort, an dem er ist; unterwegs der, von dem er kommt.
    pub place: PlaceId,
    /// Laufende Kante; `None`, solange der Weg versperrt ist.
    pub leg: Option<DepartureLeg>,
    /// Spätestens dann ist er fort.
    pub until: SimTime,
    /// Körper in LOD 0.
    pub(crate) body: Option<Body>,
}

/// Kante eines Ausgezogenen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepartureLeg {
    pub next: PlaceId,
    pub arrival: SimTime,
    /// Letzter Ort im Viertel, das Ende seines Wegs.
    pub exit: PlaceId,
}

impl Departures {
    /// Nach `AgentId`.
    pub fn iter(&self) -> impl Iterator<Item = (AgentId, &Departure)> {
        self.0.iter().map(|(&id, d)| (id, d))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: AgentId) -> Option<&Departure> {
        self.0.get(&id)
    }

    /// Nächster Tick, in dem hier etwas geschieht. Wer vor einem versperrten Weg steht,
    /// sucht im 5-Minuten-Takt, an dem der Ereignissprung ohnehin hält.
    pub(crate) fn next_due(&self) -> Option<SimTime> {
        let due = |d: &Departure| d.leg.map_or(d.until, |leg| leg.arrival.min(d.until));
        self.0.values().map(due).min()
    }

    /// `mask_lod0`: ohne Körper, siehe `SimWorld::state_hash_masked`.
    pub(crate) fn hash_into(&self, h: &mut StateHasher, mask_lod0: bool) {
        for (id, departure) in &self.0 {
            let Departure {
                identity,
                role_id,
                place,
                leg,
                until,
                body,
            } = departure;
            h.write_u64(u64::from(id.raw()));
            h.write_u64(u64::from(identity.is_some()));
            if let Some(identity) = identity {
                identity.hash_into(h);
            }
            h.write_str(role_id.as_deref().unwrap_or(""));
            h.write_u64(u64::from(place.raw()));
            h.write_u64(u64::from(leg.is_some()));
            if let Some(DepartureLeg {
                next,
                arrival,
                exit,
            }) = leg
            {
                h.write_u64(u64::from(next.raw()));
                h.write_u64(arrival.ticks());
                h.write_u64(u64::from(exit.raw()));
            }
            h.write_u64(until.ticks());
            hash_body(h, body.as_ref().filter(|_| !mask_lod0));
        }
    }
}

/// Was von einem Mitglied zu sehen bleibt, bevor `rent::move_out` es entfernt: Lage,
/// Aussehen und Körper. `None` für den Spieler und ohne Ort.
pub(crate) fn of_agent(world: &World, entity: Entity, now: SimTime) -> Option<Departure> {
    if world.get::<PlayerControlled>(entity).is_some() {
        return None;
    }
    let minutes = world.resource::<RentRules>().rent.move_out_minutes;
    Some(Departure {
        identity: world.get::<Identity>(entity).cloned(),
        role_id: world.get::<Role>(entity).map(|r| r.role_id.clone()),
        place: world.get::<Location>(entity)?.place,
        leg: None,
        until: now + u64::from(minutes) * SimTime::TICKS_PER_MINUTE,
        body: world.get::<Body>(entity).cloned(),
    })
}

/// Schickt einen eben Ausgezogenen auf den Weg. Wer schon in der Außenwelt ist oder in der
/// Tram sitzt, ist sofort fort, ebenso jeder in einem Viertel ohne Außenwelt.
pub(crate) fn begin(world: &mut World, id: AgentId, departure: Departure, now: SimTime) {
    crate::nav::departing::arrived(world, &departure);
    walk_on(world, id, departure, now);
}

/// Wohin es von einem Ort aus geht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Der nächste Ort liegt in der Außenwelt: Er steigt ein.
    Out,
    To(DepartureLeg),
    Blocked,
}

/// Der kürzeste offene Weg aus dem Viertel, unter gleich kurzen der zum Ort mit der
/// kleineren `PlaceId`.
fn way_out(world: &World, from: PlaceId, now: SimTime) -> Way {
    let places = world.resource::<PlaceIndex>();
    let Some(layout) = places.layout_of(from) else {
        return Way::Out;
    };
    let outside: Vec<PlaceId> = places
        .district_places(from)
        .filter(|m| m.category == PlaceCategory::OutsideWorld)
        .map(|m| m.id)
        .collect();
    if outside.is_empty() || outside.contains(&from) {
        return Way::Out;
    }
    let access = visitor_access(world);
    let routes = outside.iter().filter_map(|&to| {
        let route = layout.find_route(from, to, &access)?;
        Some((route.cost_ticks, to, route.places))
    });
    let Some((.., route)) = routes.min() else {
        return Way::Blocked;
    };
    let mut inside = route[1..]
        .iter()
        .take_while(|place| !outside.contains(place));
    let Some(&next) = inside.next() else {
        return Way::Out;
    };
    let exit = inside.last().copied().unwrap_or(next);
    let cost = places.edge_ticks(from, next).unwrap_or(0).max(1);
    let arrival = now + cost;
    Way::To(DepartureLeg {
        next,
        arrival,
        exit,
    })
}

/// Sucht von seinem Ort aus weiter und trägt ihn wieder ein, solange er im Viertel ist.
/// Seinen Körper zählt [`FullCount`](crate::nav::FullCount), auch über das Ende hinaus.
fn walk_on(world: &mut World, id: AgentId, mut departure: Departure, now: SimTime) {
    departure.leg = match way_out(world, departure.place, now) {
        Way::Out => return forget(world, departure),
        Way::To(leg) => Some(leg),
        Way::Blocked => None,
    };
    crate::nav::departing::start_leg(world, id, &mut departure);
    world.resource_mut::<Departures>().0.insert(id, departure);
}

fn forget(world: &mut World, mut departure: Departure) {
    crate::nav::departing::drop_body(world, &mut departure);
}

/// Bringt alle Ausgezogenen auf den aktuellen Tick, nach `AgentId`. Teil der Ausführung.
pub(crate) fn advance(world: &mut World) {
    if world.resource::<Departures>().0.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    crate::nav::departing::settle(world, now);
    let ids: Vec<AgentId> = world.resource::<Departures>().0.keys().copied().collect();
    for id in ids {
        let Departure { leg, until, .. } = world.resource::<Departures>().0[&id];
        let due = match leg {
            Some(leg) => leg.arrival <= now,
            None => now.is_aligned(SimTime::NEEDS_PERIOD),
        };
        if !due && now < until {
            continue;
        }
        let departures = &mut world.resource_mut::<Departures>().0;
        let mut departure = departures.remove(&id).expect("eben gelesen");
        if now >= until {
            forget(world, departure);
            continue;
        }
        // Ging die Tür unterwegs zu, bleibt er davor und sucht von dort neu.
        if let Some(leg) = departure.leg.take() {
            let access = visitor_access(world);
            let places = world.resource::<PlaceIndex>();
            let layout = places.layout_of(departure.place);
            if layout.is_none_or(|l| l.can_enter_from(departure.place, leg.next, &access)) {
                departure.place = leg.next;
            }
        }
        walk_on(world, id, departure, now);
    }
}

#[cfg(test)]
mod tests;
