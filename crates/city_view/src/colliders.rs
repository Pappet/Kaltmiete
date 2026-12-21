//! Statische Kollider des Viertels (Aufgabe 3.1b, Notiz 0035).
//!
//! `city_graybox::colliders` beschreibt Böden, Wände, Decken, Rampen und
//! Möbel in ganzen mm; hier entsteht daraus je (Gebäude, Stockwerk) ein
//! statischer Körper mit einem Verbund-Kollider (`city_physics`). Sichtbar
//! werden sie nur als Drahtgitter mit `--kollider` bzw. Taste `G`, und nur
//! für Stockwerke, die der Schnitt zeigt.

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_graybox::{ColliderDesc, ColliderShape};
use city_physics::prelude::*;

use crate::graybox::ViewCut;

/// Gebäude und Stockwerk eines Kollider-Körpers (für den Schnitt).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ColliderLevel {
    pub building: Option<String>,
    pub floor: i8,
}

/// Meter aus ganzen mm.
fn meters(p: [i32; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) / 1000.0
}

/// Ein Kollider-Teil in Weltkoordinaten.
pub fn part(desc: &ColliderDesc) -> (Collider, Transform) {
    match desc.shape {
        ColliderShape::Cuboid { min_mm, max_mm } => static_cuboid(meters(min_mm), meters(max_mm)),
        ColliderShape::Ramp {
            from_mm,
            to_mm,
            width_mm,
            thickness_mm,
        } => static_ramp(
            meters(from_mm),
            meters(to_mm),
            width_mm as f32 / 1000.0,
            thickness_mm as f32 / 1000.0,
        ),
    }
}

/// Teile je (Gebäude, Stockwerk), in der Reihenfolge der Beschreibung.
pub fn group(descs: &[ColliderDesc]) -> BTreeMap<(Option<String>, i8), Vec<&ColliderDesc>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for d in descs {
        out.entry((d.building.clone(), d.floor))
            .or_default()
            .push(d);
    }
    out
}

/// Erzeugt die statischen Körper; gibt die Zahl der Körper zurück.
pub fn spawn(commands: &mut Commands, descs: &[ColliderDesc]) -> usize {
    let groups = group(descs);
    let bodies = groups.len();
    for ((building, floor), parts) in groups {
        let name = format!(
            "kollider {} {}",
            building.as_deref().unwrap_or("aussen"),
            floor
        );
        commands.spawn((
            Name::new(name),
            ColliderLevel { building, floor },
            ColliderGizmo { shown: true },
            RigidBody::Static,
            static_compound(parts.into_iter().map(part)),
            Transform::IDENTITY,
        ));
    }
    info!("Kollider: {} Teile in {bodies} Körpern", descs.len());
    bodies
}

/// Drahtgitter nur für Stockwerke, die der Schnitt zeigt.
pub fn apply_cut(cut: Res<ViewCut>, mut bodies: Query<(&ColliderLevel, &mut ColliderGizmo)>) {
    if !cut.is_changed() {
        return;
    }
    for (level, mut gizmo) in &mut bodies {
        let shown = cut.shows_level(level.building.is_some(), level.floor);
        if gizmo.shown != shown {
            gizmo.shown = shown;
        }
    }
}

/// Taste `G`: Kollider-Ansicht ein und aus.
pub fn keys(keys: Res<ButtonInput<KeyCode>>, mut gizmos: ResMut<ColliderGizmos>) {
    if keys.just_pressed(KeyCode::KeyG) {
        gizmos.on = !gizmos.on;
        info!("Kollider-Ansicht {}", if gizmos.on { "an" } else { "aus" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::Registry;

    fn mini_descs() -> Vec<ColliderDesc> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(&dir).expect("Content lädt");
        let (gb, furn) = city_graybox::furnish_registry(&registry, "mini").expect("mini");
        city_graybox::colliders(&gb, &furn)
    }

    /// `spawn` legt je (Gebäude, Stockwerk) einen statischen Körper an, und
    /// der Stockwerk-Schnitt schaltet deren Drahtgitter (Außenzonen bleiben).
    #[test]
    fn spawned_bodies_follow_the_cut() {
        let descs = mini_descs();
        let mut world = World::new();
        let bodies = spawn(&mut world.commands(), &descs);
        world.flush();
        let mut q = world.query::<(&ColliderLevel, &RigidBody, &ColliderGizmo)>();
        assert_eq!(q.iter(&world).count(), bodies);
        assert_eq!(bodies, group(&descs).len());
        assert!(
            q.iter(&world)
                .all(|(_, b, g)| *b == RigidBody::Static && g.shown)
        );

        world.insert_resource(ViewCut {
            floor: Some(0),
            covers: true,
            levels: vec![-1, 0, 1, 2],
        });
        world.run_system_cached(apply_cut).unwrap();
        for (level, _, gizmo) in q.iter(&world) {
            let want = level.building.is_none() || level.floor <= 0;
            assert_eq!(gizmo.shown, want, "{level:?}");
        }
        assert!(
            q.iter(&world)
                .any(|(l, _, g)| l.building.is_none() && g.shown),
            "Außenzonen bleiben"
        );
        assert!(
            q.iter(&world).any(|(_, _, g)| !g.shown),
            "obere Stockwerke aus"
        );
    }

    /// Alle Kollider aus `mini` landen in genau einem Körper; je
    /// (Gebäude, Stockwerk) einer.
    #[test]
    fn mini_colliders_are_grouped_completely() {
        let descs = mini_descs();
        let groups = group(&descs);
        let total: usize = groups.values().map(Vec::len).sum();
        assert_eq!(total, descs.len());
        for ((building, floor), parts) in &groups {
            assert!(
                parts
                    .iter()
                    .all(|d| &d.building == building && d.floor == *floor)
            );
        }
        // Rampen werden zu gedrehten Quadern, Quader bleiben achsparallel.
        for d in &descs {
            let (_, tf) = part(d);
            match d.shape {
                ColliderShape::Cuboid { .. } => assert_eq!(tf.rotation, Quat::IDENTITY),
                ColliderShape::Ramp { .. } => assert_ne!(tf.rotation, Quat::IDENTITY),
            }
        }
    }
}
