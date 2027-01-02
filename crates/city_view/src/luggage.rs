//! Der Koffer der Ausgezogenen auf dem Weg zur Tram (Issue #206, Notiz 0080) neben einer Kapsel,
//! als Quader. An einer Figur hängt das Modell in der Hand (`figures::gear`).
//!
//! Wer einen trägt, sagt die Szene ([`AgentVisual::luggage`]). Er steht auf dem Boden, solange
//! sein Träger wartet.

use std::collections::{BTreeMap, btree_map::Entry};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_core::{AgentId, PlaceId};
use city_materials::Shared;
use city_scene::AgentVisual;

use crate::agents::{self, CAPSULE_HEIGHT, capsule_shown, room_of};
use crate::bridge::{Content, CurrentScene};
use crate::figures::show::Figures;
use crate::graybox::ViewCut;
use crate::light::LightMap;

/// Breite, Höhe und Tiefe (Meter), wie in `suitcase.sculta`.
const SIZE: Vec3 = Vec3::new(0.45, 0.65, 0.25);
const COLOR: Color = Color::srgb(0.44, 0.27, 0.16);
/// So weit rechts neben dem Fußpunkt ist seine Mitte.
const BESIDE: f32 = 0.42;
/// So hoch hängt sein Boden beim Gehen.
const LIFT: f32 = 0.10;

/// Ein Koffer im Bild.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Suitcase {
    pub agent: AgentId,
}

/// Material und je Raum ein Mesh in dessen Licht, angelegt beim ersten Mal.
#[derive(Resource, Default)]
struct LuggageLook {
    paint: Option<Handle<StandardMaterial>>,
    lit: BTreeMap<Option<PlaceId>, Handle<Mesh>>,
}

pub struct LuggagePlugin;

impl Plugin for LuggagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LuggageLook>()
            .add_systems(Update, carry.after(agents::sync_capsules));
    }
}

/// Lage des Koffers von `v`: rechts neben ihm, die lange Seite in Laufrichtung.
fn place(v: &AgentVisual) -> Transform {
    let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
    let yaw = Quat::from_rotation_y(v.yaw.to_radians());
    let lift = if v.walked.is_some() { LIFT } else { 0.0 };
    Transform::from_translation(foot + yaw * Vec3::new(BESIDE, lift, 0.0))
        .with_rotation(yaw * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
}

/// Gibt jeder Kapsel in der Szene, die einen trägt, ihren Koffer und nimmt die übrigen weg.
fn carry(
    mut commands: Commands,
    (scene, content, cut): (Res<CurrentScene>, Res<Content>, Res<ViewCut>),
    (figures, light, mut look): (Res<Figures>, Res<LightMap>, ResMut<LuggageLook>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shown: Query<(
        Entity,
        &Suitcase,
        &mut Transform,
        &mut Visibility,
        &mut Mesh3d,
    )>,
) {
    let carriers = scene.0.agents.iter();
    let carriers = carriers.filter(|v| v.luggage && !figures.shows(v.agent));
    let mut wanted: BTreeMap<AgentId, &AgentVisual> = carriers.map(|v| (v.agent, v)).collect();
    if wanted.is_empty() && shown.is_empty() {
        return;
    }
    let visibility = |v| match capsule_shown(&cut, v) {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    };
    let LuggageLook { paint, lit } = &mut *look;
    let mut mesh_in = |room| match lit.entry(room) {
        Entry::Occupied(mesh) => mesh.get().clone(),
        Entry::Vacant(new) => {
            let mesh = Mesh::from(Cuboid::from_size(SIZE)).translated_by(Vec3::Y * SIZE.y / 2.0);
            let mesh = light.body_mesh(mesh, [0.0, CAPSULE_HEIGHT], room);
            new.insert(meshes.add(mesh)).clone()
        }
    };
    for (entity, case, mut at, mut visible, mut mesh) in &mut shown {
        let Some(v) = wanted.remove(&case.agent) else {
            commands.entity(entity).despawn();
            continue;
        };
        at.set_if_neq(place(v));
        visible.set_if_neq(visibility(v));
        mesh.set_if_neq(Mesh3d(mesh_in(room_of(v, &content.layout, &light))));
    }
    for (agent, v) in wanted {
        let mesh = mesh_in(room_of(v, &content.layout, &light));
        let new = || {
            materials.add(light.lit(StandardMaterial {
                base_color: COLOR,
                perceptual_roughness: 0.7,
                ..default()
            }))
        };
        let paint = paint.get_or_insert_with(new).clone();
        commands.spawn((
            Name::new(format!("koffer {}", agent.raw())),
            Suitcase { agent },
            Mesh3d(mesh),
            MeshMaterial3d(paint),
            Shared("leather".into()),
            place(v),
            visibility(v),
            NotShadowCaster,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{CAPSULE_RADIUS, tests::visual};

    /// Der Koffer hängt rechts neben dem Träger, steckt nicht in ihm und zeigt mit der langen
    /// Seite in Laufrichtung. Wartet er, steht der Koffer auf dem Boden.
    #[test]
    fn koffer_haengt_rechts_neben_dem_traeger() {
        for yaw in [0.0_f32, 90.0, 200.0] {
            let mut v = visual(Some("house_a"), 1, yaw);
            (v.luggage, v.walked) = (true, Some(1.0));
            let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
            let own = Quat::from_rotation_y(yaw.to_radians()).inverse();
            let at = place(&v);
            let off = own * (at.translation - foot);
            assert!(
                (off - Vec3::new(BESIDE, LIFT, 0.0)).length() < 1e-5,
                "{off}"
            );
            let along = own * (at.rotation * Vec3::X);
            assert!(along.z.abs() > 0.999, "{along}");
            v.walked = None;
            assert!((place(&v).translation.y - foot.y).abs() < 1e-5);
        }
        const { assert!(BESIDE - SIZE.z / 2.0 > CAPSULE_RADIUS) };
    }
}
