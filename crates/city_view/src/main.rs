//! 3D-Frontend (Gerüst). Startet ein Fenster mit Boden, Licht und Kamera.
//!
//! Die Brücke zur Simulation, der First-Person-Controller und der Testraum
//! entstehen in den Spikes von Phase 0.

use bevy::prelude::*;
use city_physics::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Kaltmiete".into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(CityPhysicsPlugin)
        .add_systems(Startup, setup_test_scene)
        .run();
}

fn setup_test_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Boden: 100 m Gehweg-Test aus dem Spike „Raum-Zeit-Skala“.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(100.0, 4.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.55, 0.55, 0.52))),
        RigidBody::Static,
        Collider::cuboid(100.0, 0.01, 4.0),
    ));
    // Ladentheke am Ende des Gehwegs.
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(2.0, 1.0, 0.6))),
        MeshMaterial3d(materials.add(Color::srgb(0.45, 0.30, 0.20))),
        Transform::from_xyz(48.0, 0.5, 0.0),
        RigidBody::Static,
        Collider::cuboid(2.0, 1.0, 0.6),
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(10.0, 20.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // Augenhöhe 1,7 m am Anfang des Gehwegs, Blick zur Theke.
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(-48.0, 1.7, 0.0).looking_at(Vec3::new(48.0, 1.0, 0.0), Vec3::Y),
    ));
}
