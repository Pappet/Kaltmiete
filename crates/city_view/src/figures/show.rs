//! Zeichnet die Figuren aus [`FigureSet`] im Licht ihres Raums ([`FigureLight`]).
//!
//! Die Kapsel ([`crate::agents`]) bleibt der logische Körper: Schild und Fadenkreuz
//! rechnen mit ihr. Hat ein Bewohner eine Figur, steht diese am selben Fußpunkt mit
//! demselben Blick, und die Kapsel ist nur unsichtbar ([`Figures::shows`]).
//!
//! Noch bewegt sich keine Figur: Alle stehen da wie im ersten Bild von [`STAND`]. Wer
//! sitzt oder liegt, bleibt deshalb Kapsel. Eine stehende Figur ragte aus Bett, Sofa und
//! Toilette, und das Fadenkreuz träfe sie nicht, wo man sie sieht.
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
    camera::visibility::{DynamicSkinnedMeshBounds, RenderLayers},
    light::NotShadowCaster,
    mesh::{
        Indices, VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
};
use city_core::AgentId;
use city_scene::{AgentVisual, Posture};
use city_sim::scheduler::AgentIndex;

use super::FigureSet;
use super::cost::{PoseSpent, Triangles};
use super::read::{Clips, Figure, Skeleton};
use crate::agents::{self, CAPSULE_HEIGHT, capsule_shown};
use crate::bridge::{BridgeSet, Content, CurrentScene, Sim};
use crate::daylight::{self, LightMode, ShownLight};
use crate::graybox::{SHADOW_LAYER, ViewCut};
use crate::light::LightMap;
use crate::light::figure::{FigureLight, Reflections};
use crate::models::shadow_material;

/// Clip, dessen erstes Bild die Standhaltung ist.
const STAND: &str = "Idle_Loop";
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

/// Was sich alle mit demselben Outfit teilen.
#[derive(Clone, Debug)]
struct Look {
    mesh: (Handle<Mesh>, Triangles),
    shadow: (Handle<Mesh>, Triangles),
    /// Für die Schatten aller Outfits dasselbe.
    shadow_paint: Handle<StandardMaterial>,
    bindposes: Handle<SkinnedMeshInverseBindposes>,
    /// Lage über dem Wurzelknochen.
    base: Transform,
    /// Je Knochen der über ihm und seine Lage in Standhaltung.
    bones: Vec<(Option<usize>, Transform)>,
    colors: Reflections,
    roughness: f32,
    double_sided: bool,
}

impl Look {
    fn new(
        figure: &Figure,
        clips: &Clips,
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
        let parents = figure.skeleton.bones.iter().map(|b| b.parent);
        Self {
            mesh: add(mesh),
            shadow: add(figure.shadow.clone()),
            shadow_paint: shadow_paint.clone(),
            bindposes: bindposes.add(figure.skeleton.inverse_bind.clone()),
            base: figure.skeleton.base,
            bones: parents.zip(pose).collect(),
            colors: Reflections::new(&figure.colors, figure.surface.roughness),
            roughness: figure.surface.roughness,
            double_sided: figure.surface.double_sided,
        }
    }
}

/// Alle Outfits. Fehlt, wenn es keine Figuren gibt; dann bleibt alles bei Kapseln.
#[derive(Resource, Debug)]
struct Looks(BTreeMap<&'static str, Look>);

#[derive(Clone, Copy, Debug)]
struct Shown {
    root: Entity,
    /// [`FigurePart::Shadow`]
    shadow: Entity,
    outfit: &'static str,
    /// Spalte in [`FigureLight`].
    column: usize,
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
}

pub struct FiguresPlugin;

impl Plugin for FiguresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PoseSpent>()
            .add_systems(Startup, init.after(crate::setup))
            .add_systems(
                Update,
                (
                    sync_figures
                        .after(BridgeSet::Scene)
                        .after(crate::graybox::apply_cut)
                        .before(agents::sync_capsules),
                    // Das Licht des Raums muss schon in der `LightMap` stehen.
                    light_figures.after(sync_figures).after(daylight::apply),
                )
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

fn init(
    mut commands: Commands,
    set: Res<FigureSet>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut looks = BTreeMap::new();
    let shadow_paint = materials.add(shadow_material());
    for (outfit, figure, clips) in set.iter() {
        let look = Look::new(figure, clips, &mut meshes, &mut bindposes, &shadow_paint);
        looks.insert(outfit, look);
    }
    if looks.is_empty() {
        return;
    }
    let people = sim.0.world().resource::<AgentIndex>().0.len();
    let columns = people.next_multiple_of(SPARE_COLUMNS);
    commands.insert_resource(FigureLight::new(&mut images, columns));
    commands.insert_resource(Looks(looks));
}

/// Outfit, mit dem ein Bewohner gerade als Figur dasteht; `None` heißt Kapsel.
fn standing(v: &AgentVisual, looks: &Looks) -> Option<&'static str> {
    let outfit = city_scene::figure(v.agent, v.gender?);
    (v.posture == Posture::Standing && looks.0.contains_key(outfit)).then_some(outfit)
}

fn place(v: &AgentVisual) -> Transform {
    Transform::from_xyz(v.position.x, v.position.y, v.position.z)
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
    (at, [visible, shadow_visible]): (Transform, [Visibility; 2]),
) -> (Entity, Entity) {
    let root = commands
        .spawn((
            Name::new(format!("figur {}", agent.raw())),
            FigureRoot { agent },
            at,
            visible,
        ))
        .id();
    let base = commands.spawn((look.base, ChildOf(root))).id();
    let joints: Vec<Entity> = look
        .bones
        .iter()
        .map(|(_, pose)| commands.spawn(*pose).id())
        .collect();
    // Erst jetzt: Ein Knochen darf in der Liste vor dem über ihm stehen.
    for (&bone, (parent, _)) in joints.iter().zip(&look.bones) {
        let above = parent.map_or(base, |p| joints[p]);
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

/// Stellt die Figuren dorthin, wo die Szene die Bewohner zeigt.
#[allow(clippy::too_many_arguments)]
fn sync_figures(
    mut commands: Commands,
    (scene, sim): (Res<CurrentScene>, Res<Sim>),
    (cut, daylight): (Res<ViewCut>, Res<ShownLight>),
    looks: Res<Looks>,
    mut light: ResMut<FigureLight>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut figures, mut spent): (ResMut<Figures>, ResMut<PoseSpent>),
    mut roots: Query<(&mut Transform, &mut Visibility), With<FigureRoot>>,
    mut shadows: Query<&mut Visibility, OnlyShadow>,
) {
    let start = Instant::now();
    let mut stand = BTreeSet::new();
    for v in &scene.0.agents {
        let Some(outfit) = standing(v, &looks) else {
            continue;
        };
        let visibility = visibility(capsule_shown(&cut, v), daylight.0);
        if let Some(figure) = figures.0.get(&v.agent) {
            if let Ok((mut at, mut visible)) = roots.get_mut(figure.root) {
                at.set_if_neq(place(v));
                visible.set_if_neq(visibility[0]);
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
            let at = (place(v), visibility);
            let (root, shadow) = spawn(&mut commands, (v.agent, look), material, at);
            let figure = Shown {
                root,
                shadow,
                outfit,
                column,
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
            if let Ok((_, mut visible)) = roots.get_mut(figure.root) {
                visible.set_if_neq(Visibility::Hidden);
            }
            if let Ok(mut visible) = shadows.get_mut(figure.shadow) {
                visible.set_if_neq(Visibility::Inherited);
            }
        }
        true
    });
    spent.own = start.elapsed();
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
