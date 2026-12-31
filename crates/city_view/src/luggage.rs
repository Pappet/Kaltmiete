//! Der Koffer der Ausgezogenen auf dem Weg zur Tram (Issue #206, Notiz 0080). Ohne das GLB
//! ist er ein Quader.
//!
//! Wer einen trägt, sagt die Szene ([`AgentVisual::luggage`]). Er hängt neben der rechten
//! Hüfte, für Kapseln und Figuren gleich, und steht auf dem Boden, solange sein Träger
//! wartet. In die Hand der Figur kommt er mit den übrigen Gegenständen (Issue #279).

use std::collections::BTreeMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_core::{AgentId, PlaceId};
use city_scene::AgentVisual;

use crate::agents::{CAPSULE_HEIGHT, capsule_shown, room_of};
use crate::bridge::{BridgeSet, Content, CurrentScene};
use crate::graybox::ViewCut;
use crate::light::LightMap;
use crate::models::{ModelSet, Paints};

/// Breite, Höhe und Tiefe (Meter), wie in `suitcase.sculta`.
const SIZE: Vec3 = Vec3::new(0.45, 0.65, 0.25);
const COLOR: Color = Color::srgb(0.44, 0.27, 0.16);
/// So weit rechts neben dem Fußpunkt ist seine Mitte: neben Rumpf und Arm.
const BESIDE: f32 = 0.38;
/// So hoch hängt sein Boden beim Gehen: Der Griff ist dann auf Höhe der Hand.
const LIFT: f32 = 0.10;

/// Ein Koffer im Bild.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct Suitcase {
    agent: AgentId,
    /// Raum, dessen Licht seine Meshes zeigen.
    room: Option<PlaceId>,
}

/// Oberflächen des Koffers und seine Meshes je Raum, angelegt beim ersten Mal.
#[derive(Resource, Default)]
struct Look {
    paints: Paints,
    lit: BTreeMap<Option<PlaceId>, Vec<Part>>,
    plain: Option<Handle<StandardMaterial>>,
}

type Part = (Handle<Mesh>, Handle<StandardMaterial>);

impl Look {
    fn parts(
        &mut self,
        room: Option<PlaceId>,
        (light, models): (&LightMap, Option<&ModelSet>),
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Vec<Part> {
        if let Some(parts) = self.lit.get(&room) {
            return parts.clone();
        }
        let mut lit = |mesh: Mesh| meshes.add(light.body_mesh(mesh, [0.0, CAPSULE_HEIGHT], room));
        let parts: Vec<Part> = match models.and_then(ModelSet::suitcase) {
            Some(model) => {
                let copies = model.copies(0, &[Vec3::ZERO], |_| [0.0; 2]).into_iter();
                let paint = |(surface, mesh)| {
                    let paint = self.paints.of(&surface, materials, light);
                    (lit(mesh), paint)
                };
                copies.map(paint).collect()
            }
            None => {
                let new = || {
                    materials.add(light.lit(StandardMaterial {
                        base_color: COLOR,
                        perceptual_roughness: 0.7,
                        ..default()
                    }))
                };
                let paint = self.plain.get_or_insert_with(new).clone();
                let center = Vec3::Y * (SIZE.y / 2.0);
                let mesh = Mesh::from(Cuboid::from_size(SIZE)).translated_by(center);
                vec![(lit(mesh), paint)]
            }
        };
        self.lit.insert(room, parts.clone());
        parts
    }
}

pub struct LuggagePlugin;

impl Plugin for LuggagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Look>().add_systems(
            Update,
            carry
                .after(BridgeSet::Scene)
                .after(crate::graybox::apply_cut),
        );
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

/// Gibt jedem in der Szene, der einen trägt, seinen Koffer und nimmt die übrigen weg.
#[allow(clippy::too_many_arguments)]
fn carry(
    mut commands: Commands,
    (scene, content, cut): (Res<CurrentScene>, Res<Content>, Res<ViewCut>),
    (light, models, mut look): (Res<LightMap>, Option<Res<ModelSet>>, ResMut<Look>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shown: Query<(Entity, &Suitcase, &mut Transform, &mut Visibility)>,
) {
    let carriers = scene.0.agents.iter().filter(|v| v.luggage);
    let mut wanted: BTreeMap<AgentId, &AgentVisual> = carriers.map(|v| (v.agent, v)).collect();
    let visibility = |v| match capsule_shown(&cut, v) {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    };
    for (entity, case, mut at, mut visible) in &mut shown {
        let same_light = |v: &&AgentVisual| room_of(v, &content.layout, &light) == case.room;
        if wanted.get(&case.agent).is_some_and(same_light) {
            let v = wanted.remove(&case.agent).expect("eben gesehen");
            at.set_if_neq(place(v));
            visible.set_if_neq(visibility(v));
        } else {
            // Im neuen Raum entsteht er unten mit dessen Licht.
            commands.entity(entity).despawn();
        }
    }
    for (agent, v) in wanted {
        let room = room_of(v, &content.layout, &light);
        let sources = (&*light, models.as_deref());
        let parts = look.parts(room, sources, &mut meshes, &mut materials);
        commands
            .spawn((
                Name::new(format!("koffer {}", agent.raw())),
                Suitcase { agent, room },
                place(v),
                visibility(v),
            ))
            .with_children(|case| {
                for (mesh, material) in parts {
                    case.spawn((Mesh3d(mesh), MeshMaterial3d(material), NotShadowCaster));
                }
            });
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
        const { assert!(BESIDE - SIZE.z / 2.0 > CAPSULE_RADIUS - 0.03) };
    }
}
