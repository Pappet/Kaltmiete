//! Einziger Ort, an dem Avian 3D eingebunden wird. Fällt Avian aus oder
//! hinkt einem Bevy-Upgrade hinterher, wird nur diese Crate ersetzt
//! (Rückfallebene: Rapier 3D).
//!
//! Der kinematische First-Person-Controller liegt in [`walk`].
//!
//! Statische Kollider (Aufgabe 3.1b, Notiz 0035): [`static_cuboid`],
//! [`static_ramp`] und [`static_compound`] bauen aus Weltkoordinaten in
//! Metern Avian-Kollider. Die Crate kennt `city_graybox` nicht; die
//! Umrechnung aus dessen Kollider-Beschreibung macht das Frontend.
//! [`CityPhysicsDebugPlugin`] zeichnet die Kollider als Drahtgitter, ein-
//! und ausgeschaltet über [`ColliderGizmos`].

pub mod walk;

use bevy::prelude::*;

/// Bindet die Physik ein. Das Frontend kennt nur dieses Plugin.
///
/// Avian gibt vor einem Schritt **nicht** noch einmal alle Transforms der App weiter,
/// auch nicht die von Möbeln und Knochen (Issue #360). Das tut Bevy am Ende des Bildes.
/// Ein neuer Körper braucht es nicht: Avian rechnet seine Lage beim Einfügen aus
/// `Transform` und den Eltern aus.
///
/// Im Spiel bewegt sich kein Körper. Wer einen über `Transform` verschiebt, sieht ihn in
/// der Physik erst nach Bevys Weitergabe. Vor seinem ersten Schritt ginge die Verschiebung
/// verloren: Avian schreibt dann die Lage vom Einfügen zurück.
pub struct CityPhysicsPlugin;

impl Plugin for CityPhysicsPlugin {
    fn build(&self, app: &mut App) {
        // `transform_to_position` muss an bleiben: Ohne es legt Avian neue Körper in den
        // Ursprung, und verschlossene Türen sperrten nicht.
        app.insert_resource(avian3d::physics_transform::PhysicsTransformConfig {
            propagate_before_physics: false,
            ..default()
        });
        app.add_plugins(avian3d::prelude::PhysicsPlugins::default());
    }
}

/// Achsparalleler Quader von `min` bis `max` (Meter, Welt): Kollider mit
/// seiner Mitte als Transform.
pub fn static_cuboid(min: Vec3, max: Vec3) -> (avian3d::prelude::Collider, Transform) {
    let size = max - min;
    (
        avian3d::prelude::Collider::cuboid(size.x, size.y, size.z),
        Transform::from_translation((min + max) / 2.0),
    )
}

/// Schräge Platte unter einem Treppenlauf.
///
/// `from` und `to` sind die Mittellinie der **Oberkante** (Meter, Welt);
/// quer zur Laufrichtung ist sie `width` breit, nach unten (senkrecht zur
/// Oberkante) `thickness` dick. Die Querrichtung liegt waagerecht. Zurück
/// kommt ein gedrehter Quader mit seiner Mitte als Transform.
pub fn static_ramp(
    from: Vec3,
    to: Vec3,
    width: f32,
    thickness: f32,
) -> (avian3d::prelude::Collider, Transform) {
    let run = to - from;
    let length = run.length();
    debug_assert!(
        length > 0.0 && run.x.hypot(run.z) > 0.0,
        "Rampe ohne waagerechten Lauf: {from} → {to}"
    );
    let along = run / length;
    // Waagerecht quer zum Lauf; `normal` steht senkrecht auf der Oberkante
    // und zeigt nach oben. Die Spalten (along, normal, across) bilden ein
    // Rechtssystem: along × normal = across.
    let across = along.cross(Vec3::Y).normalize();
    let normal = across.cross(along);
    let rotation = Quat::from_mat3(&Mat3::from_cols(along, normal, across));
    let center = (from + to) / 2.0 - normal * (thickness / 2.0);
    (
        avian3d::prelude::Collider::cuboid(length, thickness, width),
        Transform::from_translation(center).with_rotation(rotation),
    )
}

/// Ein Kollider aus mehreren Teilen in Weltkoordinaten. Der Körper, der
/// ihn trägt, steht im Ursprung (`Transform::IDENTITY`).
pub fn static_compound(
    parts: impl IntoIterator<Item = (avian3d::prelude::Collider, Transform)>,
) -> avian3d::prelude::Collider {
    avian3d::prelude::Collider::compound(
        parts
            .into_iter()
            .map(|(c, t)| (t.translation, t.rotation, c))
            .collect(),
    )
}

/// Quader von `min` bis `max` (Meter, Welt), der sich an- und abschalten lässt
/// ([`set_blocking`]). Anfangs ist er aus.
///
/// Aus steht er nicht in Avians Suchbaum. Alle anderen Abfragen rechnen dann
/// bitgleich, als gäbe es ihn nicht. Leere Kollisionsschichten sichern das nicht: Mit
/// ihnen bleibt er im Baum, und dessen Aufbau kann bei Gleichstand entscheiden,
/// welche Fläche zuerst zählt.
pub fn switchable_cuboid(min: Vec3, max: Vec3) -> impl Bundle {
    let (collider, at) = static_cuboid(min, max);
    (
        avian3d::prelude::RigidBody::Static,
        collider,
        at,
        avian3d::prelude::ColliderDisabled,
    )
}

/// Schaltet einen [`switchable_cuboid`]. Das gilt sofort für die nächste Abfrage,
/// ohne einen Physikschritt dazwischen.
pub fn set_blocking(body: &mut EntityCommands, on: bool) {
    if on {
        body.remove::<avian3d::prelude::ColliderDisabled>();
    } else {
        body.insert(avian3d::prelude::ColliderDisabled);
    }
}

/// Erster Treffer eines Strahls: der Körper und der Punkt auf ihm (Welt).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub body: Entity,
    pub point: Vec3,
}

/// Was liegt von `eye` aus in Richtung `dir` zuerst im Weg, höchstens `reach`
/// Meter weit? Jeder Kollider hält den Strahl auf, auch Wände und Decken.
pub fn first_hit(
    query: &avian3d::prelude::SpatialQuery,
    eye: Vec3,
    dir: Dir3,
    reach: f32,
) -> Option<RayHit> {
    let filter = avian3d::prelude::SpatialQueryFilter::default();
    // Nicht `cast_ray`: Das zeichnete den Strahl in der Kollider-Ansicht mit,
    // und er beginnt im Auge.
    let hit = query.cast_ray_predicate(eye, dir, reach, true, &filter, &|_| true)?;
    Some(RayHit {
        body: hit.entity,
        point: eye + dir * hit.distance,
    })
}

/// Kollider-Ansicht: Drahtgitter aller Kollider (Avians Debug-Darstellung,
/// ohne Achsenkreuze).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColliderGizmos {
    pub on: bool,
}

/// Drahtgitter eines einzelnen Körpers in der Kollider-Ansicht zeigen oder
/// nicht (z. B. nach dem Stockwerk-Schnitt). Ohne diese Komponente wird er
/// gezeigt.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColliderGizmo {
    pub shown: bool,
}

/// Systeme, die [`ColliderGizmos`] und [`ColliderGizmo`] auf Avians
/// Debug-Darstellung übertragen (`Update`). Wer `ColliderGizmo` ändert, ordnet
/// sich davor ein, damit die Änderung im selben Frame wirkt.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColliderGizmoSet;

/// Bindet Avians Debug-Darstellung ein. Sie ist anfangs aus
/// (`ColliderGizmos::default()`) oder wie die schon eingefügte Ressource.
pub struct CityPhysicsDebugPlugin;

impl Plugin for CityPhysicsDebugPlugin {
    fn build(&self, app: &mut App) {
        let on = app
            .world()
            .get_resource::<ColliderGizmos>()
            .copied()
            .unwrap_or_default();
        app.insert_resource(on)
            .add_plugins(avian3d::prelude::PhysicsDebugPlugin);
        // Nur ändern, was die Ansicht braucht; Avians Linienbreite bleibt.
        let mut store = app.world_mut().resource_mut::<GizmoConfigStore>();
        let (config, gizmos) = store.config_mut::<avian3d::prelude::PhysicsGizmos>();
        config.enabled = on.on;
        gizmos.axis_lengths = None;
        app.add_systems(
            Update,
            (apply_collider_gizmos, apply_body_gizmos).in_set(ColliderGizmoSet),
        );
    }
}

fn apply_body_gizmos(
    mut commands: Commands,
    bodies: Query<(Entity, &ColliderGizmo), Changed<ColliderGizmo>>,
) {
    for (e, g) in &bodies {
        let render = if g.shown {
            avian3d::prelude::DebugRender {
                axis_lengths: None,
                ..default()
            }
        } else {
            avian3d::prelude::DebugRender::none()
        };
        commands.entity(e).insert(render);
    }
}

fn apply_collider_gizmos(show: Res<ColliderGizmos>, mut store: ResMut<GizmoConfigStore>) {
    if show.is_changed() {
        let (config, _) = store.config_mut::<avian3d::prelude::PhysicsGizmos>();
        config.enabled = show.on;
    }
}

/// Re-Exporte, die das Frontend für Kollider, Abfragen und den Controller braucht – ohne direkt von Avian abzuhängen.
pub mod prelude {
    pub use super::{
        CityPhysicsDebugPlugin, CityPhysicsPlugin, ColliderGizmo, ColliderGizmoSet, ColliderGizmos,
        RayHit, first_hit, set_blocking, static_compound, static_cuboid, static_ramp,
        switchable_cuboid, walk,
    };
    pub use avian3d::prelude::{
        Collider, MoveAndSlide, RigidBody, SpatialQuery, SpatialQueryFilter,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use avian3d::prelude::SimpleCollider;

    const MM: f32 = 0.001;

    /// Höhe der Oberkante über dem Punkt `(x, z)`: Strahl von oben.
    fn top_at(collider: &avian3d::prelude::Collider, tf: &Transform, x: f32, z: f32) -> f32 {
        let origin = Vec3::new(x, 50.0, z);
        let (t, normal) = collider
            .cast_ray(
                tf.translation,
                tf.rotation,
                origin,
                Vec3::NEG_Y,
                100.0,
                true,
            )
            .unwrap_or_else(|| panic!("kein Treffer bei ({x}, {z})"));
        assert!(normal.y > 0.5, "Treffer auf der Oberkante: {normal:?}");
        origin.y - t
    }

    /// Unterkante (Strahl von unten).
    fn bottom_at(collider: &avian3d::prelude::Collider, tf: &Transform, x: f32, z: f32) -> f32 {
        let origin = Vec3::new(x, -50.0, z);
        let (t, _) = collider
            .cast_ray(tf.translation, tf.rotation, origin, Vec3::Y, 100.0, true)
            .unwrap_or_else(|| panic!("kein Treffer von unten bei ({x}, {z})"));
        origin.y + t
    }

    /// Rampen aus `mini` (Snapshot `mini_furniture__mini_colliders`): beide
    /// Läufe der Kellertreppe von Haus A (Achse Z, steigend nach +Z bzw.
    /// −Z) und zwei Läufe entlang X. Die Oberkante endet an beiden Enden
    /// auf der Sollhöhe (±1 mm), auch quer an den Rändern der Laufbreite.
    #[test]
    fn ramp_ends_at_target_heights() {
        let cases = [
            // Lauf 1 und 2 der Kellertreppe Haus A (entlang Z).
            (
                Vec3::new(11.30, -3.00, -7.975),
                Vec3::new(11.30, -1.50, -5.50),
            ),
            (
                Vec3::new(10.10, -1.50, -5.225),
                Vec3::new(10.10, 0.00, -7.70),
            ),
            // Entlang X, steigend nach +X und nach −X.
            (Vec3::new(2.0, 3.0, 4.0), Vec3::new(4.475, 4.5, 4.0)),
            (Vec3::new(4.75, 4.5, 2.8), Vec3::new(2.275, 6.0, 2.8)),
        ];
        let (width, thickness) = (1.2, 0.2);
        for (from, to) in cases {
            let (collider, tf) = static_ramp(from, to, width, thickness);
            let horizontal = Vec3::new(to.x - from.x, 0.0, to.z - from.z).normalize();
            let across = Vec3::new(-horizontal.z, 0.0, horizontal.x);
            for (end, inward) in [(from, horizontal), (to, -horizontal)] {
                for side in [-0.59, 0.0, 0.59] {
                    // 1 mm nach innen, damit der Strahl nicht die Stirnkante trifft.
                    let p = end + inward * MM + across * side;
                    let h = top_at(&collider, &tf, p.x, p.z);
                    let slope = (to.y - from.y) / (to - from).with_y(0.0).length();
                    let want = end.y + slope * MM * if end == from { 1.0 } else { -1.0 };
                    assert!(
                        (h - want).abs() <= MM,
                        "{from:?} → {to:?}, Ende {end:?}, quer {side}: {h} statt {want}"
                    );
                }
            }
            // Mitte: Dicke senkrecht zur Oberkante, also senkrecht gemessen
            // thickness / cos(Neigung).
            let mid = (from + to) / 2.0;
            let top = top_at(&collider, &tf, mid.x, mid.z);
            let bottom = bottom_at(&collider, &tf, mid.x, mid.z);
            let cos = (to - from).with_y(0.0).length() / (to - from).length();
            assert!((top - mid.y).abs() <= MM, "Mitte oben {top}");
            assert!(
                ((top - bottom) - thickness / cos).abs() <= MM,
                "Dicke {}",
                top - bottom
            );
            // Außerhalb der Laufbreite kein Treffer.
            let outside = mid + across * 0.61;
            assert!(
                collider
                    .cast_ray(
                        tf.translation,
                        tf.rotation,
                        outside.with_y(50.0),
                        Vec3::NEG_Y,
                        100.0,
                        true
                    )
                    .is_none(),
                "Breite"
            );
        }
    }

    #[test]
    fn cuboid_spans_min_to_max() {
        let (min, max) = (Vec3::new(1.0, 0.1, -2.0), Vec3::new(1.65, 0.9, -1.5));
        let (collider, tf) = static_cuboid(min, max);
        assert_eq!(tf.rotation, Quat::IDENTITY);
        let h = top_at(&collider, &tf, 1.3, -1.7);
        assert!((h - 0.9).abs() <= MM, "{h}");
        let b = bottom_at(&collider, &tf, 1.3, -1.7);
        assert!((b - 0.1).abs() <= MM, "{b}");
        let aabb = collider.aabb(tf.translation, tf.rotation, 0.0);
        assert!((aabb.min - min).abs().max_element() <= MM, "{aabb:?}");
        assert!((aabb.max - max).abs().max_element() <= MM, "{aabb:?}");
    }

    /// Die Ansicht startet aus, behält Avians Linienbreite, folgt
    /// [`ColliderGizmos`] und blendet einzelne Körper über [`ColliderGizmo`]
    /// aus.
    #[test]
    fn debug_plugin_switches_gizmos() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            bevy::asset::AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            bevy::gizmos::GizmoPlugin,
            CityPhysicsPlugin,
            CityPhysicsDebugPlugin,
        ));
        // Ohne `finish` fehlen Avian je nach Reihenfolge der Systeme Ressourcen.
        app.finish();
        app.cleanup();
        let config = |app: &App| {
            let store = app.world().resource::<GizmoConfigStore>();
            let (config, gizmos) = store.config::<avian3d::prelude::PhysicsGizmos>();
            (config.enabled, config.line.width, gizmos.axis_lengths)
        };
        assert_eq!(config(&app), (false, 1.5, None));
        let body = app.world_mut().spawn(ColliderGizmo { shown: true }).id();
        app.world_mut().resource_mut::<ColliderGizmos>().on = true;
        app.update();
        assert!(config(&app).0);
        let render = |app: &App| {
            app.world()
                .get::<avian3d::prelude::DebugRender>(body)
                .cloned()
                .expect("DebugRender gesetzt")
        };
        assert!(render(&app).collider_color.is_some());
        app.world_mut()
            .get_mut::<ColliderGizmo>(body)
            .unwrap()
            .shown = false;
        app.update();
        assert!(render(&app).collider_color.is_none());
    }

    /// Ein Verbund aus Quader und Rampe trifft wie die Teile einzeln.
    #[test]
    fn compound_keeps_parts_in_place() {
        let cube = static_cuboid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.5, 1.0));
        let ramp = static_ramp(
            Vec3::new(3.0, 0.0, 0.5),
            Vec3::new(5.475, 1.5, 0.5),
            1.2,
            0.2,
        );
        let ramp_top = top_at(&ramp.0, &ramp.1, 4.0, 0.5);
        let all = static_compound([cube, ramp]);
        let id = Transform::IDENTITY;
        assert!((top_at(&all, &id, 0.5, 0.5) - 0.5).abs() <= MM);
        assert!((top_at(&all, &id, 4.0, 0.5) - ramp_top).abs() <= MM);
        assert!(
            all.cast_ray(
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::new(2.0, 50.0, 0.5),
                Vec3::NEG_Y,
                100.0,
                true
            )
            .is_none()
        );
    }

    /// Der Strahl nennt den ersten Körper und den Punkt auf seiner Oberfläche;
    /// was dahinter liegt, trifft er nicht. Er endet nach seiner Reichweite.
    #[test]
    fn ray_stops_at_the_first_body() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            bevy::asset::AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            CityPhysicsPlugin,
        ));
        app.finish();
        app.cleanup();
        let mut spawn = |x: f32| {
            let part = static_cuboid(Vec3::new(x, -1.0, -1.0), Vec3::new(x + 0.2, 1.0, 1.0));
            let body = (prelude::RigidBody::Static, static_compound([part]));
            app.world_mut().spawn((body, Transform::IDENTITY)).id()
        };
        let (wall, bed) = (spawn(1.0), spawn(1.5));
        app.update();
        let mut state =
            bevy::ecs::system::SystemState::<prelude::SpatialQuery>::new(app.world_mut());
        let query = state.get(app.world()).unwrap();
        let ray = |x: f32, reach: f32| first_hit(&query, Vec3::X * x, Dir3::X, reach);
        let hit = ray(0.0, 2.0).expect("Wand");
        assert_eq!(hit.body, wall);
        assert!(hit.point.distance(Vec3::X) <= MM, "{}", hit.point);
        assert_eq!(ray(1.3, 2.0).map(|h| h.body), Some(bed));
        assert_eq!(ray(0.0, 0.9), None, "außer Reichweite");
    }

    /// Ein schaltbarer Quader beginnt aus und steht dann nicht im Suchbaum. Umschalten
    /// gilt für den nächsten Strahl, ohne einen Frame dazwischen, auch gleich nach dem
    /// Erzeugen und ohne dass er je an war.
    #[test]
    fn switchable_cuboid_leaves_the_tree() {
        for frames in [0, 3] {
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                TransformPlugin,
                bevy::asset::AssetPlugin::default(),
                bevy::mesh::MeshPlugin,
                CityPhysicsPlugin,
            ));
            app.finish();
            app.cleanup();
            let cuboid = switchable_cuboid(Vec3::new(5.0, -1.0, -1.0), Vec3::new(5.2, 1.0, 1.0));
            let body = app.world_mut().spawn(cuboid).id();
            for _ in 0..frames {
                app.update();
            }
            let mut state =
                bevy::ecs::system::SystemState::<prelude::SpatialQuery>::new(app.world_mut());
            let mut check = |app: &mut App, on: bool| {
                let trees = app
                    .world()
                    .resource::<avian3d::collider_tree::ColliderTrees>();
                let entries: usize = trees.iter_trees().map(|t| t.proxies.len()).sum();
                assert_eq!(entries, usize::from(on), "nach {frames} Frames");
                let query = state.get(app.world()).unwrap();
                let hit = first_hit(&query, Vec3::X * 4.0, Dir3::X, 2.0);
                assert_eq!(hit.map(|h| h.body), on.then_some(body), "{frames} Frames");
            };
            check(&mut app, false);
            for on in [true, false, true] {
                set_blocking(&mut app.world_mut().commands().entity(body), on);
                app.world_mut().flush();
                check(&mut app, on);
            }
        }
    }

    /// App mit Physik, in der jedes Bild nach dem ersten genau einen festen Schritt rechnet.
    fn stepping_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            bevy::asset::AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            CityPhysicsPlugin,
        ));
        let step = app.world().resource::<Time<Fixed>>().timestep();
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(step));
        app.finish();
        app.cleanup();
        app
    }

    /// Was ein Strahl trifft, der 1 m über `at` beginnt und 2 m weit nach unten reicht.
    fn from_above(app: &mut App, at: Vec3) -> Option<RayHit> {
        let mut state =
            bevy::ecs::system::SystemState::<prelude::SpatialQuery>::new(app.world_mut());
        let query = state.get(app.world()).unwrap();
        first_hit(&query, at + Vec3::Y, Dir3::NEG_Y, 2.0)
    }

    /// Ein schaltbarer Quader sperrt an seiner Stelle und nicht im Ursprung: gleich nach
    /// dem Erzeugen wie nach festen Schritten, allein wie unter einem gedrehten Elternteil,
    /// das im selben Zug entsteht (Issue #360).
    #[test]
    fn switchable_cuboid_blocks_at_its_place() {
        let (min, max) = (Vec3::new(5.0, 2.0, -8.0), Vec3::new(5.8, 2.5, -7.6));
        let top = Vec3::new(5.4, 2.5, -7.8);
        let parent = Transform::from_xyz(10.0, 1.0, 4.0)
            .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        for (under, steps) in [(false, 0), (false, 3), (true, 0), (true, 3)] {
            let mut app = stepping_app();
            let world = app.world_mut();
            let (body, want) = if under {
                let root = world.spawn(parent).id();
                let child = (ChildOf(root), switchable_cuboid(min, max));
                (world.spawn(child).id(), parent.transform_point(top))
            } else {
                (world.spawn(switchable_cuboid(min, max)).id(), top)
            };
            for _ in 0..steps {
                app.update();
            }
            for on in [true, false, true] {
                set_blocking(&mut app.world_mut().commands().entity(body), on);
                app.world_mut().flush();
                let case = format!("Elternteil {under}, {steps} Schritte, an {on}");
                let hit = from_above(&mut app, want);
                assert_eq!(hit.map(|h| h.body), on.then_some(body), "{case}");
                if let Some(hit) = hit {
                    assert!(hit.point.distance(want) <= MM, "{case}: {}", hit.point);
                }
                assert_eq!(from_above(&mut app, Vec3::ZERO), None, "{case}: Ursprung");
            }
        }
    }

    /// Ein über `Transform` verschobener Körper kommt in der Physik an, sobald Bevy die
    /// Transforms weitergegeben hat und der nächste Schritt gerechnet ist. Seinen ersten
    /// Schritt muss er hinter sich haben, siehe [`CityPhysicsPlugin`].
    #[test]
    fn moved_body_follows_its_transform() {
        let mut app = stepping_app();
        let (old, new) = (Vec3::new(3.0, 0.0, 3.0), Vec3::new(9.0, 0.0, -2.0));
        let (collider, at) = static_cuboid(old - Vec3::splat(0.2), old + Vec3::splat(0.2));
        let body = (prelude::RigidBody::Static, collider, at);
        let body = app.world_mut().spawn(body).id();
        // Das erste Bild rechnet keinen Schritt, seine Zeit steht noch auf null.
        for _ in 0..2 {
            app.update();
        }
        assert_eq!(from_above(&mut app, old).map(|h| h.body), Some(body));
        let mut at = app.world_mut().get_mut::<Transform>(body).unwrap();
        at.translation = new;
        for _ in 0..2 {
            app.update();
        }
        assert_eq!(from_above(&mut app, new).map(|h| h.body), Some(body));
        assert_eq!(from_above(&mut app, old), None);
    }
}
