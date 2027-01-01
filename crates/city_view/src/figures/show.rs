//! Zeichnet die Figuren aus [`FigureSet`] im Licht ihres Raums ([`FigureLight`]).
//!
//! Hat ein Bewohner eine Figur, vertritt sie immer die Kapsel ([`crate::agents`]). Die ist
//! dann nur unsichtbar ([`Figures::shows`]). Schild und Fadenkreuz folgen dem Körper, den
//! man sieht ([`Figures::body`]): Wer sitzt, dessen Rumpf ist hinter den Füßen, wer kniet,
//! ist kleiner, und wer liegt, liegt so hoch wie sein Bett.
//!
//! Was sie tut, sagt [`super::motion`], und wo am Möbel sie das tut, [`super::seats`].
//!
//! Je Outfit gibt es ein Mesh je Entfernungsstufe ([`super::levels`]), je Bewohner ein
//! Material mit eigener Spalte in der Lichttextur und eigene Knochen. Das Mesh kennt damit
//! weder Raum noch Bewohner.
//!
//! Schatten wirft nur eine grobe Form an denselben Knochen, wie bei den Möbeln
//! ([`crate::models`]). Die Kamera sieht sie nicht ([`SHADOW_LAYER`]). Verbirgt der
//! Schnitt das Stockwerk, bleibt am Tag ihr Schatten, wie der von Wänden und Decken.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    app::AnimationSystems,
    asset::AssetEventSystems,
    camera::visibility::{DynamicSkinnedMeshBounds, RenderLayers},
    light::NotShadowCaster,
    mesh::{
        Indices, VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
};
use city_content::Gender;
use city_core::AgentId;
use city_scene::AgentVisual;
use city_sim::scheduler::AgentIndex;

use super::FigureSet;
use super::acts;
use super::cost::{PoseSpent, PoseSystems, Triangles};
use super::gear;
use super::levels::{self, Levels, Part};
use super::motion::{self, Motion, Moves, Puppet};
use super::pose::{Clip, Play, Pose};
use super::read::{Clips, Figure, Skeleton, target};
use super::seats::Spots;
use crate::agents::{self, Body, CAPSULE_HEIGHT, CAPSULE_RADIUS, capsule_shown};
use crate::bridge::{self, BridgeSet, Clockwork, Content, CurrentScene, Sim};
use crate::daylight::{self, LightMode, ShownLight};
use crate::furniture::Furniture;
use crate::glide::{self, Glide};
use crate::graybox::{SHADOW_LAYER, ViewCut};
use crate::light::LightMap;
use crate::light::figure::{FigureLight, Reflections};
use crate::models::{ModelSet, shadow_material};

/// Clip, dessen erstes Bild die Standhaltung ist. In ihr entsteht jede Figur, und nach ihr
/// richtet sich, welche Ecke im Verlauf des Raumlichts wie hoch liegt.
const STAND: &str = Clip::Idle.name();
/// Die Lichttextur wächst nicht mit. Ihre Breite ist ein Vielfaches davon.
const SPARE_COLUMNS: usize = 64;
/// An so vielen Stellen des Clips misst [`Look`], wie tief eine Figur beim Knien einsinkt.
const KNEEL_SAMPLES: usize = 16;
/// So hoch (Meter) dürfen der vordere Fuß und das Knie dabei höchstens über dem Boden
/// stehen. Dieselbe Grenze gilt im Bauskript für die Sohle.
const KNEEL_AIR: f32 = 0.03;

/// Eine gezeichnete Figur; `agent` verweist auf den Simulationsagenten.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FigureRoot {
    pub agent: AgentId,
}

/// Die beiden Meshes einer Figur, unter [`FigureRoot`] und am selben Skelett.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FigurePart {
    /// Was man sieht. Wirft keinen Schatten.
    Body,
    /// Die grobe Form, von der nur der Schatten zu sehen ist.
    Shadow,
}

/// Ein Knochen, wie er entsteht.
#[derive(Clone, Copy, Debug)]
struct Joint {
    parent: Option<usize>,
    /// In Standhaltung.
    at: Transform,
    /// Daran erkennen ihn die Clips.
    target: AnimationTargetId,
}

/// Was sich alle mit demselben Outfit teilen.
#[derive(Clone, Debug)]
pub struct Look {
    levels: Levels,
    shadow: Part,
    /// Für die Schatten aller Outfits dasselbe.
    shadow_paint: Handle<StandardMaterial>,
    bindposes: Handle<SkinnedMeshInverseBindposes>,
    /// Lage über dem Wurzelknochen.
    base: Transform,
    joints: Vec<Joint>,
    pub motion: Motion,
    /// Umriss gegenüber dem Ursprung der Figur in jeder Haltung, die nicht aufrecht ist.
    /// Das Knien fehlt in Figuren von einem älteren Bau.
    rests: Vec<(Clip, Body)>,
    /// So weit (Meter) hebt die Figur sich beim Knien, damit ihr Bein weniger im Boden steckt.
    kneel: f32,
    colors: Reflections,
    roughness: f32,
    double_sided: bool,
}

impl Look {
    fn new(
        figure: &Figure,
        (clips, motion): (&Clips, &Motion),
        meshes: &mut Assets<Mesh>,
        bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
        shadow_paint: &Handle<StandardMaterial>,
    ) -> Self {
        let pose = first(&figure.skeleton, clips, STAND);
        let rests = [Clip::Sit, Clip::Lie, Clip::Act(acts::Clip::Kneel)].into_iter();
        let rests = rests.filter(|clip| clips.by_name.contains_key(clip.name()));
        let rests = rests.map(|clip| (clip, outline(figure, clips, clip)));
        let mut add = |mesh: Mesh| {
            let corners = mesh.indices().map_or(0, Indices::len);
            (meshes.add(mesh), Triangles((corners / 3) as u32))
        };
        let stages = figure.stages.iter().cloned();
        let stages: Vec<Part> = stages
            .map(|mesh| add(with_light(mesh, figure, &pose)))
            .collect();
        let joints = figure.skeleton.bones.iter().zip(pose);
        let joints = joints.map(|(bone, at)| Joint {
            parent: bone.parent,
            at,
            target: target(&bone.name),
        });
        Self {
            levels: Levels::new(figure.drawn.map(|stage| stages[stage].clone())),
            shadow: add(figure.shadow.clone()),
            shadow_paint: shadow_paint.clone(),
            bindposes: bindposes.add(figure.skeleton.inverse_bind.clone()),
            base: figure.skeleton.base,
            joints: joints.collect(),
            motion: motion.clone(),
            rests: rests.collect(),
            kneel: kneel(figure, clips),
            colors: Reflections::new(&figure.colors, figure.surface.roughness),
            roughness: figure.surface.roughness,
            double_sided: figure.surface.double_sided,
        }
    }

    /// Höhe über dem Boden (Meter). Zu der aus der Pose kommt beim Knien, was dieses Outfit
    /// braucht, beim Überblenden anteilig.
    fn lift(&self, pose: &Pose) -> f32 {
        let plays = [Some(pose.play), pose.fading].into_iter().flatten();
        let kneeling = plays.filter(|play| play.clip == Clip::Act(acts::Clip::Kneel));
        pose.lift + self.kneel * kneeling.map(|play| play.weight).sum::<f32>()
    }

    /// Umriss der Figur, solange sie `play` zeigt. Beim Hinsetzen und Aufstehen geht er
    /// gleichmäßig in den anderen über, damit das Schild nicht springt.
    fn body(&self, play: &Play) -> Body {
        let rest = |clip: Clip| {
            let rest = self.rests.iter().find(|(c, _)| *c == clip);
            rest.map_or_else(Body::upright, |(_, body)| *body)
        };
        let (down, up) = (self.motion.lengths.sit_down, self.motion.lengths.stand_up);
        match play.clip {
            Clip::SitDown => rest(Clip::Idle).toward(&rest(Clip::Sit), play.seconds / down),
            Clip::StandUp => rest(Clip::Sit).toward(&rest(Clip::Idle), play.seconds / up),
            clip => rest(clip),
        }
    }
}

/// Alle Outfits. Fehlt, wenn es keine Figuren gibt; dann bleibt alles bei Kapseln.
#[derive(Resource, Debug)]
pub struct Looks(BTreeMap<&'static str, Look>);

impl Looks {
    /// Outfit eines Bewohners. `None`, wenn es dazu keine Figur gibt; dann ist er Kapsel.
    pub fn of(&self, v: &AgentVisual) -> Option<(&'static str, &Look)> {
        let outfit = city_scene::figure(v.agent, v.gender?);
        Some((outfit, self.0.get(outfit)?))
    }
}

#[derive(Clone, Copy, Debug)]
struct Shown {
    root: Entity,
    /// [`FigurePart::Shadow`]
    shadow: Entity,
    outfit: &'static str,
    /// Spalte in [`FigureLight`].
    column: usize,
    /// Höhe über dem Boden (Meter).
    lift: f32,
    /// Umriss in ihrer Haltung, gegenüber ihrem Ursprung.
    body: Body,
    /// Vertritt sie gerade die Kapsel? Auch dann kann der Schnitt sie verbergen.
    stands: bool,
}

/// Die Figuren im Bild, je Bewohner. Angelegt, wenn er zum ersten Mal erscheint.
#[derive(Resource, Default, Debug)]
pub struct Figures(BTreeMap<AgentId, Shown>);

impl Figures {
    /// Ist statt der Kapsel die Figur zu sehen?
    pub fn shows(&self, agent: AgentId) -> bool {
        self.0.get(&agent).is_some_and(|f| f.stands)
    }

    /// Der Körper, den man von ihm sieht: der seiner Figur, sonst der seiner Kapsel.
    pub fn body(&self, v: &AgentVisual) -> Body {
        match self.0.get(&v.agent).filter(|f| f.stands) {
            Some(figure) => figure.body.at(&place(v, figure.lift)),
            None => Body::capsule(v),
        }
    }

    /// Alle Figuren im Bild.
    pub fn roots(&self) -> impl Iterator<Item = Entity> {
        self.0.values().map(|figure| figure.root)
    }

    /// Wurzel, Outfit und Höhe über dem Boden (Meter) der Figur, die statt der Kapsel steht.
    pub(super) fn standing(&self, agent: AgentId) -> Option<(Entity, &'static str, f32)> {
        let figure = self.0.get(&agent).filter(|f| f.stands)?;
        Some((figure.root, figure.outfit, figure.lift))
    }

    /// Hat er eine, auch wenn sie gerade verborgen ist?
    pub fn has(&self, agent: AgentId) -> bool {
        self.0.contains_key(&agent)
    }

    /// Nur der Eintrag, ohne Entities: `agent` ist als Figur zu sehen, um `lift` Meter
    /// höher und mit dem Umriss `body`.
    #[cfg(test)]
    pub(crate) fn only(agent: AgentId, lift: f32, body: Body) -> Self {
        let shown = Shown {
            root: Entity::PLACEHOLDER,
            shadow: Entity::PLACEHOLDER,
            outfit: "",
            column: 0,
            lift,
            body,
            stands: true,
        };
        Self(BTreeMap::from([(agent, shown)]))
    }
}

pub struct FiguresPlugin;

impl Plugin for FiguresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PoseSpent>()
            .add_systems(Startup, init.after(crate::setup))
            .add_systems(
                Update,
                (
                    motion::seat
                        .in_set(BridgeSet::Scene)
                        .after(bridge::update_scene)
                        .before(glide::soften),
                    sync_figures
                        .after(BridgeSet::Scene)
                        .after(crate::graybox::apply_cut)
                        .before(agents::sync_capsules),
                    // Das Licht des Raums muss schon in der `LightMap` stehen.
                    light_figures.after(sync_figures).after(daylight::apply),
                )
                    .run_if(resource_exists::<Looks>),
            )
            .add_plugins(gear::plugin)
            .add_systems(
                PostUpdate,
                (motion::play, levels::choose)
                    .in_set(PoseSystems)
                    .before(AnimationSystems)
                    // Wie Bevys Vorbereitung der Graphen: Beide hören im selben Bild von
                    // einem neuen.
                    .before(AssetEventSystems)
                    .run_if(resource_exists::<Looks>),
            );
    }
}

/// Lage aller Knochen im ersten Bild eines Clips, je gegenüber dem über ihm. Was kein Clip
/// bewegt, bleibt in Ruhe.
fn first(skeleton: &Skeleton, clips: &Clips, clip: &str) -> Vec<Transform> {
    let bones = skeleton.bones.iter();
    bones.map(|bone| clips.pose(clip, bone, 0.0)).collect()
}

/// Wohin die Knochen eine Ecke des Meshes tragen, gegenüber der Mitte zwischen den Füßen.
pub(super) fn carriers(skeleton: &Skeleton, pose: &[Transform]) -> Vec<Mat4> {
    let place = |bone: usize| {
        let (mut to_scene, mut next) = (skeleton.inverse_bind[bone], Some(bone));
        while let Some(i) = next {
            to_scene = pose[i].to_matrix() * to_scene;
            next = skeleton.bones[i].parent;
        }
        skeleton.base.to_matrix() * to_scene
    };
    (0..pose.len()).map(place).collect()
}

/// Wo alle Ecken eines Meshes liegen, wenn die Knochen in `pose` stehen.
pub(super) fn posed(mesh: &Mesh, skeleton: &Skeleton, pose: &[Transform]) -> Vec<Vec3> {
    let carriers = carriers(skeleton, pose);
    let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
    let positions = positions.and_then(|p| p.as_float3());
    let (
        Some(positions),
        Some(VertexAttributeValues::Uint16x4(joints)),
        Some(VertexAttributeValues::Float32x4(weights)),
    ) = (
        positions,
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX),
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT),
    )
    else {
        unreachable!("so baut es der Leser");
    };
    let corner = |(i, &at): (usize, &[f32; 3])| -> Vec3 {
        let parts = joints[i].iter().zip(weights[i]);
        parts
            .map(|(&bone, weight)| weight * carriers[usize::from(bone)].transform_point3(at.into()))
            .sum()
    };
    positions.iter().enumerate().map(corner).collect()
}

/// Umriss der Figur im ersten Bild von `clip`. Füße und Kopf sind, was im Stehen ganz unten
/// und ganz oben ist. Gemessen statt festgelegt, denn wo der Körper gegenüber dem Ursprung
/// liegt, sagt nur der Clip.
fn outline(figure: &Figure, clips: &Clips, clip: Clip) -> Body {
    let (mesh, skeleton) = (&figure.stages[0], &figure.skeleton);
    let corners = |name: &str| posed(mesh, skeleton, &first(skeleton, clips, name));
    let (standing, resting) = (corners(STAND), corners(clip.name()));
    let height = standing.iter().map(|p| p.y).fold(0.0, f32::max);
    // So viel vom Körper, wie an der Kapsel zu einem runden Ende gehört.
    let end = CAPSULE_RADIUS.min(height / 2.0);
    let part = |inside: &dyn Fn(f32) -> bool| -> Vec<Vec3> {
        let both = standing.iter().zip(&resting);
        both.filter(|(s, _)| inside(s.y)).map(|(_, r)| *r).collect()
    };
    let middle = |part: &[Vec3]| part.iter().sum::<Vec3>() / part.len().max(1) as f32;
    let (feet, head) = (part(&|y| y <= end), part(&|y| y >= height - end));
    let axis = (middle(&feet), middle(&head));
    // Im Liegen steht das Schild über der Mitte, wie bei der Kapsel.
    let above = match clip {
        Clip::Lie => axis.0.midpoint(axis.1),
        _ => axis.1,
    };
    let top = head.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    Body {
        axis,
        top: above.with_y(top),
    }
}

/// Wie die Beine an einer Stelle des Knie-Clips stehen, als Höhe über dem Boden (Meter).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Contact {
    /// Tiefster Punkt der Beine ohne Füße, also das Knie, auf dem sie kniet. Hände und
    /// Oberkörper zählen nirgends.
    knee: f32,
    /// Tiefster Punkt beider Füße.
    feet: f32,
    /// Tiefster Punkt des vorderen Fußes. Sein Knie steht höher, auf dem anderen kniet sie.
    front: f32,
}

impl Contact {
    /// Tiefster Punkt der Beine samt Füßen.
    fn low(self) -> f32 {
        self.knee.min(self.feet)
    }

    /// So weit darf die Figur hier steigen: bis das Bein auf dem Boden liegt, aber nur so
    /// weit, dass weder der vordere Fuß noch das Knie schwebt.
    fn raise(self) -> f32 {
        let highest = self.front.max(self.knee);
        (-self.low()).min(KNEEL_AIR - highest).max(0.0)
    }
}

/// Der Knochen, an dem eine Ecke am stärksten hängt, je Ecke.
pub(super) fn main_bones(mesh: &Mesh) -> Vec<usize> {
    let (
        Some(VertexAttributeValues::Uint16x4(joints)),
        Some(VertexAttributeValues::Float32x4(weights)),
    ) = (
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX),
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT),
    )
    else {
        unreachable!("so baut es der Leser");
    };
    let main = |(joints, weights): (&[u16; 4], &[f32; 4])| {
        let most = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]));
        usize::from(joints[most.unwrap_or(0)])
    };
    joints.iter().zip(weights).map(main).collect()
}

/// Misst den Knie-Clip an [`KNEEL_SAMPLES`] Stellen von Anfang bis Ende. Leer, wenn es ihn,
/// einen Knochen der Beine oder Ecken an einem der Füße nicht gibt.
fn contacts(figure: &Figure, clips: &Clips) -> Vec<Contact> {
    let clip = Clip::Act(acts::Clip::Kneel).name();
    let (mesh, skeleton) = (&figure.stages[0], &figure.skeleton);
    let bone = |name: &str| skeleton.bones.iter().position(|b| b.name == name);
    let leg = |[upper, lower, foot]: [&str; 3]| Some([bone(upper)?, bone(lower)?, bone(foot)?]);
    let legs = [
        leg(["UpperLeg.L", "LowerLeg.L", "Foot.L"]),
        leg(["UpperLeg.R", "LowerLeg.R", "Foot.R"]),
    ];
    let (Some(length), [Some(left), Some(right)]) =
        (clips.by_name.get(clip).map(AnimationClip::duration), legs)
    else {
        return Vec::new();
    };
    let main = main_bones(mesh);
    if [left, right].iter().any(|leg| !main.contains(&leg[2])) {
        return Vec::new();
    }
    let measure = |sample: usize| {
        let at = length * sample as f32 / (KNEEL_SAMPLES - 1) as f32;
        let bones = skeleton.bones.iter();
        let pose: Vec<Transform> = bones.map(|bone| clips.pose(clip, bone, at)).collect();
        let (corners, carriers) = (posed(mesh, skeleton, &pose), carriers(skeleton, &pose));
        let lowest = |bones: &[usize]| {
            let near = corners.iter().zip(&main);
            let near = near.filter(|(_, bone)| bones.contains(bone));
            near.map(|(p, _)| p.y).fold(f32::INFINITY, f32::min)
        };
        let knee = |[_, lower, _]: [usize; 3]| {
            let bound = skeleton.inverse_bind[lower].inverse().w_axis.truncate();
            carriers[lower].transform_point3(bound).y
        };
        let front = if knee(left) > knee(right) {
            left
        } else {
            right
        };
        Contact {
            knee: lowest(&[&left[..2], &right[..2]].concat()),
            feet: lowest(&[left[2], right[2]]),
            front: lowest(&front[2..]),
        }
    };
    (0..KNEEL_SAMPLES).map(measure).collect()
}

/// Um so viel hebt die Ansicht eine kniende Figur an ([`Contact::raise`]), im ganzen Clip
/// gleich viel. Das Bein ist je Outfit verschieden dick, der Clip aber für alle derselbe.
fn kneel(figure: &Figure, clips: &Clips) -> f32 {
    let raises = contacts(figure, clips).into_iter().map(Contact::raise);
    raises.reduce(f32::min).unwrap_or(0.0)
}

/// `mesh` mit den Stellen in der Lichttextur: die Farbe wählt den Block, die Höhe in
/// Standhaltung die Zeile darin, auf derselben Skala wie bei der Kapsel.
fn with_light(mesh: Mesh, figure: &Figure, pose: &[Transform]) -> Mesh {
    let corners = posed(&mesh, &figure.skeleton, pose);
    let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
    else {
        unreachable!("so baut es der Leser");
    };
    let color = |i: usize| {
        let mut palette = figure.colors.iter();
        palette.position(|c| c[..] == colors[i][..3]).unwrap_or(0)
    };
    let uvs = corners.iter().enumerate();
    let uvs: Vec<[f32; 2]> = uvs
        .map(|(i, at)| FigureLight::uv(color(i), at.y / CAPSULE_HEIGHT))
        .collect();
    mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
}

#[allow(clippy::too_many_arguments)]
fn init(
    mut commands: Commands,
    (set, furniture, models): (Res<FigureSet>, Res<Furniture>, Option<Res<ModelSet>>),
    (sim, mut glide): (Res<Sim>, ResMut<Glide>),
    (mut clip_assets, mut graphs): (
        ResMut<Assets<AnimationClip>>,
        ResMut<Assets<AnimationGraph>>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut looks = BTreeMap::new();
    let mut motions = BTreeMap::<Gender, Motion>::new();
    let shadow_paint = materials.add(shadow_material());
    for (outfit, gender, figure, clips) in set.iter() {
        let motion = motions.entry(gender);
        let motion = motion.or_insert_with(|| Motion::new(clips, &mut clip_assets, &mut graphs));
        let moves = (clips, &*motion);
        let look = Look::new(figure, moves, &mut meshes, &mut bindposes, &shadow_paint);
        looks.insert(outfit, look);
    }
    if looks.is_empty() {
        return;
    }
    let people = sim.0.world().resource::<AgentIndex>().0.len();
    let people = people + sim.0.departures().iter().count();
    let columns = people.next_multiple_of(SPARE_COLUMNS);
    commands.insert_resource(FigureLight::new(&mut images, columns));
    commands.insert_resource(Looks(looks));
    let modelled = |object: &str| models.as_ref().is_some_and(|models| models.has(object));
    let spots = Spots::new(&furniture.0, |p| modelled(&p.object_type));
    commands.insert_resource(Moves::new(spots));
    glide.rests_in_pause = true;
}

pub(super) fn place(v: &AgentVisual, lift: f32) -> Transform {
    Transform::from_xyz(v.position.x, v.position.y + lift, v.position.z)
        .with_rotation(Quat::from_rotation_y(v.yaw.to_radians()))
}

/// Sichtbarkeit der Figur und ihrer Schattenform. Am Tag wirft auch Schatten, wen der
/// Schnitt verbirgt: Die verborgenen Wände und Decken um ihn tun es ebenso
/// ([`crate::graybox::apply_cut`]).
fn visibility(shown: bool, light: LightMode) -> [Visibility; 2] {
    match (shown, light) {
        (true, _) => [Visibility::Inherited; 2],
        // `Visible` gilt auch unter der verborgenen Figur.
        (false, LightMode::Day) => [Visibility::Hidden, Visibility::Visible],
        (false, LightMode::Fixed) => [Visibility::Hidden, Visibility::Inherited],
    }
}

/// Legt eine Figur mit allen Knochen an. Gibt sie und ihre Schattenform zurück.
fn spawn(
    commands: &mut Commands,
    (agent, look): (AgentId, &Look),
    material: Handle<StandardMaterial>,
    (at, [visible, shadow_visible], pose): (Transform, [Visibility; 2], Option<Pose>),
) -> (Entity, Entity) {
    let root = commands
        .spawn((
            Name::new(format!("figur {}", agent.raw())),
            FigureRoot { agent },
            at,
            visible,
            look.motion.puppet(pose),
        ))
        .id();
    let base = commands.spawn((look.base, ChildOf(root))).id();
    let joints = look.joints.iter();
    let joints: Vec<Entity> = joints
        .map(|j| commands.spawn((j.at, j.target, AnimatedBy(root))).id())
        .collect();
    // Erst jetzt: Ein Knochen darf in der Liste vor dem über ihm stehen.
    for (&bone, joint) in joints.iter().zip(&look.joints) {
        let above = joint.parent.map_or(base, |p| joints[p]);
        commands.entity(bone).insert(ChildOf(above));
    }
    let skin = SkinnedMesh {
        inverse_bindposes: look.bindposes.clone(),
        joints,
    };
    commands.spawn((
        FigurePart::Body,
        look.levels.bundle(),
        MeshMaterial3d(material),
        skin.clone(),
        // Sonst gälte am Rand des Bilds und der Schattenkarte die Lage, in der das Mesh
        // gebaut ist.
        DynamicSkinnedMeshBounds,
        NotShadowCaster,
        ChildOf(root),
    ));
    let shadow = commands.spawn((
        FigurePart::Shadow,
        Mesh3d(look.shadow.0.clone()),
        look.shadow.1,
        MeshMaterial3d(look.shadow_paint.clone()),
        skin,
        DynamicSkinnedMeshBounds,
        RenderLayers::layer(SHADOW_LAYER),
        shadow_visible,
        ChildOf(root),
    ));
    (root, shadow.id())
}

type OnlyShadow = (With<FigurePart>, Without<FigureRoot>);

/// Stellt die Figuren dorthin, wo die Szene die Bewohner zeigt, und rechnet ihre Pose
/// weiter.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_figures(
    mut commands: Commands,
    (scene, sim): (Res<CurrentScene>, Res<Sim>),
    (clock, time, glide): (Res<Clockwork>, Res<Time<Real>>, Res<Glide>),
    (cut, daylight): (Res<ViewCut>, Res<ShownLight>),
    (looks, mut moves): (Res<Looks>, ResMut<Moves>),
    mut light: ResMut<FigureLight>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut figures, mut spent): (ResMut<Figures>, ResMut<PoseSpent>),
    mut roots: Query<(&mut Transform, &mut Visibility, &mut Puppet), With<FigureRoot>>,
    mut shadows: Query<&mut Visibility, OnlyShadow>,
) {
    let start = Instant::now();
    let now = motion::now(&sim, &clock, &time);
    let mut stand = BTreeSet::new();
    for v in &scene.0.agents {
        let Some((outfit, look)) = looks.of(v) else {
            continue;
        };
        // Auch wer verborgen ist: Erscheint seine Figur, stimmt ihre Pose.
        let Some(pose) = moves.advance(v, &now, &glide, &look.motion) else {
            continue;
        };
        let lift = look.lift(&pose);
        let shown = capsule_shown(&cut, v);
        let visibility = visibility(shown, daylight.0);
        let want = (shown || clock.held).then_some(pose);
        if let Some(figure) = figures.0.get_mut(&v.agent) {
            (figure.lift, figure.body) = (lift, look.body(&pose.play));
            if let Ok((mut at, mut visible, mut puppet)) = roots.get_mut(figure.root) {
                at.set_if_neq(place(v, lift));
                visible.set_if_neq(visibility[0]);
                puppet.want = want;
            }
            if let Ok(mut visible) = shadows.get_mut(figure.shadow) {
                visible.set_if_neq(visibility[1]);
            }
        } else {
            // Mehr Bewohner als Spalten: Wer zu viel ist, bleibt Kapsel.
            let Some(column) = light.claim() else {
                continue;
            };
            let material = light.material(column, look.roughness, look.double_sided);
            let material = materials.add(material);
            let at = (place(v, lift), visibility, want);
            let (root, shadow) = spawn(&mut commands, (v.agent, look), material, at);
            let figure = Shown {
                root,
                shadow,
                outfit,
                column,
                lift,
                body: look.body(&pose.play),
                stands: true,
            };
            figures.0.insert(v.agent, figure);
        }
        stand.insert(v.agent);
    }
    let index = &sim.0.world().resource::<AgentIndex>().0;
    figures.0.retain(|agent, figure| {
        figure.stands = stand.contains(agent);
        // Wer ausgezogen ist, behält sie bis zur Tram.
        if !index.contains_key(agent) && sim.0.departures().get(*agent).is_none() {
            // Das Material hängt nur an der Entity und geht mit ihr.
            commands.entity(figure.root).despawn();
            light.release(figure.column);
            return false;
        }
        if !figure.stands {
            if let Ok((_, mut visible, mut puppet)) = roots.get_mut(figure.root) {
                visible.set_if_neq(Visibility::Hidden);
                puppet.want = None;
            }
            if let Ok(mut visible) = shadows.get_mut(figure.shadow) {
                visible.set_if_neq(Visibility::Inherited);
            }
        }
        true
    });
    spent.own += start.elapsed();
}

/// Gibt jeder Figur das Licht des Raums, in dem ihr Fußpunkt am Boden liegt.
fn light_figures(
    scene: Res<CurrentScene>,
    (content, map): (Res<Content>, Res<LightMap>),
    (looks, figures): (Res<Looks>, Res<Figures>),
    mut light: ResMut<FigureLight>,
    mut images: ResMut<Assets<Image>>,
) {
    for v in &scene.0.agents {
        if let Some(figure) = figures.0.get(&v.agent).filter(|f| f.stands) {
            let room = agents::room_of(v, &content.layout, &map);
            let colors = &looks.0[figure.outfit].colors;
            light.show(&mut images, (&map, room), figure.column, colors);
        }
    }
}

#[cfg(test)]
mod tests;
