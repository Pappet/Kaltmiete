//! Liest Figuren und ihre Clips aus GLBs, wie das Bauskript sie schreibt.
//!
//! **Figur:** vier Knoten mit Mesh, drei Stufen ([`STAGES`]) und die Schattenform
//! ([`SHADOW`]), alle am selben Skin. Je Mesh ein Primitiv, die Farbe der früheren
//! Materialien steht an den Ecken (`COLOR_0`). Die gröberen Stufen dürfen fehlen, dann gilt
//! die nächstfeinere ([`Figure::drawn`]).
//!
//! **Clips:** liegen je Geschlecht einmal in einer eigenen Datei. Was sie bewegen, finden
//! sie über den Namen des Knochens ([`target`]); deshalb müssen beide Dateien dasselbe
//! Skelett haben ([`Clips::fits`]). Die Kennwerte stehen als `extras` an der Szene.
//!
//! Die Ecken bleiben im System des Meshes. Wo der Knoten des Meshes steht, zählt bei
//! einem Skin nicht, das sagt glTF so; wohin die Knochen sie tragen, ergibt sich aus
//! deren Lage und der inversen Bindematrix.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use bevy::{
    animation::{AnimationTargetId, animated_field, gltf_curves::SteppedKeyframeCurve},
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    pbr::MAX_JOINTS,
    prelude::*,
    reflect::{FromReflect, Reflectable},
};
use gltf::animation::{Interpolation, Property};
use serde::Deserialize;

use super::acts;
use crate::glb::{self, MAX_DEPTH};
use crate::light::figure::MAX_COLORS;
use crate::models::{Surface, read_surface};

/// Knoten der Stufen, von voll bis grob.
pub const STAGES: [&str; 3] = ["lod0", "lod1", "lod2"];
/// Knoten der groben Form, die nur den Schatten wirft.
pub const SHADOW: &str = "shadow";
/// Ohne diese Clips ist die Datei unbrauchbar. Weitere stören nicht: Ältere Dateien haben noch
/// `Jog_Fwd_Loop`.
pub const CLIPS: [&str; 6] = [
    "Idle_Loop",
    "Walk_Loop",
    "Sitting_Enter",
    "Sitting_Idle_Loop",
    "Sitting_Exit",
    "LayToIdle",
];
/// Zu diesem gehört eine Schrittlänge.
const STRIDE: &str = "Walk_Loop";

/// So weit darf die Summe der Gewichte einer Ecke von 1 abweichen, ebenso die Länge einer
/// Drehung.
const UNIT_TOLERANCE: f32 = 0.01;
/// So weit darf die Länge eines Clips von der abweichen, die das Bauskript nennt: ein Bild.
const CLIP_TOLERANCE: f32 = 1.0 / 30.0;

/// Ein Knochen in Ruhe, gegenüber seinem Elternknochen.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
}

/// Die Knochen in der Reihenfolge, auf die sich die Ecken beziehen.
#[derive(Clone, Debug)]
pub struct Skeleton {
    /// Lage der Knoten über dem Wurzelknochen. Clips bewegen sie nicht.
    pub base: Transform,
    pub bones: Vec<Bone>,
    pub inverse_bind: Vec<Mat4>,
}

/// Eine gelesene Figur. Ihre Meshes haben noch kein Raumlicht (`ATTRIBUTE_UV_0`).
#[derive(Clone, Debug)]
pub struct Figure {
    pub skeleton: Skeleton,
    /// Die vorhandenen Stufen, von voll bis grob, mit den Farben an den Ecken. Die volle ist
    /// immer dabei.
    pub stages: Vec<Mesh>,
    /// Zu [`STAGES`]: welche aus `stages` dafür gilt.
    pub drawn: [usize; STAGES.len()],
    /// Zu [`SHADOW`], nur Lage und Knochen.
    pub shadow: Mesh,
    /// Alle Farben der Figur (linear), in der Reihenfolge ihres ersten Auftretens.
    pub colors: Vec<[f32; 3]>,
    /// Oberfläche für alle Stufen; die Farbe darin ist weiß.
    pub surface: Surface,
}

/// Kennwerte, die das Bauskript misst.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Measures {
    /// Beinlänge der Figuren gegenüber der Clip-Bibliothek.
    pub leg_factor: f32,
    /// Weg je Durchlauf in Metern.
    pub stride_m: BTreeMap<String, f32>,
    /// Länge der Clips in Sekunden.
    pub clip_s: BTreeMap<String, f32>,
}

/// Die Clips eines Geschlechts.
#[derive(Clone, Debug)]
pub struct Clips {
    pub by_name: BTreeMap<String, AnimationClip>,
    pub measures: Measures,
    /// Knoten der Datei und wie der über ihnen heißt.
    parents: BTreeMap<String, Option<String>>,
    /// Knoten, die ein Clip bewegt.
    moved: BTreeSet<String>,
}

/// Woran ein Clip den Knochen `name` erkennt. Der Name allein genügt, so passt ein Clip
/// zu jeder Figur.
pub fn target(name: &str) -> AnimationTargetId {
    AnimationTargetId::from_name(&Name::new(name.to_owned()))
}

/// Ein Knoten der Szene mit dem über ihm und seiner Lage in der Szene.
struct Placed<'a> {
    node: gltf::Node<'a>,
    parent: Option<usize>,
    to_scene: Mat4,
}

/// Alle Knoten der Szene nach ihrem Index.
fn nodes(document: &gltf::Document) -> Result<BTreeMap<usize, Placed<'_>>, String> {
    fn add<'a>(
        node: gltf::Node<'a>,
        (parent, above, depth): (Option<usize>, Mat4, usize),
        out: &mut BTreeMap<usize, Placed<'a>>,
    ) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err(format!("mehr als {MAX_DEPTH} Knoten ineinander"));
        }
        let (index, children) = (node.index(), node.children());
        let to_scene = above * Mat4::from_cols_array_2d(&node.transform().matrix());
        let placed = Placed {
            node,
            parent,
            to_scene,
        };
        if out.insert(index, placed).is_some() {
            return Err("ein Knoten hängt an zwei Stellen".into());
        }
        for child in children {
            add(child, (Some(index), to_scene, depth + 1), out)?;
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    for node in glb::scene(document)?.nodes() {
        add(node, (None, Mat4::IDENTITY, 0), &mut out)?;
    }
    Ok(out)
}

/// Lage eines Knotens gegenüber dem über ihm.
fn rest(node: &gltf::Node) -> Result<Transform, String> {
    let (translation, rotation, scale) = node.transform().decomposed();
    let rest = Transform {
        translation: translation.into(),
        rotation: Quat::from_array(rotation).normalize(),
        scale: scale.into(),
    };
    match rest.is_finite() {
        true => Ok(rest),
        false => Err("steht nirgends (Lage nicht endlich)".into()),
    }
}

impl Skeleton {
    fn read(
        skin: &gltf::Skin,
        nodes: &BTreeMap<usize, Placed>,
        blob: &[u8],
    ) -> Result<Self, String> {
        let joints: Vec<gltf::Node> = skin.joints().collect();
        if joints.len() > MAX_JOINTS {
            return Err(format!(
                "{} Knochen, höchstens {MAX_JOINTS} gehen",
                joints.len()
            ));
        }
        let places: BTreeMap<usize, usize> = joints
            .iter()
            .enumerate()
            .map(|(place, joint)| (joint.index(), place))
            .collect();
        let mut names = BTreeSet::new();
        let (mut bones, mut base) = (Vec::new(), None);
        for joint in &joints {
            let name = joint.name().ok_or("Knochen ohne Namen")?;
            if !names.insert(name) {
                return Err(format!("Knochen `{name}` gibt es zweimal"));
            }
            let placed = nodes.get(&joint.index());
            let placed = placed.ok_or(format!("Knochen `{name}` steht nicht in der Szene"))?;
            let parent = placed.parent.and_then(|p| places.get(&p).copied());
            if parent.is_none() {
                let above = placed.parent.map(|p| nodes[&p].to_scene);
                let above = Transform::from_matrix(above.unwrap_or_default());
                if base.replace(above).is_some() {
                    return Err(format!(
                        "zweiter Wurzelknochen `{name}` (oder ein fremder Knoten zwischen Knochen)"
                    ));
                }
            }
            bones.push(Bone {
                name: name.to_owned(),
                parent,
                rest: rest(joint).map_err(|e| format!("Knochen `{name}`: {e}"))?,
            });
        }
        let base = base.filter(|b| b.is_finite());
        let base = base.ok_or("Skin ohne Wurzelknochen")?;
        let accessor = skin.inverse_bind_matrices();
        let accessor = accessor.ok_or("Skin ohne inverse Bindematrizen")?;
        let inverse_bind: Vec<Mat4> = glb::floats::<16>(&accessor, blob)
            .map_err(|e| format!("Bindematrizen: {e}"))?
            .iter()
            .map(Mat4::from_cols_array)
            .collect();
        if inverse_bind.len() != bones.len() {
            return Err(format!(
                "{} Bindematrizen bei {} Knochen",
                inverse_bind.len(),
                bones.len()
            ));
        }
        let usable = |m: &Mat4| m.is_finite() && m.determinant().abs() > 1e-12;
        if let Some(i) = inverse_bind.iter().position(|m| !usable(m)) {
            return Err(format!(
                "unbrauchbare Bindematrix am Knochen `{}`",
                bones[i].name
            ));
        }
        Ok(Self {
            base,
            bones,
            inverse_bind,
        })
    }
}

/// Dreiecke mit Lage und Gewichten, mehr braucht der Schatten nicht.
fn read_shape(
    primitive: &gltf::Primitive,
    joints: usize,
    blob: &[u8],
) -> Result<(Mesh, Vec<[u32; 3]>), String> {
    let vectors = |a: &gltf::Accessor| glb::vectors(a, blob);
    let positions = (gltf::Semantic::Positions, "Positionen");
    let positions = glb::attribute(primitive, positions, vectors)?;
    if positions.iter().any(|p| !p.is_finite()) {
        return Err("Ecke ohne endliche Lage".into());
    }
    let index = (gltf::Semantic::Joints(0), "Knochen");
    let index = glb::attribute(primitive, index, |a| glb::quadruples(a, blob))?;
    let weights = (gltf::Semantic::Weights(0), "Gewichte");
    let mut weights = glb::attribute(primitive, weights, |a| glb::floats::<4>(a, blob))?;
    if primitive.get(&gltf::Semantic::Joints(1)).is_some() {
        return Err("mehr als vier Knochen je Ecke".into());
    }
    if index.len() != positions.len() || weights.len() != positions.len() {
        return Err("nicht zu jeder Ecke Knochen und Gewichte".into());
    }
    if let Some(i) = index.iter().flatten().find(|&&i| usize::from(i) >= joints) {
        return Err(format!("Ecke am Knochen {i}, es gibt {joints}"));
    }
    for weights in &mut weights {
        let sum: f32 = weights.iter().sum();
        // Auch NaN fällt durch beide Vergleiche.
        let whole = (sum - 1.0).abs() <= UNIT_TOLERANCE;
        if !whole || !weights.iter().all(|w| *w >= 0.0) {
            return Err(format!("Gewichte {weights:?} einer Ecke ergeben nicht 1"));
        }
        *weights = weights.map(|w| w / sum);
    }
    let triangles = glb::triangles(primitive, positions.len(), blob)?;
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(index),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights)
    .with_inserted_indices(Indices::U32(triangles.as_flattened().to_vec()));
    // Ohne diese Grenzen verschwände, wer sich aus der Bindepose bewegt, am Bildrand.
    let mesh = mesh.with_generated_skinned_mesh_bounds();
    Ok((mesh.map_err(|e| e.to_string())?, triangles))
}

fn read_colors(
    primitive: &gltf::Primitive,
    factor: [f32; 4],
    blob: &[u8],
) -> Result<Vec<[f32; 3]>, String> {
    let read = |a: &gltf::Accessor| match a.dimensions() {
        gltf::accessor::Dimensions::Vec4 => {
            let colors = glb::floats::<4>(a, blob)?;
            Ok(colors.iter().map(|&[r, g, b, _]| [r, g, b]).collect())
        }
        _ => glb::floats::<3>(a, blob),
    };
    let colors = (gltf::Semantic::Colors(0), "Farben");
    let mut colors = glb::attribute(primitive, colors, read)?;
    for color in &mut colors {
        *color = std::array::from_fn(|i| color[i] * factor[i]);
        if !color.iter().all(|c| c.is_finite() && *c >= 0.0) {
            return Err(format!("Farbe {color:?}"));
        }
    }
    Ok(colors)
}

/// Eine Stufe mit Normalen und Farben; neue Farben kommen zu `palette`.
fn read_stage(
    primitive: &gltf::Primitive,
    joints: usize,
    palette: &mut Vec<[f32; 3]>,
    blob: &[u8],
) -> Result<(Mesh, Surface), String> {
    let (mesh, triangles) = read_shape(primitive, joints, blob)?;
    let mut surface = read_surface(&primitive.material())?;
    if surface.metallic != 0.0 {
        // Fehlt die Angabe im GLB, gilt 1.
        return Err(format!("Metall {} statt 0", surface.metallic));
    }
    let factor = std::mem::replace(&mut surface.color, [1.0; 4]);
    let colors = read_colors(primitive, factor, blob)?;
    let normals = (gltf::Semantic::Normals, "Normalen");
    let normals = glb::attribute(primitive, normals, |a| glb::vectors(a, blob))?;
    if normals.len() != mesh.count_vertices() || colors.len() != normals.len() {
        return Err("nicht zu jeder Ecke Normale und Farbe".into());
    }
    if normals.iter().any(|n| !n.is_finite()) {
        return Err("Ecke ohne endliche Normale".into());
    }
    let normals: Vec<Vec3> = normals.iter().map(|n| n.normalize_or(Vec3::Y)).collect();
    // Das Licht einer Farbe steht später in eigenen Zeilen einer Textur. Dazwischen
    // liegende Farben gäbe es dort nicht.
    let mixed = |t: &&[u32; 3]| {
        t.iter()
            .any(|&i| colors[i as usize] != colors[t[0] as usize])
    };
    if triangles.iter().any(|t| mixed(&t)) {
        return Err("Dreieck mit zwei Farben".into());
    }
    for color in &colors {
        if !palette.contains(color) {
            palette.push(*color);
        }
        // Sind es mehr, hat das Reduzieren sie gemischt.
        if palette.len() > MAX_COLORS {
            return Err(format!("mehr als {MAX_COLORS} Farben"));
        }
    }
    let colors: Vec<[f32; 4]> = colors.iter().map(|&[r, g, b]| [r, g, b, 1.0]).collect();
    let mesh = mesh
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    Ok((mesh, surface))
}

impl Figure {
    /// Stufen, die in der Datei fehlen.
    pub fn missing(&self) -> impl Iterator<Item = &'static str> {
        let drawn = STAGES.into_iter().enumerate();
        drawn
            .filter(|&(i, _)| i > 0 && self.drawn[i] == self.drawn[i - 1])
            .map(|(_, name)| name)
    }

    /// Liest ein GLB. Der Fehler sagt, was daran nicht stimmt.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        glb::read(bytes, Self::parse)
    }

    fn parse(document: &gltf::Document, blob: &[u8]) -> Result<Self, String> {
        let nodes = nodes(document)?;
        let mut parts: BTreeMap<&str, (gltf::Skin, gltf::Primitive)> = BTreeMap::new();
        for placed in nodes.values() {
            let Some(mesh) = placed.node.mesh() else {
                continue;
            };
            let name = placed.node.name().unwrap_or("ohne Namen");
            if name != SHADOW && !STAGES.contains(&name) {
                return Err(format!("Teil `{name}` ist weder Stufe noch Schatten"));
            }
            let skin = placed
                .node
                .skin()
                .ok_or(format!("Teil `{name}` ohne Skin"))?;
            let mut primitives = mesh.primitives();
            let (Some(primitive), None) = (primitives.next(), primitives.next()) else {
                return Err(format!("Teil `{name}`: nicht genau ein Material"));
            };
            if parts.insert(name, (skin, primitive)).is_some() {
                return Err(format!("Teil `{name}` gibt es zweimal"));
            }
        }
        let part = |name: &str| parts.get(name).ok_or(format!("Teil `{name}` fehlt"));
        let skin = &part(STAGES[0])?.0;
        if parts.values().any(|(s, _)| s.index() != skin.index()) {
            return Err("die Teile hängen an verschiedenen Skins".into());
        }
        let skeleton = Skeleton::read(skin, &nodes, blob)?;
        let joints = skeleton.bones.len();

        let (mut stages, mut colors, mut surface) = (Vec::new(), Vec::new(), None);
        let mut drawn = [0; STAGES.len()];
        for (name, drawn) in STAGES.into_iter().zip(&mut drawn) {
            // Dass es die volle gibt, steht schon fest.
            let Some((_, primitive)) = parts.get(name) else {
                *drawn = stages.len() - 1;
                continue;
            };
            let (mesh, found) = read_stage(primitive, joints, &mut colors, blob)
                .map_err(|e| format!("Teil `{name}`: {e}"))?;
            if *surface.get_or_insert(found) != found {
                return Err(format!("Teil `{name}` hat eine andere Oberfläche"));
            }
            *drawn = stages.len();
            stages.push(mesh);
        }
        let (_, primitive) = part(SHADOW)?;
        let (shadow, _) =
            read_shape(primitive, joints, blob).map_err(|e| format!("Teil `{SHADOW}`: {e}"))?;
        let Some(surface) = surface else {
            unreachable!("die Schleife liest die volle Stufe");
        };
        Ok(Self {
            skeleton,
            stages,
            drawn,
            shadow,
            colors,
            surface,
        })
    }
}

/// Was ein Kanal an einem Knochen bewegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Channel {
    Translation,
    Rotation,
    Scale,
}

/// Kurve durch die Stützstellen, dazwischen linear (Drehungen auf dem kürzesten Bogen)
/// oder in Stufen.
fn curve<P>(field: P, keys: Vec<(f32, P::Property)>, stepped: bool) -> Result<VariableCurve, String>
where
    P: AnimatableProperty<Property: StableInterpolate + Copy + Debug + FromReflect + Reflectable>
        + Clone,
{
    if let [(_, only)] = keys[..] {
        let still = ConstantCurve::new(Interval::EVERYWHERE, only);
        return Ok(VariableCurve::new(AnimatableCurve::new(field, still)));
    }
    let bad = "zu wenige Stützstellen";
    Ok(if stepped {
        let curve = SteppedKeyframeCurve::new(keys).map_err(|_| bad)?;
        VariableCurve::new(AnimatableCurve::new(field, curve))
    } else {
        let curve = UnevenSampleAutoCurve::new(keys).map_err(|_| bad)?;
        VariableCurve::new(AnimatableCurve::new(field, curve))
    })
}

impl Channel {
    /// Kurve aus den gelesenen Stützstellen.
    fn curve(
        self,
        (times, output): (&[f32], &gltf::Accessor),
        stepped: bool,
        blob: &[u8],
    ) -> Result<VariableCurve, String> {
        let vectors = || -> Result<Vec<(f32, Vec3)>, String> {
            let values = glb::vectors(output, blob)?;
            if values.iter().any(|v| !v.is_finite()) {
                return Err("Wert nicht endlich".into());
            }
            zip(times, values)
        };
        match self {
            Self::Translation => {
                curve(animated_field!(Transform::translation), vectors()?, stepped)
            }
            Self::Scale => curve(animated_field!(Transform::scale), vectors()?, stepped),
            Self::Rotation => {
                let turns = glb::floats::<4>(output, blob)?.into_iter();
                let turns: Vec<Quat> = turns.map(Quat::from_array).collect();
                let unit = |q: &Quat| (q.length() - 1.0).abs() <= UNIT_TOLERANCE;
                if !turns.iter().all(unit) {
                    return Err("Wert ist keine Drehung".into());
                }
                let turns = turns.into_iter().map(Quat::normalize).collect();
                curve(
                    animated_field!(Transform::rotation),
                    zip(times, turns)?,
                    stepped,
                )
            }
        }
    }

    /// Hält den Knochen in Ruhe.
    fn still(self, rest: &Transform) -> Result<VariableCurve, String> {
        match self {
            Self::Translation => curve(
                animated_field!(Transform::translation),
                vec![(0.0, rest.translation)],
                false,
            ),
            Self::Rotation => curve(
                animated_field!(Transform::rotation),
                vec![(0.0, rest.rotation)],
                false,
            ),
            Self::Scale => curve(
                animated_field!(Transform::scale),
                vec![(0.0, rest.scale)],
                false,
            ),
        }
    }
}

fn zip<T>(times: &[f32], values: Vec<T>) -> Result<Vec<(f32, T)>, String> {
    if times.len() != values.len() {
        let (times, values) = (times.len(), values.len());
        return Err(format!("{values} Werte zu {times} Zeiten"));
    }
    Ok(times.iter().copied().zip(values).collect())
}

type Curves = BTreeMap<(String, Channel), VariableCurve>;

/// Kurven eines Clips, je Knochen und Kanal.
fn read_curves(animation: &gltf::Animation, blob: &[u8]) -> Result<Curves, String> {
    let mut out = Curves::new();
    for channel in animation.channels() {
        let bone = channel.target().node();
        let bone = bone.name().ok_or("bewegt einen Knoten ohne Namen")?;
        let kind = match channel.target().property() {
            Property::Translation => Channel::Translation,
            Property::Rotation => Channel::Rotation,
            Property::Scale => Channel::Scale,
            Property::MorphTargetWeights => return Err(format!("`{bone}` verformt das Mesh")),
        };
        let read = || {
            let sampler = channel.sampler();
            let stepped = match sampler.interpolation() {
                Interpolation::Linear => false,
                Interpolation::Step => true,
                Interpolation::CubicSpline => return Err("Splines kennt der Leser nicht".into()),
            };
            let times = glb::floats::<1>(&sampler.input(), blob);
            let times = times.map_err(|e| format!("Zeiten: {e}"))?;
            let times = times.as_flattened();
            // `UnevenSampleAutoCurve` sortiert stillschweigend und ließe Doppeltes weg.
            let rising = times.windows(2).all(|t| t[0] < t[1]);
            if !rising || times.iter().any(|t| !t.is_finite() || *t < 0.0) {
                return Err("Zeiten steigen nicht ab 0".into());
            }
            kind.curve((times, &sampler.output()), stepped, blob)
        };
        let curve = read().map_err(|e: String| format!("`{bone}`, {kind:?}: {e}"))?;
        if out.insert((bone.to_owned(), kind), curve).is_some() {
            return Err(format!("`{bone}`, {kind:?}: zweimal bewegt"));
        }
    }
    Ok(out)
}

impl Measures {
    fn read(scene: &gltf::Scene) -> Result<Self, String> {
        let extras = scene.extras().as_ref().ok_or("ohne Kennwerte (`extras`)")?;
        let measures: Self = serde_json::from_str(extras.get())
            .map_err(|e| format!("Kennwerte (`extras`) unlesbar: {e}"))?;
        let stride = (&measures.stride_m, "stride_m", STRIDE);
        let lengths = CLIPS.map(|clip| (&measures.clip_s, "clip_s", clip));
        for (map, name, clip) in [stride].into_iter().chain(lengths) {
            if !map.contains_key(clip) {
                return Err(format!("Kennwert `{name}` ohne `{clip}`"));
            }
        }
        let lists = measures.stride_m.values().chain(measures.clip_s.values());
        let useless = |v: &f32| !v.is_finite() || *v <= 0.0;
        if lists.chain([&measures.leg_factor]).any(useless) {
            return Err("Kennwert (`extras`) nicht größer als 0".into());
        }
        Ok(measures)
    }
}

impl Clips {
    /// Die Clips für Tätigkeiten, die da sind.
    pub fn acts(&self) -> acts::Lengths {
        let clips = self.by_name.iter();
        acts::Lengths::new(clips.map(|(name, clip)| (name.as_str(), clip.duration())))
    }

    /// Liest die Clips eines Geschlechts. Der Fehler sagt, was daran nicht stimmt.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        glb::read(bytes, Self::parse)
    }

    fn parse(document: &gltf::Document, blob: &[u8]) -> Result<Self, String> {
        let nodes = nodes(document)?;
        let name = |p: &Placed| p.node.name().map(str::to_owned);
        let (mut parents, mut rests) = (BTreeMap::new(), BTreeMap::new());
        for placed in nodes.values() {
            let Some(own) = name(placed) else {
                continue;
            };
            let rest = rest(&placed.node).map_err(|e| format!("Knoten `{own}`: {e}"))?;
            rests.insert(own.clone(), rest);
            let above = placed.parent.and_then(|p| name(&nodes[&p]));
            if parents.insert(own.clone(), above).is_some() {
                return Err(format!("Knoten `{own}` gibt es zweimal"));
            }
        }
        let mut curves: BTreeMap<String, Curves> = BTreeMap::new();
        for animation in document.animations() {
            let name = animation.name().ok_or("Clip ohne Namen")?;
            let read = read_curves(&animation, blob).map_err(|e| format!("Clip `{name}`: {e}"))?;
            if curves.insert(name.to_owned(), read).is_some() {
                return Err(format!("Clip `{name}` gibt es zweimal"));
            }
        }
        let missing: Vec<&str> = CLIPS
            .into_iter()
            .filter(|c| !curves.contains_key(*c))
            .collect();
        if !missing.is_empty() {
            return Err(format!("ohne Clip {}", missing.join(", ")));
        }
        let measures = Measures::read(&glb::scene(document)?)?;

        let tracks: BTreeSet<(String, Channel)> =
            curves.values().flat_map(|c| c.keys().cloned()).collect();
        let mut by_name = BTreeMap::new();
        for (name, mut curves) in curves {
            let mut clip = AnimationClip::default();
            for track @ (bone, kind) in &tracks {
                let curve = match curves.remove(track) {
                    Some(curve) => curve,
                    // Bevy lässt stehen, was ein Clip nicht nennt: Der Knochen behielte die
                    // Haltung des Clips davor.
                    None => {
                        let rest = rests.get(bone);
                        kind.still(rest.ok_or(format!("`{bone}` steht nicht in der Szene"))?)?
                    }
                };
                clip.add_variable_curve_to_target(target(bone), curve);
            }
            if let Some(&want) = measures.clip_s.get(&name)
                && (clip.duration() - want).abs() > CLIP_TOLERANCE
            {
                let found = clip.duration();
                return Err(format!("Clip `{name}` dauert {found} s statt {want} s"));
            }
            by_name.insert(name, clip);
        }
        Ok(Self {
            by_name,
            measures,
            parents,
            moved: tracks.into_iter().map(|(bone, _)| bone).collect(),
        })
    }

    /// Lage eines Knochens gegenüber dem über ihm, `at` Sekunden nach dem Anfang von `clip`.
    /// Was kein Clip bewegt, bleibt in Ruhe.
    pub fn pose(&self, clip: &str, bone: &Bone, at: f32) -> Transform {
        let mut pose = bone.rest;
        let Some(clip) = self.by_name.get(clip) else {
            return pose;
        };
        let bone = target(&bone.name);
        let place = animated_field!(Transform::translation);
        if let Some(place) = clip.sample_clamped(place, bone, at) {
            pose.translation = place;
        }
        let turn = animated_field!(Transform::rotation);
        if let Some(turn) = clip.sample_clamped(turn, bone, at) {
            pose.rotation = turn;
        }
        let size = animated_field!(Transform::scale);
        if let Some(size) = clip.sample_clamped(size, bone, at) {
            pose.scale = size;
        }
        pose
    }

    /// Passen die Clips zu diesem Skelett? Der Fehler nennt den ersten Knochen, an dem es
    /// nicht so ist.
    pub fn fits(&self, skeleton: &Skeleton) -> Result<(), String> {
        for bone in &skeleton.bones {
            let name = &bone.name;
            let above = self.parents.get(name);
            let above = above.ok_or(format!("Knochen `{name}` fehlt bei den Clips"))?;
            let want = bone.parent.map(|p| &skeleton.bones[p].name);
            // Über der Wurzel darf in den beiden Dateien Verschiedenes stehen.
            if want.is_some() && above.as_ref() != want {
                return Err(format!("Knochen `{name}` hängt bei den Clips woanders"));
            }
        }
        let known = |name: &&String| skeleton.bones.iter().any(|b| b.name == **name);
        match self.moved.iter().find(|name| !known(name)) {
            Some(name) => Err(format!("die Clips bewegen `{name}`, das ist kein Knochen")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
