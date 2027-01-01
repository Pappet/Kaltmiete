//! Wege der Körper in LOD 0 (Issue #119): Navigation der Welt, Wegbau je
//! Kante des Ortsgraphen und Zähler dazu.
//!
//! Die Simulation bestimmt Orte und Zeiten; hier entsteht nur die Strecke, die
//! ein [`Body`] in dieser Zeit geht. Ohne Agenten in LOD 0 tut dieses Modul
//! nichts, und nichts davon geht in den Zustands-Hash ein außer dem Körper
//! selbst.
//!
//! Neue Wege gibt es aus der Ausführung (`execution`): entlang einer Kante
//! (Abfahrt, Folgekante, `start_edge`) und im Raum zum Slot einer Interaktion
//! (`walk_to_slot`). In `advance_bodies` rückt vor, wer ansteht, und wer an
//! einem Slot nichts mehr zu tun hat, geht zu einem freien Ruhepunkt: seinem
//! Standpunkt oder einem Punkt daneben. Steht ein Untätiger dort jemandem zu
//! nah, weicht er aus. Wen ein Abbruch auf der Kante stehen ließ, der geht nach
//! kurzer Zeit heim, zu einem Ruhepunkt in seinem Ort. Kanten ohne
//! Übergabepunkte (Tram, Orte ohne Kachel) haben keinen Weg; der Körper wird
//! bei der Ankunft umgesetzt (`arrive_without_path`).
//!
//! Wen die Simulation bei der Ankunft nicht hineinlässt, dessen Körper bleibt
//! schon vor der Tür stehen (Issue #158, [`wait_at_door`]).
//!
//! Wer einen Körper hat, bestimmt [`lod`] (Issue #120).

use crate::ai::{Location, PlaceIndex, Routes, agent_access};
use crate::body::{Body, LegPath, MAX_COORD_MM, mm_to_world, world_to_mm};
use crate::components::Agent;
use crate::execution::{CurrentTask, TaskPhase, current_step};
use crate::goods::ground::point;
use crate::goods::{ItemLocation, Items};
use crate::objects::ActiveInteraction;
use crate::population::object_id;
use crate::queues::{Queues, capacity, select_queue, waiting_slot};
use crate::scheduler::{AgentIndex, SimLod};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, StepDef};
use city_core::{AgentId, ItemId, ObjectId, PlaceId, SimTime};
use city_nav::geometry::{
    NavGeometry, NavPlace, NavPortal, NavSlot, SIDE_RADIUS_MM, side_points, standpoint_mm,
};
use city_nav::{EdgeKind, NavBackend, NavError, NavMeshData, TileId, WALK_TICKS_PER_METER};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use thiserror::Error;

/// Warum [`crate::SimWorld::set_nav`] die Navigation ablehnt.
#[derive(Debug, Error)]
pub enum NavSetupError {
    #[error("Kachel {tile:?}: {source}")]
    Build { tile: TileId, source: NavError },
    #[error("{what} liegt außerhalb von ±{MAX_COORD_MM} mm")]
    OutOfRange { what: String },
    #[error("Navigation lässt sich nicht wechseln, solange Agenten in LOD 0 sind")]
    BodiesPresent,
}

/// Warum ein Agent nicht in LOD 0 wechseln kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum LodError {
    #[error("unbekannter Agent {0:?}")]
    UnknownAgent(AgentId),
    #[error("keine Navigation gesetzt (`set_nav`)")]
    NoNav,
    #[error("der Ort des Agenten hat keine Nav-Kachel")]
    NoTile,
    #[error("der Agent ist unterwegs")]
    Travelling,
    #[error("die Kante des Agenten hat keinen Körperweg (Tram)")]
    NoPath,
}

/// Ende eines Wegs im Zielort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegEnd {
    /// Standpunkt des Agenten ([`standpoint_mm`]).
    Standpoint,
    /// Slot, Index in [`NavGeometry::slots`].
    Slot(u32),
    /// Punkt auf dem Netz: Ruhepunkt eines Untätigen, sein Standpunkt oder ein Punkt
    /// daneben, oder die Stelle neben einem Gegenstand, den er aufhebt.
    Rest([i32; 3]),
}

/// Grundriss eines Weltpunkts.
const fn plan([x, _, z]: [i32; 3]) -> [i32; 2] {
    [x, z]
}

/// Quadrat des waagerechten Abstands.
fn plan_distance2(a: [i32; 3], b: [i32; 3]) -> u64 {
    let [dx, dz] = [0, 2].map(|k| u64::from(a[k].abs_diff(b[k])));
    dx * dx + dz * dz
}

/// Navigation der Welt: Geometrie und die daraus gebauten Netze. Abgeleitet,
/// geht nicht in den Hash ein.
#[derive(Resource)]
pub(crate) struct Nav {
    backend: Arc<dyn NavBackend>,
    geometry: NavGeometry,
    meshes: BTreeMap<TileId, NavMeshData>,
    place_by_tile: BTreeMap<TileId, PlaceId>,
    slot_by_object: BTreeMap<(ObjectId, String), u32>,
    /// Prüfsumme der Geometrie, siehe [`Nav::fingerprint`].
    fingerprint: u64,
}

/// Ab dieser Höhe über dem Antritt steht ein Körper auf der Treppe. Darunter
/// kann er auch auf ebenem Boden stehen: Die Zellen eines Netzes liegen dort
/// bis zu 80 mm neben der Bodenhöhe.
const ON_STAIRS_MM: i32 = 100;

/// Verzug in Ticks (12 s bei 1×), ab dem ein Körper als festhängend zählt.
pub const LATE_TICKS: u64 = 360;

/// Abstand, den Untätige zu Stehenden halten: zwei Kapseln (Radius 0,28 m) und
/// etwas Luft.
pub const REST_GAP_MM: i32 = 600;

/// So weit vor den Füßen legt ein Körper etwas ab, und so nah stellt er sich dazu (mm).
const FEET_AHEAD_MM: i32 = 400;

/// So oft prüfen Untätige, ob ihnen jemand zu nah steht oder ein Abbruch auf
/// der Kante sie stehen ließ (1,6 s bei 1×).
pub const REST_CHECK_TICKS: u64 = 48;

/// So nah kommt ein Abgewiesener der Mitte einer Tür: Radius der Kapsel (0,28 m),
/// halbe Zarge (0,11 m) und etwas Luft. Er hält im ersten Tick darunter, also
/// höchstens [`crate::body::MAX_MM_PER_TICK`] näher. Geht die Tür erst zu, wenn er
/// schon näher ist, hält er auf der Stelle.
pub const DOOR_STOP_MM: i32 = 600;

/// Zahl der Agenten in LOD 0 (mit [`Body`]). Solange sie nicht 0 ist, springt
/// `run_until` nicht. Nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub(crate) struct FullCount(pub u32);

/// Zähler der Körperwege seit dem Start. Nur Statistik, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavStats {
    /// Wege innerhalb eines Raums zu einem Slot (Slot-Wechsel, Schlange).
    pub inner: u64,
    /// Wege Untätiger vom Slot zu einem Ruhepunkt.
    pub idle: u64,
    /// Wege entlang einer Kante.
    pub edges: u64,
    /// Davon mit verschobener Ankunft (Tempo-Klemme).
    pub clamped: u64,
    /// Davon mit weiterer Kante danach.
    pub clamped_with_next: u64,
    /// Größter Verzug eines Körpers gegenüber `leg_arrival`; nach einem
    /// Aufstufen unterwegs auch mehr, denn der Rest der Zeit reicht dann oft
    /// nicht für den ganzen Weg.
    pub max_lag_ticks: u64,
    /// Stücke ohne Weg des Backends, gerade ersetzt, auch wenn nur das letzte
    /// Stück durch eine Tür fehlt.
    pub fallbacks: u64,
    /// Körper ohne Weg zu ihrem Ort, die umgesetzt wurden.
    pub resyncs: u64,
    /// Wege, deren Task endete, bevor der Körper ankam.
    pub cut_short: u64,
    /// Zugangspunkte und Ziele, die unerreichbar waren und durch einen
    /// begehbaren Punkt daneben ersetzt wurden.
    pub displaced: u64,
    /// Wege einer Kante, auf denen der Körper mehr als [`LATE_TICKS`] nach der
    /// Simulation ankommt.
    pub late: u64,
    /// Der letzte Festhänger.
    pub last_stuck: Option<Stuck>,
    /// Wege Untätiger, die jemandem ausweichen.
    pub sidesteps: u64,
    /// Suchen Untätiger nach einem Ruhepunkt, bei denen keiner frei war.
    pub crowded: u64,
    /// Wege Untätiger nach Hause, die ein Abbruch auf der Kante stehen ließ.
    pub sent_home: u64,
    /// Wege einer Kante, die vor einer verschlossenen Tür endeten.
    pub turned_away: u64,
}

impl NavStats {
    /// Festhänger: So oft war ein Körper sichtbar falsch, durch Wände, mit
    /// einem Sprung oder weit hinter seinem Agenten.
    pub const fn stuck(&self) -> u64 {
        self.fallbacks + self.resyncs + self.late
    }
}

/// Wo, wann und warum ein Körper festhing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stuck {
    pub at: SimTime,
    pub agent: AgentId,
    pub place: PlaceId,
    pub kind: StuckKind,
}

/// Art eines Festhängers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StuckKind {
    /// Ersatzstrecke; der Ort ist der, in dem kein Weg führte.
    Fallback,
    /// Abgleich; der Ort ist der, in den der Körper gesetzt wurde.
    Resync,
    /// Verzug über [`LATE_TICKS`]; der Ort ist das Ziel der Kante.
    Late,
}

/// Ergebnis des Wegbaus. `leg` beginnt am Körper bzw. nach einem Abgleich an
/// `resync`.
struct Built {
    leg: LegPath,
    resync: Option<([i32; 3], TileId)>,
    fallbacks: u64,
    /// Kachel der letzten Ersatzstrecke.
    fallback_in: Option<TileId>,
    displaced: u64,
}

impl Nav {
    pub(crate) fn new(
        backend: Arc<dyn NavBackend>,
        geometry: NavGeometry,
    ) -> Result<Self, NavSetupError> {
        check_range(&geometry)?;
        let mut meshes = BTreeMap::new();
        for t in &geometry.tiles {
            let mesh = backend
                .build(&t.input, &geometry.settings)
                .map_err(|source| NavSetupError::Build {
                    tile: t.tile,
                    source,
                })?;
            meshes.insert(t.tile, mesh);
        }
        let place_by_tile = geometry.places.iter().map(|p| (p.tile, p.place)).collect();
        let slot_by_object = geometry
            .slots
            .iter()
            .zip(0..)
            .map(|(s, i)| {
                let object = object_id(&s.district, &s.object_key);
                ((object, s.slot.clone()), i)
            })
            .collect();
        let fingerprint = crate::determinism::fingerprint(&geometry);
        Ok(Self {
            backend,
            fingerprint,
            geometry,
            meshes,
            place_by_tile,
            slot_by_object,
        })
    }

    /// Prüfsumme der Geometrie. Körper nennen Kacheln und Slots mit Nummern, die
    /// nur bei gleicher Prüfsumme dasselbe bedeuten (Speicherstand, Notiz 0051).
    pub(crate) fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    fn slot(&self, slot: u32) -> &NavSlot {
        &self.geometry.slots[slot as usize]
    }

    /// Slot eines Objekts, sofern er in `place` liegt.
    pub(crate) fn slot_at(&self, object: ObjectId, slot: &str, place: PlaceId) -> Option<u32> {
        let &index = self.slot_by_object.get(&(object, slot.to_owned()))?;
        (self.slot(index).place == place).then_some(index)
    }

    /// Portal mit Übergabepunkten für `from → to`. `None` heißt: Kante ohne
    /// Körperweg (Tram, Ort ohne Kachel).
    fn crossing(&self, from: PlaceId, to: PlaceId) -> Option<&NavPortal> {
        self.geometry.place(from)?;
        self.geometry.place(to)?;
        self.geometry
            .portal_between(from, to)
            .filter(|p| p.points.len() >= 2)
    }

    /// Orte, durch die ein Körper von `start` nach `goal` geht, beide
    /// eingeschlossen: die Folge mit den wenigsten Kanten mit Körperweg, unter
    /// gleich kurzen die zuerst gefundene (`pair_portal` ist sortiert). `None`,
    /// wenn es keine gibt, etwa weil nur eine Tram dazwischen liegt.
    fn places_between(&self, start: PlaceId, goal: PlaceId) -> Option<Vec<PlaceId>> {
        let pairs = &self.geometry.pair_portal;
        let mut previous = BTreeMap::from([(start, start)]);
        let mut open = VecDeque::from([start]);
        while !previous.contains_key(&goal) {
            let here = open.pop_front()?;
            let first = pairs.partition_point(|&((from, _), _)| from < here);
            let edges = pairs[first..].iter().map(|&(pair, _)| pair);
            for (_, next) in edges.take_while(|&(from, _)| from == here) {
                if !previous.contains_key(&next) && self.crossing(here, next).is_some() {
                    previous.insert(next, here);
                    open.push_back(next);
                }
            }
        }
        let mut route = vec![goal];
        while route[0] != start {
            route.insert(0, previous[&route[0]]);
        }
        Some(route)
    }

    /// Standpunkt von `agent` auf dem Netz von `place`.
    fn standpoint(&self, agent: AgentId, place: &NavPlace) -> [i32; 3] {
        let p = standpoint_mm(agent, place);
        self.nearest(place.tile, p).unwrap_or(p)
    }

    fn nearest(&self, tile: TileId, p: [i32; 3]) -> Option<[i32; 3]> {
        let mesh = self.meshes.get(&tile)?;
        self.backend
            .nearest_walkable(mesh, mm_to_world(p))
            .map(world_to_mm)
    }

    /// Punkte auf dem Netz von `tile`, waagerecht höchstens
    /// [`SIDE_RADIUS_MM`] von `center` entfernt: erst der nächste zu `center`,
    /// dann die zu den Ausweichpunkten ([`side_points`]).
    fn around(&self, tile: TileId, center: [i32; 3]) -> impl Iterator<Item = [i32; 3]> + '_ {
        let reach = u64::from(SIDE_RADIUS_MM.unsigned_abs());
        std::iter::once(center)
            .chain(side_points(center))
            .filter_map(move |p| self.nearest(tile, p))
            .filter(move |&p| plan_distance2(p, center) <= reach * reach)
    }

    /// Ruhepunkte eines Untätigen mit dem Standpunkt `home`, für die `free` gilt,
    /// der nächste zuerst: `home` und die Rasterpunkte daneben
    /// ([`side_points`]), die auf dem Netz liegen, Platz haben wie ein
    /// Standpunkt und von `home` gerade erreichbar sind. Sonst läge der Punkt
    /// hinter einem Möbel. Das Netz fragt die Suche zuletzt, denn jede Frage
    /// dekodiert die Kachel.
    fn rest_points<'a>(
        &'a self,
        place: &'a NavPlace,
        home: [i32; 3],
        free: impl Fn([i32; 3]) -> bool + Copy + 'a,
    ) -> impl Iterator<Item = [i32; 3]> + 'a {
        let on_mesh = move |p: [i32; 3]| {
            let near = self.nearest(place.tile, p)?;
            (plan(near) == plan(p)).then_some(near)
        };
        let beside = side_points(home)
            .filter(move |&p| place.has_room_at(p) && free(p))
            .filter_map(on_mesh)
            .filter(move |&p| self.is_straight(place.tile, home, p));
        std::iter::once(home)
            .filter(move |&p| free(p))
            .chain(beside)
    }

    /// Ließ ein Abbruch auf der Kante den Untätigen stehen? Er steht dann ohne
    /// Weg und Slot in einem anderen Ort als sein Agent oder abseits seiner
    /// Ruhepunkte. Ob von `home` ein gerader Weg zu ihm führt, zählt hier nicht:
    /// Zufällig trifft kaum jemand das Raster. So fragt fast nur ein
    /// Gestrandeter das Netz, auch wenn viele nebeneinander ruhen.
    fn is_stranded(&self, agent: AgentId, place: &NavPlace, body: &Body) -> bool {
        if body.leg.is_some() || body.at_slot.is_some() {
            return false;
        }
        let p = body.pos_mm;
        let rests_at = |home: [i32; 3]| {
            let beside = || side_points(home).any(|q| plan(q) == plan(p));
            plan(home) == plan(p) || place.has_room_at(p) && beside()
        };
        body.tile != Some(place.tile)
            || !rests_at(standpoint_mm(agent, place)) && !rests_at(self.standpoint(agent, place))
    }

    fn is_straight(&self, tile: TileId, a: [i32; 3], b: [i32; 3]) -> bool {
        self.inner_points(tile, a, b)
            .is_some_and(|inner| inner.is_empty())
    }

    /// Weg in einer Kachel ohne seine Endpunkte.
    fn inner_points(&self, tile: TileId, a: [i32; 3], b: [i32; 3]) -> Option<Vec<[i32; 3]>> {
        let mesh = self.meshes.get(&tile)?;
        let path =
            self.backend
                .find_path(mesh, mm_to_world(a), mm_to_world(b), &self.geometry.agent)?;
        let n = path.points.len();
        let inner = path.points.get(1..n.saturating_sub(1)).unwrap_or(&[]);
        Some(inner.iter().map(|&p| world_to_mm(p)).collect())
    }

    /// Weg des Körpers aus dem Ort `from` nach `to` (oder innerhalb von
    /// `from`, wenn beide gleich sind) bis `end`, Dauer `ticks(länge)`. `None`,
    /// wenn die Kante keinen Körperweg hat. Der Körper muss auf `depart`
    /// ausgewertet sein ([`Body::settle_body`]).
    fn build_leg(
        &self,
        agent: AgentId,
        body: &Body,
        (from, to): (PlaceId, PlaceId),
        end: LegEnd,
        depart: SimTime,
        ticks: impl FnOnce(u64) -> u64,
    ) -> Option<Built> {
        let (from_place, to_place) = (self.geometry.place(from)?, self.geometry.place(to)?);
        if from != to {
            self.crossing(from, to)?;
        }
        // Der Körper kann hinter der Simulation liegen (Klemme) oder in einem
        // Ort stehen, den der Agent nicht betreten hat. Er geht dann erst
        // durch die Orte dazwischen; nur ohne solche Folge wird er umgesetzt.
        let mut start = body.clone();
        let mut resync = None;
        let behind = body
            .tile
            .and_then(|t| self.place_by_tile.get(&t))
            .and_then(|&place| self.places_between(place, from));
        let mut route = behind.unwrap_or_else(|| {
            let at = self.standpoint(agent, from_place);
            resync = Some((at, from_place.tile));
            start.relocate(at, Some(from_place.tile));
            vec![from]
        });
        // Steht er schon im Zielort oder kommt er hindurch, bleibt er dort.
        match route.iter().position(|&place| place == to) {
            Some(i) => route.truncate(i + 1),
            None => route.push(to),
        }
        let mut stages = Vec::new();
        for pair in route.windows(2) {
            let tile = self.geometry.place(pair[0])?.tile;
            let portal = self.crossing(pair[0], pair[1])?;
            let mut crossing = crossing_stages(portal, tile);
            // Wer auf der Treppe steht, geht nicht erst hinunter zum Antritt.
            if stages.is_empty() && is_on_stairs(&start, portal, tile) {
                crossing.remove(0);
            }
            stages.extend(crossing);
        }
        let (end_slot, targets) = match end {
            LegEnd::Standpoint => (None, vec![self.standpoint(agent, to_place)]),
            LegEnd::Slot(slot) => (Some(slot), self.access_points(slot)),
            LegEnd::Rest(point) => (None, vec![point]),
        };
        stages.push(Stage::Walk {
            tile: to_place.tile,
            targets,
        });
        if let Some(slot) = end_slot {
            stages.push(Stage::Fixed(self.slot(slot).point_mm));
        }

        let mut path = PathBuilder::new(self, start.pos_mm);
        path.leave_body(&start, &stages[0]);
        for (i, stage) in stages.iter().enumerate() {
            match stage {
                // Auf eine Tür folgt der Weg dahinter, auf das Endstück zum
                // Slot nichts mehr.
                Stage::Walk { tile, targets } => {
                    let crosses = matches!(stages[i + 1..], [Stage::Fixed(_), _, ..]);
                    path.walk(*tile, targets, crosses);
                }
                Stage::Fixed(p) => path.line(*p, None),
            }
        }
        let PathBuilder {
            points,
            tiles,
            fallbacks,
            fallback_in,
            displaced,
            ..
        } = path;
        let mut leg = LegPath::new(depart, 1, points, tiles, Some(to_place.tile), end_slot);
        leg.arrive = depart + ticks(leg.total_mm()).max(1);
        Some(Built {
            leg,
            resync,
            fallbacks,
            fallback_in,
            displaced,
        })
    }

    /// Der Körper geht die Kante `from → next` bis `leg_arrival`, begrenzt durch die
    /// Tempo-Klemme. `last`: Danach folgt keine mehr.
    #[allow(clippy::too_many_arguments)]
    fn walk_edge(
        &self,
        id: AgentId,
        body: &mut Body,
        (from, next): (PlaceId, PlaceId),
        end: LegEnd,
        leg_arrival: SimTime,
        last: bool,
        now: SimTime,
        stats: &mut NavStats,
    ) {
        body.leg = None;
        let ticks = leg_arrival - now;
        let Some(mut built) = self.build_leg(id, body, (from, next), end, now, |_| ticks) else {
            return;
        };
        stats.edges += 1;
        if built.leg.clamp_speed() {
            stats.clamped += 1;
            stats.clamped_with_next += u64::from(!last);
            let lag = built.leg.arrive.ticks().saturating_sub(leg_arrival.ticks());
            stats.max_lag_ticks = stats.max_lag_ticks.max(lag);
            if lag > LATE_TICKS {
                stats.late += 1;
                stats.last_stuck = Some(Stuck {
                    at: now,
                    agent: id,
                    place: next,
                    kind: StuckKind::Late,
                });
            }
        }
        install(self, id, body, built, stats);
    }

    /// Zugangspunkte eines Slots auf Bodenhöhe, der erste zuerst. Ohne
    /// Zugangspunkt der begehbare Punkt, der ihm am nächsten liegt.
    fn access_points(&self, slot: u32) -> Vec<[i32; 3]> {
        let slot = self.slot(slot);
        let Some(place) = self.geometry.place(slot.place) else {
            return vec![slot.point_mm];
        };
        if slot.access_mm.is_empty() {
            let p = self.nearest(place.tile, slot.point_mm);
            return vec![p.unwrap_or(slot.point_mm)];
        }
        slot.access_mm
            .iter()
            .map(|&[x, z]| [x, place.floor_mm, z])
            .collect()
    }
}

/// Abschnitt eines Wegs.
enum Stage {
    /// Auf dem Netz von `tile` zum ersten erreichbaren Ziel.
    Walk {
        tile: TileId,
        targets: Vec<[i32; 3]>,
    },
    /// Gerade, ohne Netz (Treppe oben, Slot-Endstück).
    Fixed([i32; 3]),
}

/// Abschnitte durch ein Portal aus der Kachel `from` bis zum ersten Punkt der
/// Kachel dahinter. Eine Treppe geht aufwärts, wenn `from` die untere Kachel
/// ist; ihr oberer Teil (Lauf 2 oben, Lochkante, Austritt) ist ein festes
/// Stück.
fn crossing_stages(portal: &NavPortal, from: TileId) -> Vec<Stage> {
    let mut points = portal.points.clone();
    if points[0].tile != Some(from) {
        points.reverse();
    }
    let mut tile = Some(from);
    let mut out = Vec::new();
    for p in points {
        // Auf dem Netz geht es nur zwischen zwei Punkten derselben Kachel.
        match p.tile {
            Some(t) if tile == Some(t) => out.push(Stage::Walk {
                tile: t,
                targets: vec![p.point_mm],
            }),
            _ => out.push(Stage::Fixed(p.point_mm)),
        }
        tile = p.tile;
    }
    out
}

/// Steht der Körper in der unteren Kachel `from` schon auf der Treppe, die
/// `portal` hinaufführt?
fn is_on_stairs(body: &Body, portal: &NavPortal, from: TileId) -> bool {
    let foot = portal.points[0];
    portal.kind == EdgeKind::Stairs
        && foot.tile == Some(from)
        && body.at_slot.is_none()
        && body.pos_mm[1] > foot.point_mm[1] + ON_STAIRS_MM
}

/// Baut den Streckenzug eines Wegs.
struct PathBuilder<'a> {
    nav: &'a Nav,
    points: Vec<[i32; 3]>,
    tiles: Vec<Option<TileId>>,
    fallbacks: u64,
    fallback_in: Option<TileId>,
    displaced: u64,
}

impl<'a> PathBuilder<'a> {
    fn new(nav: &'a Nav, start: [i32; 3]) -> Self {
        Self {
            nav,
            points: vec![start],
            tiles: Vec::new(),
            fallbacks: 0,
            fallback_in: None,
            displaced: 0,
        }
    }

    fn at(&self) -> [i32; 3] {
        self.points[self.points.len() - 1]
    }

    /// Gerade bis `to`. Ein Segment ohne Länge entfällt, außer es wechselt die
    /// Kachel: Der Körper merkt sich daran, wo er zuletzt war.
    fn line(&mut self, to: [i32; 3], tile: Option<TileId>) {
        let known = tile.is_none() || self.tiles.last() == Some(&tile);
        if to == self.at() && known {
            return;
        }
        self.points.push(to);
        self.tiles.push(tile);
    }

    /// Fester Anfang, wenn der Körper nicht auf dem Netz steht: vom Slot zum
    /// ersten Zugangspunkt, von dem aus `next` erreichbar ist. Taugt keiner,
    /// zu einem Punkt neben dem ersten (gezählt). Ohne Slot zum nächsten
    /// begehbaren Punkt.
    fn leave_body(&mut self, body: &Body, next: &Stage) {
        let pos = self.at();
        if let Some(slot) = body.at_slot {
            let access = self.nav.access_points(slot);
            let reaches = |a: &[i32; 3]| match next {
                Stage::Walk { tile, targets } => targets
                    .iter()
                    .any(|&t| self.nav.inner_points(*tile, *a, t).is_some()),
                Stage::Fixed(_) => true,
            };
            let found = access.iter().copied().find(&reaches);
            let first = found.or_else(|| {
                let place = self.nav.geometry.place(self.nav.slot(slot).place)?;
                let beside = self.nav.around(place.tile, access[0]).find(&reaches)?;
                self.displaced += 1;
                Some(beside)
            });
            self.line(first.unwrap_or(access[0]), None);
        } else if let Some(near) = body.tile.and_then(|t| self.nav.nearest(t, pos))
            && (near[0], near[2]) != (pos[0], pos[2])
        {
            self.line(near, None);
        }
    }

    /// Auf dem Netz von `tile` zum ersten erreichbaren Ziel. Ist keins
    /// erreichbar, zu einem Punkt neben dem ersten (gezählt); geht auch das
    /// nicht, gerade zum ersten. Das ist eine Ersatzstrecke, ebenso ein Punkt
    /// neben einer Tür (`crosses`): Von dort geht es ohne Netz durch das, was
    /// die Tür versperrt.
    fn walk(&mut self, tile: TileId, targets: &[[i32; 3]], crosses: bool) {
        let from = self.at();
        let path_to = |t| Some((self.nav.inner_points(tile, from, t)?, t));
        let mut found = targets.iter().copied().find_map(path_to);
        if found.is_none() {
            found = self.nav.around(tile, targets[0]).find_map(path_to);
            if found.is_some() && !crosses {
                self.displaced += 1;
            } else {
                self.fallbacks += 1;
                self.fallback_in = Some(tile);
            }
        }
        let (inner, target) = found.unwrap_or_else(|| (Vec::new(), targets[0]));
        for p in inner {
            self.line(p, Some(tile));
        }
        self.line(target, Some(tile));
    }
}

/// Alle Koordinaten müssen den Transport zum Backend verlustfrei überstehen.
fn check_range(geo: &NavGeometry) -> Result<(), NavSetupError> {
    let fits = |c: &[i32]| {
        c.iter()
            .all(|v| v.unsigned_abs() <= MAX_COORD_MM.unsigned_abs())
    };
    let bad = |what: String| Err(NavSetupError::OutOfRange { what });
    for p in &geo.places {
        if !fits(&p.rect_mm) || !fits(&[p.floor_mm]) {
            return bad(format!("Ort {:?}", p.place));
        }
    }
    for p in &geo.portals {
        let plan_fits = p.plan_mm.is_none_or(|p| fits(&p));
        if !plan_fits || !p.points.iter().all(|q| fits(&q.point_mm)) {
            return bad(format!("Portal {}", p.portal));
        }
    }
    for s in &geo.slots {
        if !fits(&s.point_mm) || !s.access_mm.iter().all(|a| fits(a)) {
            return bad(format!("Slot {}/{}/{}", s.district, s.object_key, s.slot));
        }
    }
    Ok(())
}

/// Yaw eines Slots für [`Body::settle_body`].
fn slot_yaw(nav: &Nav) -> impl Fn(u32) -> Option<i32> + '_ {
    |slot| Some(nav.slot(slot).yaw_cdeg)
}

/// Wertet den Körper von `entity` jetzt aus und gibt ihn mit der Navigation an
/// `f`. Ohne Körper passiert nichts.
fn with_body<R>(
    world: &mut World,
    entity: Entity,
    f: impl FnOnce(&Nav, &mut Body, &mut NavStats, SimTime) -> R,
) -> Option<R> {
    world.get::<Body>(entity)?;
    let now = world.resource::<Clock>().now;
    let mut stats = *world.resource::<NavStats>();
    let out = world.resource_scope(|world, nav: Mut<Nav>| {
        let mut body = world.get_mut::<Body>(entity).expect("Körper vorhanden");
        body.settle_body(now, slot_yaw(&nav));
        f(&nav, &mut body, &mut stats, now)
    });
    *world.resource_mut::<NavStats>() = stats;
    Some(out)
}

/// Setzt einen gebauten Weg von `agent` ein und zählt, was daran nicht stimmt;
/// nach einem Abgleich steht der Körper vorher an dessen Punkt.
fn install(nav: &Nav, agent: AgentId, body: &mut Body, built: Built, stats: &mut NavStats) {
    let at = built.leg.depart;
    let stuck = |tile, kind| {
        Some(Stuck {
            at,
            agent,
            place: nav.place_by_tile[&tile],
            kind,
        })
    };
    if let Some((point, tile)) = built.resync {
        stats.resyncs += 1;
        stats.last_stuck = stuck(tile, StuckKind::Resync);
        body.relocate(point, Some(tile));
    }
    if let Some(tile) = built.fallback_in {
        stats.last_stuck = stuck(tile, StuckKind::Fallback);
    }
    stats.fallbacks += built.fallbacks;
    stats.displaced += built.displaced;
    body.start_leg(built.leg);
}

/// Neue Kante `from → next` eines Agenten (aus `execution`, nachdem der Task
/// mit [`TaskPhase::Travelling`] eingesetzt ist): Der Körper geht sie in der
/// Zeit der Simulation, begrenzt durch die Tempo-Klemme. Ohne Körper passiert
/// nichts; auf einer Kante ohne Körperweg bleibt er stehen.
pub(crate) fn start_edge(world: &mut World, id: AgentId, entity: Entity, from: PlaceId) {
    if world.get::<Body>(entity).is_none() {
        return;
    }
    let Some(task) = world.get::<CurrentTask>(entity) else {
        return;
    };
    let TaskPhase::Travelling {
        next,
        leg_arrival,
        ref remaining,
    } = task.phase
    else {
        return;
    };
    let last = remaining.is_empty();
    let end = match last {
        true => edge_end(world, id, entity, next),
        false => LegEnd::Standpoint,
    };
    with_body(world, entity, |nav, body, stats, now| {
        nav.walk_edge(id, body, (from, next), end, leg_arrival, last, now, stats);
    });
}

/// Ende der letzten Kante einer Reise: der Slot des Ziels, neben einem losen Gegenstand, bei einem
/// `Queue`-Schritt der nächste freie Warteplatz, sonst der Standpunkt.
fn edge_end(world: &World, id: AgentId, entity: Entity, place: PlaceId) -> LegEnd {
    let item = world
        .get::<CurrentTask>(entity)
        .and_then(|task| task.target.as_ref()?.item);
    if let Some(end) = item.and_then(|item| beside_item(world, id, place, item)) {
        return end;
    }
    let slot = world
        .get::<CurrentTask>(entity)
        .and_then(|task| match &task.target {
            Some(t) => Some((t.object_id, t.slot.clone())),
            None => free_waiting_place(world, entity, task, place),
        });
    slot.and_then(|(object, slot)| world.resource::<Nav>().slot_at(object, &slot, place))
        .map_or(LegEnd::Standpoint, LegEnd::Slot)
}

/// Punkt vor den Füßen des Körpers (x, z in mm): [`FEET_AHEAD_MM`] in die Richtung, in die ihn
/// die Ansicht blicken lässt. Unterwegs ist das die Laufrichtung, am Slot dessen Blick, sonst
/// die Mitte des Orts. `None` ohne Körper und für einen, der in keiner Kachel steht.
pub(crate) fn feet_ahead(world: &World, entity: Entity) -> Option<[i32; 2]> {
    let body = world.get::<Body>(entity)?;
    let now = world.resource::<Clock>().now;
    let at = body
        .leg
        .as_ref()
        .map_or(body.pos_mm, |leg| leg.position(now));
    let walking = body.leg.as_ref().and_then(|leg| leg.direction(now));
    let ahead = match (walking, body.at_slot) {
        (Some(way), _) => way,
        (None, Some(_)) => compass(body.yaw_cdeg),
        (None, None) => {
            let nav = world.resource::<Nav>();
            let place = nav.place_by_tile.get(&body.tile?)?;
            let [x0, z0, x1, z1] = nav.geometry.place(*place)?.rect_mm;
            [(x0 + x1) / 2 - at[0], (z0 + z1) / 2 - at[2]]
        }
    };
    Some(toward(plan(at), ahead, FEET_AHEAD_MM))
}

/// Himmelsrichtung eines Blicks (Hundertstelgrad, 0 = Norden, gegen den Uhrzeigersinn), auf
/// 45° gerundet: So bleibt es ganzzahlig.
fn compass(yaw_cdeg: i32) -> [i32; 2] {
    let eighth = (yaw_cdeg + 2_250).rem_euclid(36_000) / 4_500;
    [
        [0, -1],
        [-1, -1],
        [-1, 0],
        [-1, 1],
        [0, 1],
        [1, 1],
        [1, 0],
        [1, -1],
    ][eighth as usize]
}

/// Punkt `reach` mm von `from` in Richtung `way`; ohne Richtung nach Süden.
fn toward(from: [i32; 2], way: [i32; 2], reach: i32) -> [i32; 2] {
    let way = if way == [0, 0] { [0, 1] } else { way };
    // Kurze Richtungen gestreckt, sonst rundete die Länge zu grob.
    let way = way.map(|c| i64::from(c) * 1_000);
    let length = (way[0].unsigned_abs().pow(2) + way[1].unsigned_abs().pow(2)).isqrt() as i64;
    [0, 1].map(|k| from[k] + (way[k] * i64::from(reach) / length) as i32)
}

/// Stelle, an der ein Agent in `place` steht, um den losen Gegenstand `item` aufzuheben:
/// [`FEET_AHEAD_MM`] vor ihm, von seinem Standpunkt aus gesehen. `None`, wenn der Gegenstand
/// dort nicht lose liegt oder kein Weg hinführt.
fn beside_item(world: &World, id: AgentId, place: PlaceId, item: ItemId) -> Option<LegEnd> {
    let ItemLocation::Loose { room, pose, .. } = world.resource::<Items>().get(item)?.location
    else {
        return None;
    };
    let nav = world.get_resource::<Nav>()?;
    let here = nav.geometry.place(place).filter(|_| room == place)?;
    let home = nav.standpoint(id, here);
    let [x, z] = point(pose);
    let way = [home[0] - x, home[2] - z];
    let [x, z] = toward([x, z], way, FEET_AHEAD_MM);
    let at = nav.nearest(here.tile, [x, here.floor_mm, z])?;
    nav.inner_points(here.tile, home, at)?;
    Some(LegEnd::Rest(at))
}

/// Innenweg zum losen Gegenstand `item`, wie [`walk_to_slot`] zu einem Slot.
pub(crate) fn walk_to_item(world: &mut World, id: AgentId, entity: Entity, item: ItemId) {
    if world.get::<Body>(entity).is_none() {
        return;
    }
    let Some(place) = world.get::<Location>(entity).map(|l| l.place) else {
        return;
    };
    if let Some(end) = beside_item(world, id, place, item) {
        walk_inside(world, id, entity, place, end, |stats| &mut stats.inner);
    }
}

/// Warteplatz, den ein `Queue`-Schritt nach dem jetzigen Stand in `place`
/// bekäme: dieselbe Schlange, die die Ankunft wählt, hinter allen Wartenden,
/// höchstens der letzte. Den wirklichen Platz bestimmt die Ankunft; der Körper
/// rückt dann nach.
fn free_waiting_place(
    world: &World,
    entity: Entity,
    task: &CurrentTask,
    place: PlaceId,
) -> Option<(ObjectId, String)> {
    let StepDef::Queue { at, serves, .. } = current_step(world, task)? else {
        return None;
    };
    let at = task.frames.last()?.resolve(&at)?;
    let mut access = agent_access(world, entity);
    access.locked_places.extend(task.avoided.iter().copied());
    let routes = Routes::direct(world.resource::<PlaceIndex>(), &access);
    let now = world.resource::<Clock>().now;
    let (queue, ..) = select_queue(world, place, now, at, &serves, &routes)?;
    let last = capacity(world, queue).checked_sub(1)?;
    let position = world.resource::<Queues>().len(queue).min(last);
    Some((queue, waiting_slot(world, queue, position)?))
}

/// Warteplatz eines Agenten, der in einer Schlange steht.
fn waiting_place(world: &World, id: AgentId, entity: Entity) -> Option<(ObjectId, String)> {
    let TaskPhase::Queued { queue, .. } = world.get::<CurrentTask>(entity)?.phase else {
        return None;
    };
    let position = world.resource::<Queues>().position(id)?;
    Some((queue, waiting_slot(world, queue, position)?))
}

/// Innenweg zum Slot `slot` am Objekt `object` im Raum des Agenten, mit
/// Nenntempo und ohne Klemme. Die Simulation wartet nicht darauf: Eine kurze
/// Interaktion endet womöglich vor der Ankunft, der nächste Weg beginnt dann
/// unterwegs. Ohne Körper passiert nichts, ebenso, wenn der Körper schon dort
/// steht oder dorthin geht.
pub(crate) fn walk_to_slot(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    object: ObjectId,
    slot: &str,
) {
    if world.get::<Body>(entity).is_none() {
        return;
    }
    let Some(place) = world.get::<Location>(entity).map(|l| l.place) else {
        return;
    };
    if let Some(index) = world.resource::<Nav>().slot_at(object, slot, place)
        && world.get::<Body>(entity).and_then(bound_slot) != Some(index)
    {
        let end = LegEnd::Slot(index);
        walk_inside(world, id, entity, place, end, |stats| &mut stats.inner);
    }
}

/// Slot, an dem der Körper steht oder zu dem er geht.
fn bound_slot(body: &Body) -> Option<u32> {
    body.leg.as_ref().map_or(body.at_slot, |leg| leg.end_slot)
}

/// Innenweg in `place` bis `end`, gezählt in `count`. Steht der Körper schon
/// dort, gibt es keinen: Ist der Standpunkt eines Untätigen unerreichbar, ginge
/// er sonst bei jeder Prüfung auf der Stelle.
fn walk_inside(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    place: PlaceId,
    end: LegEnd,
    count: fn(&mut NavStats) -> &mut u64,
) {
    with_body(world, entity, |nav, body, stats, now| {
        body.leg = None;
        let Some(built) = nav.build_leg(id, body, (place, place), end, now, inner_ticks) else {
            return;
        };
        let moves = built.leg.total_mm() > 0 || built.resync.is_some();
        if moves || body.at_slot != built.leg.end_slot {
            *count(stats) += 1;
            install(nav, id, body, built, stats);
        }
    });
}

/// Hat der Agent weder Task noch Interaktion?
fn is_unoccupied(world: &World, entity: Entity) -> bool {
    world.get::<CurrentTask>(entity).is_none() && world.get::<ActiveInteraction>(entity).is_none()
}

/// Hat der Agent nichts zu tun? Die Aktionswahl nach dem Ende eines Tasks
/// läuft erst im nächsten Tick; bis dahin gilt er nicht als untätig, damit
/// sein Körper zwischen zwei Aufgaben am Slot bleibt.
fn is_idle(world: &World, entity: Entity) -> bool {
    let next = world.resource::<Clock>().now + 1;
    is_unoccupied(world, entity)
        && world
            .get::<SimLod>(entity)
            .is_none_or(|lod| lod.next_wake != next)
}

/// Wo die anderen Körper in `tile` stehen: Wer steht, zählt mit seinem Punkt,
/// auch am Slot; ein Untätiger auf dem Weg zu einem Ruhepunkt mit diesem. Wer
/// sonst unterwegs ist, zählt nicht.
fn standing_in(
    world: &World,
    bodies: &[(AgentId, Entity)],
    id: AgentId,
    tile: TileId,
) -> Vec<[i32; 3]> {
    let others = bodies.iter().filter(|&&(other, _)| other != id);
    others
        .filter_map(|&(_, entity)| {
            let body = world.get::<Body>(entity)?;
            let (at, on) = match &body.leg {
                None => (body.pos_mm, body.tile),
                Some(leg) => {
                    let resting = leg.end_slot.is_none() && is_unoccupied(world, entity);
                    (*leg.points_mm.last().filter(|_| resting)?, leg.end_tile)
                }
            };
            (on == Some(tile)).then_some(at)
        })
        .collect()
}

/// Ort des Agenten, sofern er eine Kachel hat.
fn place_of(world: &World, entity: Entity) -> Option<&NavPlace> {
    let place = world.get::<Location>(entity)?.place;
    world.resource::<Nav>().geometry.place(place)
}

/// Hält `p` Abstand zu allen in `others`?
fn has_gap(others: &[[i32; 3]], p: [i32; 3]) -> bool {
    let gap = u64::from(REST_GAP_MM.unsigned_abs());
    others.iter().all(|&o| plan_distance2(o, p) >= gap * gap)
}

/// Ein Untätiger verlässt seinen Slot sofort und geht zu einem freien
/// Ruhepunkt, ohne freien zu seinem Standpunkt. Steht er schon an einem, prüft
/// er alle [`REST_CHECK_TICKS`], ob ihm jemand zu nah steht, und weicht dann
/// aus; ist nichts frei, bleibt er. Er geht nur dorthin, wo er zu allen Abstand
/// hat, und kehrt nicht zurück: So pendelt keiner.
fn rest(world: &mut World, bodies: &[(AgentId, Entity)], id: AgentId, entity: Entity) {
    let (Some(here), Some(body)) = (place_of(world, entity), world.get::<Body>(entity)) else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let leaves_slot = bound_slot(body).is_some();
    if !leaves_slot && (body.leg.is_some() || !now.is_aligned(REST_CHECK_TICKS)) {
        return;
    }
    let others = standing_in(world, bodies, id, here.tile);
    if leaves_slot {
        walk_to_rest(world, id, entity, &others, true, |stats| &mut stats.idle);
    } else if !has_gap(&others, body.pos_mm) {
        walk_to_rest(world, id, entity, &others, false, |stats| {
            &mut stats.sidesteps
        });
    }
}

/// Ließ ein Abbruch auf der Kante den Untätigen stehen, geht er heim: durch die
/// Orte dazwischen zu einem freien Ruhepunkt in dem Ort, in dem er laut
/// Simulation ist, ohne freien zu seinem Standpunkt. Ob eine Tür dorthin
/// inzwischen verschlossen ist, zählt nicht: Laut Simulation ist er schon dort.
fn go_home(world: &mut World, bodies: &[(AgentId, Entity)], id: AgentId, entity: Entity) {
    let (Some(here), Some(body)) = (place_of(world, entity), world.get::<Body>(entity)) else {
        return;
    };
    if world.resource::<Nav>().is_stranded(id, here, body) {
        let others = standing_in(world, bodies, id, here.tile);
        walk_to_rest(world, id, entity, &others, true, |stats| {
            &mut stats.sent_home
        });
    }
}

/// Weg eines Untätigen zum nächsten Ruhepunkt mit Abstand zu `others`, gezählt
/// in `count`. Ist keiner frei, geht er zu seinem Standpunkt, wenn er
/// `must_leave`, sonst bleibt er.
fn walk_to_rest(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    others: &[[i32; 3]],
    must_leave: bool,
    count: fn(&mut NavStats) -> &mut u64,
) {
    let Some(here) = place_of(world, entity) else {
        return;
    };
    let (nav, place) = (world.resource::<Nav>(), here.place);
    let home = nav.standpoint(id, here);
    let point = nav.rest_points(here, home, |p| has_gap(others, p)).next();
    if point.is_none() {
        world.resource_mut::<NavStats>().crowded += 1;
    }
    if let Some(point) = point.or(must_leave.then_some(home)) {
        walk_inside(world, id, entity, place, LegEnd::Rest(point), count);
    }
}

/// Tür, durch die der Agent auf seiner Kante muss, solange sein Körper noch in
/// dem Ort davor ist.
struct DoorAhead {
    from: PlaceId,
    next: PlaceId,
    /// Mitte der Tür auf der Wandlinie.
    at_mm: [i32; 3],
}

fn door_ahead(world: &World, entity: Entity) -> Option<DoorAhead> {
    let body = world.get::<Body>(entity)?;
    let TaskPhase::Travelling { next, .. } = world.get::<CurrentTask>(entity)?.phase else {
        return None;
    };
    let from = world.get::<Location>(entity)?.place;
    let nav = world.resource::<Nav>();
    let portal = nav.crossing(from, next)?;
    let door = matches!(portal.kind, EdgeKind::Door | EdgeKind::Passage);
    (door && body.tile == nav.geometry.place(from).map(|p| p.tile)).then(|| DoorAhead {
        from,
        next,
        at_mm: portal.points[0].point_mm,
    })
}

/// Weist die Simulation den Agenten bei der Ankunft am Ende seiner Kante ab?
/// Dieselbe Prüfung wie dort (`execution::arrive_at`), mit der Uhrzeit der
/// Ankunft: Der Körper ist früher an der Tür, und ein Laden kann dazwischen
/// öffnen oder schließen.
fn is_refused(world: &World, entity: Entity) -> bool {
    let Some(task) = world.get::<CurrentTask>(entity) else {
        return false;
    };
    let TaskPhase::Travelling {
        next, leg_arrival, ..
    } = task.phase
    else {
        return false;
    };
    let mut access = agent_access(world, entity);
    access.locked_places.extend(task.avoided.iter().copied());
    let on_arrival = AccessContext {
        time: Some(leg_arrival),
        ..access
    };
    !world.resource::<PlaceIndex>().can_enter(next, &on_arrival)
}

/// Kante `(von, nach)`, an deren Tür der Agent abgewiesen wird, solange sein
/// Körper davor ist. Liest nur.
pub(crate) fn refused_door(world: &World, id: AgentId) -> Option<(PlaceId, PlaceId)> {
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    let door = door_ahead(world, entity)?;
    is_refused(world, entity).then_some((door.from, door.next))
}

/// Wer abgewiesen wird, bleibt vor der Tür stehen, bis die Simulation die Kante
/// abbricht oder umleitet; der nächste Weg beginnt dann dort. Darf er vorher doch
/// hinein, geht er weiter. Wer die Wandlinie schon hinter sich hat, wenn die Tür
/// zugeht, ist drin und kehrt dort um.
fn wait_at_door(world: &mut World, id: AgentId, entity: Entity) {
    let Some(door) = door_ahead(world, entity) else {
        return;
    };
    let body = world.get::<Body>(entity).expect("Körper vorhanden");
    let stop = u64::from(DOOR_STOP_MM.unsigned_abs());
    // Eine Treppe im selben Ort kann über die Tür hinwegführen.
    let near = plan_distance2(body.pos_mm, door.at_mm) < stop * stop
        && body.pos_mm[1].abs_diff(door.at_mm[1]) <= ON_STAIRS_MM.unsigned_abs();
    if !near {
        return;
    }
    let walks = body.leg.is_some();
    match (walks, is_refused(world, entity)) {
        (true, true) => {
            world.get_mut::<Body>(entity).expect("Körper vorhanden").leg = None;
            world.resource_mut::<NavStats>().turned_away += 1;
        }
        (false, false) => start_edge(world, id, entity, door.from),
        _ => (),
    }
}

/// Der Agent darf bei der Ankunft hinein, sein Körper steht aber abgewiesen vor
/// der Tür: Sie ging erst in diesem Tick auf. Er geht die Kante jetzt zu Ende.
/// Vor dem Wechsel des Orts aufzurufen.
pub(crate) fn enter_after_all(world: &mut World, id: AgentId, entity: Entity) {
    let stands = world
        .get::<Body>(entity)
        .is_some_and(|body| body.leg.is_none());
    if stands && let Some(door) = door_ahead(world, entity) {
        start_edge(world, id, entity, door.from);
    }
}

/// Dauer eines Innenwegs im Nenntempo.
fn inner_ticks(total_mm: u64) -> u64 {
    (total_mm * WALK_TICKS_PER_METER as u64).div_ceil(1_000)
}

/// Ankunft in `next` aus `from`: Hatte die Kante keinen Körperweg (Tram, Ort
/// ohne Kachel), steht der Körper jetzt am Standpunkt in `next` bzw. in keiner
/// Kachel. Das ist kein Abgleich.
pub(crate) fn arrive_without_path(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    from: Option<PlaceId>,
    next: PlaceId,
) {
    with_body(world, entity, |nav, body, _, _| {
        if from.is_none_or(|from| nav.crossing(from, next).is_none()) {
            nav.put(id, body, next);
        }
    });
}

impl Nav {
    fn put(&self, id: AgentId, body: &mut Body, place: PlaceId) {
        match self.geometry.place(place) {
            Some(p) => body.relocate(self.standpoint(id, p), Some(p.tile)),
            None => body.relocate(body.pos_mm, None),
        }
    }
}

/// Der Task des Agenten endet. Mitten auf einer Kante bleibt der Körper stehen,
/// wo er jetzt ist, bis zur nächsten Aufgabe oder bis er ohne eine heimgeht
/// ([`go_home`]). Einen Weg im Raum geht er weiter, bis die Aktionswahl im
/// nächsten Tick entschieden hat: Der Weg der neuen Aufgabe beginnt dann
/// unterwegs, ohne neue Aufgabe geht der Körper zu einem Ruhepunkt
/// ([`advance_bodies`]). An einem erreichten Slot bleibt `at_slot` gesetzt.
///
/// Ohne Task passiert nichts: Auch eine ergebnislose Aktionswahl räumt auf und
/// darf den Weg eines Untätigen nicht anhalten.
pub(crate) fn halt(world: &mut World, entity: Entity) {
    let Some(task) = world.get::<CurrentTask>(entity) else {
        return;
    };
    // Bei der Ankunft gilt noch die Phase der Reise.
    let here = world.get::<Location>(entity).map(|l| l.place);
    let on_edge = matches!(task.phase, TaskPhase::Travelling { next, .. } if here != Some(next));
    with_body(world, entity, |_, body, stats, _| {
        stats.cut_short += u64::from(body.leg.is_some());
        if on_edge {
            body.leg = None;
        }
    });
}

/// Bewegt alle Körper auf den aktuellen Tick. Letztes System der Ausführung,
/// nach `settle_queues`: Wer ansteht, geht zu seinem Warteplatz, sobald der
/// feststeht oder sich ändert. Wer nichts zu tun hat, macht seinen Slot frei
/// und wartet an einem Ruhepunkt ([`rest`]), möglichst dort, wo ihn auch LOD 2
/// zeigt. Untätige sehen, wo andere stehen: Deshalb rücken erst alle vor, dann
/// entscheiden sie, die größte `AgentId` zuerst, und jeder sieht die Ziele der
/// vorigen. Von zwei Untätigen weicht so der mit der größeren, und findet er
/// keinen Platz, der andere.
///
/// Wen ein Abbruch auf der Kante stehen ließ, der geht heim, bevor die übrigen
/// prüfen: Ihm muss dann keiner mehr ausweichen.
pub(crate) fn advance_bodies(world: &mut World) {
    if world.resource::<FullCount>().0 == 0 {
        return;
    }
    let mut query = world.query_filtered::<(Entity, &Agent), With<Body>>();
    let mut agents: Vec<(AgentId, Entity)> = query.iter(world).map(|(e, a)| (a.id, e)).collect();
    agents.sort_unstable_by_key(|&(id, _)| id);
    for &(_, entity) in &agents {
        with_body(world, entity, |_, _, _, _| ());
    }
    for &(id, entity) in &agents {
        wait_at_door(world, id, entity);
    }
    if world.resource::<Clock>().now.is_aligned(REST_CHECK_TICKS) {
        for &(id, entity) in agents.iter().rev() {
            if is_idle(world, entity) {
                go_home(world, &agents, id, entity);
            }
        }
    }
    for &(id, entity) in agents.iter().rev() {
        if let Some((queue, slot)) = waiting_place(world, id, entity) {
            walk_to_slot(world, id, entity, queue, &slot);
        } else if is_idle(world, entity) {
            rest(world, &agents, id, entity);
        }
    }
}

pub(crate) mod departing;

/// Wer in LOD 0 ist: Zuweisung aus Fokus und Zeitfaktor, Auf- und Abstufen.
pub(crate) mod lod;

pub use lod::{LOD0_BUDGET, LOD0_RADIUS_MM, LOD0_RELEASE_MM, LodStats};

/// Haken für Tests (Feature `test-hooks`): Agenten in LOD 0 heben und halten,
/// parken, Wege messen. Im Spiel kommt die Stufe nur über Intents.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) mod hooks;

#[cfg(test)]
mod tests;
