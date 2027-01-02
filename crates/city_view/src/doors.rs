//! Türen: wann sie öffnen und schließen (Issue #123, Notiz 0041).
//!
//! Türblätter haben keine Kollision, stehen nicht in der Navigation und ändern die
//! Simulation nicht. Aus ihr kommt nur, welche Türen der Spieler offen gelassen hat
//! (`SimWorld::door_opened_from`, Notiz 0068).
//!
//! - **Auf** geht eine Tür, sobald jemand in ihr Feld kommt: 0,9 m vor und hinter
//!   der Wandlinie, so breit wie die Öffnung (`Opening::apron`). Dort steht kein
//!   Möbel. Das gilt für jeden sichtbaren Bewohner und für den Autopilot.
//! - **Der Spieler** öffnet und schließt mit `E` (`hands`). Nur Ladentüren gehen vor ihm
//!   von selbst auf, wenn ihn keine Sperre aufhält (`locks`). Jedes Blatt weicht ihm aus
//!   ([`Door::entry`]): Es schließt erst, wenn er ihm nicht mehr im Weg steht.
//!   Ohne Spieler im Lauf öffnet, wer in First-Person geht, wie ein Bewohner.
//! - **Abgewiesene** öffnen nicht (Issue #158): Wen die Simulation nicht hineinlässt,
//!   dessen Körper bleibt vor der Tür stehen und kehrt um. Er zählt an ihr erst
//!   wieder, wenn er ihr Feld verlassen hat ([`TurnedAway`]).
//! - **Zu** geht sie [`CLOSE_AFTER`] Echtsekunden, nachdem das Feld frei ist, auch
//!   in Pause und Zeitraffer, und sofort, wenn der Spieler sie schließt.
//! - Im Zeitraffer öffnet sie um den Faktor schneller, mit dem auch die Bewohner
//!   gehen ([`haste`]). Sonst gingen sie durch ein fast geschlossenes Blatt.
//! - Sie schwingt vom Gehenden **weg** ([`DoorState::step`]). Schwingt sie gerade,
//!   weicht sie dem Spieler schon aus größerem Abstand aus ([`EARLY`]).
//! - Zwischen zwei Frames zählt die Strecke, denn bei 120× geht ein Bewohner etwa
//!   4 m je Frame ([`Walker`]).
//! - Blatt und Zarge verdecken Namensschilder und den Strahl des Fadenkreuzes dort,
//!   wo sie gerade stehen, offen wie geschlossen (`Occluders::doors`). Das gilt auch
//!   für Ladentüren mit Glas (Notiz 0055).
//!
//! Zu sehen ist das Modell der Türart ([`LeafKind`], Notiz 0055), ohne GLB der Quader
//! [`LEAF`]. Alles andere rechnet immer mit dem Quader.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;

use bevy::{camera::visibility::RenderLayers, light::NotShadowCaster, math::Affine3A, prelude::*};
use city_content::{DistrictDef, DistrictLayout, PlaceMeta, PortalKind, UnitKind};
use city_core::{AgentId, PlaceId, TimeScale};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::lit::Facing;
use city_graybox::{Graybox, Opening, WallAxis};
use city_materials::Shared;
use city_scene::{AgentVisual, VisualState};
use city_sim::SimWorld;

use crate::autopilot;
use crate::bridge::{BridgeSet, Clockwork, CurrentScene, Sim};
use crate::graybox::{
    Cuboid, DoorPart, GrayPart, Look, Occluders, SHADOW_LAYER, ViewCut, segment_hits_box,
};
use crate::light::{LightMap, Sides};
use crate::locks::{CLOSE_DISTANCE, Locks, distance};
use crate::models::{Model, ModelSet, Paints, shadow_material};
use crate::player::{Player, ViewMode};
use crate::switches::ray_enters;
use crate::wear;

/// So lange bleibt eine Tür offen, nachdem ihr Feld frei ist (Echtsekunden).
pub const CLOSE_AFTER: f32 = 2.0;
/// Von zu bis ganz offen (Echtsekunden), im Zeitraffer kürzer ([`haste`]).
pub const SWING_TIME: f32 = 0.25;
/// Ab diesem Anteil ist ein Blatt aus dem Weg: Bei 60° liegt es neben der Mitte
/// der Öffnung.
const CLEAR: f32 = 2.0 / 3.0;
/// So nah muss der Spieler einer schwingenden Tür kommen, damit sie ihm ausweicht
/// (Meter bis zur Mitte der Öffnung).
const EARLY: f32 = 1.6;
/// Weiter kommt niemand gehend in einem Frame (Meter): Bei 120× und 30 Bildern/s
/// sind es bis zu 9,6 m. Dazu kommt in LOD 2 der Schritt vom Möbel zum Standpunkt,
/// wenn er in denselben Frame fällt, bis knapp 5 m (zusammen gemessen: 12,3 m).
/// Darüber war es ein Sprung (Tram, „Max“), und nur das Ziel zählt. Mit weniger
/// Bildern/s bleibt bei 120× manche Tür zu.
const MAX_STEP: f32 = 15.0;

/// Türblatt: Breite, Höhe und Dicke (Meter). Auch ganz offen bleibt es im
/// möbelfreien Feld von 0,9 m.
const LEAF_WIDTH: f32 = 0.9;
const LEAF_HEIGHT: f32 = 2.05;
const LEAF_THICKNESS: f32 = 0.04;
/// Das Blatt in seinem Raum: vom Band aus nach +X, auf dem Boden stehend.
pub const LEAF: Cuboid = [
    [0.0, 0.0, -LEAF_THICKNESS / 2.0],
    [LEAF_WIDTH, LEAF_HEIGHT, LEAF_THICKNESS / 2.0],
];
/// So weit dürfen Klinken vor der Mitte des Blatts stehen, auf beiden Seiten (Meter):
/// Offen reichen sie damit bis an den Rand des möbelfreien Felds.
pub const HANDLE_REACH: f32 = 0.05;
/// Zarge: füllt den Rest der Öffnung und steht so weit aus der Wand vor.
const FRAME_WIDTH: f32 = 0.05;
const FRAME_DEPTH: f32 = 0.22;
/// Hell, damit die Zarge sich vom Blatt und von der Wand abhebt.
const FRAME_COLOR: Color = Color::srgb(0.93, 0.91, 0.86);

/// Wie Zargen und einfarbige Blätter altern: Schlüssel in `props` der Materialdatei.
const FRAME_NAME: &str = "door_frame";
const LEAF_NAME: &str = "door_wood";

/// Fuß eines Gehenden im letzten und in diesem Frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    pub from: Vec3,
    pub to: Vec3,
}

impl Walker {
    /// Weg seit dem letzten Frame; wer neu ist, steht.
    fn since(last: Option<Vec3>, to: Vec3) -> Self {
        let from = last.filter(|l| l.distance(to) <= MAX_STEP).unwrap_or(to);
        Self { from, to }
    }
}

/// Seite einer Tür: der Ort `a` oder `b` ihrer [`Opening`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorSide {
    A,
    B,
}

/// Feld vor und hinter der Tür in Metern, um ihr Stockwerk herum.
fn field(o: &Opening) -> (Vec3, Vec3) {
    let r = o.apron();
    let y = mm_to_meters(floor_elevation_mm(o.floor));
    let [x0, z0, x1, z1] = [r.x0, r.y0, r.x1, r.y1].map(mm_to_meters);
    // Im Feld liegt keine Treppe; die Höhe trennt nur die Stockwerke.
    (Vec3::new(x0, y - 1.0, z0), Vec3::new(x1, y + 1.0, z1))
}

/// Auf welcher Seite der Tür dieser Fuß steht.
fn side_of(o: &Opening, foot: Vec3) -> DoorSide {
    if o.from_to(city_core::Vec3::new(foot.x, foot.y, foot.z)).0 == o.a {
        DoorSide::A
    } else {
        DoorSide::B
    }
}

/// Berührt der Gehende das Feld der Tür? Dann die Seite, von der er kommt.
pub fn enters(o: &Opening, w: &Walker) -> Option<DoorSide> {
    let (min, max) = field(o);
    segment_hits_box(w.from, w.to, min, max).then(|| side_of(o, w.from))
}

/// Portal, vor dem ein Bewohner abgewiesen wurde, und der Ort davor. Gilt, bis er
/// das Feld der Tür oder diesen Ort verlässt: Schließt erst im Tick der Ankunft
/// jemand auf, ist er laut Simulation sofort drin, und das Blatt muss weg.
///
/// Die Simulation vergisst die Abweisung mit dem Ende der Aufgabe. Dann steht er
/// aber noch vor der Tür, und sie ginge auf, während er sich abwendet.
#[derive(Clone, Debug, Default)]
struct TurnedAway(BTreeMap<AgentId, (usize, PlaceId)>);

impl TurnedAway {
    /// Hält der Bewohner `v`, der als `w` geht, die Tür `o` offen? Dann die Seite,
    /// von der er kommt.
    fn enters(
        &mut self,
        sim: &SimWorld,
        o: &Opening,
        v: &AgentVisual,
        w: &Walker,
    ) -> Option<DoorSide> {
        let Some(side) = enters(o, w) else {
            if self.0.get(&v.agent).is_some_and(|&(at, _)| at == o.portal) {
                self.0.remove(&v.agent);
            }
            return None;
        };
        if let VisualState::Travelling { next, .. } = v.state
            && [(o.a, o.b), (o.b, o.a)].contains(&(v.place, next))
        {
            if sim.refused_door(v.agent) == Some((v.place, next)) {
                self.0.insert(v.agent, (o.portal, v.place));
            } else {
                self.0.remove(&v.agent);
            }
        }
        (self.0.get(&v.agent) != Some(&(o.portal, v.place))).then_some(side)
    }

    /// Seite des ersten Bewohners, der die Tür `o` offen hält. Fragt trotzdem alle:
    /// Jeder merkt sich seine Abweisung.
    fn first(
        &mut self,
        sim: &SimWorld,
        o: &Opening,
        walkers: &[(&AgentVisual, Walker)],
    ) -> Option<DoorSide> {
        let mut first = None;
        for (v, w) in walkers {
            let side = self.enters(sim, o, v, w);
            first = first.or(side);
        }
        first
    }
}

/// Wer eine Tür in diesem Frame offen hält.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    /// Von dieser Seite kommt er.
    pub side: DoorSide,
    /// Der Spieler, gerade ins Feld getreten: Er bestimmt die Richtung auch dann
    /// noch, wenn die Tür schon für einen anderen aufgeht.
    pub leads: bool,
}

/// Was eine Tür für den Spieler ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Sie geht vor ihm auf.
    Free,
    /// Gesperrt.
    Locked,
    /// Er bedient sie mit `E`.
    ByHandle,
}

/// Lage einer Tür.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorState {
    /// 0 = zu, 1 = ganz zur Seite `b` offen, −1 = ganz zur Seite `a`.
    swing: f32,
    /// Wohin sie geht: −1, 0 oder 1.
    target: f32,
    /// Seit wann das Feld frei ist (Echtsekunden).
    free_for: f32,
}

impl Default for DoorState {
    fn default() -> Self {
        Self {
            swing: 0.0,
            target: 0.0,
            free_for: CLOSE_AFTER,
        }
    }
}

/// Richtung vom Gehenden weg.
const fn away(side: DoorSide) -> f32 {
    match side {
        DoorSide::A => 1.0,
        DoorSide::B => -1.0,
    }
}

impl DoorState {
    /// Anteil 0 (zu) bis 1 (ganz offen).
    pub fn open(&self) -> f32 {
        self.swing.abs()
    }

    /// Ein Frame von `dt` Echtsekunden; aufgehend läuft das Blatt `haste`-mal so
    /// schnell.
    ///
    /// Die Richtung wird gewählt, wenn eine geschlossene oder schließende Tür
    /// aufgeht: vom Gehenden weg. Steht das Blatt dabei auf seiner Seite noch weit
    /// offen ([`CLEAR`]), geht es dort wieder auf, denn es ist schon aus dem Weg.
    /// Sonst schwingt es durch die Öffnung auf die andere Seite. Danach bleibt die
    /// Richtung, bis die Tür wieder schließt.
    pub fn step(&mut self, entry: Option<Entry>, dt: f32, haste: f32) {
        if let Some(entry) = entry {
            self.free_for = 0.0;
            if self.target == 0.0 || entry.leads {
                self.target = if self.open() < CLEAR {
                    away(entry.side)
                } else {
                    self.swing.signum()
                };
            }
        } else {
            self.free_for += dt;
            if self.free_for >= CLOSE_AFTER {
                self.target = 0.0;
            }
        }
        let haste = if self.target == 0.0 { 1.0 } else { haste };
        let reach = dt * haste / SWING_TIME;
        let left = self.target - self.swing;
        // Der Rest einer Rundung ist kein Weg.
        self.swing = if left.abs() <= reach + 1e-4 {
            self.target
        } else {
            self.swing + reach.copysign(left)
        };
    }

    /// Ohne Bewegung, für Aufnahmen: ganz offen, solange jemand im Feld ist,
    /// sonst zu.
    pub fn settle(&mut self, entry: Option<Entry>) {
        *self = Self::default();
        if let Some(entry) = entry {
            self.target = away(entry.side);
            self.swing = self.target;
            self.free_for = 0.0;
        }
    }
}

/// Art des Türblatts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeafKind {
    /// Wohnungstür mit Spion.
    Apartment,
    /// Zimmertür zwischen Räumen derselben Einheit.
    Interior,
    /// Tür mit Glas: Läden, andere Betriebe und Haustüren.
    Glass,
}

impl LeafKind {
    pub const ALL: [Self; 3] = [Self::Apartment, Self::Interior, Self::Glass];

    /// Modell unter `assets/`. Mittig um x = 0, Klinke bei +X, außen +Z.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Apartment => "props/building/door_apartment.glb",
            Self::Interior => "props/building/door_interior.glb",
            Self::Glass => "props/building/door_shop.glb",
        }
    }

    /// Art einer Tür zwischen diesen Orten und die Seite, die außen ist. Es zählen nur
    /// die Einheiten: Innerhalb einer sind es Zimmertüren, in eine Wohnung führt eine
    /// Wohnungstür, alles Übrige führt von der Straße oder dem Hof hinein.
    fn between(a: &PlaceMeta, b: &PlaceMeta) -> (Self, DoorSide) {
        // Je kleiner, desto weiter draußen.
        let depth = |m: &PlaceMeta| match m.unit_kind {
            None => 0,
            Some(UnitKind::Common) => 1,
            Some(UnitKind::Shop | UnitKind::Staff) => 2,
            Some(UnitKind::Apartment) => 3,
        };
        let same = a.unit_id.is_some() && a.unit_id == b.unit_id;
        let kind = match (same, depth(a).max(depth(b))) {
            (true, _) => Self::Interior,
            (false, 3) => Self::Apartment,
            _ => Self::Glass,
        };
        let outside = match depth(a) <= depth(b) {
            true => DoorSide::A,
            false => DoorSide::B,
        };
        (kind, outside)
    }
}

/// Drehung eines Blatts, das vom Band aus in diese Richtung zeigt.
fn heading(dir: Vec3) -> Quat {
    Quat::from_rotation_y((-dir.z).atan2(dir.x))
}

/// Eine Tür des Viertels.
#[derive(Clone, Debug)]
pub struct Door {
    pub opening: Opening,
    pub state: DoorState,
    /// Schiebetür an einem Ladeneingang.
    pub sliding: bool,
    pub kind: LeafKind,
    /// Diese Seite ist außen: Dorthin blickt die Vorderseite des Blatts.
    pub outside: DoorSide,
    /// Gebäude und Stockwerk, für den Schnitt.
    pub part: GrayPart,
    /// Der Spieler hat sie geöffnet, und zwar von dieser Seite.
    pub held_from: Option<DoorSide>,
    /// Er hat sie geschlossen, und das Blatt ist noch nicht zu.
    shutting: bool,
}

impl Door {
    /// Öffnet der Spieler diese Tür?
    ///
    /// Schwingt sie gerade, zählt er schon ab [`EARLY`], wenn er auf sie zugeht.
    /// Sonst träfe ihn beim Rennen ein Blatt, das auf seiner Seite schließt oder
    /// für einen Entgegenkommenden aufgeht.
    fn for_player(&self, w: &Walker) -> Option<Entry> {
        let o = &self.opening;
        let c = o.center();
        let ahead = Vec3::new(c.x, c.y, c.z) - w.from;
        let way = w.to - w.from;
        let moving = self.state.swing != self.state.target;
        let early = moving
            && ahead.length() <= EARLY
            && way.dot(ahead) > 0.7 * way.length() * ahead.length();
        let side = enters(o, w).or_else(|| early.then(|| side_of(o, w.from)))?;
        let stood = Walker {
            from: w.from,
            to: w.from,
        };
        Some(Entry {
            side,
            leads: enters(o, &stood).is_none(),
        })
    }

    /// Steht das Blatt auf dieser Seite der Wand, und sei es nur einen Spalt? Eine
    /// Schiebetür bleibt in der Wand.
    fn leans_to(&self, side: DoorSide) -> bool {
        !self.sliding && self.state.swing * away(side) < 0.0
    }

    /// Wer sie offen hält. Der Spieler zuerst: Kommt ihm jemand entgegen, weicht
    /// das Blatt ihm aus.
    ///
    /// Eine gesperrte Tür (`locked`) öffnet er nicht. Er zählt dort nur, damit ihn
    /// das Blatt nicht trifft: wenn sie gerade für einen Bewohner aufgeht und wenn
    /// das Blatt schon auf seiner Seite steht und sich durch ihn schlösse. Dasselbe
    /// gilt für eine Tür, die er mit `E` bedient; steht er in der Öffnung, wartet sie
    /// auch. `agent` ist die Seite des ersten, der sie offen hält: ein Bewohner oder der
    /// Spieler, als er sie öffnete.
    fn entry(&self, player: Option<&Walker>, agent: Option<DoorSide>, hold: Hold) -> Option<Entry> {
        let in_the_way = |me: &Entry| match hold {
            Hold::Free => true,
            Hold::Locked => self.leans_to(me.side),
            Hold::ByHandle => self.leans_to(me.side) || self.under_lintel(player),
        };
        let entry = player
            .and_then(|w| self.for_player(w))
            .filter(|me| agent.is_some() || in_the_way(me))
            .or(agent.map(|side| Entry { side, leads: false }))?;
        // Eine Schiebetür kennt nur eine Richtung.
        Some(if self.sliding {
            Entry {
                side: DoorSide::A,
                leads: false,
            }
        } else {
            entry
        })
    }

    /// Steht der Spieler in der Öffnung einer Tür, die nicht zu ist?
    fn under_lintel(&self, player: Option<&Walker>) -> bool {
        let near = |w: &Walker| distance(&self.opening, w.to) < CLOSE_DISTANCE;
        self.state.open() > 0.0 && player.is_some_and(near)
    }

    /// Übernimmt, ob der Spieler sie offen gelassen hat. Schließt er sie, wartet das Blatt
    /// nicht wie hinter einem Bewohner.
    fn hold(&mut self, held_from: Option<DoorSide>) {
        self.shutting |= self.held_from.is_some() && held_from.is_none();
        self.shutting &= held_from.is_none() && self.state.target != 0.0;
        self.held_from = held_from;
    }

    /// Ist die Öffnung frei für den Spieler? Mit dem Blatt über [`CLEAR`] kommt er hindurch.
    pub fn passable(&self) -> bool {
        self.state.open() >= CLEAR
    }

    /// Bedient der Spieler sie mit `E`?
    pub const fn by_handle(&self) -> bool {
        !self.sliding
    }

    /// Wo ein Strahl das offene Blatt trifft (Meter ab `eye`).
    pub fn ray_hits_leaf(&self, eye: Vec3, dir: Dir3) -> Option<f32> {
        let to_local = self.leaf().compute_affine().inverse();
        let local = Dir3::new(to_local.transform_vector3(*dir)).ok()?;
        let [min, max] = LEAF.map(Vec3::from);
        ray_enters(to_local.transform_point3(eye), local, min, max)
    }

    /// Wo ein Strahl in die Öffnung tritt (Meter ab `eye`), auch von innen.
    pub fn ray_hits_opening(&self, eye: Vec3, dir: Dir3) -> Option<f32> {
        let space = self.opening.clearance();
        let [min, max] = [space.min(), space.max()].map(|p| Vec3::new(p.x, p.y, p.z));
        let inside = eye.cmpge(min).all() && eye.cmple(max).all();
        inside
            .then_some(0.0)
            .or_else(|| ray_enters(eye, dir, min, max))
    }

    /// Richtung der Wand (Welt) und quer dazu von `a` nach `b`.
    fn axes(&self) -> (Vec3, Vec3) {
        let (along, across) = match self.opening.edge.axis {
            WallAxis::AlongX => (Vec3::X, Vec3::Z),
            WallAxis::AlongZ => (Vec3::Z, Vec3::X),
        };
        let sign = if self.opening.a_first { 1.0 } else { -1.0 };
        (along, across * sign)
    }

    /// Lage des Blatts. Das Mesh reicht vom Band aus nach +X ([`LEAF`]). Eine
    /// Drehtür dreht sich um das Band. Eine Schiebetür fährt in die Wand: Sie
    /// wird schmaler, denn im Wandstück daneben sitzt später ein Schaufenster.
    fn leaf(&self) -> Transform {
        let (along, across) = self.axes();
        let c = self.opening.center();
        let hinge = Vec3::new(c.x, c.y, c.z) - along * (LEAF_WIDTH / 2.0);
        let angle = if self.sliding {
            0.0
        } else {
            self.state.swing * FRAC_PI_2
        };
        let dir = along * angle.cos() + across * angle.sin();
        // Ein Blatt der Breite null hätte keine Normalen; offen ist es verborgen.
        let width = if self.sliding {
            (1.0 - self.state.open()).max(0.01)
        } else {
            1.0
        };
        Transform::from_translation(hinge)
            .with_rotation(heading(dir))
            .with_scale(Vec3::new(width, 1.0, 1.0))
    }

    /// Eine offene Schiebetür steckt in der Wand.
    fn leaf_gone(&self) -> bool {
        self.sliding && self.state.open() == 1.0
    }

    /// Ist das Blatt bei diesem Schnitt zu sehen?
    fn leaf_shown(&self, cut: &ViewCut) -> bool {
        cut.shows(&self.part) && !self.leaf_gone()
    }

    /// Zarge und Blatt, wie sie gerade stehen, als Hindernisse für Blicke.
    fn blocks(&self) -> impl Iterator<Item = DoorPart> {
        let leaf = (!self.leaf_gone()).then(|| (self.leaf().compute_affine().inverse(), LEAF));
        let frame = self.frame().map(|bar| (Affine3A::IDENTITY, bar));
        let all = frame.into_iter().chain(leaf);
        all.map(|(to_local, cuboid)| DoorPart {
            portal: self.opening.portal,
            part: self.part.clone(),
            to_local,
            cuboid,
        })
    }

    /// Zarge: zwei Pfosten und ein Riegel.
    fn frame(&self) -> [Cuboid; 3] {
        let (along, across) = self.axes();
        let across = across.abs();
        let c = self.opening.center();
        let c = Vec3::new(c.x, c.y, c.z);
        let half = LEAF_WIDTH / 2.0;
        let bar = |from: f32, to: f32, bottom: f32, top: f32| {
            let deep = across * (FRAME_DEPTH / 2.0);
            let min = c + along * from + Vec3::Y * bottom - deep;
            let max = c + along * to + Vec3::Y * top + deep;
            [min.to_array(), max.to_array()]
        };
        [
            bar(-half - FRAME_WIDTH, -half, 0.0, LEAF_HEIGHT),
            bar(half, half + FRAME_WIDTH, 0.0, LEAF_HEIGHT),
            bar(
                -half - FRAME_WIDTH,
                half + FRAME_WIDTH,
                LEAF_HEIGHT,
                LEAF_HEIGHT + FRAME_WIDTH,
            ),
        ]
    }

    /// Die Zarge an der Wandlinie geteilt: Jede Hälfte liegt im Licht ihres Raums. An der
    /// Wandlinie, wo sich die Hälften mit gleichen Ecken berühren, und unter den Pfosten
    /// fehlen die Flächen. Oben bleiben die Pfosten zu, sonst fiele an der Fuge zum
    /// Riegel Sonne hindurch.
    fn frame_halves(&self) -> impl Iterator<Item = (Cuboid, Sides)> {
        let (_, across) = self.axes();
        let c = self.opening.center();
        let wall = Vec3::new(c.x, c.y, c.z);
        let (a, b) = (self.opening.a, self.opening.b);
        let sides = move |place, inward: Vec3, post: bool| {
            Facing::ALL.map(|facing| {
                let normal = Vec3::from(facing.normal().map(|n| n as f32));
                let foot = post && normal.y < 0.0;
                (!foot && normal.dot(inward) < 0.5).then_some((Some(place), facing))
            })
        };
        let bars = self.frame().into_iter().zip([true, true, false]);
        bars.flat_map(move |([min, max], post)| {
            // Die Seite mit der kleineren Koordinate zuerst.
            let (low, high) = if across.max_element() > 0.5 {
                (a, b)
            } else {
                (b, a)
            };
            let axis = across.abs().max_position();
            let (mut until, mut from) = (max, min);
            until[axis] = wall[axis];
            from[axis] = wall[axis];
            [
                ([min, until], sides(low, across.abs(), post)),
                ([from, max], sides(high, -across.abs(), post)),
            ]
        })
    }

    /// Drehung des geschlossenen Blatts, wie es auch gerade steht.
    fn shut(&self) -> Quat {
        heading(self.axes().0)
    }

    /// Seite der Tür, zu der die Fläche +Z des geschlossenen Blatts blickt.
    fn plus_z(&self) -> DoorSide {
        match (self.shut() * Vec3::Z).dot(self.axes().1) > 0.0 {
            true => DoorSide::B,
            false => DoorSide::A,
        }
    }

    const fn place(&self, side: DoorSide) -> PlaceId {
        match side {
            DoorSide::A => self.opening.a,
            DoorSide::B => self.opening.b,
        }
    }

    /// Wohin eine Fläche des Blatts blickt, wenn es geschlossen ist.
    fn facing_shut(&self, side: Facing) -> Facing {
        let vec = |f: Facing| Vec3::from(f.normal().map(|n| n as f32));
        let normal = self.shut() * vec(side);
        let is = |f: &Facing| normal.dot(vec(*f)) > 0.5;
        Facing::ALL.into_iter().find(is).unwrap_or(side)
    }

    /// Licht des Blatts: jede Seite wie ihr Raum bei geschlossener Tür, auch wenn es
    /// gerade in den anderen schwingt. Die Kanten zählen zu `a`.
    fn leaf_sides(&self) -> Sides {
        Facing::ALL.map(|side| {
            let normal = self.shut() * Vec3::from(side.normal().map(|n| n as f32));
            let to_b = normal.dot(self.axes().1) > 0.5;
            let place = self.place(if to_b { DoorSide::B } else { DoorSide::A });
            Some((Some(place), self.facing_shut(side)))
        })
    }

    /// Licht eines Dreiecks am Modell, wie bei [`Self::leaf_sides`]. Es zählt, auf
    /// welcher Seite der Blattmitte es liegt: Auch der Drücker von unten gehört zu dem
    /// Raum, in den er ragt. Was durch das ganze Blatt geht, ist eine Kante.
    fn triangle_light(&self, corners: [Vec3; 3], side: Facing) -> (PlaceId, Facing) {
        let (plus, minus) = match self.plus_z() {
            DoorSide::A => (DoorSide::A, DoorSide::B),
            DoorSide::B => (DoorSide::B, DoorSide::A),
        };
        let side_of_leaf = if corners.iter().all(|p| p.z >= -1e-4) {
            plus
        } else if corners.iter().all(|p| p.z <= 1e-4) {
            minus
        } else {
            DoorSide::A
        };
        (self.place(side_of_leaf), self.facing_shut(side))
    }

    /// Das Modell mit der Vorderseite nach außen. Die Klinke bleibt bei +X.
    fn outward(&self, model: &Model) -> Model {
        match self.plus_z() == self.outside {
            true => model.clone(),
            false => model.mirrored(),
        }
    }
}

/// Alle Türen, in der Reihenfolge der Portale.
#[derive(Resource, Clone, Debug, Default)]
pub struct Doors {
    pub all: Vec<Door>,
    /// Fuß jedes sichtbaren Bewohners im letzten Frame.
    agents: BTreeMap<AgentId, Vec3>,
    turned_away: TurnedAway,
    /// Fuß des Spielers im letzten Frame, nur in First-Person.
    player: Option<Vec3>,
    /// Neuer Spielstand: Die Blätter stehen im nächsten Bild gleich, wie sie sollen.
    fresh: bool,
    /// In Aufnahmen aus Augenhöhe (`fp:…`): Fuß dessen, der dort steht. Er öffnet
    /// Türen wie der Spieler, sonst zeigte das Bild vor einer Tür nur ihr Blatt.
    pub viewer: Option<Vec3>,
}

impl Doors {
    pub fn new(def: &DistrictDef, layout: &DistrictLayout, gb: &Graybox) -> Self {
        let building = |place: PlaceId| layout.place_meta(place)?.building_id.clone();
        let all = gb
            .openings
            .iter()
            .filter(|o| matches!(def.portals[o.portal].kind, PortalKind::Door { .. }))
            .map(|o| {
                let (a, b) = (building(o.a), building(o.b));
                let meta = |p| layout.place_meta(p).expect("Ort der Tür im Viertel");
                let (kind, outside) = LeafKind::between(meta(o.a), meta(o.b));
                Door {
                    kind,
                    outside,
                    sliding: layout.opens_itself(o.a, o.b),
                    part: GrayPart {
                        building: a.or(b),
                        floor: o.floor,
                        look: Look::Door,
                    },
                    opening: o.clone(),
                    state: DoorState::default(),
                    held_from: None,
                    shutting: false,
                }
            })
            .collect();
        Self { all, ..default() }
    }

    /// Ein anderer Spielstand: Niemand steht mehr vor einer Tür, und was offen war, sagt die
    /// neue Simulation.
    pub fn restart(&mut self) {
        for door in &mut self.all {
            (door.state, door.held_from, door.shutting) = (DoorState::default(), None, false);
        }
        *self = Self {
            all: std::mem::take(&mut self.all),
            fresh: true,
            ..default()
        };
    }

    /// Fuß des Spielers in First-Person, oder dessen, aus dessen Augen eine Aufnahme
    /// ist. Gilt nach [`update`] für den laufenden Frame.
    pub fn player(&self) -> Option<Vec3> {
        self.player
    }
}

/// Türen; braucht Takt, Szene und Spieler.
pub struct DoorsPlugin;

impl Plugin for DoorsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Occluders>().add_systems(
            Update,
            (
                update.before(crate::hud::place_labels),
                draw.after(crate::graybox::apply_cut),
            )
                .chain()
                .run_if(resource_exists::<Doors>)
                .after(BridgeSet::Scene),
        );
    }
}

/// Blatt der Tür mit dieser Nummer in [`Doors::all`]. Hat die Art ein Modell, trägt
/// diese Entität nur den Schatten, und die sichtbaren Teile hängen an ihr.
#[derive(Component, Clone, Copy, Debug)]
pub struct Leaf(usize);

/// Türen des Viertels: je Tür ein Blatt, je Gebäude und Stockwerk ein Mesh mit
/// den Zargen, alle im Licht ihrer Räume. Schatten wirft immer nur ein Quader, bei Glas
/// die grobe Form des Rahmens. Die Sichtbarkeit setzen [`draw`] und `graybox::apply_cut`.
pub fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    (doors, models): (Doors, &ModelSet),
    cut: &ViewCut,
    light: &LightMap,
) {
    let mut paint = |base_color| {
        materials.add(light.lit(StandardMaterial {
            base_color,
            perceptual_roughness: 0.8,
            reflectance: 0.2,
            ..default()
        }))
    };
    let (wood, frame_paint) = (paint(Look::Door.color()), paint(FRAME_COLOR));
    let visibility = |on: bool| {
        if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    };
    let mut frames: BTreeMap<_, (Vec<_>, Vec<_>)> = BTreeMap::new();
    let shadow_paint = materials.add(shadow_material());
    let mut paints = Paints::default();
    let mut shadows: BTreeMap<LeafKind, _> = BTreeMap::new();
    for (i, door) in doors.all.iter().enumerate() {
        let owner = wear::owner(wear::DOOR_ROW, i);
        let (a, b) = (&door.opening.a_key, &door.opening.b_key);
        let mut leaf = commands.spawn((
            Name::new(format!("tür {a} {b}")),
            Leaf(i),
            door.leaf(),
            visibility(door.leaf_shown(cut)),
        ));
        if let Some(model) = models.leaf(door.kind) {
            // Das Modell steht mittig, das Blatt beginnt am Band.
            let by = Vec3::X * (LEAF_WIDTH / 2.0);
            let shadow = shadows
                .entry(door.kind)
                .or_insert_with(|| meshes.add(model.leaf_shadow(by)))
                .clone();
            let uv = |corners, side| {
                let (place, facing) = door.triangle_light(corners, side);
                light.uv(Some(place), facing)
            };
            leaf.insert((
                Mesh3d(shadow),
                MeshMaterial3d(shadow_paint.clone()),
                RenderLayers::layer(SHADOW_LAYER),
            ))
            .with_children(|parts| {
                for (surface, name, mesh) in door.outward(model).leaf_meshes(by, owner, uv) {
                    parts.spawn((
                        Name::new(format!("türblatt {a} {b}")),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(paints.of(&surface, materials, light)),
                        Shared(name.to_string()),
                        NotShadowCaster,
                        Visibility::Inherited,
                    ));
                }
            });
        } else {
            leaf.insert((
                Mesh3d(meshes.add(wear::owned(
                    light.sided_mesh([(LEAF, door.leaf_sides())]),
                    owner,
                ))),
                MeshMaterial3d(wood.clone()),
                Shared(LEAF_NAME.into()),
            ));
        }
        let key = (door.part.building.clone(), door.part.floor);
        let (boxes, owners) = frames.entry(key).or_default();
        for (bar, sides) in door.frame_halves() {
            // Vier Ecken je gezeichneter Seite, wie in `sided_mesh`.
            owners.extend(std::iter::repeat_n(
                owner,
                4 * sides.iter().flatten().count(),
            ));
            boxes.push((bar, sides));
        }
    }
    for ((building, floor), (boxes, owners)) in frames {
        let mesh = light.sided_mesh(boxes);
        let mesh = mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, owners);
        let part = GrayPart {
            building,
            floor,
            look: Look::Door,
        };
        commands.spawn((
            Name::new(format!(
                "zargen {} {floor}",
                part.building.as_deref().unwrap_or("aussen")
            )),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(frame_paint.clone()),
            Shared(FRAME_NAME.into()),
            visibility(cut.shows(&part)),
            part,
        ));
    }
    commands.insert_resource(doors);
}

/// Lage und Sichtbarkeit der Blätter. Sie tragen kein `GrayPart`, denn eine
/// offene Schiebetür ist auch auf einem gezeigten Stockwerk verborgen.
pub fn draw(
    doors: Res<Doors>,
    cut: Res<ViewCut>,
    mut leaves: Query<(&Leaf, &mut Transform, &mut Visibility)>,
) {
    for (leaf, mut transform, mut vis) in &mut leaves {
        let door = &doors.all[leaf.0];
        transform.set_if_neq(door.leaf());
        vis.set_if_neq(if door.leaf_shown(&cut) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Wie viel schneller als bei 1× die Bewohner gehen, bei „Max“ wie bei 120×. Die
/// Vergleichsstufen von 1× (`--x1`) ändern daran nichts: Dort reicht der Schwung.
fn haste(scale: TimeScale) -> f32 {
    let ticks = |s: TimeScale| s.ticks_per_real_second();
    let of = |s: TimeScale| ticks(s).or(ticks(TimeScale::X120)).unwrap_or(1) as f32;
    of(scale) / of(TimeScale::X1)
}

/// Führt alle Türen nach.
#[allow(clippy::too_many_arguments)]
pub fn update(
    time: Res<Time<Real>>,
    clock: Res<Clockwork>,
    mode: Res<ViewMode>,
    player: Res<Player>,
    (sim, scene): (Res<Sim>, Res<CurrentScene>),
    locks: Option<Res<Locks>>,
    mut doors: ResMut<Doors>,
    mut occluders: ResMut<Occluders>,
) {
    let doors = &mut *doors;
    // In Aufnahmen liegen zwischen zwei Bildern keine Wege, sondern Stunden.
    let last = |foot: Option<Vec3>| foot.filter(|_| !clock.held);
    let me = if clock.held {
        doors.viewer
    } else {
        (*mode == ViewMode::FirstPerson).then_some(player.walk.foot)
    };
    let player = me.map(|foot| Walker::since(last(doors.player), foot));
    doors.player = me;
    let feet = |v: &AgentVisual| Vec3::new(v.position.x, v.position.y, v.position.z);
    let walkers: Vec<(&AgentVisual, Walker)> = (scene.0.agents.iter())
        .map(|v| {
            let before = last(doors.agents.get(&v.agent).copied());
            (v, Walker::since(before, feet(v)))
        })
        .collect();
    doors.agents = walkers.iter().map(|(v, w)| (v.agent, w.to)).collect();
    // Wer aus dem Bild ist, steht vor keiner Tür mehr.
    let shown = &doors.agents;
    doors.turned_away.0.retain(|id, _| shown.contains_key(id));

    // Wer mit einem Spieler im Lauf selbst geht, öffnet mit `E`. In Aufnahmen stünde sonst nur
    // ein Blatt im Bild.
    let by_hand = locks.as_ref().is_some_and(|l| l.active())
        && !clock.held
        && !autopilot::steers(&sim.0, &clock);
    let (dt, haste) = (time.delta_secs(), haste(clock.scale));
    let mut changed = occluders.doors.is_empty();
    let settles = clock.held || std::mem::take(&mut doors.fresh);
    for door in &mut doors.all {
        let locked = locks
            .as_ref()
            .is_some_and(|l| l.blocks(door.opening.portal));
        let hold = match locked {
            _ if by_hand && door.by_handle() => Hold::ByHandle,
            true => Hold::Locked,
            false => Hold::Free,
        };
        let agent = doors.turned_away.first(&sim.0, &door.opening, &walkers);
        let from = sim.0.door_opened_from(door.opening.a, door.opening.b);
        door.hold(from.map(|from| match from == door.opening.a {
            true => DoorSide::A,
            false => DoorSide::B,
        }));
        door.shutting &= agent.is_none();
        let entry = door.entry(player.as_ref(), agent.or(door.held_from), hold);
        if door.shutting && entry.is_none() {
            door.state.free_for = CLOSE_AFTER;
        }
        let before = door.state.swing;
        if settles {
            door.state.settle(entry);
        } else {
            door.state.step(entry, dt, haste);
        }
        changed |= before != door.state.swing;
    }
    if changed {
        occluders.doors = doors.all.iter().flat_map(Door::blocks).collect();
    }
}

#[cfg(test)]
mod leaf_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::aim::AimPlugin;
    use crate::args::Args;
    use crate::camera::{CamPoint, FlyCam, Follow};
    use crate::locks::LocksPlugin;
    use crate::player::tests::{frames, tap, view_app_with};
    use crate::walk_tests::registry;
    use bevy::ecs::system::RunSystemOnce;
    use city_core::SimTime;
    use city_physics::prelude::walk::WalkState;
    use city_sim::scheduler::AgentIndex;
    use city_sim::{Body, SimWorld};

    const FRAME: f32 = 1.0 / 60.0;

    pub(crate) fn mini() -> Doors {
        let reg = registry();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let (gb, _) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        Doors::new(def.unwrap(), layout.unwrap(), &gb)
    }

    /// Das Viertel mit Bild und Fadenkreuz: `setup` aus `main.rs`, HUD und
    /// Fadenkreuz wie beim Start, ohne Fenster und ohne zu zeichnen.
    pub(crate) fn drawn_app() -> App {
        drawn(false, |_| {})
    }

    /// Wie [`drawn_app`], mit einem Spieler im Viertel und seinen Sperren. Er steht noch
    /// im Treppenhaus.
    pub(crate) fn player_app() -> App {
        player_app_with(|_| {})
    }

    /// Wie [`player_app`]; `more` ergänzt die App vor dem ersten Frame.
    pub(crate) fn player_app_with(more: impl FnOnce(&mut App)) -> App {
        drawn(true, more)
    }

    fn drawn(player: bool, more: impl FnOnce(&mut App)) -> App {
        view_app_with(60.0, false, false, |app| {
            if player {
                let start = city_content::PlayerStartDef::default();
                let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                sim.spawn_player(&registry(), "mini", &start).unwrap();
            }
            app.insert_resource(Locks::new(player));
            // `setup` bringt seine eigene Kamera mit.
            let mut cams = app.world_mut().query_filtered::<Entity, With<FlyCam>>();
            let old = cams.single(app.world()).unwrap();
            app.world_mut().despawn(old);
            let start = crate::Start {
                args: Args::default(),
                cam: CamPoint::looking(Vec3::new(50.0, 60.0, 50.0), Vec3::ZERO),
            };
            app.init_asset::<StandardMaterial>()
                .init_asset::<Image>()
                .init_asset::<Font>()
                .insert_resource(start)
                .add_plugins((DoorsPlugin, AimPlugin, LocksPlugin))
                .add_systems(
                    Startup,
                    (crate::setup, crate::hud::spawn, crate::aim::spawn).chain(),
                );
            more(app);
        })
    }

    /// Ecken eines gespawnten Meshs (Welt).
    fn vertices(app: &App, mesh: &Mesh3d, at: &Transform) -> Vec<Vec3> {
        let mesh = app.world().resource::<Assets<Mesh>>().get(&mesh.0).unwrap();
        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let points = points.as_float3().unwrap().iter();
        points.map(|&p| at.transform_point(Vec3::from(p))).collect()
    }

    /// Lage zu einer Tür: neben der Mitte, über dem Boden, hinter der Wandlinie.
    fn local(o: &Opening, p: Vec3) -> Vec3 {
        let d = p - near(o, 0.0, 0.0);
        match o.edge.axis {
            WallAxis::AlongX => d,
            WallAxis::AlongZ => Vec3::new(d.z, d.y, d.x),
        }
    }

    /// Punkt auf Bodenhöhe: `depth` vor der Wandlinie (auf der Seite mit der
    /// kleineren Koordinate, wenn negativ), `along` neben der Mitte.
    fn near(o: &Opening, depth: f32, along: f32) -> Vec3 {
        let c = o.center();
        Vec3::new(c.x, c.y, c.z)
            + match o.edge.axis {
                WallAxis::AlongX => Vec3::new(along, 0.0, depth),
                WallAxis::AlongZ => Vec3::new(depth, 0.0, along),
            }
    }

    fn entry(side: DoorSide) -> Option<Entry> {
        Some(Entry { side, leads: false })
    }

    /// Lässt eine Tür `seconds` lang laufen.
    fn run(state: &mut DoorState, entry: Option<Entry>, seconds: f32) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            state.step(entry, FRAME, 1.0);
        }
    }

    /// Kommen Spieler und Bewohner im selben Frame von zwei Seiten, schwingt das
    /// Blatt vom Spieler weg.
    #[test]
    fn spieler_geht_vor() {
        for door in mini().all {
            let o = &door.opening;
            let walker = |from: f32, to: f32| Walker {
                from: near(o, from, 0.0),
                to: near(o, to, 0.0),
            };
            let (me, other) = (walker(-1.0, -0.8), walker(1.0, 0.8));
            let other_side = enters(o, &other);
            let entry = door.entry(Some(&me), other_side, Hold::Free).unwrap();
            let alone = door.entry(None, other_side, Hold::Free).unwrap();
            assert!(!alone.leads);
            // Gesperrt öffnet er sie nicht, das Blatt weicht ihm aber aus.
            for hold in [Hold::Locked, Hold::ByHandle] {
                assert_eq!(door.entry(Some(&me), other_side, hold), Some(entry));
                assert_eq!(door.entry(Some(&me), None, hold), None);
            }
            if door.sliding {
                assert_eq!((entry, alone.side), (alone, DoorSide::A));
            } else {
                assert!(entry.leads && entry.side == side_of(o, me.from));
                assert_eq!(alone.side, side_of(o, other.from));
            }
            assert_eq!(door.entry(None, None, Hold::Free), None);
        }
    }

    /// Alle 64 Türen von `mini`, davon vier Schiebetüren; je ein Gebäude.
    #[test]
    fn mini_hat_64_tueren() {
        let doors = mini();
        assert_eq!(doors.all.len(), 64);
        let keys = |d: &Door| [d.opening.a_key.clone(), d.opening.b_key.clone()];
        let sliding: Vec<_> = doors.all.iter().filter(|d| d.sliding).collect();
        assert_eq!(sliding.len(), 4, "{sliding:?}");
        for shop in ["agency_office", "bakery_shop", "kiosk_shop", "pub_taproom"] {
            assert!(sliding.iter().any(|d| keys(d).contains(&shop.to_owned())));
        }
        assert!(doors.all.iter().all(|d| d.part.building.is_some()));
    }

    /// Sie bleibt offen, solange jemand im Feld steht, und zwei Sekunden danach.
    #[test]
    fn schliesst_zwei_sekunden_nach_dem_letzten() {
        let mut state = DoorState::default();
        run(&mut state, entry(DoorSide::A), SWING_TIME);
        assert_eq!(state.open(), 1.0);
        run(&mut state, entry(DoorSide::A), 10.0);
        run(&mut state, None, 1.9);
        assert_eq!(state.open(), 1.0);
        run(&mut state, None, 0.1 + SWING_TIME + 2.0 * FRAME);
        assert_eq!(state.open(), 0.0);
        // Zwischendurch jemand: Die Zeit beginnt neu.
        run(&mut state, entry(DoorSide::A), 1.0);
        run(&mut state, None, 1.5);
        state.step(entry(DoorSide::B), FRAME, 1.0);
        run(&mut state, None, 1.9);
        assert_eq!(state.open(), 1.0);
    }

    /// Sie schwingt weg von dem, der sie öffnet. Wer von der anderen Seite
    /// dazukommt, ändert nichts, nur der Spieler dreht ein Blatt um, das ihm noch
    /// entgegenkommt.
    #[test]
    fn schwingt_vom_gehenden_weg() {
        for (side, other) in [(DoorSide::A, DoorSide::B), (DoorSide::B, DoorSide::A)] {
            let mut state = DoorState::default();
            run(&mut state, entry(side), 0.1);
            assert_eq!(state.swing.signum(), away(side));
            let mut led = state;
            run(&mut state, entry(other), 1.0);
            assert_eq!(state.swing, away(side), "bleibt");
            let player = Some(Entry {
                side: other,
                leads: true,
            });
            led.step(player, FRAME, 1.0);
            run(&mut led, entry(other), 1.0);
            assert_eq!(led.swing, away(other), "weicht dem Spieler");
            // Ganz offen ist das Blatt aus dem Weg und bleibt.
            state.step(player, FRAME, 1.0);
            assert_eq!(state.swing, away(side));
        }
    }

    /// Wer umkehrt, während sie schließt: Ein weit offenes Blatt geht auf seiner
    /// Seite wieder auf, sonst schwingt es ohne Sprung durch die Öffnung.
    #[test]
    fn umkehren_vor_dem_schliessenden_blatt() {
        for (closing, want) in [(0.05, 1.0), (0.15, -1.0), (0.24, -1.0)] {
            let mut state = DoorState::default();
            run(&mut state, entry(DoorSide::A), 1.0);
            run(&mut state, None, CLOSE_AFTER - FRAME);
            assert_eq!(state.swing, 1.0);
            run(&mut state, None, closing);
            assert!(state.target == 0.0 && state.swing < 1.0);
            let mut last = state.swing;
            for _ in 0..40 {
                state.step(entry(DoorSide::B), FRAME, 1.0);
                assert!((state.swing - last).abs() <= FRAME / SWING_TIME + 1e-5);
                last = state.swing;
            }
            assert_eq!(state.swing, want, "{closing} s nach Beginn");
        }
    }

    /// Ein Schritt von 3 m durch die Tür (120×) öffnet sie, ein Sprung von 30 m
    /// nicht. Auf einem anderen Stockwerk oder neben dem Feld geht nichts auf.
    #[test]
    fn strecke_oeffnet_sprung_nicht() {
        let doors = mini();
        for d in &doors.all {
            let o = &d.opening;
            let way = |from: Vec3, to: Vec3| enters(o, &Walker::since(Some(from), to));
            assert!(way(near(o, -1.5, 0.0), near(o, 1.5, 0.0)).is_some());
            assert!(way(near(o, -7.3, 0.0), near(o, 7.3, 0.0)).is_some());
            assert_eq!(way(near(o, -15.0, 0.0), near(o, 15.0, 0.0)), None);
            let up = Vec3::Y * 3.0;
            assert_eq!(way(near(o, -1.5, 0.0) + up, near(o, 1.5, 0.0) + up), None);
            assert_eq!(way(near(o, -1.5, 0.6), near(o, 1.5, 0.6)), None);
            assert!(enters(o, &Walker::since(None, near(o, 0.85, 0.4))).is_some());
            assert_eq!(enters(o, &Walker::since(None, near(o, 0.95, 0.0))), None);
        }
    }

    /// Ticks je Echtsekunde bei 1× im Spiel.
    fn game_x1() -> u32 {
        TimeScale::X1.ticks_per_real_second().unwrap()
    }

    /// Das Viertel wie im Spiel ab `at`, mit Türen, ohne Fenster.
    fn town(hz: f64, at: SimTime, scale: TimeScale, x1: u32) -> App {
        view_app_with(hz, true, false, |app| {
            let (content, mut sim, _) = crate::load(&Args::default(), at).unwrap();
            let mut clock = Clockwork::new(scale);
            clock.compare(x1);
            clock.set_scale(&mut sim, scale);
            app.insert_resource(content)
                .insert_resource(Sim(sim))
                .insert_resource(clock)
                .insert_resource(mini())
                .add_plugins(DoorsPlugin);
        })
    }

    use crate::bridge::Sim;

    fn doors(app: &App) -> &Doors {
        app.world().resource()
    }

    /// Eine Durchquerung: Tür, Bewohner mit Körper, Anteil offen, Weg in diesem
    /// Frame (Meter).
    #[derive(Debug)]
    struct Crossing {
        door: usize,
        full: bool,
        open: f32,
        way: f32,
    }

    /// Lässt die App `n` Frames laufen und meldet, wie weit jede Tür offen war,
    /// als ein Bewohner ihre Wandlinie querte.
    fn crossings(app: &mut App, n: u32, mut each: impl FnMut(&Doors)) -> Vec<Crossing> {
        let feet = |app: &App| -> BTreeMap<AgentId, Vec3> {
            let scene = &app.world().resource::<CurrentScene>().0;
            let foot = |p: city_core::Vec3| Vec3::new(p.x, p.y, p.z);
            scene
                .agents
                .iter()
                .map(|v| (v.agent, foot(v.position)))
                .collect()
        };
        let mut out = Vec::new();
        let mut last = feet(app);
        for _ in 0..n {
            app.update();
            let now = feet(app);
            let sim: &SimWorld = &app.world().resource::<Sim>().0;
            for (agent, &to) in &now {
                let Some(&from) = last.get(agent) else {
                    continue;
                };
                for (i, d) in doors(app).all.iter().enumerate() {
                    let c = near(&d.opening, 0.0, 0.0);
                    let through = near(&d.opening, 1.0, 0.0) - c;
                    let (p, q) = ((from - c).dot(through), (to - c).dot(through));
                    if p * q > 0.0 || p == q || (from.y - c.y).abs() > 0.5 {
                        continue;
                    }
                    let at = from.lerp(to, p / (p - q)) - c;
                    if at.with_y(0.0).length() < 0.5 {
                        let entity = sim.world().resource::<AgentIndex>().0[agent];
                        out.push(Crossing {
                            door: i,
                            full: sim.world().get::<Body>(entity).is_some(),
                            open: d.state.open(),
                            way: from.distance(to),
                        });
                    }
                }
            }
            last = now;
            each(doors(app));
        }
        out
    }

    /// Bewohner öffnen in LOD 0 und in LOD 2, auch bei 1:15, und zwar früh genug:
    /// Wer die Wandlinie quert, hat das Blatt schon hinter 60°.
    #[test]
    fn bewohner_oeffnen_rechtzeitig() {
        let mut count = [0, 0];
        for (at, x1) in [
            (SimTime::at(1, 4, 50), 30),
            (SimTime::at(1, 6, 58), 24),
            (SimTime::at(1, 7, 20), 30),
        ] {
            let mut app = town(60.0, at, TimeScale::X1, x1);
            app.world_mut().resource_mut::<Follow>().agent = None;
            let seen = crossings(&mut app, 60 * 90, |_| {});
            for full in [false, true] {
                let of = seen.iter().filter(|c| c.full == full);
                let least = of.clone().map(|c| c.open).fold(1.0, f32::min);
                eprintln!(
                    "ab {}, {x1} Ticks/s, Körper {full}: {} Durchgänge, mindestens {least:.2} offen",
                    city_scene::clock_text(at),
                    of.clone().count()
                );
                assert!(least >= CLEAR, "{least}");
                count[usize::from(full)] += of.count();
            }
        }
        assert!(count.iter().all(|&n| n >= 5), "LOD 2 und LOD 0: {count:?}");
    }

    /// Issue #158: Die Backstube ist zu, bevor der Bäcker ihre Tür erreicht. Sie
    /// bleibt zu, solange er davor steht, und auch, während er sich abwendet und
    /// geht. Unverschlossen geht sie für ihn auf, auch wenn erst jemand aufschließt,
    /// während er davor wartet.
    #[test]
    fn abgewiesene_oeffnen_nicht() {
        for (refused, reopened) in [(false, false), (true, false), (true, true)] {
            let mut app = town(60.0, SimTime::at(1, 4, 49), TimeScale::X1, 24);
            let layout = registry();
            let layout = layout.district_layout("mini").unwrap();
            let [street, bakehouse] =
                ["sidewalk_d", "bakehouse"].map(|k| layout.place_id(k).unwrap());
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            let baker = crate::camera::find_agent(sim, "Peter_Schwarz").unwrap();
            sim.set_full_for_test(baker).unwrap();
            let i = (doors(&app).all.iter())
                .position(|d| {
                    let (a, b) = (d.opening.a, d.opening.b);
                    [(a, b), (b, a)].contains(&(street, bakehouse))
                })
                .unwrap();
            let o = doors(&app).all[i].opening.clone();
            let look = |app: &App| {
                let scene = &app.world().resource::<CurrentScene>().0;
                let v = scene.agents.iter().find(|v| v.agent == baker).unwrap();
                let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
                (enters(&o, &Walker::since(None, foot)).is_some(), v.clone())
            };
            // Bis er auf dem Gehweg zur Backstube aufbricht.
            for frame in 0.. {
                app.update();
                let v = look(&app).1;
                if v.place == street
                    && matches!(v.state, VisualState::Travelling { next, .. } if next == bakehouse)
                {
                    break;
                }
                assert!(frame < 60 * 60 * 10, "kommt nicht an");
            }
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            sim.set_place_locked(bakehouse, refused);
            // Er kann schon im Feld der Tür stehen, dann ging sie in diesem Bild noch auf.
            app.world_mut().resource_mut::<Doors>().all[i].state = DoorState::default();
            let (mut before, mut after, mut open) = (0, 0, 0.0_f32);
            for _ in 0..60 * 60 {
                app.update();
                let (inside, v) = look(&app);
                let at_door = inside
                    && matches!(v.state, VisualState::Travelling { next, .. } if next == bakehouse);
                match (at_door, inside) {
                    (true, _) => {
                        before += 1;
                        if refused && before == 60 {
                            let sim = &app.world().resource::<Sim>().0;
                            let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
                            let w = Walker::since(None, foot);
                            // Neben ihm hält ein anderer die Tür offen: Er merkt
                            // sich seine Abweisung trotzdem.
                            let mut other = v.clone();
                            (other.agent, other.state) = (AgentId(0), VisualState::Idle);
                            let mut away = TurnedAway::default();
                            assert!(away.first(sim, &o, &[(&other, w), (&v, w)]).is_some());
                            let mut later = v.clone();
                            later.state = VisualState::Idle;
                            assert_eq!(away.first(sim, &o, &[(&later, w)]), None);
                            assert_eq!(away.first(sim, &o, &[(&v, w)]), None);
                            // Laut Simulation im Tick der Ankunft doch hinein.
                            later.place = bakehouse;
                            assert!(away.first(sim, &o, &[(&later, w)]).is_some());
                        }
                        if reopened && before == 60 {
                            assert_eq!(open, 0.0);
                            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                            sim.set_place_locked(bakehouse, false);
                        }
                    }
                    (_, true) => after += 1,
                    _ if before > 0 => break,
                    _ => continue,
                }
                open = open.max(doors(&app).all[i].state.open());
            }
            eprintln!(
                "verschlossen {refused}: {before} Frames davor, {after} danach, {open} offen"
            );
            assert!(before > 30);
            if !refused || reopened {
                assert_eq!(open, 1.0);
                continue;
            }
            assert!(after > 0, "die Abweisung endet vor der Tür");
            assert_eq!(open, 0.0);
            // Der Weg seit dem letzten Frame zählt noch zum Feld.
            app.update();
            assert!(doors(&app).turned_away.0.is_empty(), "er ist gegangen");
        }
    }

    /// Zeitraffer: Jede Tür, die aufgeht, geht ganz auf, bleibt es mindestens zwei
    /// Echtsekunden und wechselt dabei nicht die Seite; zu geht sie so ruhig wie bei
    /// 1×. Wer die Wandlinie quert, hat auch hier das Blatt schon hinter 60°.
    #[test]
    fn zeitraffer_ohne_flackern() {
        for (scale, hz) in [
            (TimeScale::X5, 60.0),
            (TimeScale::X20, 60.0),
            (TimeScale::X20, 30.0),
            (TimeScale::X120, 60.0),
            (TimeScale::X120, 30.0),
        ] {
            let mut app = town(hz, SimTime::at(1, 6, 55), scale, game_x1());
            app.world_mut().resource_mut::<Follow>().agent = None;
            let mut last: Vec<_> = mini().all.iter().map(|d| (d.state, 0)).collect();
            let (mut cycles, mut shortest, mut frame) = (0, u32::MAX, 0);
            let seen = crossings(&mut app, (20.0 * hz) as u32, |doors| {
                frame += 1;
                for (i, d) in doors.all.iter().enumerate() {
                    let ((before, since), now) = (last[i], d.state);
                    let turned = (now.swing - before.swing).abs() * hz as f32;
                    let calm = turned <= 1.02 / SWING_TIME;
                    assert!(calm || now.target != 0.0, "Tür {i} springt zu");
                    if before.target == now.target {
                        last[i].0 = now;
                        continue;
                    }
                    if before.target != 0.0 {
                        assert_eq!(now.target, 0.0, "Tür {i} wechselt die Seite");
                        assert_eq!(before.open(), 1.0, "Tür {i} war nicht ganz offen");
                        cycles += 1;
                        shortest = shortest.min(frame - since);
                    }
                    last[i] = (now, frame);
                }
            });
            let least = seen.iter().map(|c| c.open).fold(1.0, f32::min);
            let used: std::collections::BTreeSet<_> = seen.iter().map(|c| c.door).collect();
            eprintln!(
                "{scale:?} bei {hz} Bildern/s: {} Durchgänge an {} Türen, mindestens \
                 {least:.2} offen; {cycles} mal auf und zu, kürzestens {:.2} s offen",
                seen.len(),
                used.len(),
                f64::from(shortest) / hz
            );
            assert!(seen.len() > 5 && cycles > 3);
            assert!(f64::from(shortest) / hz >= f64::from(CLOSE_AFTER));
            assert!(least >= CLEAR, "{scale:?} bei {hz} Bildern/s: {least}");
        }
    }

    /// Ein ganzer Tag bei 120× und 30 Bildern/s: Auch wer in einem Frame vom Möbel
    /// aufsteht und weit geht, kommt durch eine offene Tür. In 20 Sekunden ab
    /// 06:55 kommt so ein Weg nicht vor.
    #[test]
    fn zeitraffer_einen_tag() {
        let mut app = town(30.0, SimTime::at(4, 0, 40), TimeScale::X120, game_x1());
        app.world_mut().resource_mut::<Follow>().agent = None;
        let seen = crossings(&mut app, 24 * 60, |_| {});
        let farthest = seen.iter().map(|c| c.way).fold(0.0, f32::max);
        let shut: Vec<_> = seen.iter().filter(|c| c.open < CLEAR).collect();
        eprintln!(
            "{} Durchgänge, weitester {farthest:.2} m in einem Frame",
            seen.len()
        );
        assert!(seen.len() > 50);
        assert!(shut.is_empty(), "{shut:?}");
    }

    /// Der Spieler öffnet nur in First-Person. Die Tür bleibt bei Pause offen,
    /// solange er davor steht, und schließt auch dann, wenn er geht.
    #[test]
    fn spieler_oeffnet_nur_in_first_person() {
        let mut app = view_app_with(60.0, true, false, |app| {
            app.insert_resource(mini()).add_plugins(DoorsPlugin);
        });
        let home = |d: &Door| {
            let o = &d.opening;
            [&o.a_key, &o.b_key].map(String::as_str) == ["a_flat_2_room", "a_stairs_0"]
        };
        let i = doors(&app).all.iter().position(home).unwrap();
        let o = doors(&app).all[i].opening.clone();
        let stand = |app: &mut App, depth: f32| {
            let foot = near(&o, depth, 0.0);
            let mut p = app.world_mut().resource_mut::<Player>();
            (p.walk, p.prev) = (WalkState::at(foot), foot);
        };
        let open = |app: &App| doors(app).all[i].state.open();
        stand(&mut app, -0.7);
        frames(&mut app, 30);
        assert_eq!(open(&app), 0.0, "Beobachter");
        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 20);
        assert_eq!(open(&app), 1.0);
        // Die Bruchbude liegt im Osten, das Blatt schwingt hinein.
        let state = doors(&app).all[i].state;
        assert_eq!(state.swing, away(DoorSide::B), "von a_stairs_0 her");
        tap(&mut app, KeyCode::Space);
        frames(&mut app, 300);
        assert_eq!(open(&app), 1.0, "Pause, er steht davor");
        stand(&mut app, -1.5);
        frames(&mut app, 115);
        assert_eq!(open(&app), 1.0);
        frames(&mut app, 25);
        assert_eq!(open(&app), 0.0, "Pause, er ist weg");
        stand(&mut app, -0.7);
        frames(&mut app, 20);
        assert_eq!(open(&app), 1.0);
        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 140);
        assert_eq!(open(&app), 0.0, "zurück im Beobachter");
    }

    /// In Aufnahmen ist jede Tür im ersten Bild ganz offen, wenn jemand in ihrem
    /// Feld steht, sonst zu. Der Weg seit dem vorigen Bild zählt nicht.
    #[test]
    fn aufnahmen_ohne_bewegung() {
        let mut app = town(60.0, SimTime::at(1, 7, 0), TimeScale::X1, game_x1());
        app.world_mut().resource_mut::<Clockwork>().held = true;
        let mut opened = 0;
        for step in 1..=80_u64 {
            let at = SimTime::at(1, 7, 0) + step * 27;
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            sim.run_until(at, true);
            app.update();
            let scene = &app.world().resource::<CurrentScene>().0;
            for d in &doors(&app).all {
                let (min, max) = field(&d.opening);
                let used = scene.agents.iter().any(|v| {
                    let p = Vec3::new(v.position.x, v.position.y, v.position.z);
                    p.cmpge(min).all() && p.cmple(max).all()
                });
                assert_eq!(d.state.open(), f32::from(u8::from(used)), "{at:?}");
                opened += u32::from(used);
            }
        }
        assert!(opened > 5, "{opened}");
    }

    /// Eine geschlossene Tür verdeckt wie eine Wand, eine offene nur dort, wo ihr
    /// Blatt steht. Über dem Schnitt verdeckt keine.
    #[test]
    fn blatt_verdeckt_wo_es_steht() {
        let mut app = town(60.0, SimTime::at(1, 3, 30), TimeScale::X1, game_x1());
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        frames(&mut app, 200);
        let blocks = |app: &App, floor: Option<i8>, a: Vec3, b: Vec3| {
            let cut = ViewCut {
                floor,
                covers: true,
                levels: vec![-1, 0, 1, 2, 3],
            };
            let head = Vec3::Y * 1.6;
            let occluders = app.world().resource::<Occluders>();
            occluders.blocks(&cut, a + head, b + head)
        };
        // Quer durch die Öffnung, und davor von Laibung zu Laibung.
        let through = |o: &Opening| (near(o, -1.2, 0.0), near(o, 1.2, 0.0));
        let beside = |o: &Opening, depth: f32| (near(o, depth, -0.6), near(o, depth, 0.6));
        let closed: Vec<_> = doors(&app)
            .all
            .iter()
            .filter(|d| d.state.open() == 0.0)
            .cloned()
            .collect();
        assert!(closed.len() > 50, "{}", closed.len());
        tap(&mut app, KeyCode::Tab);
        for door in closed
            .iter()
            .filter(|d| d.sliding)
            .chain(closed.iter().step_by(6))
        {
            let o = &door.opening;
            let name = format!("{} | {}", o.a_key, o.b_key);
            let ((a, b), (c, d)) = (through(o), beside(o, -0.5));
            assert!(blocks(&app, None, a, b), "{name}: zu");
            assert!(!blocks(&app, Some(o.floor - 1), a, b), "{name}: Schnitt");
            assert!(!blocks(&app, None, c, d), "{name}: zu, davor");
            // Er kommt von derselben Seite, sonst wiche das Blatt zur anderen aus.
            for (depth, n) in [(1.6, 1), (0.7, 20)] {
                let foot = near(o, depth, 0.0);
                let mut p = app.world_mut().resource_mut::<Player>();
                (p.walk, p.prev) = (WalkState::at(foot), foot);
                frames(&mut app, n);
            }
            assert!(!blocks(&app, None, a, b), "{name}: offen");
            // Das Blatt steht jetzt auf der anderen Seite quer vor der Wand.
            assert_eq!(blocks(&app, None, c, d), !door.sliding, "{name}: Blatt");
        }
    }

    /// Ecken des Blatts auf dem Boden (Welt).
    fn corners(leaf: &Transform) -> [Vec3; 4] {
        let t = LEAF_THICKNESS / 2.0;
        [(0.0, -t), (0.0, t), (LEAF_WIDTH, -t), (LEAF_WIDTH, t)]
            .map(|(x, z)| leaf.transform_point(Vec3::new(x, 0.0, z)))
    }

    /// Abstand eines Punkts zur Fläche des Blatts (Meter).
    fn off_leaf(leaf: &Transform, p: Vec3) -> f32 {
        let q = leaf.to_matrix().inverse().transform_point3(p);
        let t = LEAF_THICKNESS / 2.0;
        let beside = Vec2::new(
            (q.x - LEAF_WIDTH).max(-q.x).max(0.0),
            (q.z.abs() - t).max(0.0),
        );
        beside.length()
    }

    /// Jedes Blatt füllt geschlossen seine Öffnung und bleibt beim Schwingen im
    /// Feld vor der Tür: Es berührt kein Möbel und keine Treppe. Offen steht es auf
    /// der Seite, zu der der Gehende will.
    #[test]
    fn blatt_schwingt_im_freien_feld() {
        let reg = registry();
        let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        for mut door in mini().all {
            let o = door.opening.clone();
            let name = format!("{} | {}", o.a_key, o.b_key);
            let (min, max) = field(&o);
            for (side, there) in [(DoorSide::A, o.b), (DoorSide::B, o.a)] {
                for open in 0..=20_u8 {
                    let share = f32::from(open) / 20.0;
                    door.state.swing = away(side) * share;
                    let points = corners(&door.leaf());
                    for p in points {
                        let inside = p.cmpge(min - 0.001).all() && p.cmple(max + 0.001).all();
                        assert!(inside, "{name}: {p} bei {share}");
                    }
                    if door.sliding {
                        continue;
                    }
                    let tip = (points[2] + points[3]) / 2.0;
                    let at = o.from_to(city_core::Vec3::new(tip.x, tip.y, tip.z)).0;
                    assert!(share < 0.05 || at == there, "{name}: falsche Seite");
                    let mm = points.map(|p| (p * 1000.0).round().as_ivec3());
                    let lo = mm.into_iter().reduce(IVec3::min).unwrap() + 1;
                    let hi = mm.into_iter().reduce(IVec3::max).unwrap() - 1;
                    for b in furn.boxes.iter().filter(|b| b.floor == o.floor) {
                        let gap = (b.min_mm[0] - hi.x)
                            .max(lo.x - b.max_mm[0])
                            .max(b.min_mm[2] - hi.z)
                            .max(lo.z - b.max_mm[2]);
                        assert!(gap >= 0, "{name}: {} im Weg", b.object);
                    }
                    for s in gb.stairs.iter().filter(|s| s.floor == o.floor) {
                        let f = s.footprint;
                        let apart = f.x1 <= lo.x || hi.x <= f.x0 || f.y1 <= lo.z || hi.z <= f.y0;
                        assert!(apart, "{name}: Treppe im Weg");
                    }
                }
            }
            door.state.swing = 0.0;
            let [from, _, to, _] = corners(&door.leaf());
            let mid = (from + to) / 2.0;
            assert!(mid.distance(near(&o, 0.0, 0.0)) < 0.03, "{name}: {mid}");
        }
    }

    /// Wege eines Spielers durch eine Tür, von der Seite `a`: gerade und schräg,
    /// mittig und am Rahmen, und an der Wand entlang. Je Weg Anfang, Knick, Ende
    /// als (quer zur Mitte, Tiefe).
    fn paths() -> Vec<[Vec2; 3]> {
        let mut out = Vec::new();
        for x in [-0.2, -0.1, 0.0, 0.1, 0.2] {
            for degrees in [-40.0_f32, -30.0, -15.0, 0.0, 15.0, 30.0, 40.0] {
                let dir = Vec2::new(degrees.to_radians().sin(), degrees.to_radians().cos());
                let mid = Vec2::new(x, 0.0);
                out.push([mid - dir * 2.0, mid, mid + dir * 1.5]);
            }
            for side in [-1.0, 1.0] {
                let turn = Vec2::new(x, -0.42);
                out.push([Vec2::new(2.0 * side, -0.42), turn, Vec2::new(x, 1.5)]);
            }
        }
        out
    }

    /// Geht einen Weg mit `speed` und gibt den kleinsten Abstand vom Auge zum Blatt
    /// zurück und wie weit die Tür offen ist, wenn die Kapsel die Wandlinie
    /// erreicht. Eine gesperrte Tür (`locked`) öffnet er nicht. Der Fuß springt mit
    /// 64 Hz, das Auge gleitet bis zu einen Schritt dahinter, die Tür rechnet je
    /// Frame.
    fn walk(
        door: &Door,
        hold: Hold,
        path: [Vec2; 3],
        speed: f32,
        hz: f32,
        phase: f32,
    ) -> (f32, f32) {
        const STEP: f32 = 1.0 / 64.0;
        let mut door = door.clone();
        let (first, second) = (path[0].distance(path[1]), path[1].distance(path[2]));
        let sign = if door.opening.a_first { 1.0 } else { -1.0 };
        let at = |t: f32| {
            let way = (speed * t).max(0.0);
            let p = if way < first {
                path[0].lerp(path[1], way / first)
            } else {
                path[1].lerp(path[2], ((way - first) / second).min(1.0))
            };
            (p, near(&door.opening, p.y * sign, p.x))
        };
        let (mut least, mut open, mut arrived) = (f32::MAX, None, false);
        let mut last = at(0.0).1;
        for frame in 0..(((first + second) / speed + STEP) * hz) as u32 {
            let t = (frame as f32 + phase) / hz;
            let (p, foot) = at((t / STEP).floor() * STEP);
            let w = Walker {
                from: last,
                to: foot,
            };
            let entry = door.entry(Some(&w), None, hold);
            last = foot;
            // Bis er das Feld betritt, wartet die Tür in ihrer Lage.
            arrived |= entry.is_some();
            if arrived {
                door.state.step(entry, 1.0 / hz, 1.0);
            }
            // Durch ein Blatt, das schon still steht, geht man (ohne Kollision)
            // höchstens selbst.
            if door.state.swing != door.state.target {
                least = least.min(off_leaf(&door.leaf(), at(t - STEP).1));
            }
            if p.y >= 0.0 && open.is_none() {
                open = Some(door.state.open());
            }
        }
        (least, open.unwrap())
    }

    /// Gehend und rennend, auch bei 1:15, kommt ein schwingendes Blatt dem Auge nie
    /// nahe: wenn die Tür zu ist, wenn sie auf der Seite des Spielers schließt und
    /// wenn sie dort gerade für einen Entgegenkommenden aufgeht. Das gilt auch, wenn
    /// sie für ihn gesperrt ist.
    #[test]
    fn nichts_schwingt_ins_gesicht() {
        let door = mini().all.into_iter().find(|d| !d.sliding).unwrap();
        let mut states = vec![("zu", 0.0, 0.0)];
        for swing in 1..20_u8 {
            // Auf der Seite des Spielers.
            let swing = -f32::from(swing) / 20.0;
            states.push(("schließt", swing, 0.0));
            states.push(("öffnet für einen anderen", swing, -1.0));
        }
        let mut worst: BTreeMap<_, (f32, f32, String)> = BTreeMap::new();
        let holds = [Hold::Free, Hold::Locked, Hold::ByHandle];
        let all = states.iter().flat_map(|&s| holds.map(|hold| (hold, s)));
        for (hold, (name, swing, target)) in all {
            let locked = hold != Hold::Free;
            let mut door = door.clone();
            (door.state.swing, door.state.target) = (swing, target);
            for speed in [1.5, 1.875, 3.0, 3.75] {
                for hz in [30.0, 60.0, 144.0] {
                    for (path, phase) in paths().iter().flat_map(|p| [(p, 0.0), (p, 0.5)]) {
                        let (least, open) = walk(&door, hold, *path, speed, hz, phase);
                        let w =
                            worst
                                .entry((locked, name))
                                .or_insert((f32::MAX, 1.0, String::new()));
                        if least < w.0 {
                            w.0 = least;
                            w.2 = format!("Schwung {swing}, {speed} m/s, {hz} Bilder/s, {path:?}");
                        }
                        w.1 = w.1.min(open);
                    }
                }
            }
        }
        for ((locked, name), (least, open, at)) in &worst {
            eprintln!(
                "{name}, gesperrt {locked}: Auge–Blatt {least:.3} m, offen {open:.2} an der Wandlinie; {at}"
            );
        }
        for (least, _, at) in worst.values() {
            assert!(*least > 0.05, "{least} m: {at}");
        }
        let open = worst[&(false, "zu")].1;
        assert!(open > 0.5, "zu spät: {open}");
        assert_eq!(worst[&(true, "zu")].1, 0.0, "gesperrt bleibt sie zu");
    }

    /// Im laufenden Spiel: Das gezeichnete Blatt füllt geschlossen die Öffnung und
    /// steht offen quer auf der anderen Seite. Die Zargen lassen 0,9 × 2,05 m frei.
    #[test]
    fn gezeichnet_wie_gerechnet() {
        let mut app = drawn_app();
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        frames(&mut app, 200);
        // Kleinste und größte Ecke des Blatts, von der Tür aus gesehen.
        let leaf = |app: &mut App, i: usize| {
            let mut leaves = app
                .world_mut()
                .query::<(&Leaf, &Mesh3d, &Transform, &Visibility)>();
            let mut found = leaves.iter(app.world()).filter(|(leaf, ..)| leaf.0 == i);
            let (_, mesh, at, vis) = found.next().expect("kein Blatt im Bild");
            assert!(found.next().is_none());
            let o = &doors(app).all[i].opening;
            let points = vertices(app, mesh, at).into_iter().map(|p| local(o, p));
            let min = points.clone().reduce(Vec3::min).unwrap();
            (min, points.reduce(Vec3::max).unwrap(), *vis)
        };
        let same = |a: Vec3, x: f32, y: f32, z: f32| a.distance(Vec3::new(x, y, z)) < 0.001;
        tap(&mut app, KeyCode::Tab);
        let all = doors(&app).all.clone();
        let mut opened = 0;
        for (i, door) in all.iter().enumerate() {
            if door.state.open() > 0.0 {
                continue;
            }
            let (min, max, vis) = leaf(&mut app, i);
            assert!(same(min, -0.45, 0.0, -0.02), "{i}: {min}");
            assert!(same(max, 0.45, 2.05, 0.02), "{i}: {max}");
            assert_eq!(vis, Visibility::Inherited);
            // Er steht auf einmal da, auf der Seite mit der größeren Koordinate.
            app.world_mut().resource_mut::<Doors>().player = None;
            let foot = near(&door.opening, 0.7, 0.0);
            let mut p = app.world_mut().resource_mut::<Player>();
            (p.walk, p.prev) = (WalkState::at(foot), foot);
            frames(&mut app, 20);
            let (min, max, vis) = leaf(&mut app, i);
            if door.sliding {
                assert_eq!(vis, Visibility::Hidden);
            } else {
                assert!(same(min, -0.47, 0.0, -0.9), "{i}: {min}");
                assert!(same(max, -0.43, 2.05, 0.0), "{i}: {max}");
            }
            opened += 1;
        }
        assert!(opened > 50, "{opened}");

        let mut frames = app
            .world_mut()
            .query::<(&GrayPart, &Mesh3d, &Transform, Option<&Leaf>)>();
        let frames: Vec<Vec3> = frames
            .iter(app.world())
            .filter(|(part, _, _, leaf)| part.look == Look::Door && leaf.is_none())
            .flat_map(|(_, mesh, at, _)| vertices(&app, mesh, at))
            .collect();
        for door in &all {
            let near = frames
                .iter()
                .map(|&p| local(&door.opening, p))
                .filter(|p| p.x.abs() < 0.501 && (-0.001..2.101).contains(&p.y) && p.z.abs() < 0.2);
            // Vier Pfostenhälften zu vier Seiten, zwei Riegelhälften zu fünf, keine Ecke
            // davon in der Öffnung.
            assert_eq!(
                near.clone().count(),
                4 * (4 * 4 + 2 * 5),
                "{}",
                door.opening.a_key
            );
            let free = |p: Vec3| p.x.abs() > 0.449 || p.y > 2.049;
            assert!(near.clone().all(free), "{}", door.opening.a_key);
        }
    }

    /// Im Bild: 60 Blätter und ihre Zargen. Der Stockwerk-Schnitt nimmt die Türen
    /// darüber mit, und eine offene Schiebetür ist weg.
    #[test]
    fn schnitt_und_schiebetueren_im_bild() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>();
        let cut = |floor| ViewCut {
            floor,
            covers: false,
            levels: vec![-1, 0, 1, 2, 3],
        };
        let mut opened = mini();
        for door in &mut opened.all {
            door.state.settle(entry(DoorSide::A));
        }
        let first = cut(Some(1));
        let spawn = move |mut commands: Commands,
                          mut meshes: ResMut<Assets<Mesh>>,
                          mut materials: ResMut<Assets<StandardMaterial>>| {
            let light = LightMap::default();
            super::spawn(
                &mut commands,
                &mut meshes,
                &mut materials,
                (mini(), &ModelSet::default()),
                &first,
                &light,
            );
        };
        app.world_mut().run_system_once(spawn).unwrap();
        for (floor, doors) in [
            (Some(1), None),
            (Some(0), Some(mini())),
            (None, Some(opened)),
            (Some(-1), None),
        ] {
            app.insert_resource(cut(floor));
            if let Some(doors) = doors {
                app.insert_resource(doors);
            }
            app.world_mut().run_system_once(draw).unwrap();
            let mut leaves = app.world_mut().query::<(&Leaf, &Transform, &Visibility)>();
            let doors = app.world().resource::<Doors>();
            assert_eq!(leaves.iter(app.world()).count(), 64);
            for (leaf, transform, vis) in leaves.iter(app.world()) {
                let door = &doors.all[leaf.0];
                let below = floor.is_none_or(|f| door.opening.floor <= f);
                let gone = door.sliding && door.state.open() == 1.0;
                assert_eq!(vis == Visibility::Inherited, below && !gone);
                assert_eq!(*transform, door.leaf());
            }
        }
        let mut frames = app.world_mut().query::<&GrayPart>();
        let levels: std::collections::BTreeSet<_> = frames
            .iter(app.world())
            .map(|p| (p.building.clone(), p.floor))
            .collect();
        assert_eq!(levels.len(), frames.iter(app.world()).count());
        assert!(
            mini()
                .all
                .iter()
                .all(|d| { levels.contains(&(d.part.building.clone(), d.part.floor)) })
        );
    }
}
