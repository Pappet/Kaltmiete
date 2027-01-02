//! Was hinter Wänden und geschlossenen Türen liegt, wird nicht gezeichnet (Issue #275).
//!
//! Von dem Ort, an dem das Auge ist, geht es durch Türen, Fenster und Treppenlöcher weiter
//! ([`Sight::seen`]). Jede Öffnung lässt nur den Ausschnitt des Bilds übrig, in dem sie liegt,
//! und nur von der Seite, auf der das Auge ist: Ein gerader Blick kehrt nicht um.
//! Der Ausschnitt ist ein Rechteck und eher zu groß: Ein Raum fehlt nur, wenn ihn wirklich
//! nichts zeigt. Gerechnet wird in dem Bild, für das es gilt, auch mit den Türen; deshalb
//! springt nichts ins Bild.
//!
//! Das gilt nur mit allen Stockwerken und Decken, also in First-Person. Im Beobachter fehlen
//! Decken und Dächer, dort ist alles zu sehen.
//!
//! Betroffen ist, was [`InRoom`] trägt: Möbel und Kulisse, der größte Teil aller Dreiecke. Ihre
//! Schatten sind eigene Meshes. Sie bleiben, wenn der Raum zu sehen ist oder die Sonne durch
//! ihn hindurch anderswo hinscheint ([`Sight::sun_crosses`]).

use std::collections::BTreeMap;

use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::prelude::*;
use city_content::{DistrictDef, DistrictLayout};
use city_core::PlaceId;
use city_graybox::coords::{FLOOR_HEIGHT_MM, floor_elevation_mm};
use city_graybox::walls::{Edge, WALL_THICKNESS_MM, WallAxis};
use city_graybox::{BoxKind, CLEAR_HEIGHT_MM, GrayBox, Graybox, PlanRect, SLAB_MM, Space};

use crate::daylight::Sun;
use crate::doors::{Door, Doors, LeafKind};
use crate::graybox::{SHADOW_LAYER, ViewCut, segment_hits_box};

/// Ort für die Sicht: ein Raum, oder `None` für alles draußen.
pub type Node = Option<PlaceId>;

/// So nah an einer Wand oder Decke zählt das Auge auch zum Raum dahinter (mm): Es kann in
/// einer Türöffnung oder auf einer Treppe zwischen zwei Stockwerken sein.
const NEAR_WALL_MM: i32 = 250;
/// Zugabe um jede Öffnung (Meter), gegen Rundung.
const SLACK: f32 = 0.02;
/// Näher an der Ebene des Auges lässt sich eine Ecke nicht mehr ins Bild rechnen (Meter).
const NEAR: f32 = 0.01;

/// Ausschnitt des Bilds, je Achse von −1 bis 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    min: Vec2,
    max: Vec2,
}

impl Region {
    const FULL: Self = Self {
        min: Vec2::NEG_ONE,
        max: Vec2::ONE,
    };

    fn intersect(self, other: Self) -> Option<Self> {
        let (min, max) = (self.min.max(other.min), self.max.min(other.max));
        min.cmple(max).all().then_some(Self { min, max })
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// Wo der Quader im Bild liegt. `None` hinter dem Auge, das ganze Bild, wenn er bis
    /// hinter das Auge reicht.
    fn of((min, max): (Vec3, Vec3), clip_from_world: &Mat4) -> Option<Self> {
        let corners: [Vec4; 8] = std::array::from_fn(|i| {
            let pick = |bit: usize, k: usize| if i >> bit & 1 == 0 { min[k] } else { max[k] };
            *clip_from_world * Vec4::new(pick(0, 0), pick(1, 1), pick(2, 2), 1.0)
        });
        // `w` ist der Abstand von der Ebene des Auges.
        let behind = corners.iter().filter(|c| c.w < NEAR).count();
        match behind {
            8 => return None,
            0 => {}
            _ => return Some(Self::FULL),
        }
        let start = Self {
            min: Vec2::INFINITY,
            max: Vec2::NEG_INFINITY,
        };
        Some(corners.iter().fold(start, |all, c| {
            let at = c.xy() / c.w;
            Self {
                min: all.min.min(at),
                max: all.max.max(at),
            }
        }))
    }
}

/// Öffnung zwischen zwei Orten.
#[derive(Clone, Debug)]
struct Gap {
    /// Die Orte auf der Seite mit der kleineren und der größeren Koordinate auf `axis`.
    ends: [Node; 2],
    /// Achse, die hindurchführt: 0 bis 2 für x, y und z.
    axis: usize,
    hull: (Vec3, Vec3),
    /// Portal, wenn eine Tür sie verschließen kann.
    door: Option<usize>,
}

impl Gap {
    /// Wohin ein Blick von `eye` aus kommt, der am Ort `node` in diese Öffnung fällt.
    fn beyond(&self, node: Node, eye: Vec3) -> Option<Node> {
        let (min, max) = self.hull;
        if self.ends[0] == node {
            (eye[self.axis] <= max[self.axis]).then_some(self.ends[1])
        } else {
            (eye[self.axis] >= min[self.axis]).then_some(self.ends[0])
        }
    }
}

/// Achse quer zu einer Wand.
const fn across(edge: &Edge) -> usize {
    match edge.axis {
        WallAxis::AlongX => 2,
        WallAxis::AlongZ => 0,
    }
}

/// Räume und Öffnungen des Viertels.
#[derive(Resource, Clone, Debug, Default)]
pub struct Sight {
    rooms: BTreeMap<PlaceId, (PlanRect, i8)>,
    /// Umriss jedes Hauses mit Unter- und Oberkante (mm).
    houses: Vec<(PlanRect, [i32; 2])>,
    gaps: Vec<Gap>,
    /// Öffnungen je Ort, als Stellen in `gaps`.
    at: BTreeMap<Node, Vec<usize>>,
}

/// Was man sieht, und in welchem Ausschnitt.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    nodes: BTreeMap<Node, Region>,
    clip_from_world: Mat4,
}

impl Seen {
    /// Ist etwas mit diesem Hüllquader an diesem Ort vielleicht zu sehen?
    pub fn shows(&self, node: Node, hull: (Vec3, Vec3)) -> bool {
        self.nodes.get(&node).is_some_and(|region| {
            let on = Region::of(hull, &self.clip_from_world);
            on.is_some_and(|on| on.intersect(*region).is_some())
        })
    }
}

fn hull_of(b: &GrayBox) -> (Vec3, Vec3) {
    let (min, max) = (b.min(), b.max());
    let (min, max) = (
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, max.y, max.z),
    );
    (min - SLACK, max + SLACK)
}

impl Sight {
    pub fn new(def: &DistrictDef, layout: &DistrictLayout, gb: &Graybox) -> Self {
        let spaces = city_graybox::spaces(def, layout).0;
        let indoor = |s: &&Space| !s.is_outdoor();
        let rooms: BTreeMap<_, _> = spaces
            .iter()
            .filter(indoor)
            .map(|s| (s.place, (s.rect, s.floor)))
            .collect();
        let node = |place| rooms.contains_key(&place).then_some(place);
        let doors = Doors::new(def, layout, gb).all;
        let mut gaps = Vec::new();
        for o in &gb.openings {
            let door = doors.iter().find(|d| d.opening.portal == o.portal);
            let (low, high) = if o.a_first { (o.a, o.b) } else { (o.b, o.a) };
            gaps.push(Gap {
                ends: [node(low), node(high)],
                axis: across(&o.edge),
                hull: hull_of(&o.clearance()),
                // Durch Glas sieht man auch, wenn sie zu ist.
                door: door.filter(|d| shuts(d)).map(|d| d.opening.portal),
            });
        }
        for w in &gb.windows {
            let Some((rect, _)) = rooms.get(&w.place) else {
                continue;
            };
            let (low, high) = match w.edge.axis {
                WallAxis::AlongX => (rect.y0, rect.y1),
                WallAxis::AlongZ => (rect.x0, rect.x1),
            };
            let room = Some(w.place);
            gaps.push(Gap {
                ends: match low + high < 2 * w.edge.line {
                    true => [room, None],
                    false => [None, room],
                },
                axis: across(&w.edge),
                hull: hull_of(&w.hole()),
                door: None,
            });
        }
        for s in &gb.stairs {
            let low = floor_elevation_mm(s.floor) + CLEAR_HEIGHT_MM;
            let high = floor_elevation_mm(s.floor) + FLOOR_HEIGHT_MM;
            let hole = GrayBox::over(BoxKind::Stairs, None, s.floor, None, s.footprint, low, high);
            gaps.push(Gap {
                ends: [node(s.lower), node(s.upper)],
                axis: 1,
                hull: hull_of(&hole),
                door: None,
            });
        }
        gaps.retain(|g| g.ends[0] != g.ends[1]);
        let mut at: BTreeMap<Node, Vec<usize>> = BTreeMap::new();
        for (i, gap) in gaps.iter().enumerate() {
            for end in gap.ends {
                at.entry(end).or_default().push(i);
            }
        }
        let mut houses: BTreeMap<&str, (PlanRect, [i32; 2])> = BTreeMap::new();
        for b in &gb.boxes {
            let Some(name) = b.building.as_deref() else {
                continue;
            };
            let of_box = (b.plan(), [b.min_mm[1], b.max_mm[1]]);
            houses
                .entry(name)
                .and_modify(|(plan, [low, high])| {
                    *plan = plan.union_bounds(&of_box.0);
                    (*low, *high) = ((*low).min(of_box.1[0]), (*high).max(of_box.1[1]));
                })
                .or_insert(of_box);
        }
        Self {
            rooms,
            houses: houses.into_values().collect(),
            gaps,
            at,
        }
    }

    /// Liegt der Quader ganz an diesem Ort? Was durch eine Wand ragt, ist auch von nebenan
    /// zu sehen.
    fn holds(&self, node: Node, (min, max): (Vec3, Vec3)) -> bool {
        let [min, max] = [min, max].map(|c| (c * 1_000.0).round().as_ivec3());
        let plan = PlanRect::new(min.x, min.z, max.x, max.z);
        let Some(place) = node else {
            let inside = |(house, [low, high]): &(PlanRect, [i32; 2])| {
                min.y < *high && max.y > *low && house.grow(-WALL_THICKNESS_MM).overlaps(&plan)
            };
            return !self.houses.iter().any(inside);
        };
        self.rooms.get(&place).is_some_and(|(rect, floor)| {
            let low = floor_elevation_mm(*floor);
            rect.contains_rect(&plan) && min.y >= low - SLAB_MM && max.y <= low + FLOOR_HEIGHT_MM
        })
    }

    /// Kann Sonnenlicht, das in Richtung `sun` fällt, durch eine Öffnung in den Raum und durch
    /// eine andere wieder hinaus? Nur dann ist ein Schatten von dort auch anderswo zu sehen.
    /// Gerechnet für ganze Hüllquader, also eher zu oft ja.
    fn sun_crosses(&self, node: Node, sun: Vec3, shut: impl Fn(usize) -> bool) -> bool {
        let gaps = self.at.get(&node).into_iter().flatten();
        let gaps: Vec<&Gap> = gaps
            .map(|&i| &self.gaps[i])
            .filter(|gap| !gap.door.is_some_and(&shut))
            .collect();
        // Von einem Punkt in `a` zu einem in `b`: Alle Unterschiede bilden wieder einen Quader.
        let meets = |a: &Gap, b: &Gap| {
            let way = 100.0 * sun;
            segment_hits_box(Vec3::ZERO, way, b.hull.0 - a.hull.1, b.hull.1 - a.hull.0)
        };
        let pairs = (0..gaps.len()).flat_map(|i| (0..gaps.len()).map(move |k| (i, k)));
        pairs
            .filter(|(i, k)| i != k)
            .any(|(i, k)| meets(gaps[i], gaps[k]))
    }

    /// Orte, an denen das Auge sein kann; leer, wenn es mitten in einer Wand oder Decke
    /// steckt.
    fn starts(&self, eye: Vec3) -> Vec<Node> {
        let [x, y, z] = eye.to_array().map(|m| (m * 1_000.0).round() as i32);
        let within = |r: &PlanRect, by: i32| {
            (r.x0 - by..=r.x1 + by).contains(&x) && (r.y0 - by..=r.y1 + by).contains(&z)
        };
        let rooms = self.rooms.iter().filter(|(_, (rect, floor))| {
            let low = floor_elevation_mm(*floor);
            let high = low + FLOOR_HEIGHT_MM;
            within(rect, NEAR_WALL_MM) && (low - NEAR_WALL_MM..=high + NEAR_WALL_MM).contains(&y)
        });
        let mut out: Vec<Node> = rooms.map(|r| Some(*r.0)).collect();
        let deep = self.houses.iter().any(|(plan, [low, high])| {
            within(plan, -NEAR_WALL_MM) && (low + NEAR_WALL_MM..=high - NEAR_WALL_MM).contains(&y)
        });
        if !deep {
            out.push(None);
        }
        out
    }

    /// Was von `eye` aus zu sehen ist; `shut` sagt, ob die Tür eines Portals geschlossen
    /// ist. `None`, wenn sich das nicht sagen lässt.
    pub fn seen(
        &self,
        eye: Vec3,
        clip_from_world: Mat4,
        shut: impl Fn(usize) -> bool,
    ) -> Option<Seen> {
        let mut open: Vec<(Node, Region)> = self
            .starts(eye)
            .into_iter()
            .map(|node| (node, Region::FULL))
            .collect();
        if open.is_empty() {
            return None;
        }
        // Wo jede offene Öffnung im Bild liegt. Ecken kosten, und dieselbe kommt oft dran.
        let mut shown: Vec<Option<Option<Region>>> = vec![None; self.gaps.len()];
        let mut nodes: BTreeMap<Node, Region> = BTreeMap::new();
        while let Some((node, region)) = open.pop() {
            let known = nodes.get(&node).copied();
            let all = known.map_or(region, |known| known.union(region));
            if known == Some(all) {
                continue;
            }
            nodes.insert(node, all);
            for &i in self.at.get(&node).into_iter().flatten() {
                let gap = &self.gaps[i];
                let Some(other) = gap.beyond(node, eye) else {
                    continue;
                };
                let on = *shown[i].get_or_insert_with(|| {
                    let open = !gap.door.is_some_and(&shut);
                    open.then(|| Region::of(gap.hull, &clip_from_world))
                        .flatten()
                });
                let Some(rest) = on.and_then(|on| on.intersect(all)) else {
                    continue;
                };
                open.push((other, rest));
            }
        }
        Some(Seen {
            nodes,
            clip_from_world,
        })
    }
}

/// Verdeckt das Blatt dieser Tür, was dahinter liegt?
fn shuts(door: &Door) -> bool {
    door.kind != LeafKind::Glass && !door.sliding
}

/// Ein Mesh, das ganz an einem Ort liegt. Es trägt auch [`RenderLayers`]: Darüber und nicht
/// über die Sichtbarkeit blendet [`hide`] es aus, denn die gehört dem Schnitt.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(RenderLayers)]
pub struct InRoom {
    pub node: Node,
    pub hull: (Vec3, Vec3),
    /// Wirft nur Schatten und ist selbst nicht zu sehen.
    pub shadow: bool,
    /// Ragt durch eine Wand und ist deshalb auch von nebenan zu sehen; setzt [`hide`].
    sticks_out: bool,
}

impl InRoom {
    pub fn new(node: Node, hull: (Vec3, Vec3), shadow: bool) -> Self {
        Self {
            node,
            hull,
            shadow,
            sticks_out: false,
        }
    }
}

pub struct SightPlugin;

impl Plugin for SightPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            hide.after(TransformSystems::Propagate)
                .after(VisibilitySystems::UpdateFrusta)
                .before(VisibilitySystems::CheckVisibility)
                .run_if(resource_exists::<Sight>),
        );
    }
}

/// Nimmt aus dem Bild und aus der Schattenkarte, was hinter Wänden liegt.
fn hide(
    sight: Res<Sight>,
    cut: Res<ViewCut>,
    doors: Res<Doors>,
    camera: Query<(&GlobalTransform, &Projection), With<Camera3d>>,
    sun: Query<&GlobalTransform, With<Sun>>,
    mut parts: Query<(Mut<InRoom>, &mut RenderLayers)>,
) {
    let shut = |portal: usize| {
        let door = doors.all.iter().find(|d| d.opening.portal == portal);
        door.is_some_and(|d| d.state.open() == 0.0)
    };
    let whole = cut.covers && cut.floor.is_none();
    let seen = camera.single().ok().filter(|_| whole);
    let seen = seen.and_then(|(at, projection)| {
        let clip = projection.get_clip_from_view() * at.to_matrix().inverse();
        sight.seen(at.translation(), clip, shut)
    });
    let sun = sun.single().ok().map(|at| Vec3::from(at.forward()));
    let mut crossed: BTreeMap<Node, bool> = BTreeMap::new();
    let mut casts = |seen: &Seen, part: &InRoom| {
        seen.nodes.contains_key(&part.node)
            || *crossed
                .entry(part.node)
                .or_insert_with(|| sun.is_none_or(|sun| sight.sun_crosses(part.node, sun, shut)))
    };
    for (mut part, mut layers) in &mut parts {
        if part.is_added() {
            part.sticks_out = !sight.holds(part.node, part.hull);
        }
        let on = part.sticks_out
            || seen.as_ref().is_none_or(|seen| match part.shadow {
                true => casts(seen, &part),
                false => seen.shows(part.node, part.hull),
            });
        layers.set_if_neq(match (on, part.shadow) {
            (true, false) => RenderLayers::layer(0),
            (true, true) => RenderLayers::layer(SHADOW_LAYER),
            (false, _) => RenderLayers::none(),
        });
    }
}

#[cfg(test)]
mod tests;
