//! Platz der Kulisse (Notiz 0075): Props ohne Funktion, nach den Möbeln.
//!
//! [`decorate`] liest nur, wo die Möbel schon stehen; verschoben wird nie eines. Was im Weg
//! ist ([`DecorPlacement::blocks`]), bekommt Kollider und sperrt die Navigation, alles andere
//! ist nur Bild. Geprüft wird jedes Stück mit seinem Hüllquader aus dem Katalog; was erst über
//! Kopfhöhe auslädt (Baum, Laterne), steht nur mit seiner Standfläche im Weg.
//!
//! Vorlagen je Raumart (Notiz 0083) füllt [`fill`] danach mit denselben Prüfungen: Was es
//! aufstellt, hat nie einen Befund.
//!
//! Lagen und Grundflächen dessen, was im Weg ist, sind ganze mm ohne Winkelfunktionen: Sie
//! gehen in die Navigation. Schräg gedreht ist nur, wodurch man hindurchgeht.

mod fill;

use super::{Item, ReachFact, Room, floods, reach_facts, rotate, strictly_inside, walk_grid};
use crate::boxes::{BoxKind, PlanRect};
use crate::coords::floor_elevation_mm;
use crate::placement::{Placement, PlacementFinding, PoseSource, Side};
use crate::switches::{LightSwitch, light_switches};
use crate::walls::{DOOR_HEIGHT_MM, WALL_THICKNESS_MM, WallAxis};
use crate::{CLEAR_HEIGHT_MM, Furnishing, Graybox, Space, spaces};
use city_content::{
    Decor, DecorDef, DecorSet, DistrictDecor, DistrictDef, DistrictLayout, MIN_FOOTPRINT_SIDE_MM,
    PoseDef, Prop, WallSide,
};
use city_core::PlaceId;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Darunter ragt etwas an Wand oder Decke in Kopfhöhe in den Weg (Unterkante über dem Boden).
pub const HEADROOM_MM: i32 = 2_000;
/// So flach darf etwas überall auf dem Boden liegen, auch vor Türen und unter Möbeln.
pub const FLAT_MM: i32 = 30;
/// So hoch über dem Boden hält eine flache Sperre ([`DecorDef::Barred`]) den Spieler auf.
pub const BARRED_MM: i32 = 2_200;
/// So tief dürfen zwei Hüllquader ineinanderragen: Rundung und Berührung.
const TOUCH_MM: f64 = 5.0;
/// So weit darf etwas über die Grundfläche seines Möbels ragen.
const OVERHANG_MM: i32 = 50;
/// So weit über der Höhe der Grundfläche darf es stehen.
const ABOVE_MM: i32 = 20;

/// Ein Stück Kulisse an seinem Platz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorPlacement {
    /// Datei und Stelle darin, wie in [`Decor`].
    pub file: String,
    pub key: String,
    /// ID im Katalog.
    pub prop: String,
    /// Ort, in dessen Licht es steht.
    pub place: PlaceId,
    pub building: Option<String>,
    pub floor: i8,
    /// Ursprung des Modells in der Welt.
    pub origin_mm: [i32; 3],
    /// Drehung in Grad wie `PoseDef::rot`, aber jedes ganze Grad.
    pub rot: u16,
    /// Hüllquader in der Welt, bei einer flachen Sperre bis [`BARRED_MM`].
    pub min_mm: [i32; 3],
    pub max_mm: [i32; 3],
    /// Im Weg wie ein Möbel: hat Kollider und sperrt die Navigation, mit der Fläche [`Self::way`].
    pub blocks: bool,
    /// Grundfläche unter Kopfhöhe. Kleiner als [`Self::plan`] nur bei dem, was frei steht und
    /// erst darüber auslädt ([`Prop::foot_mm`]): Unter einer Baumkrone geht man hindurch.
    pub way: PlanRect,
}

impl DecorPlacement {
    /// Grundfläche des Hüllquaders.
    pub const fn plan(&self) -> PlanRect {
        let (a, b) = (self.min_mm, self.max_mm);
        PlanRect::new(a[0], a[2], b[0], b[2])
    }
}

/// Was an einem Stück nicht stimmt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecorProblem {
    /// Das Möbel hat keinen Platz im Grundriss.
    ObjectWithoutPlace {
        object: String,
    },
    /// Ragt seitlich über sein Möbel oder schwebt darüber.
    OffObject {
        object: String,
    },
    /// Darunter ist keine Kulisse, auf oder in der es stehen könnte.
    NothingBelow,
    /// Liegt dort, wo jemand auf dem Möbel sitzt, liegt oder steht.
    OnSlot {
        object: String,
        slot: String,
    },
    /// Ragt aus der Innenfläche des Orts.
    OutsideRoom {
        place: String,
    },
    /// Steckt in Wand, Decke, Boden oder Treppe.
    InBuilding,
    /// Dahinter ist nicht überall Wand.
    NoWall,
    /// Draußen gibt es keine Decke.
    NoCeiling,
    OverWindow,
    OverSwitch,
    /// Überlappt ein Möbel oder andere Kulisse.
    Overlap {
        other: String,
    },
    InDoorApron {
        a: String,
        b: String,
    },
    InStairZone {
        a: String,
        b: String,
    },
    /// Liegt im Freiquadrat eines Slots.
    BlocksSlot {
        object: String,
        slot: String,
    },
    /// Ein Slot ist nicht mehr von überall erreichbar.
    CutsOffSlot {
        object: String,
        slot: String,
    },
    /// Vor einem Möbel, auf dem man sitzt oder liegt, kann niemand mehr stehen.
    InFrontOf {
        object: String,
        slot: String,
    },
    /// Der Zugang eines Portals ist nicht mehr begehbar oder abgeschnitten.
    CutsOffPortal {
        a: String,
        b: String,
    },
}

impl DecorProblem {
    /// `true` für Regel 5 (begehbar, erreichbar), `false` für Regel 10.
    pub const fn is_reachability(&self) -> bool {
        matches!(
            self,
            DecorProblem::CutsOffSlot { .. }
                | DecorProblem::InFrontOf { .. }
                | DecorProblem::CutsOffPortal { .. }
        )
    }
}

impl fmt::Display for DecorProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecorProblem::ObjectWithoutPlace { object } => {
                write!(f, "`{object}` steht an keinem Platz im Grundriss")
            }
            DecorProblem::OffObject { object } => {
                write!(f, "ragt über `{object}` hinaus oder schwebt darüber")
            }
            DecorProblem::NothingBelow => {
                f.write_str("steht auf keiner Kulisse oder ragt über sie hinaus")
            }
            DecorProblem::OnSlot { object, slot } => {
                write!(f, "liegt auf dem Slot `{object}.{slot}`")
            }
            DecorProblem::OutsideRoom { place } => {
                write!(f, "ragt aus der Innenfläche von `{place}`")
            }
            DecorProblem::InBuilding => f.write_str("steckt in Wand, Decke, Boden oder Treppe"),
            DecorProblem::NoWall => f.write_str("hängt nicht ganz vor einer Wand"),
            DecorProblem::NoCeiling => f.write_str("hängt draußen, dort ist keine Decke"),
            DecorProblem::OverWindow => f.write_str("verdeckt ein Fenster"),
            DecorProblem::OverSwitch => f.write_str("verdeckt den Lichtschalter"),
            DecorProblem::Overlap { other } => write!(f, "überlappt `{other}`"),
            DecorProblem::InDoorApron { a, b } => {
                write!(f, "liegt in der Vorzone der Tür `{a} ↔ {b}`")
            }
            DecorProblem::InStairZone { a, b } => {
                write!(f, "liegt in der Zone der Treppe `{a} ↔ {b}`")
            }
            DecorProblem::BlocksSlot { object, slot } => {
                write!(f, "liegt im Freiquadrat vor dem Slot `{object}.{slot}`")
            }
            DecorProblem::CutsOffSlot { object, slot } => {
                write!(f, "versperrt den Weg zum Slot `{object}.{slot}`")
            }
            DecorProblem::InFrontOf { object, slot } => {
                write!(f, "steht dort, wo man an `{object}.{slot}` herantritt")
            }
            DecorProblem::CutsOffPortal { a, b } => {
                write!(f, "versperrt den Weg zum Portal `{a} ↔ {b}`")
            }
        }
    }
}

/// Befund zu einem Stück Kulisse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorFinding {
    pub file: String,
    pub key: String,
    pub problem: DecorProblem,
}

/// Dreht wie [`rotate`], aber um jedes ganze Grad.
fn rotate_any(x: i32, z: i32, rot: u16) -> (i32, i32) {
    if PoseDef::ROTATIONS.contains(&rot) {
        return rotate(x, z, rot);
    }
    let (sin, cos) = f64::from(rot).to_radians().sin_cos();
    let (x, z) = (f64::from(x), f64::from(z));
    let mm = |v: f64| v.round() as i32;
    (mm(x * cos + z * sin), mm(z * cos - x * sin))
}

/// Gedrehter Quader: Ecken der Grundfläche der Reihe nach, Unter- und Oberkante.
#[derive(Clone, Copy, Debug)]
struct Body {
    corners: [[i32; 2]; 4],
    y: [i32; 2],
}

impl Body {
    fn of(prop: &Prop, origin: [i32; 3], rot: u16) -> Self {
        let ([x0, y0, z0], [x1, y1, z1]) = (prop.min_mm, prop.max_mm);
        let corners = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)].map(|(x, z)| {
            let (dx, dz) = rotate_any(x, z, rot);
            [origin[0] + dx, origin[2] + dz]
        });
        let y = [origin[1] + y0, origin[1] + y1];
        Self { corners, y }
    }

    const fn cuboid(min: [i32; 3], max: [i32; 3]) -> Self {
        let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
        Self {
            corners: [[x0, z0], [x1, z0], [x1, z1], [x0, z1]],
            y: [y0, y1],
        }
    }

    fn plan(&self) -> PlanRect {
        let [xs, zs] = [0, 1].map(|k| self.corners.map(|c| c[k]));
        let low = |v: [i32; 4]| v.into_iter().min().unwrap_or(0);
        let high = |v: [i32; 4]| v.into_iter().max().unwrap_or(0);
        PlanRect::new(low(xs), low(zs), high(xs), high(zs))
    }

    /// Ragen beide mehr als [`TOUCH_MM`] ineinander? Trennende Achsen: die Seiten beider
    /// Grundflächen und die Höhe.
    fn overlaps(&self, other: &Self) -> bool {
        let height = self.y[1].min(other.y[1]) - self.y[0].max(other.y[0]);
        if f64::from(height) <= TOUCH_MM {
            return false;
        }
        let sides = [self, other].into_iter().flat_map(|b| {
            let [p, q, r, _] = b.corners;
            [[p, q], [q, r]]
        });
        sides.into_iter().all(|[p, q]| {
            let [dx, dz] = [0, 1].map(|k| f64::from(q[k] - p[k]));
            let len = dx.hypot(dz).max(1.0);
            let span = |b: &Self| {
                let along = |c: [i32; 2]| (f64::from(c[0]) * dx + f64::from(c[1]) * dz) / len;
                let all = b.corners.map(along);
                let low = all.into_iter().fold(f64::MAX, f64::min);
                (low, all.into_iter().fold(f64::MIN, f64::max))
            };
            let (a, b) = (span(self), span(other));
            a.1.min(b.1) - a.0.max(b.0) > TOUCH_MM
        })
    }
}

/// Ein Stück mit dem, was die Prüfung braucht.
struct Piece<'a> {
    decor: Cow<'a, Decor>,
    placed: DecorPlacement,
    /// Der Hüllquader. Mit eigener Standfläche zwei: bis zur Kopfhöhe und darüber.
    bodies: Vec<Body>,
    /// Gruppe einer Vorlage und ob es deren Prop ist, nicht nur ein Teil.
    group: Option<(usize, bool)>,
}

impl Piece<'_> {
    fn overlaps(&self, other: &[Body]) -> bool {
        let mut all = self.bodies.iter();
        all.any(|a| other.iter().any(|b| a.overlaps(b)))
    }

    /// Unter- und Oberkante über dem Boden.
    fn heights(&self) -> [i32; 2] {
        let floor = floor_elevation_mm(self.placed.floor);
        [self.placed.min_mm[1], self.placed.max_mm[1]].map(|y| y - floor)
    }

    /// Steht oder liegt `self` zu Recht in `other`: ein Teil in oder unter dem Prop seiner
    /// Gruppe, oder etwas auf oder in anderer Kulisse?
    fn belongs_to(&self, other: &Self) -> bool {
        match (self.group, other.group) {
            (Some((a, false)), Some((b, true))) if a == b => true,
            _ => matches!(self.decor.def, DecorDef::OnDecor { .. }) && self.sits_on(other),
        }
    }

    /// Liegt `self` über der Grundfläche von `other`, auf oder in ihm?
    fn sits_on(&self, other: &Self) -> bool {
        let y = [other.placed.min_mm[1], other.placed.max_mm[1]];
        !matches!(other.decor.def, DecorDef::OnDecor { .. })
            && !other.is_flat()
            && other.placed.place == self.placed.place
            && (y[0]..=y[1] + ABOVE_MM).contains(&self.placed.min_mm[1])
            && (other.placed.plan().grow(OVERHANG_MM)).contains_rect(&self.placed.plan())
    }

    /// Stoßen zwei Stücke ineinander?
    fn clashes(&self, other: &Self) -> bool {
        self.placed.place == other.placed.place
            && self.is_flat() == other.is_flat()
            && self.overlaps(&other.bodies)
            && !self.belongs_to(other)
            && !other.belongs_to(self)
    }

    fn is_flat(&self) -> bool {
        matches!(self.decor.def, DecorDef::OnFloor { .. }) && self.heights()[1] <= FLAT_MM
    }
}

const fn side(wall: WallSide) -> Side {
    match wall {
        WallSide::North => Side::North,
        WallSide::East => Side::East,
        WallSide::South => Side::South,
        WallSide::West => Side::West,
    }
}

/// Ursprung und Drehung eines Stücks mit der Rückseite an der Wand `side`.
fn on_wall(prop: &Prop, inner: &PlanRect, side: Side, along: i32) -> ([i32; 2], u16) {
    let rot = side.back_to_wall_rot();
    let hull = Body::of(prop, [0; 3], rot).plan();
    let x = along - (hull.x0 + hull.x1).div_euclid(2);
    let y = along - (hull.y0 + hull.y1).div_euclid(2);
    let at = match side {
        Side::North => [x, inner.y0 - hull.y0],
        Side::South => [x, inner.y1 - hull.y1],
        Side::West => [inner.x0 - hull.x0, y],
        Side::East => [inner.x1 - hull.x1, y],
    };
    (at, rot)
}

/// Stellt die Kulisse `decor` auf und prüft sie, zuletzt die Vorlagen. Einträge mit unbekanntem
/// Prop, Möbel oder Ort fehlen; die meldet schon die Ladeprüfung.
pub fn decorate(
    def: &DistrictDef,
    layout: &DistrictLayout,
    (set, decor): (&DecorSet, &DistrictDecor),
    gb: &Graybox,
    furn: &Furnishing,
) -> (Vec<DecorPlacement>, Vec<DecorFinding>) {
    let (all, _) = spaces(def, layout);
    let by_place: BTreeMap<PlaceId, &Space> = all.iter().map(|s| (s.place, s)).collect();
    let objects: BTreeMap<&str, &Placement> = furn
        .placements
        .iter()
        .map(|p| (p.object.as_str(), p))
        .collect();
    let mut rooms: BTreeMap<PlaceId, Room> = BTreeMap::new();
    let mut findings = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for d in &decor.decor {
        let Some(prop) = set.props.get(d.def.prop()) else {
            continue;
        };
        let place = match &d.def {
            DecorDef::OnObject { object, .. } => match objects.get(object.as_str()) {
                Some(p) => Some(p.place),
                None => {
                    // Fehlt es an einem Ort mit Grundriss, ist sein Typ oder seine Pose
                    // ungültig. Das meldet schon die Ladeprüfung.
                    let mut all = layout.placed_objects().iter();
                    let host = all.find(|o| o.key == *object);
                    if host.is_some_and(|o| !by_place.contains_key(&o.place)) {
                        let object = object.clone();
                        push(
                            &mut findings,
                            d,
                            DecorProblem::ObjectWithoutPlace { object },
                        );
                    }
                    None
                }
            },
            DecorDef::OnWall { room, .. }
            | DecorDef::OnCeiling { room, .. }
            | DecorDef::OnFloor { room, .. }
            | DecorDef::Standing { room, .. }
            | DecorDef::OnDecor { room, .. }
            | DecorDef::Barred { room, .. } => layout.place_id(room),
        };
        let Some(space) = place.and_then(|p| by_place.get(&p)) else {
            continue;
        };
        let room = rooms
            .entry(space.place)
            .or_insert_with(|| Room::new(space, &all, def, gb));
        pieces.push(piece(Cow::Borrowed(d), prop, space, room, &objects));
    }
    let switches = light_switches(layout, gb, furn);
    let faulty = faulty(furn);
    for (i, p) in pieces.iter().enumerate() {
        let room = &rooms[&p.placed.place];
        if let DecorDef::OnObject { object, .. } = &p.decor.def
            && faulty.contains(object.as_str())
        {
            continue;
        }
        let ctx = Check {
            def,
            gb,
            furn,
            faulty: &faulty,
            room,
        };
        let mut problems = Vec::new();
        ctx.own_place(p, &mut problems);
        ctx.surroundings(p, &switches, &mut problems);
        if matches!(p.decor.def, DecorDef::OnDecor { .. }) && !pieces.iter().any(|o| p.sits_on(o)) {
            problems.push(DecorProblem::NothingBelow);
        }
        for other in &pieces[i + 1..] {
            if p.clashes(other) {
                let other = other.decor.key.clone();
                problems.push(DecorProblem::Overlap { other });
            }
        }
        for problem in problems {
            push(&mut findings, &p.decor, problem);
        }
    }
    for (place, room) in &rooms {
        let here = pieces.iter().filter(|p| p.placed.place == *place);
        let blocking: Vec<&Piece> = here.filter(|p| p.placed.blocks).collect();
        for (p, problem) in cut_off(def, room, (furn, &faulty), *place, &blocking) {
            push(&mut findings, &p.decor, problem);
        }
    }
    let town = Town {
        def,
        layout,
        set,
        gb,
        furn,
        faulty: &faulty,
        switches: &switches,
        objects: &objects,
        spaces: &all,
    };
    fill::fill(&town, &decor.templates, &mut rooms, &mut pieces);
    (pieces.into_iter().map(|p| p.placed).collect(), findings)
}

/// Was [`fill`] vom Viertel braucht.
struct Town<'a> {
    def: &'a DistrictDef,
    layout: &'a DistrictLayout,
    set: &'a DecorSet,
    gb: &'a Graybox,
    furn: &'a Furnishing,
    faulty: &'a BTreeSet<&'a str>,
    switches: &'a [LightSwitch],
    objects: &'a BTreeMap<&'a str, &'a Placement>,
    spaces: &'a [Space],
}

/// Möbel mit eigenem Befund. Gemeldet wird nur der Verursacher (Notiz 0035, Peter,
/// 2026-12-21): Was daraus für die Kulisse folgt, bleibt still.
fn faulty(furn: &Furnishing) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    for f in &furn.findings {
        out.insert(f.id());
        if let PlacementFinding::Overlap { other, .. } = f {
            out.insert(other);
        }
    }
    out
}

fn push(out: &mut Vec<DecorFinding>, decor: &Decor, problem: DecorProblem) {
    out.push(DecorFinding {
        file: decor.file.clone(),
        key: decor.key.clone(),
        problem,
    });
}

/// Rechnet die Lage eines Eintrags aus.
fn piece<'a>(
    decor: Cow<'a, Decor>,
    prop: &Prop,
    space: &Space,
    room: &Room,
    objects: &BTreeMap<&str, &Placement>,
) -> Piece<'a> {
    let floor = floor_elevation_mm(space.floor);
    let (at, y, rot) = match &decor.def {
        DecorDef::OnObject {
            object,
            x_mm,
            y_mm,
            z_mm,
            rot,
            ..
        } => {
            let pose = objects[object.as_str()].pose;
            let (dx, dy) = rotate(*x_mm, *z_mm, pose.rot);
            let at = [pose.x_mm + dx, pose.y_mm + dy];
            (at, *y_mm, (pose.rot + rot) % 360)
        }
        DecorDef::OnWall {
            wall,
            along_mm,
            height_mm,
            ..
        } => {
            let (at, rot) = on_wall(prop, &room.inner, side(*wall), *along_mm);
            (at, *height_mm, rot)
        }
        DecorDef::OnCeiling {
            x_mm, y_mm, rot, ..
        } => {
            let height = prop.max_mm[1] - prop.min_mm[1];
            ([*x_mm, *y_mm], CLEAR_HEIGHT_MM - height, *rot)
        }
        DecorDef::OnFloor {
            x_mm, y_mm, rot, ..
        }
        | DecorDef::Standing {
            x_mm, y_mm, rot, ..
        }
        | DecorDef::Barred {
            x_mm, y_mm, rot, ..
        } => ([*x_mm, *y_mm], 0, *rot),
        DecorDef::OnDecor {
            x_mm,
            y_mm,
            height_mm,
            rot,
            ..
        } => ([*x_mm, *y_mm], *height_mm, *rot),
    };
    // `y` ist die Unterkante des Stücks, nicht der Ursprung des Modells.
    let origin_mm = [at[0], floor + y - prop.min_mm[1], at[1]];
    let body = Body::of(prop, origin_mm, rot);
    let plan = body.plan();
    let foot = match decor.def {
        DecorDef::Standing { .. } => prop.foot_mm,
        _ => None,
    };
    let bodies = match foot {
        None => vec![body],
        Some([x0, z0, x1, z1]) => {
            let head = floor + HEADROOM_MM;
            let mut narrow = prop.clone();
            [narrow.min_mm[0], narrow.min_mm[2]] = [x0, z0];
            [narrow.max_mm[0], narrow.max_mm[2]] = [x1, z1];
            let mut below = Body::of(&narrow, origin_mm, rot);
            let mut above = body;
            (below.y[1], above.y[0]) = (head, head);
            vec![below, above]
        }
    };
    let way = bodies[0].plan();
    let wide = plan.width().min(plan.depth()) > MIN_FOOTPRINT_SIDE_MM;
    let blocks = match decor.def {
        DecorDef::Standing { .. } | DecorDef::Barred { .. } => true,
        DecorDef::OnWall { curtain: true, .. } => false,
        DecorDef::OnWall { .. } | DecorDef::OnCeiling { .. } => wide && y < HEADROOM_MM,
        DecorDef::OnObject { .. } | DecorDef::OnFloor { .. } | DecorDef::OnDecor { .. } => false,
    };
    let top = match decor.def {
        DecorDef::Barred { .. } => floor + BARRED_MM,
        _ => body.y[1],
    };
    let placed = DecorPlacement {
        file: decor.file.clone(),
        key: decor.key.clone(),
        prop: prop.id.clone(),
        place: space.place,
        building: space.building.clone(),
        floor: space.floor,
        origin_mm,
        rot,
        min_mm: [plan.x0, body.y[0], plan.y0],
        max_mm: [plan.x1, top, plan.y1],
        blocks,
        way,
    };
    Piece {
        decor,
        placed,
        bodies,
        group: None,
    }
}

/// Prüfung eines Stücks in seinem Ort.
struct Check<'a> {
    def: &'a DistrictDef,
    gb: &'a Graybox,
    furn: &'a Furnishing,
    /// Möbel mit eigenem Befund ([`faulty`]).
    faulty: &'a BTreeSet<&'a str>,
    room: &'a Room,
}

impl Check<'_> {
    /// Passt es zu dem, worauf oder woran es sitzt?
    fn own_place(&self, p: &Piece, out: &mut Vec<DecorProblem>) {
        let plan = p.placed.plan();
        match &p.decor.def {
            DecorDef::OnObject { object, .. } => {
                let mut all = self.furn.placements.iter();
                let Some(host) = all.find(|o| o.object == *object) else {
                    return;
                };
                let foot = host.footprint.map(|f| f.grow(OVERHANG_MM));
                let bottom = p.heights()[0];
                let on_it = (0..=host.height_mm + ABOVE_MM).contains(&bottom);
                if !on_it || !foot.is_some_and(|f| f.contains_rect(&plan)) {
                    let object = object.clone();
                    out.push(DecorProblem::OffObject { object });
                }
                for s in host.slots.iter().filter(|s| s.clearance.is_none()) {
                    if strictly_inside(&plan, [s.point_mm[0], s.point_mm[2]]) {
                        out.push(DecorProblem::OnSlot {
                            object: object.clone(),
                            slot: s.slot.clone(),
                        });
                    }
                }
                return;
            }
            DecorDef::OnWall { wall, curtain, .. } => self.wall(p, side(*wall), *curtain, out),
            DecorDef::OnCeiling { .. } if p.placed.building.is_none() => {
                out.push(DecorProblem::NoCeiling);
            }
            _ => {}
        }
        // Eine Krone darf über die Straße ragen.
        if !self.room.inner.contains_rect(&p.placed.way) {
            let place = self.room.key.clone();
            out.push(DecorProblem::OutsideRoom { place });
        }
    }

    /// Ist hinter dem ganzen Stück Wand, und kein Fenster? Vorhänge dürfen davor hängen.
    fn wall(&self, p: &Piece, side: Side, curtain: bool, out: &mut Vec<DecorProblem>) {
        let inner = self.room.inner;
        let half = WALL_THICKNESS_MM / 2;
        let (axis, line) = match side {
            Side::North => (WallAxis::AlongX, inner.y0 - half),
            Side::South => (WallAxis::AlongX, inner.y1 + half),
            Side::West => (WallAxis::AlongZ, inner.x0 - half),
            Side::East => (WallAxis::AlongZ, inner.x1 + half),
        };
        // Fläche der Wand: entlang der Wand und in der Höhe.
        let front = |min: [i32; 3], max: [i32; 3]| match axis {
            WallAxis::AlongX => PlanRect::new(min[0], min[1], max[0], max[1]),
            WallAxis::AlongZ => PlanRect::new(min[2], min[1], max[2], max[1]),
        };
        let across = match axis {
            WallAxis::AlongX => 2,
            WallAxis::AlongZ => 0,
        };
        let own = front(p.placed.min_mm, p.placed.max_mm);
        let solid = [BoxKind::Wall, BoxKind::StairWall, BoxKind::Filler];
        let behind = self.gb.boxes.iter().filter(|b| {
            solid.contains(&b.kind) && b.min_mm[across] <= line && line <= b.max_mm[across]
        });
        let behind: Vec<PlanRect> = behind.map(|b| front(b.min_mm, b.max_mm)).collect();
        if !own.subtract(&behind).is_empty() {
            out.push(DecorProblem::NoWall);
        }
        if curtain {
            return;
        }
        let mut panes = self.gb.windows.iter().filter(|w| {
            let edge = w.edge;
            edge.axis == axis && (edge.line - line).abs() <= half
        });
        if panes.any(|w| {
            let hole = w.hole();
            front(hole.min_mm, hole.max_mm).overlaps(&own)
        }) {
            out.push(DecorProblem::OverWindow);
        }
    }

    /// Gebäude, Möbel, Türen, Treppen, Slots und Lichtschalter.
    fn surroundings(&self, p: &Piece, switches: &[LightSwitch], out: &mut Vec<DecorProblem>) {
        let same_house =
            |b: &Option<String>| p.placed.building.is_none() || *b == p.placed.building;
        let solid = self.gb.boxes.iter().filter(|b| same_house(&b.building));
        if solid
            .map(|b| Body::cuboid(b.min_mm, b.max_mm))
            .any(|b| p.overlaps(&[b]))
        {
            out.push(DecorProblem::InBuilding);
        }
        if p.is_flat() {
            return;
        }
        let host = match &p.decor.def {
            DecorDef::OnObject { object, .. } => Some(object),
            _ => None,
        };
        let sound = |object: &str| !self.faulty.contains(object);
        for b in self.furn.boxes.iter().filter(|b| sound(&b.object)) {
            if host != Some(&b.object) && p.overlaps(&[Body::cuboid(b.min_mm, b.max_mm)]) {
                let other = b.object.clone();
                out.push(DecorProblem::Overlap { other });
            }
        }
        if host.is_some() {
            return;
        }
        let plan = p.placed.way;
        let pair = |portal: usize| {
            let portal = &self.def.portals[portal];
            (portal.a.clone(), portal.b.clone())
        };
        let [bottom, top] = p.heights();
        if bottom < DOOR_HEIGHT_MM {
            for apron in self.room.aprons.iter().filter(|a| a.rect.overlaps(&plan)) {
                let (a, b) = pair(apron.portal);
                out.push(DecorProblem::InDoorApron { a, b });
            }
        }
        // Flaches an der Wand stört auf der Treppe niemanden.
        let on_floor = matches!(p.decor.def, DecorDef::OnFloor { .. });
        if p.placed.blocks || on_floor {
            let zones = self.room.stair_zones.iter();
            for zone in zones.filter(|z| z.rect.overlaps(&plan)) {
                let (a, b) = pair(zone.portal);
                out.push(DecorProblem::InStairZone { a, b });
            }
            let here = self.furn.placements.iter();
            for o in here.filter(|o| o.place == p.placed.place && sound(&o.object)) {
                for s in &o.slots {
                    if s.clearance.is_some_and(|c| c.overlaps(&plan)) {
                        out.push(DecorProblem::BlocksSlot {
                            object: o.object.clone(),
                            slot: s.slot.clone(),
                        });
                    }
                }
            }
        }
        let floor = floor_elevation_mm(p.placed.floor);
        if switches.iter().any(|s| {
            let (area, low, high) = s.keep_free();
            s.place == p.placed.place
                && area.overlaps(&plan)
                && bottom + floor < high
                && top + floor > low
        }) {
            out.push(DecorProblem::OverSwitch);
        }
    }
}

/// Probleme mit Wegen in einem Ort: die der Slots, Portale, die nicht von einander aus
/// erreichbar sind, und Slots (Möbel, Slot), deren erster Zugangspunkt nicht begehbar ist.
/// Regel 5 genügt einer von dreien, aber am ersten setzt man sich aufs Sofa und kniet am Bett.
type Ways = (
    BTreeSet<ReachFact>,
    BTreeSet<(usize, usize)>,
    BTreeSet<(usize, usize)>,
);

fn ways(room: &Room, items: &[&Item], blocking: &[Item]) -> Ways {
    let all: Vec<&Item> = items.iter().copied().chain(blocking).collect();
    let grid = walk_grid(room, &all);
    let floods = floods(room, &grid);
    let mut apart = BTreeSet::new();
    for (k, flood) in floods.iter().enumerate() {
        for (l, start) in room.starts.iter().enumerate() {
            let cell = grid.walkable(start.point);
            if let (Some(flood), Some(cell)) = (flood, cell)
                && !flood[cell]
            {
                apart.insert((k, l));
            }
        }
    }
    let slots = items.iter().enumerate();
    let slots = slots.flat_map(|(i, item)| item.slots.iter().enumerate().map(move |s| (i, s)));
    let behind = slots
        .filter(|(_, (_, slot))| {
            let first = slot.access_mm.first();
            first.is_some_and(|&p| grid.walkable(p).is_none())
        })
        .map(|(i, (s, _))| (i, s))
        .collect();
    (reach_facts(room, &grid, items), apart, behind)
}

/// Wege in einem Ort, wie sie ohne die geprüften Stücke sind.
struct Paths<'a> {
    def: &'a DistrictDef,
    room: &'a Room,
    items: Vec<Item>,
    before: Ways,
}

impl<'a> Paths<'a> {
    /// `already` steht schon da; was es versperrt, zählt nicht noch einmal.
    fn new(
        def: &'a DistrictDef,
        room: &'a Room,
        (furn, faulty): (&Furnishing, &BTreeSet<&str>),
        place: PlaceId,
        already: &[Item],
    ) -> Self {
        let here = furn.placements.iter().filter(|p| p.place == place);
        let items: Vec<Item> = here
            .filter(|p| p.source != PoseSource::Fallback)
            .map(|p| Item {
                key: p.object.clone(),
                footprint: p.footprint,
                slots: match faulty.contains(p.object.as_str()) {
                    true => Vec::new(),
                    false => p.slots.clone(),
                },
            })
            .collect();
        let before = ways(room, &items.iter().collect::<Vec<_>>(), already);
        Self {
            def,
            room,
            items,
            before,
        }
    }

    /// Was mit `blocking` im Weg nicht mehr erreichbar ist, vorher aber war.
    fn worse(&self, blocking: &[Item]) -> Option<DecorProblem> {
        let items: Vec<&Item> = self.items.iter().collect();
        let (before, after) = (&self.before, ways(self.room, &items, blocking));
        let portal = |k: usize| {
            let p = &self.def.portals[self.room.starts[k].portal];
            let (a, b) = (p.a.clone(), p.b.clone());
            DecorProblem::CutsOffPortal { a, b }
        };
        if let Some(fact) = after.0.difference(&before.0).next() {
            let (i, s) = match *fact {
                ReachFact::Portal(k) => return Some(portal(k)),
                ReachFact::SlotNotWalkable(i, s)
                | ReachFact::SlotFrom(i, s, _)
                | ReachFact::SlotSplit(i, s) => (i, s),
            };
            return Some(DecorProblem::CutsOffSlot {
                object: items[i].key.clone(),
                slot: items[i].slots[s].slot.clone(),
            });
        }
        if let Some(&(_, l)) = after.1.difference(&before.1).next() {
            return Some(portal(l));
        }
        let &(i, s) = after.2.difference(&before.2).next()?;
        Some(DecorProblem::InFrontOf {
            object: items[i].key.clone(),
            slot: items[i].slots[s].slot.clone(),
        })
    }
}

/// Radius des Spielers in der Ansicht, wie in `city_headless/tests/autopilot_lod0.rs`.
const PLAYER_MM: i32 = 280;
/// Abstand der geprüften Plätze. Der Radius zählt um die Hälfte kleiner, damit kein schmaler
/// Streifen zwischen zwei Plätze fällt.
const STAND_STEP_MM: i32 = 50;
/// So weit ist es von jedem Platz, an dem der Spieler stehen kann, höchstens zur nächsten
/// erreichbaren Zelle. Darunter bleibt der Versatz seines Körpers sicher unter 0,5 m.
const NICHE_MM: i32 = 400;

/// Plätze, auf denen der Spieler stehen kann, aber niemand in der Nähe gehen: Nischen hinter
/// Tischen und neben Schränken.
fn niches(room: &Room, items: &[Item], blocking: &[Item]) -> BTreeSet<[i32; 2]> {
    let all: Vec<&Item> = items.iter().chain(blocking).collect();
    let grid = walk_grid(room, &all);
    let floods = floods(room, &grid);
    let reached = |[x, y]: [i32; 2]| {
        let cell = room
            .inner
            .contains_point(x, y)
            .then(|| grid.walkable([x, y]));
        let cell = cell.flatten();
        cell.is_some_and(|c| floods.iter().flatten().any(|f| f[c]))
    };
    let solid = all.iter().filter_map(|i| i.footprint);
    let solid: Vec<PlanRect> = solid.chain(room.stair_blocks.iter().copied()).collect();
    let radius = PLAYER_MM - STAND_STEP_MM / 2;
    let space = room.inner.grow(-radius);
    let stands = |x: i32, y: i32| {
        space.contains_point(x, y)
            && solid.iter().all(|r| {
                let dx = (r.x0 - x).max(x - r.x1).max(0);
                let dy = (r.y0 - y).max(y - r.y1).max(0);
                dx * dx + dy * dy >= radius * radius
            })
    };
    let (step, cells) = (grid.cell, NICHE_MM / grid.cell);
    let near = |x: i32, y: i32| {
        (-cells..=cells).any(|j| {
            (-cells..=cells)
                .any(|i| i * i + j * j <= cells * cells && reached([x + i * step, y + j * step]))
        })
    };
    let mut out = BTreeSet::new();
    for y in (space.y0..=space.y1).step_by(STAND_STEP_MM as usize) {
        for x in (space.x0..=space.x1).step_by(STAND_STEP_MM as usize) {
            if stands(x, y) && !near(x, y) {
                out.insert([x, y]);
            }
        }
    }
    out
}

/// Ein Stück als Hindernis.
fn obstacle(p: &Piece) -> Item {
    Item {
        key: p.decor.key.clone(),
        footprint: Some(p.placed.way),
        slots: Vec::new(),
    }
}

/// Wer in diesem Ort einen Weg versperrt, der ohne ihn frei ist. Das Stück, mit dem es
/// eng wird, bekommt den Befund und zählt für die übrigen nicht mehr.
fn cut_off<'a, 'b>(
    def: &DistrictDef,
    room: &Room,
    furn: (&Furnishing, &BTreeSet<&str>),
    place: PlaceId,
    blocking: &[&'a Piece<'b>],
) -> Vec<(&'a Piece<'b>, DecorProblem)> {
    if blocking.is_empty() {
        return Vec::new();
    }
    let paths = Paths::new(def, room, furn, place, &[]);
    let all: Vec<Item> = blocking.iter().map(|p| obstacle(p)).collect();
    if paths.worse(&all).is_none() {
        return Vec::new();
    }
    let (mut kept, mut out) = (Vec::new(), Vec::new());
    for &p in blocking {
        kept.push(obstacle(p));
        if let Some(problem) = paths.worse(&kept) {
            kept.pop();
            out.push((p, problem));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::PortalPoint;

    /// Zwischen einer Stuhlreihe und der Wand bleiben 0,61 m: Der Spieler passt hinein
    /// (0,56 m), die Navigation nicht (0,6 m im 0,1-m-Raster).
    #[test]
    fn nische_hinter_der_stuhlreihe() {
        let room = Room {
            key: "r".into(),
            inner: PlanRect::new(100, 100, 6_100, 5_100),
            aprons: Vec::new(),
            stair_zones: Vec::new(),
            stair_blocks: Vec::new(),
            starts: vec![PortalPoint {
                point: [3_000, 4_500],
                portal: 0,
            }],
            walls: [true; 4],
        };
        let row = |gap: i32| Item {
            key: "stuhlreihe".into(),
            footprint: Some(PlanRect::new(2_000, 100 + gap, 4_000, 1_500 + gap)),
            slots: Vec::new(),
        };
        assert!(niches(&room, &[], &[]).is_empty());
        assert!(niches(&room, &[], &[row(0)]).is_empty(), "an der Wand");
        assert!(!niches(&room, &[], &[row(610)]).is_empty());
        assert!(niches(&room, &[], &[row(900)]).is_empty(), "begehbar");
    }

    /// Um 45° gedreht passt ein Quader neben einen anderen, auch wenn sich die Hüllen
    /// überdecken. Berührung ist keine Überlappung.
    #[test]
    fn schraege_quader() {
        let prop = |half: i32| Prop {
            id: "p".into(),
            model: "p.glb".into(),
            min_mm: [-half, 0, -half],
            max_mm: [half, 100, half],
            foot_mm: None,
            triangles: 12,
        };
        let turned = Body::of(&prop(100), [0, 0, 0], 45);
        assert_eq!(turned.plan(), PlanRect::new(-141, -141, 141, 141));
        let at = |x: i32, z: i32, y: i32| Body::cuboid([x, y, z], [x + 100, y + 50, z + 100]);
        assert!(turned.plan().overlaps(&at(90, 90, 0).plan()));
        assert!(!turned.overlaps(&at(90, 90, 0)));
        assert!(turned.overlaps(&at(50, 50, 0)));
        assert!(!turned.overlaps(&at(50, 50, 100)), "darüber");
        let straight = Body::of(&prop(100), [0, 0, 0], 0);
        assert!(!straight.overlaps(&at(100, 0, 0)), "Berührung");
        assert!(straight.overlaps(&at(90, 0, 0)));
    }

    /// Vierteldrehungen kommen aus der Tabelle, dazwischen liegt der Winkel im selben Sinn.
    #[test]
    fn drehsinn() {
        assert_eq!(rotate_any(0, 1_000, 90), (1_000, 0));
        assert_eq!(rotate_any(0, 1_000, 89), (1_000, 17));
        assert_eq!(rotate_any(0, 1_000, 271), (-1_000, 17));
        assert_eq!(rotate_any(1_000, 0, 45), (707, -707));
    }
}
