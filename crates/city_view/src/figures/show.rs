//! Zeichnet die Figuren aus [`FigureSet`] im Licht ihres Raums ([`FigureLight`]).
//!
//! Die Kapsel ([`crate::agents`]) bleibt der logische Körper: Schild und Fadenkreuz
//! rechnen mit ihr. Hat ein Bewohner eine Figur, steht diese am selben Punkt mit demselben
//! Blick, und die Kapsel ist nur unsichtbar ([`Figures::shows`]). Höher als die Kapsel steht
//! nur, wessen Platz höher liegt, etwa in der Dusche. Schild und Fadenkreuz rechnen das dazu
//! ([`Figures::lift`]).
//!
//! Was sie tut, sagt [`super::motion`]. Wer sitzt oder liegt, ist noch eine Kapsel: Eine
//! stehende Figur ragte aus Bett, Sofa und Toilette, und das Fadenkreuz träfe sie nicht,
//! wo man sie sieht.
//!
//! Je Outfit gibt es ein Mesh, je Bewohner ein Material mit eigener Spalte in der
//! Lichttextur und eigene Knochen. Das Mesh kennt damit weder Raum noch Bewohner.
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
use city_scene::{AgentVisual, Posture};
use city_sim::scheduler::AgentIndex;

use super::FigureSet;
use super::cost::{PoseSpent, PoseSystems, Triangles};
use super::motion::{self, Motion, Moves, Puppet};
use super::pose::{Clip, Pose};
use super::read::{Clips, Figure, Skeleton, target};
use super::seats::Spots;
use crate::agents::{self, CAPSULE_HEIGHT, capsule_shown};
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
    mesh: (Handle<Mesh>, Triangles),
    shadow: (Handle<Mesh>, Triangles),
    /// Für die Schatten aller Outfits dasselbe.
    shadow_paint: Handle<StandardMaterial>,
    bindposes: Handle<SkinnedMeshInverseBindposes>,
    /// Lage über dem Wurzelknochen.
    base: Transform,
    joints: Vec<Joint>,
    pub motion: Motion,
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
        let pose = stand(&figure.skeleton, clips);
        // Noch zeigt jede Entfernung die volle Stufe.
        let mesh = with_light(figure.stages[0].clone(), figure, &pose);
        let mut add = |mesh: Mesh| {
            let corners = mesh.indices().map_or(0, Indices::len);
            (meshes.add(mesh), Triangles((corners / 3) as u32))
        };
        let joints = figure.skeleton.bones.iter().zip(pose);
        let joints = joints.map(|(bone, at)| Joint {
            parent: bone.parent,
            at,
            target: target(&bone.name),
        });
        Self {
            mesh: add(mesh),
            shadow: add(figure.shadow.clone()),
            shadow_paint: shadow_paint.clone(),
            bindposes: bindposes.add(figure.skeleton.inverse_bind.clone()),
            base: figure.skeleton.base,
            joints: joints.collect(),
            motion: motion.clone(),
            colors: Reflections::new(&figure.colors, figure.surface.roughness),
            roughness: figure.surface.roughness,
            double_sided: figure.surface.double_sided,
        }
    }
}

/// Alle Outfits. Fehlt, wenn es keine Figuren gibt; dann bleibt alles bei Kapseln.
#[derive(Resource, Debug)]
pub struct Looks(BTreeMap<&'static str, Look>);

impl Looks {
    /// Outfit eines Bewohners. `None`, wenn es dazu keine Figur gibt.
    fn outfit(&self, v: &AgentVisual) -> Option<&'static str> {
        let outfit = city_scene::figure(v.agent, v.gender?);
        self.0.contains_key(outfit).then_some(outfit)
    }

    pub fn of(&self, v: &AgentVisual) -> Option<&Look> {
        self.0.get(self.outfit(v)?)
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
    /// Höhe über dem Fußpunkt der Kapsel (Meter).
    lift: f32,
    /// Vertritt sie gerade die Kapsel? Auch dann kann der Schnitt sie verbergen.
    stands: bool,
}

/// Die Figuren im Bild, je Bewohner. Angelegt beim ersten Mal, dass er steht.
#[derive(Resource, Default, Debug)]
pub struct Figures(BTreeMap<AgentId, Shown>);

impl Figures {
    /// Ist statt der Kapsel die Figur zu sehen?
    pub fn shows(&self, agent: AgentId) -> bool {
        self.0.get(&agent).is_some_and(|f| f.stands)
    }

    /// So viel höher als die Kapsel steht sein sichtbarer Körper (Meter), etwa in der
    /// Dusche. Schild und Fadenkreuz rechnen damit.
    pub fn lift(&self, agent: AgentId) -> f32 {
        let figure = self.0.get(&agent).filter(|f| f.stands);
        figure.map_or(0.0, |f| f.lift)
    }

    /// Hat er eine, auch wenn sie gerade verborgen ist?
    pub fn has(&self, agent: AgentId) -> bool {
        self.0.contains_key(&agent)
    }

    /// Nur der Eintrag, ohne Entities: `agent` steht als Figur um `lift` Meter höher.
    #[cfg(test)]
    pub(crate) fn raised(agent: AgentId, lift: f32) -> Self {
        let shown = Shown {
            root: Entity::PLACEHOLDER,
            shadow: Entity::PLACEHOLDER,
            outfit: "",
            column: 0,
            lift,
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
            .add_systems(
                PostUpdate,
                motion::play
                    .in_set(PoseSystems)
                    .before(AnimationSystems)
                    // Wie Bevys Vorbereitung der Graphen: Beide hören im selben Bild von
                    // einem neuen.
                    .before(AssetEventSystems)
                    .run_if(resource_exists::<Looks>),
            );
    }
}

/// Lage aller Knochen in Standhaltung, je gegenüber dem über ihm. Was kein Clip bewegt,
/// bleibt in Ruhe.
fn stand(skeleton: &Skeleton, clips: &Clips) -> Vec<Transform> {
    let bones = skeleton.bones.iter();
    bones.map(|bone| clips.pose(STAND, bone, 0.0)).collect()
}

/// Wohin die Knochen eine Ecke des Meshes tragen, gegenüber der Mitte zwischen den Füßen.
fn carriers(skeleton: &Skeleton, pose: &[Transform]) -> Vec<Mat4> {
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

/// `mesh` mit den Stellen in der Lichttextur: die Farbe wählt den Block, die Höhe in
/// Standhaltung die Zeile darin, auf derselben Skala wie bei der Kapsel.
fn with_light(mesh: Mesh, figure: &Figure, pose: &[Transform]) -> Mesh {
    let carriers = carriers(&figure.skeleton, pose);
    let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
    let positions = positions.and_then(|p| p.as_float3());
    let (
        Some(positions),
        Some(VertexAttributeValues::Uint16x4(joints)),
        Some(VertexAttributeValues::Float32x4(weights)),
        Some(VertexAttributeValues::Float32x4(colors)),
    ) = (
        positions,
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX),
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT),
        mesh.attribute(Mesh::ATTRIBUTE_COLOR),
    )
    else {
        unreachable!("so baut es der Leser");
    };
    let height = |i: usize| -> f32 {
        let at = Vec3::from(positions[i]);
        let parts = joints[i].iter().zip(weights[i]);
        parts
            .map(|(&bone, weight)| weight * carriers[usize::from(bone)].transform_point3(at).y)
            .sum()
    };
    let color = |i: usize| {
        let mut palette = figure.colors.iter();
        palette.position(|c| c[..] == colors[i][..3]).unwrap_or(0)
    };
    let uvs: Vec<[f32; 2]> = (0..positions.len())
        .map(|i| FigureLight::uv(color(i), height(i) / CAPSULE_HEIGHT))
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
    let columns = people.next_multiple_of(SPARE_COLUMNS);
    commands.insert_resource(FigureLight::new(&mut images, columns));
    commands.insert_resource(Looks(looks));
    let modelled = |object: &str| models.as_ref().is_some_and(|models| models.has(object));
    let spots = Spots::new(&furniture.0, |p| modelled(&p.object_type));
    commands.insert_resource(Moves::new(spots));
    glide.rests_in_pause = true;
}

/// Outfit, mit dem ein Bewohner gerade als Figur dasteht; `None` heißt Kapsel.
fn standing(v: &AgentVisual, looks: &Looks) -> Option<&'static str> {
    looks.outfit(v).filter(|_| v.posture == Posture::Standing)
}

fn place(v: &AgentVisual, lift: f32) -> Transform {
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
        Mesh3d(look.mesh.0.clone()),
        look.mesh.1,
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
fn sync_figures(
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
        // Auch wer Kapsel oder verborgen ist: Erscheint seine Figur, stimmt ihre Pose.
        let pose = looks.of(v);
        let Some(pose) = pose.and_then(|look| moves.advance(v, &now, &glide, &look.motion)) else {
            continue;
        };
        let Some(outfit) = standing(v, &looks) else {
            continue;
        };
        let shown = capsule_shown(&cut, v);
        let visibility = visibility(shown, daylight.0);
        let want = (shown || clock.held).then_some(pose);
        if let Some(figure) = figures.0.get_mut(&v.agent) {
            figure.lift = pose.lift;
            if let Ok((mut at, mut visible, mut puppet)) = roots.get_mut(figure.root) {
                at.set_if_neq(place(v, pose.lift));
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
            let look = &looks.0[outfit];
            let material = light.material(column, look.roughness, look.double_sided);
            let material = materials.add(material);
            let at = (place(v, pose.lift), visibility, want);
            let (root, shadow) = spawn(&mut commands, (v.agent, look), material, at);
            let figure = Shown {
                root,
                shadow,
                outfit,
                column,
                lift: pose.lift,
                stands: true,
            };
            figures.0.insert(v.agent, figure);
        }
        stand.insert(v.agent);
    }
    let index = &sim.0.world().resource::<AgentIndex>().0;
    figures.0.retain(|agent, figure| {
        figure.stands = stand.contains(agent);
        if !index.contains_key(agent) {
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

/// Gibt jeder Figur das Licht des Raums, in dem die Kapsel stünde.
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
