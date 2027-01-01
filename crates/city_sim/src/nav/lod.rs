//! LOD-Zuweisung (Issue #120): Wer in der Nähe eines Fokus ist, geht in LOD 0
//! mit einem echten [`Body`], alle anderen rechnet die Simulation in LOD 2.
//!
//! Die Stufe folgt nur aus dem Zustand der Simulation (`Location`,
//! `CurrentTask`), den Intents (Pose, Fokus, Zeitfaktor) und der bisherigen
//! Stufe. Den Körper liest sie nie: Er quert ein Portal zu einer anderen Zeit
//! als die Simulation, die Stufe würde flackern.
//!
//! - **LOD 0 gibt es nur** mit gesetzter Navigation, beim Zeitfaktor 1× und mit
//!   mindestens einem Fokus ([`lod0_active`]).
//! - **Fokuspunkte** sind die letzte Pose des Spielers und der letzte Fokus des
//!   Beobachters, beide, bis sie ersetzt werden.
//! - **Geeignet** ist, wer einen Ort im Gebäude eines Fokus berührt (alle
//!   Stockwerke) oder draußen höchstens [`LOD0_RADIUS_MM`] entfernt ist; wer
//!   schon in LOD 0 ist, bleibt es draußen bis [`LOD0_RELEASE_MM`]. Unterwegs
//!   berührt man beide Orte der Kante.
//! - **Vorläufig (Frage an Peter):** Ein Haus wechselt, wenn ein Fokus es
//!   betritt, nicht schon davor. Andere Häuser im Umkreis bleiben in LOD 2.
//!   An der Hauswand gibt es keine Spanne wie draußen: Pendelt ein Fokus dort
//!   hin und her, wechselt das ganze Haus jedes Mal mit.
//! - **Nie geeignet** ist, wo es keine Kachel und keinen Körperweg gibt:
//!   Außenwelt, Tram, Kopien des Viertels.
//! - **Der Spieler** hat von Hand nie einen Körper: Seinen bewegt der
//!   First-Person-Controller, die Simulation kennt nur die Pose. Im Autopilot hat er
//!   immer einen, solange es LOD 0 gibt und sein Ort eine Kachel hat, egal wie weit der
//!   Fokus ist: Die Kamera folgt ihm, und das Bild spränge sonst (Notiz 0058). Beim
//!   Einschalten beginnt der Körper dort, wo der Spieler steht ([`promote_at`]).
//! - **Budget:** Die [`LOD0_BUDGET`] Nächsten bekommen LOD 0.
//!
//! Auf- und Abstufen ändern nur Körper und Stufe, nie den Ablauf.

use super::*;
use crate::components::PlayerControlled;
use crate::departure::{Departure, Departures};
use crate::intents::SimInputs;
use crate::player::by_hand;
use crate::scheduler::LodLevel;
use city_core::TimeScale;
use city_nav::geometry::{leg_point_mm, project_leg_point};
use city_nav::motion::place_at;
use std::collections::BTreeSet;

/// Waagerechter Abstand zum nächsten Fokus, bis zu dem jemand draußen in LOD 0
/// kommt.
pub const LOD0_RADIUS_MM: i64 = 35_000;
/// Waagerechter Abstand, bis zu dem er dort bleibt.
pub const LOD0_RELEASE_MM: i64 = 45_000;
/// Größte Zahl zugewiesener Agenten in LOD 0.
pub const LOD0_BUDGET: usize = 80;

/// Zähler der LOD-Zuweisung seit dem Start. Nur Statistik, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LodStats {
    /// Ticks mit mindestens einem Agenten in LOD 0.
    pub full_ticks: u64,
    pub promotions: u64,
    pub demotions: u64,
    /// Aufstufungen mitten auf einer Kante.
    pub promoted_en_route: u64,
    /// Agenten mal Ticks: geeignet, aber über dem Budget.
    pub over_budget: u64,
    /// Größter waagerechter Abstand zwischen dem Punkt, den LOD 2 zeigte, und
    /// dem neuen Körper, nur beim Aufstufen unterwegs.
    pub max_promote_offset_mm: u64,
    /// Größter räumlicher Abstand zwischen dem Fuß des Spielers und seinem neuen Körper
    /// beim Einschalten des Autopilot.
    pub max_engage_offset_mm: u64,
}

/// Punkt, um den LOD 0 gilt.
struct FocusPoint {
    pos_mm: [i32; 3],
    /// Gebäude, in dem er liegt; `None` draußen.
    building: Option<String>,
}

/// Wo ein Agent laut Simulation ist, sofern es dort einen Körper geben kann.
struct Whereabouts<'a> {
    here: &'a NavPlace,
    edge: Option<Edge<'a>>,
}

/// Kante, auf der er gerade geht.
struct Edge<'a> {
    next: &'a NavPlace,
    portal: &'a NavPortal,
    /// Punkt, den LOD 2 zeigt, und ob er hinter dem Portal liegt.
    at: ([i32; 3], bool),
}

impl Whereabouts<'_> {
    /// Punkt, den LOD 2 zeigt.
    fn shown_mm(&self, id: AgentId) -> [i32; 3] {
        match &self.edge {
            Some(edge) => edge.at.0,
            None => standpoint_mm(id, self.here),
        }
    }
}

fn whereabouts<'a>(
    world: &World,
    nav: &'a Nav,
    id: AgentId,
    entity: Entity,
) -> Result<Whereabouts<'a>, LodError> {
    let location = world.get::<Location>(entity).ok_or(LodError::NoTile)?;
    let phase = world.get::<CurrentTask>(entity).map(|task| &task.phase);
    let edge = match phase {
        Some(&TaskPhase::Travelling {
            next, leg_arrival, ..
        }) => Some((next, leg_arrival)),
        _ => None,
    };
    on_way(world, nav, id, location.place, edge)
}

/// Wo ein Ausgezogener ist (Issue #206).
fn departure_at<'a>(
    world: &World,
    nav: &'a Nav,
    id: AgentId,
    departure: &Departure,
) -> Result<Whereabouts<'a>, LodError> {
    let edge = departure.leg.map(|leg| (leg.next, leg.arrival));
    on_way(world, nav, id, departure.place, edge)
}

/// Wer in `place` ist, `edge` nennt den nächsten Ort und die Ankunft dort.
fn on_way<'a>(
    world: &World,
    nav: &'a Nav,
    id: AgentId,
    place: PlaceId,
    edge: Option<(PlaceId, SimTime)>,
) -> Result<Whereabouts<'a>, LodError> {
    let here = nav.geometry.place(place).ok_or(LodError::NoTile)?;
    let place = |place| nav.geometry.place(place).ok_or(LodError::NoTile);
    let Some((next, leg_arrival)) = edge else {
        return Ok(Whereabouts { here, edge: None });
    };
    let next = place(next)?;
    let portal = nav
        .crossing(here.place, next.place)
        .ok_or(LodError::NoPath)?;
    let cost = world
        .resource::<PlaceIndex>()
        .edge_ticks(here.place, next.place)
        .ok_or(LodError::NoPath)?;
    let now = world.resource::<Clock>().now;
    let left = leg_arrival.ticks().saturating_sub(now.ticks());
    let at = leg_point_mm(id, here, next, portal, cost.saturating_sub(left), cost);
    let edge = Some(Edge { next, portal, at });
    Ok(Whereabouts { here, edge })
}

/// Kann es jetzt Agenten in LOD 0 geben? Solange ja, rechnet `run_until` jeden
/// Tick: Wer unterwegs ist, kommt einem Fokus auch ohne Ereignis näher.
pub(crate) fn lod0_active(world: &World) -> bool {
    let inputs = world.resource::<SimInputs>();
    inputs.time_scale == TimeScale::X1
        && (inputs.player_pose.is_some() || inputs.focus.is_some())
        && world.contains_resource::<Nav>()
}

/// Pose des Spielers (Augenhöhe) und Fokus des Beobachters mit ihrem Gebäude.
fn focus_points(world: &World, nav: &Nav) -> Vec<FocusPoint> {
    let inputs = world.resource::<SimInputs>();
    let places = world.resource::<PlaceIndex>();
    let pose = inputs.player_pose.map(|pose| pose.position);
    [pose, inputs.focus]
        .into_iter()
        .flatten()
        .map(|position| {
            let pos_mm = world_to_mm(position);
            let place = place_at(pos_mm, nav.geometry.places.iter().map(NavPlace::place_box));
            FocusPoint {
                pos_mm,
                building: place.and_then(|p| places.meta(p)?.building_id.clone()),
            }
        })
        .collect()
}

/// Quadrat des waagerechten Abstands zum nächsten Fokus, wenn der Agent für
/// LOD 0 geeignet ist.
fn eligible(
    world: &World,
    focus: &[FocusPoint],
    id: AgentId,
    (at, level): (&Whereabouts, LodLevel),
) -> Option<i64> {
    let shown = at.shown_mm(id);
    let distance2 = focus
        .iter()
        .map(|f| {
            [0, 2]
                .map(|k| (i64::from(shown[k]) - i64::from(f.pos_mm[k])).pow(2))
                .iter()
                .sum::<i64>()
        })
        .min()?;
    let limit = match level {
        LodLevel::Full => LOD0_RELEASE_MM,
        LodLevel::Abstract => LOD0_RADIUS_MM,
    };
    let places = world.resource::<PlaceIndex>();
    let near = |place: &NavPlace| {
        let building = places
            .meta(place.place)
            .and_then(|m| m.building_id.as_ref());
        match building {
            Some(_) => focus.iter().any(|f| f.building.as_ref() == building),
            None => distance2 <= limit * limit,
        }
    };
    let next = at.edge.as_ref().map(|edge| edge.next);
    (near(at.here) || next.is_some_and(near)).then_some(distance2)
}

/// Wer in diesem Tick in LOD 0 gehört, und wie viele das Budget abweist. Ohne
/// die von Tests gehaltenen.
fn chosen(world: &World) -> (BTreeSet<AgentId>, usize) {
    let nav = world.resource::<Nav>();
    let focus = focus_points(world, nav);
    let mut candidates: Vec<(i64, AgentId)> = world
        .resource::<AgentIndex>()
        .0
        .iter()
        .filter(|&(&id, _)| !is_pinned(world, id))
        .filter_map(|(&id, &entity)| {
            let distance2 = match world.get::<PlayerControlled>(entity) {
                None => {
                    let at = whereabouts(world, nav, id, entity).ok()?;
                    let level = world.get::<SimLod>(entity)?.level;
                    eligible(world, &focus, id, (&at, level))?
                }
                // Von Hand ist sein Körper der First-Person-Controller.
                Some(_) if by_hand(world, entity) => return None,
                Some(_) => whereabouts(world, nav, id, entity).ok().map(|_| 0)?,
            };
            Some((distance2, id))
        })
        .collect();
    let leaving = world.resource::<Departures>().iter();
    candidates.extend(leaving.filter_map(|(id, departure)| {
        let at = departure_at(world, nav, id, departure).ok()?;
        let level = match departure.body {
            Some(_) => LodLevel::Full,
            None => LodLevel::Abstract,
        };
        let distance2 = eligible(world, &focus, id, (&at, level))?;
        (!is_pinned(world, id)).then_some((distance2, id))
    }));
    candidates.sort_unstable();
    let over = candidates.len().saturating_sub(LOD0_BUDGET);
    candidates.truncate(LOD0_BUDGET);
    (candidates.into_iter().map(|(_, id)| id).collect(), over)
}

/// Weist die Stufen zu. Läuft in jedem Tick gleich nach den Intents; erst alle
/// Abstufungen, dann alle Aufstufungen, je nach `AgentId`.
pub(crate) fn assign_lod(world: &mut World) {
    let active = lod0_active(world);
    if !active && world.resource::<FullCount>().0 == 0 {
        return;
    }
    let (mut chosen, over) = if active {
        chosen(world)
    } else {
        Default::default()
    };
    let mut query = world.query_filtered::<(Entity, &Agent), With<Body>>();
    let mut full: Vec<(AgentId, Entity)> = query.iter(world).map(|(e, a)| (a.id, e)).collect();
    full.sort_unstable_by_key(|&(id, _)| id);
    for (id, entity) in full {
        // Wer bleibt, ist schon oben.
        if !chosen.remove(&id) && !is_pinned(world, id) {
            demote(world, entity);
        }
    }
    let leaving = world.resource::<Departures>().0.iter();
    let leaving = leaving.filter(|(_, d)| d.body.is_some());
    let leaving: Vec<AgentId> = leaving.map(|(&id, _)| id).collect();
    for id in leaving {
        if !chosen.remove(&id) && !is_pinned(world, id) {
            with_departure(world, id, |world, departure| {
                departing::drop_body(world, departure);
            });
            world.resource_mut::<LodStats>().demotions += 1;
        }
    }
    for id in chosen {
        let entity = world.resource::<AgentIndex>().0.get(&id).copied();
        let promoted = match entity {
            Some(entity) => promote(world, id, entity),
            None => with_departure(world, id, |world, departure| {
                promote_departure(world, id, departure)
            }),
        };
        debug_assert_eq!(promoted, Ok(()), "{id} ist geeignet");
    }
    let any = world.resource::<FullCount>().0 > 0;
    let mut stats = world.resource_mut::<LodStats>();
    stats.over_budget += over as u64;
    stats.full_ticks += u64::from(any);
}

/// Hebt einen Agenten in LOD 0. In Ruhe steht der Körper am Slot, an dem der
/// Agent gerade ist, sonst am Standpunkt. Unterwegs beginnt er auf dem Netz neben
/// dem Punkt, den LOD 2 zeigte, und geht von dort in der restlichen Zeit der
/// Kante weiter, begrenzt durch die Tempo-Klemme. Wer schon einen Körper hat,
/// bleibt unverändert.
pub(crate) fn promote(world: &mut World, id: AgentId, entity: Entity) -> Result<(), LodError> {
    if world.get::<Body>(entity).is_some() {
        return Ok(());
    }
    let nav = world.get_resource::<Nav>().ok_or(LodError::NoNav)?;
    let at = whereabouts(world, nav, id, entity)?;
    let from = at.here.place;
    let mut offset = None;
    let body = if let Some(edge) = &at.edge {
        let (body, by) = body_on_edge(nav, id, at.here, edge);
        offset = Some(by);
        body
    } else {
        slot_body(world, nav, id, entity, at.here).unwrap_or_else(|| {
            let point = nav.standpoint(id, at.here);
            Body::standing(point, 0, Some(at.here.tile))
        })
    };
    raise(world, entity, body);
    if let Some(offset) = offset {
        note_en_route(world, offset);
        // Auch im Tick der Ankunft: Nur dieser Aufruf führt den Körper auf der
        // letzten Kante noch zum Slot.
        start_edge(world, id, entity, from);
    }
    Ok(())
}

/// Körper auf dem Netz neben dem Punkt der Kante, den LOD 2 zeigt, und sein waagerechter
/// Abstand dazu.
fn body_on_edge(nav: &Nav, id: AgentId, here: &NavPlace, edge: &Edge) -> (Body, u64) {
    let nearest = |tile, p| nav.nearest(tile, p);
    let on_mesh = project_leg_point(here, edge.next, edge.portal, edge.at, nearest);
    let (shown, beyond) = edge.at;
    let (pos, tile) = on_mesh.unwrap_or_else(|| {
        let side = if beyond { edge.next } else { here };
        (nav.standpoint(id, side), side.tile)
    });
    let [dx, dz] = [0, 2].map(|k| u64::from(pos[k].abs_diff(shown[k])));
    let offset = (dx * dx + dz * dz).isqrt();
    (Body::standing(pos, 0, Some(tile)), offset)
}

fn note_en_route(world: &mut World, offset: u64) {
    let mut stats = world.resource_mut::<LodStats>();
    stats.promoted_en_route += 1;
    stats.max_promote_offset_mm = stats.max_promote_offset_mm.max(offset);
}

/// Führt `f` mit dem Ausgezogenen `id` aus, der solange nicht in der Welt steht.
fn with_departure<R>(
    world: &mut World,
    id: AgentId,
    f: impl FnOnce(&mut World, &mut Departure) -> R,
) -> R {
    world.resource_scope(|world, mut departures: Mut<Departures>| {
        f(world, departures.0.get_mut(&id).expect("ausgezogen"))
    })
}

/// Wie [`promote`] für einen Ausgezogenen. Wer wartet, steht am Standpunkt.
fn promote_departure(
    world: &mut World,
    id: AgentId,
    departure: &mut Departure,
) -> Result<(), LodError> {
    let nav = world.get_resource::<Nav>().ok_or(LodError::NoNav)?;
    let at = departure_at(world, nav, id, departure)?;
    let (body, offset) = match &at.edge {
        Some(edge) => {
            let (body, offset) = body_on_edge(nav, id, at.here, edge);
            (body, Some(offset))
        }
        None => {
            let point = nav.standpoint(id, at.here);
            (Body::standing(point, 0, Some(at.here.tile)), None)
        }
    };
    departure.body = Some(body);
    world.resource_mut::<FullCount>().0 += 1;
    world.resource_mut::<LodStats>().promotions += 1;
    if let Some(offset) = offset {
        note_en_route(world, offset);
        // Im Tick der Ankunft ist der Rest der Kante keine Zeit mehr; die nächste
        // beginnt gleich in der Ausführung.
        departing::start_leg(world, id, departure);
    }
    Ok(())
}

/// Gibt einem Agenten den Körper `body`.
fn raise(world: &mut World, entity: Entity, body: Body) {
    world.entity_mut(entity).insert(body);
    set_level(world, entity, LodLevel::Full);
    world.resource_mut::<FullCount>().0 += 1;
    world.resource_mut::<LodStats>().promotions += 1;
}

/// Hebt den Spieler beim Einschalten des Autopilot in LOD 0. Der Körper steht dort, wo
/// der Spieler mit dem Fuß `foot` steht, auf dem Netz seines Orts oder am Slot, den er
/// benutzt, je nachdem, was näher ist. Der Ort folgt aus der Augenhöhe und wechselt auf
/// der Treppe vor dem Fuß; der Lauf gehört ganz zur unteren Kachel. Deshalb zählen auch
/// die Kacheln, zu denen eine Treppe führt.
///
/// Von dort geht er zum Slot seiner Interaktion; ansteht oder untätig ist, wen
/// [`advance_bodies`] führt.
pub(crate) fn promote_at(world: &mut World, id: AgentId, entity: Entity, foot: [i32; 3]) {
    let Some(body) = body_near(world, id, entity, foot) else {
        return;
    };
    let offset = distance2(body.pos_mm, foot).isqrt();
    raise(world, entity, body);
    let mut stats = world.resource_mut::<LodStats>();
    stats.max_engage_offset_mm = stats.max_engage_offset_mm.max(offset);
    if let Some((object, slot)) = used_slot(world, entity) {
        walk_to_slot(world, id, entity, object, &slot);
    }
}

fn body_near(world: &World, id: AgentId, entity: Entity, foot: [i32; 3]) -> Option<Body> {
    let nav = world.get_resource::<Nav>()?;
    let at = whereabouts(world, nav, id, entity).ok()?;
    if at.edge.is_some() || world.get::<Body>(entity).is_some() {
        return None;
    }
    let here = at.here;
    let stairs = nav.geometry.portals.iter().filter_map(|portal| {
        let other = match here.place {
            place if place == portal.a => portal.b,
            place if place == portal.b => portal.a,
            _ => return None,
        };
        (portal.kind == EdgeKind::Stairs).then_some(nav.geometry.place(other)?.tile)
    });
    let on_mesh = |tile| Some(Body::standing(nav.nearest(tile, foot)?, 0, Some(tile)));
    let mesh = std::iter::once(here.tile).chain(stairs).filter_map(on_mesh);
    slot_body(world, nav, id, entity, here)
        .into_iter()
        .chain(mesh)
        .min_by_key(|body| distance2(body.pos_mm, foot))
}

/// Quadrat des räumlichen Abstands.
fn distance2(a: [i32; 3], b: [i32; 3]) -> u64 {
    let squares = (0..3).map(|k| u64::from(a[k].abs_diff(b[k])).pow(2));
    squares.sum()
}

/// Nimmt einem Agenten den Körper. Reise, Interaktion und Weckzeit bleiben.
fn demote(world: &mut World, entity: Entity) {
    world.entity_mut(entity).remove::<Body>();
    set_level(world, entity, LodLevel::Abstract);
    world.resource_mut::<FullCount>().0 -= 1;
    world.resource_mut::<LodStats>().demotions += 1;
}

/// Der Agent ist plötzlich woanders (Räumung des Spielers, Notiz 0070): Sein Körper
/// verschwindet, der nächste Tick hebt ihn am neuen Ort wieder.
pub(crate) fn forget_body(world: &mut World, entity: Entity) {
    if world.get::<Body>(entity).is_some() {
        demote(world, entity);
    }
}

fn set_level(world: &mut World, entity: Entity, level: LodLevel) {
    if let Some(mut lod) = world.get_mut::<SimLod>(entity) {
        lod.level = level;
    }
}

/// Körper am Slot, an dem der Agent in `here` gerade ist.
fn slot_body(
    world: &World,
    nav: &Nav,
    id: AgentId,
    entity: Entity,
    here: &NavPlace,
) -> Option<Body> {
    let index = current_slot(world, nav, id, entity, here.place)?;
    let slot = nav.slot(index);
    Some(Body {
        at_slot: Some(index),
        ..Body::standing(slot.point_mm, slot.yaw_cdeg, Some(here.tile))
    })
}

/// Körper, den ein ruhender Agent in LOD 2 beim Aufstufen am Slot bekäme.
/// `None`, wenn er schon einen Körper hat, unterwegs ist oder ohne Slot am
/// Standpunkt steht, ebenso ohne Navigation und Kachel. Liest nur.
pub(crate) fn resting_body(world: &World, id: AgentId) -> Option<Body> {
    let nav = world.get_resource::<Nav>()?;
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    if world.get::<Body>(entity).is_some() {
        return None;
    }
    let at = whereabouts(world, nav, id, entity).ok()?;
    match at.edge {
        Some(_) => None,
        None => slot_body(world, nav, id, entity, at.here),
    }
}

/// Slot, an dem der Agent laut Simulation gerade ist: der laufenden
/// Interaktion, der Warteplatz oder des Wartens auf Mitakteure.
fn current_slot(
    world: &World,
    nav: &Nav,
    id: AgentId,
    entity: Entity,
    place: PlaceId,
) -> Option<u32> {
    let (object, slot) = used_slot(world, entity).or_else(|| waiting_place(world, id, entity))?;
    nav.slot_at(object, &slot, place)
}

/// Objekt und Slot der laufenden Interaktion oder des Wartens auf Mitakteure.
fn used_slot(world: &World, entity: Entity) -> Option<(ObjectId, String)> {
    if let Some(active) = world.get::<ActiveInteraction>(entity) {
        return Some((active.object_id, active.slot.clone()));
    }
    let task = world.get::<CurrentTask>(entity)?;
    let target = task.target.as_ref()?;
    matches!(task.phase, TaskPhase::AwaitingPartners { .. })
        .then(|| (target.object_id, target.slot.clone()))
}

/// Hält ein Test diesen Agenten in LOD 0?
#[cfg(any(test, feature = "test-hooks"))]
fn is_pinned(world: &World, id: AgentId) -> bool {
    let pins = world.get_resource::<hooks::LodPins>();
    pins.is_some_and(|pins| pins.0.contains(&id))
}

#[cfg(not(any(test, feature = "test-hooks")))]
const fn is_pinned(_: &World, _: AgentId) -> bool {
    false
}
