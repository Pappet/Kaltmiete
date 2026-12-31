//! Statische Kollider des Viertels (Aufgabe 3.1b, Notiz 0035).
//!
//! `city_graybox::colliders` beschreibt Böden, Wände, Decken, Rampen und
//! Möbel in ganzen mm; hier entsteht daraus je (Gebäude, Stockwerk, Schicht)
//! ein statischer Körper mit einem Verbund-Kollider (`city_physics`).
//! Schichten sind das Gebäude (mit Rampen), Decken und Dächer, und die
//! Möbel. Sichtbar werden sie nur als Drahtgitter mit `--kollider` bzw. Taste
//! `G`, und nur für Stockwerke, die der Schnitt zeigt; Decken und Dächer
//! folgen zusätzlich der Taste `C`, Möbel der Taste `M` (Issue #137).
//!
//! Das Gelände gehört nicht zur Graubox. Es bekommt aus den Quadern seines
//! Meshes einen eigenen Körper ([`spawn_ground`]).

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_graybox::{ColliderDesc, ColliderKind, ColliderShape, Furnishing, Graybox};
use city_physics::prelude::*;

use crate::furniture::FurnitureView;
use crate::graybox::{self, Cuboid, ViewCut};
use crate::locks;

/// Was die Ansicht gemeinsam ein- und ausblendet. Die Physik unterscheidet
/// die Schichten nicht, alle Körper sind statisch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Böden, Wände, Füller, Podeste und Rampen.
    Building,
    /// Decken und Dächer (Taste `C`).
    Cover,
    /// Möbel (Taste `M`).
    Furniture,
    /// Kulisse, die im Weg ist (Taste `M`). Eigene Schicht: Das Fadenkreuz sucht zu einem
    /// Treffer auf [`Layer::Furniture`] das Möbel.
    Decor,
}

impl Layer {
    pub const fn of(kind: ColliderKind) -> Self {
        match kind {
            ColliderKind::Cover => Layer::Cover,
            ColliderKind::Furniture => Layer::Furniture,
            ColliderKind::Decor => Layer::Decor,
            ColliderKind::Structure | ColliderKind::Stairs => Layer::Building,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Layer::Building => "gebaeude",
            Layer::Cover => "decken",
            Layer::Furniture => "moebel",
            Layer::Decor => "kulisse",
        }
    }
}

/// Gebäude, Stockwerk und Schicht eines Kollider-Körpers (für den Schnitt).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ColliderLevel {
    pub building: Option<String>,
    pub floor: i8,
    pub layer: Layer,
}

impl ColliderLevel {
    /// Drahtgitter zeigen? Stockwerk nach dem Schnitt, Decken und Dächer nur
    /// mit `C`, Möbel nur mit `M` – wie ihre Meshes.
    pub fn shown(&self, cut: &ViewCut, view: &FurnitureView) -> bool {
        let on = match self.layer {
            Layer::Building => true,
            Layer::Cover => cut.covers,
            Layer::Furniture | Layer::Decor => view.furniture,
        };
        on && cut.shows_level(self.building.is_some(), self.floor)
    }
}

/// Schlüssel eines Körpers: (Gebäude, Stockwerk, Schicht).
pub type BodyKey = (Option<String>, i8, Layer);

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

/// Teile je (Gebäude, Stockwerk, Schicht), in der Reihenfolge der
/// Beschreibung.
pub fn group(descs: &[ColliderDesc]) -> BTreeMap<BodyKey, Vec<&ColliderDesc>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for d in descs {
        out.entry((d.building.clone(), d.floor, Layer::of(d.kind)))
            .or_default()
            .push(d);
    }
    out
}

/// Alles, woran der Spieler stößt: Häuser, Möbel, Gelände und die Flächen für
/// gesperrte Türen (anfangs aus, [`locks`]). Das Spiel und die Lauf-Tests rufen beide
/// nur diese Funktion auf.
pub fn spawn_all(commands: &mut Commands, gb: &Graybox, furn: &Furnishing) {
    spawn_solid(commands, gb, furn);
    locks::spawn(commands, gb);
}

/// Was immer im Weg steht: [`spawn_all`] ohne die Flächen.
pub fn spawn_solid(commands: &mut Commands, gb: &Graybox, furn: &Furnishing) {
    spawn(commands, &city_graybox::colliders(gb, furn));
    spawn_ground(commands, &graybox::ground_boxes(gb));
}

/// Erzeugt die statischen Körper; gibt die Zahl der Körper zurück.
fn spawn(commands: &mut Commands, descs: &[ColliderDesc]) -> usize {
    let groups = group(descs);
    let bodies = groups.len();
    for ((building, floor, layer), parts) in groups {
        let name = format!(
            "kollider {} {} {}",
            building.as_deref().unwrap_or("aussen"),
            floor,
            layer.name()
        );
        commands.spawn((
            Name::new(name),
            ColliderLevel {
                building,
                floor,
                layer,
            },
            ColliderGizmo { shown: true },
            RigidBody::Static,
            static_compound(parts.into_iter().map(part)),
            Transform::IDENTITY,
        ));
    }
    info!("Kollider: {} Teile in {bodies} Körpern", descs.len());
    bodies
}

/// Ein Körper für das Gelände aus den Quadern seines Meshes
/// (`graybox::ground_boxes`). Ohne ihn fiele der Spieler zwischen den Häusern
/// durch die Welt.
fn spawn_ground(commands: &mut Commands, boxes: &[Cuboid]) {
    if boxes.is_empty() {
        return;
    }
    let parts = boxes
        .iter()
        .map(|&[min, max]| static_cuboid(min.into(), max.into()));
    commands.spawn((
        Name::new("kollider gelaende"),
        ColliderLevel {
            building: None,
            floor: 0,
            layer: Layer::Building,
        },
        ColliderGizmo { shown: true },
        RigidBody::Static,
        static_compound(parts),
        Transform::IDENTITY,
    ));
}

/// Drahtgitter nur für Stockwerke, die der Schnitt zeigt; Decken und Dächer
/// folgen `C`, Möbel `M` ([`ColliderLevel::shown`]).
pub fn apply_cut(
    cut: Res<ViewCut>,
    view: Res<FurnitureView>,
    mut bodies: Query<(&ColliderLevel, &mut ColliderGizmo)>,
) {
    if !cut.is_changed() && !view.is_changed() {
        return;
    }
    for (level, mut gizmo) in &mut bodies {
        let shown = level.shown(&cut, &view);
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

    /// `spawn` legt je (Gebäude, Stockwerk, Schicht) einen statischen Körper
    /// an, und der Stockwerk-Schnitt schaltet deren Drahtgitter (Außenzonen
    /// bleiben).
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
        world.insert_resource(FurnitureView {
            furniture: true,
            slots: false,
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

    /// Taste `C` blendet die Drahtgitter von Decken und Dächern aus, Taste
    /// `M` die der Möbel (Issue #137); das Gebäude bleibt.
    #[test]
    fn covers_and_furniture_follow_their_keys() {
        let descs = mini_descs();
        let mut world = World::new();
        spawn(&mut world.commands(), &descs);
        world.flush();
        let layers: BTreeMap<Layer, usize> =
            group(&descs)
                .keys()
                .fold(BTreeMap::new(), |mut m, (_, _, layer)| {
                    *m.entry(*layer).or_default() += 1;
                    m
                });
        assert!(
            layers.len() == 3,
            "alle drei Schichten in `mini`: {layers:?}"
        );

        let mut q = world.query::<(&ColliderLevel, &ColliderGizmo)>();
        for (covers, furniture) in [(false, true), (true, false), (false, false), (true, true)] {
            world.insert_resource(ViewCut {
                floor: None,
                covers,
                levels: vec![-1, 0, 1, 2],
            });
            world.insert_resource(FurnitureView {
                furniture,
                slots: true,
            });
            world.run_system_cached(apply_cut).unwrap();
            for (level, gizmo) in q.iter(&world) {
                let want = match level.layer {
                    Layer::Building => true,
                    Layer::Cover => covers,
                    Layer::Furniture | Layer::Decor => furniture,
                };
                assert_eq!(gizmo.shown, want, "C {covers}, M {furniture}: {level:?}");
            }
        }

        // Nur `M` ändert sich, der Schnitt nicht: Die Möbel gehen trotzdem aus.
        world.resource_mut::<FurnitureView>().furniture = false;
        world.run_system_cached(apply_cut).unwrap();
        for (level, gizmo) in q.iter(&world) {
            let kept = !matches!(level.layer, Layer::Furniture | Layer::Decor);
            assert_eq!(gizmo.shown, kept, "{level:?}");
        }
    }

    /// Alle Kollider aus `mini` landen in genau einem Körper; je
    /// (Gebäude, Stockwerk, Schicht) einer.
    #[test]
    fn mini_colliders_are_grouped_completely() {
        let descs = mini_descs();
        let groups = group(&descs);
        let total: usize = groups.values().map(Vec::len).sum();
        assert_eq!(total, descs.len());
        for ((building, floor, layer), parts) in &groups {
            assert!(parts.iter().all(|d| &d.building == building
                && d.floor == *floor
                && Layer::of(d.kind) == *layer));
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
