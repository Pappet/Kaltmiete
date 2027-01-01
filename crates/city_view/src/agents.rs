//! Kapseln der Bewohner (Aufgabe 3.3, Entwurf M3 §1.4–§1.6; Haltung in LOD 0
//! nach Issue #119).
//!
//! Je Agent eine Kapsel in seiner Rollenfarbe mit einer dunklen „Nase“ in
//! Blickrichtung, dazu ein Beschriftungs-Knoten in der UI (`hud`). Pose,
//! Farbe und Text kommen fertig aus `city_scene` ([`CurrentScene`]); hier
//! werden sie nur auf Entities übertragen:
//!
//! - angelegt beim ersten Erscheinen in der Szene, danach Pose, Sichtbarkeit
//!   und Rollenfarbe je Frame nachgeführt;
//! - verborgen, solange der Agent unsichtbar ist (Außenwelt, Tram) oder sein
//!   Stockwerk über dem Schnitt liegt, und solange eine Figur an ihrer Stelle steht
//!   ([`crate::figures::show`]). Schild und Fadenkreuz folgen dem [`Body`], den man sieht;
//! - hell wie der Raum, in dem die Kapsel zu sehen ist: Je Raum gibt es ein Mesh
//!   ([`LightMap`]), beim Wechsel wird nur das Mesh getauscht;
//! - entfernt, wenn der Agent nicht mehr im `AgentIndex` steht (Räumung
//!   aus #55).

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use city_core::{AgentId, PlaceId};
use city_graybox::coords::meters_to_mm;
use city_scene::{AgentVisual, Posture, RoleColor, SceneLayout};
use city_sim::scheduler::AgentIndex;

use crate::bridge::{BridgeSet, Content, CurrentScene, Sim};
use crate::figures::show::Figures;
use crate::graybox::ViewCut;
use crate::hud::{self, HudRoot, Labels};
use crate::light::LightMap;

/// Kapsel: Radius und Gesamthöhe (Meter).
pub const CAPSULE_RADIUS: f32 = 0.28;
pub const CAPSULE_HEIGHT: f32 = 1.8;

/// Um so viel ist eine sitzende Kapsel niedriger (übliche Sitzhöhe).
pub const SEAT_HEIGHT: f32 = 0.45;

/// Mitte der Nase über der Mitte der Kapsel (Meter).
const NOSE_Y: f32 = 0.62;

/// Eine Kapsel; `agent` verweist auf den Simulationsagenten.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capsule {
    pub agent: AgentId,
}

/// Kapsel und Beschriftung je Agent.
#[derive(Resource, Default, Debug)]
pub struct Capsules(pub BTreeMap<AgentId, CapsuleEntities>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapsuleEntities {
    pub capsule: Entity,
    pub label: Entity,
}

/// Gemeinsame Meshes und eine Material-Instanz je Rollenfarbe.
#[derive(Resource)]
pub struct CapsuleAssets {
    /// Je Raum ein Mesh, das dessen Licht zeigt, `None` für draußen.
    shapes: BTreeMap<Option<PlaceId>, Shape>,
    nose_material: Handle<StandardMaterial>,
    colors: BTreeMap<(u8, u8, u8), Handle<StandardMaterial>>,
}

#[derive(Clone, Debug)]
struct Shape {
    body: Handle<Mesh>,
    nose: Handle<Mesh>,
}

/// Raum, in dem eine Kapsel oder Figur gerade zu sehen ist, für ihr Licht. Es zählt die
/// Lage im Bild, auch mitten im Gleiten, wie bei `city_scene::light::room_lights`.
pub fn room_of(v: &AgentVisual, layout: &SceneLayout, light: &LightMap) -> Option<PlaceId> {
    let foot = [v.position.x, v.position.y, v.position.z];
    let foot = foot.map(|m| meters_to_mm(f64::from(m)));
    light.room(layout.place_at_mm(foot))
}

/// Lage der Kapsel nach Pose und Haltung.
///
/// - Sitzend endet sie um [`SEAT_HEIGHT`] tiefer. Sie wird dafür gestaucht
///   statt versenkt: Sonst ragte sie unten aus der Decke des Stockwerks
///   darunter.
/// - Liegend ruht sie auf der Liegefläche, das Gesicht nach oben.
pub fn capsule_transform(v: &AgentVisual) -> Transform {
    let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
    let yaw = Quat::from_rotation_y(v.yaw.to_radians());
    match v.posture {
        Posture::Standing | Posture::Sitting => {
            let height = capsule_top(v);
            Transform::from_translation(foot + Vec3::Y * (height / 2.0))
                .with_rotation(yaw)
                .with_scale(Vec3::new(1.0, height / CAPSULE_HEIGHT, 1.0))
        }
        Posture::Lying { surface } => {
            Transform::from_translation(foot + Vec3::Y * (surface + CAPSULE_RADIUS))
                .with_rotation(yaw * Quat::from_rotation_x(FRAC_PI_2))
        }
    }
}

/// Achse der gezeichneten Kapsel, zwischen den Mitten ihrer Kappen.
pub fn capsule_axis(v: &AgentVisual) -> (Vec3, Vec3) {
    let tf = capsule_transform(v);
    let half = tf.up() * (tf.scale.y * CAPSULE_HEIGHT / 2.0 - CAPSULE_RADIUS);
    (tf.translation - half, tf.translation + half)
}

/// Oberkante der Kapsel über dem Fußpunkt (Meter); darüber sitzt die
/// Beschriftung.
pub fn capsule_top(v: &AgentVisual) -> f32 {
    match v.posture {
        Posture::Standing => CAPSULE_HEIGHT,
        Posture::Sitting => CAPSULE_HEIGHT - SEAT_HEIGHT,
        Posture::Lying { surface } => surface + 2.0 * CAPSULE_RADIUS,
    }
}

/// Der Körper, den man von einem Bewohner sieht, so grob, wie Schild und Fadenkreuz ihn
/// brauchen: alles im Abstand [`CAPSULE_RADIUS`] um eine Strecke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Von den Füßen zum Kopf, zwischen den Mitten der runden Enden.
    pub axis: (Vec3, Vec3),
    /// Oberkante; darüber sitzt die Beschriftung.
    pub top: Vec3,
}

impl Body {
    /// Wie [`capsule_transform`] ihn zeichnet.
    pub fn capsule(v: &AgentVisual) -> Self {
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        Self {
            axis: capsule_axis(v),
            top: foot + Vec3::Y * capsule_top(v),
        }
    }

    /// Aufrecht mit den Füßen im Ursprung.
    pub fn upright() -> Self {
        let end = Vec3::Y * CAPSULE_RADIUS;
        let top = Vec3::Y * CAPSULE_HEIGHT;
        Self {
            axis: (end, top - end),
            top,
        }
    }

    /// Um den Anteil `share` auf dem Weg zu `other`.
    pub fn toward(&self, other: &Self, share: f32) -> Self {
        let mix = |a: Vec3, b: Vec3| a.lerp(b, share.clamp(0.0, 1.0));
        Self {
            axis: (
                mix(self.axis.0, other.axis.0),
                mix(self.axis.1, other.axis.1),
            ),
            top: mix(self.top, other.top),
        }
    }

    pub fn at(&self, place: &Transform) -> Self {
        let to = |p: Vec3| place.transform_point(p);
        Self {
            axis: (to(self.axis.0), to(self.axis.1)),
            top: to(self.top),
        }
    }
}

/// Liegt die Kapsel auf einem gezeigten Stockwerk?
pub fn capsule_shown(cut: &ViewCut, v: &AgentVisual) -> bool {
    cut.shows_level(v.building.is_some(), v.floor)
}

pub struct AgentsPlugin;

impl Plugin for AgentsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Capsules>()
            .init_resource::<Figures>()
            .add_systems(Startup, init_assets.after(crate::setup))
            .add_systems(
                Update,
                sync_capsules
                    .after(BridgeSet::Scene)
                    .after(crate::graybox::apply_cut)
                    .before(hud::place_labels),
            );
    }
}

fn init_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    light: Res<LightMap>,
) {
    let body = Capsule3d::new(CAPSULE_RADIUS, CAPSULE_HEIGHT - 2.0 * CAPSULE_RADIUS);
    let body = Mesh::from(body);
    let nose = Mesh::from(Cuboid::new(0.16, 0.10, 0.22));
    let half = CAPSULE_HEIGHT / 2.0;
    let shapes = light.places().map(|place| {
        let mut lit = |mesh: &Mesh, y| meshes.add(light.body_mesh(mesh.clone(), y, place));
        let shape = Shape {
            body: lit(&body, [-half, half]),
            // Sie sitzt vor dem Körper und ist auf seiner Höhe so hell wie er.
            nose: lit(&nose, [-half - NOSE_Y, half - NOSE_Y]),
        };
        (place, shape)
    });
    let shapes = shapes.collect();
    let nose_material = materials.add(light.lit(StandardMaterial {
        base_color: Color::srgb(0.12, 0.12, 0.14),
        perceptual_roughness: 0.8,
        ..default()
    }));
    commands.insert_resource(CapsuleAssets {
        shapes,
        nose_material,
        colors: BTreeMap::new(),
    });
}

fn role_material(
    assets: &mut CapsuleAssets,
    materials: &mut Assets<StandardMaterial>,
    light: &LightMap,
    c: RoleColor,
) -> Handle<StandardMaterial> {
    assets
        .colors
        .entry((c.r, c.g, c.b))
        .or_insert_with(|| {
            materials.add(light.lit(StandardMaterial {
                base_color: Color::srgb_u8(c.r, c.g, c.b),
                perceptual_roughness: 0.55,
                ..default()
            }))
        })
        .clone()
}

/// Was sich an einer Kapsel je Frame ändern kann; das Kind ist ihre Nase.
type CapsuleParts = (
    &'static mut Transform,
    &'static mut Visibility,
    &'static mut MeshMaterial3d<StandardMaterial>,
    &'static mut Mesh3d,
    &'static Children,
);

#[allow(clippy::too_many_arguments)]
pub fn sync_capsules(
    mut commands: Commands,
    scene: Res<CurrentScene>,
    sim: Res<Sim>,
    (cut, figures): (Res<ViewCut>, Res<Figures>),
    (content, light): (Res<Content>, Res<LightMap>),
    root: Res<HudRoot>,
    labels: Res<Labels>,
    mut assets: ResMut<CapsuleAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut capsules: ResMut<Capsules>,
    mut poses: Query<CapsuleParts, With<Capsule>>,
    mut noses: Query<&mut Mesh3d, Without<Capsule>>,
) {
    let mut seen = BTreeSet::new();
    for v in &scene.0.agents {
        seen.insert(v.agent);
        let tf = capsule_transform(v);
        let visibility = if capsule_shown(&cut, v) && !figures.shows(v.agent) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let room = room_of(v, &content.layout, &light);
        let shape = assets.shapes[&room].clone();
        match capsules.0.get(&v.agent) {
            Some(e) => {
                if let Ok((mut t, mut vis, mut mat, mut mesh, children)) = poses.get_mut(e.capsule)
                {
                    *t = tf;
                    vis.set_if_neq(visibility);
                    // Die Rolle kann wechseln (#55); dann auch die Farbe.
                    let material = role_material(&mut assets, &mut materials, &light, v.color);
                    if mat.0 != material {
                        mat.0 = material;
                    }
                    if mesh.0 != shape.body {
                        mesh.0 = shape.body;
                        for &nose in children {
                            if let Ok(mut mesh) = noses.get_mut(nose) {
                                mesh.0 = shape.nose.clone();
                            }
                        }
                    }
                }
            }
            None => {
                let material = role_material(&mut assets, &mut materials, &light, v.color);
                let capsule = commands
                    .spawn((
                        Capsule { agent: v.agent },
                        Mesh3d(shape.body),
                        MeshMaterial3d(material),
                        tf,
                        visibility,
                        children![(
                            Mesh3d(shape.nose),
                            MeshMaterial3d(assets.nose_material.clone()),
                            // Vorne ist −Z (Blickrichtung 0° = Norden).
                            Transform::from_xyz(0.0, NOSE_Y, -CAPSULE_RADIUS + 0.02),
                        )],
                    ))
                    .id();
                let label = hud::spawn_label(&mut commands, &root, &labels, v.agent);
                capsules
                    .0
                    .insert(v.agent, CapsuleEntities { capsule, label });
            }
        }
    }
    // Unsichtbare Agenten verbergen, verschwundene entfernen.
    let index = &sim.0.world().resource::<AgentIndex>().0;
    let mut gone = Vec::new();
    for (agent, e) in &capsules.0 {
        if seen.contains(agent) {
            continue;
        }
        if index.contains_key(agent) {
            if let Ok((_, mut vis, ..)) = poses.get_mut(e.capsule) {
                vis.set_if_neq(Visibility::Hidden);
            }
        } else {
            gone.push(*agent);
        }
    }
    for agent in gone {
        if let Some(e) = capsules.0.remove(&agent) {
            commands.entity(e.capsule).despawn();
            commands.entity(e.label).despawn();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use city_core::{PlaceId, Vec3 as SimVec3};
    use city_scene::VisualState;

    pub(crate) fn visual(building: Option<&str>, floor: i8, yaw: f32) -> AgentVisual {
        AgentVisual {
            agent: AgentId(7),
            position: SimVec3::new(1.0, 3.0 * f32::from(floor), 2.0),
            yaw,
            posture: Posture::Standing,
            floor,
            building: building.map(str::to_owned),
            place: PlaceId(1),
            bound_for: None,
            color: RoleColor::new(1, 2, 3),
            label: "Peter · Duschen".into(),
            state: VisualState::Interacting,
            asleep: false,
            gender: None,
            action: None,
            walked: None,
            slot_step: None,
            luggage: false,
        }
    }

    #[test]
    fn capsule_stands_on_its_floor_and_faces_yaw() {
        let tf = capsule_transform(&visual(Some("house_a"), 2, 90.0));
        assert!((tf.translation - Vec3::new(1.0, 6.9, 2.0)).length() < 1e-5);
        // 90° = Blick nach Westen (−X), wie `PlayerPose` und die Kamera.
        assert!((tf.forward().as_vec3() - Vec3::NEG_X).length() < 1e-5);
    }

    /// Haltungen in LOD 0 (Notiz 0037): Wer sitzt, steht mit den Füßen auf dem Boden
    /// und ist um die Sitzhöhe kleiner; wer liegt, liegt auf der Oberkante
    /// des Betts, der Kopf hinten, das Gesicht nach oben.
    #[test]
    fn posture_lowers_or_lays_down_the_capsule() {
        let mut v = visual(Some("house_a"), 1, 0.0);
        let ends = |v: &AgentVisual| {
            let tf = capsule_transform(v);
            let half = CAPSULE_HEIGHT / 2.0;
            [-half, half].map(|y| tf.transform_point(Vec3::new(0.0, y, 0.0)))
        };
        v.posture = Posture::Sitting;
        let [feet, head] = ends(&v);
        assert!((feet - Vec3::new(1.0, 3.0, 2.0)).length() < 1e-5);
        assert!((head - Vec3::new(1.0, 4.35, 2.0)).length() < 1e-5);

        v.posture = Posture::Lying { surface: 0.92 };
        let [feet, head] = ends(&v);
        // Blick nach Norden: Füße im Norden, Kopf im Süden.
        assert!((feet - Vec3::new(1.0, 4.2, 1.1)).length() < 1e-5, "{feet}");
        assert!((head - Vec3::new(1.0, 4.2, 2.9)).length() < 1e-5, "{head}");
        let face = capsule_transform(&v).forward().as_vec3();
        assert!((face - Vec3::Y).length() < 1e-5, "{face}");
        assert!((capsule_top(&v) - 1.48).abs() < 1e-5);
    }

    #[test]
    fn cut_hides_capsules_above_it() {
        let cut = ViewCut {
            floor: Some(1),
            covers: false,
            levels: vec![-1, 0, 1, 2],
        };
        assert!(capsule_shown(&cut, &visual(Some("house_a"), 1, 0.0)));
        assert!(!capsule_shown(&cut, &visual(Some("house_a"), 2, 0.0)));
        // Außenzonen bleiben sichtbar.
        assert!(capsule_shown(&cut, &visual(None, 0, 0.0)));
        let all = ViewCut { floor: None, ..cut };
        assert!(capsule_shown(&all, &visual(Some("house_a"), 2, 0.0)));
    }
}
