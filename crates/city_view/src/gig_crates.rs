//! Die Kisten des Kistenjobs (Issue #170) als Quader: auf der Palette, im Regal und vor der
//! Kamera, wenn der Spieler eine trägt. So sieht er, was fehlt, ohne neue Anzeige.
//!
//! Alles kommt aus dem Bestand der Simulation und ändert sich nur mit ihm. Einen Körper haben
//! die Kisten nicht, der Strahl des Fadenkreuzes trifft Palette und Regal dahinter.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_content::{GIG_CRATE_TAG, GIG_PALLET_TAG, GIG_RACK_TAG, Registry};
use city_core::PlaceId;
use city_graybox::coords::floor_elevation_mm;
use city_graybox::{Placement, Side};
use city_sim::{Items, Location, SimWorld, object_id};

use crate::bridge::{BridgeSet, Content, Sim};
use crate::camera::FlyCam;
use crate::furniture::{Furniture, FurnitureItem, FurnitureView};
use crate::graybox::{Cuboid, ViewCut};
use crate::light::LightMap;
use crate::player::ViewMode;

const COLOR: Color = Color::srgb(0.72, 0.53, 0.32);
/// Breite, Höhe und Tiefe einer Kiste (Meter).
const SIZE: Vec3 = Vec3::new(0.36, 0.28, 0.30);
/// Lücke zwischen zwei Kisten.
const GAP: f32 = 0.03;
/// Unterkante der untersten Reihe im Regal, und wie weit sie vorn herausschaut.
const SHELF: f32 = 0.45;
const SHELF_STEP: f32 = 0.45;
const SHELF_OUT: f32 = 0.12;
/// Mitte der getragenen Kiste vor der Kamera.
const IN_HANDS: Vec3 = Vec3::new(0.0, -0.36, -0.55);

/// Kisten in einem Möbel, zum Zählen: Objekt und Zahl.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct Stack {
    object: String,
    count: u32,
}

/// Die Kiste in seinen Händen, mit dem Licht dieses Raums.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct InHands(Option<PlaceId>);

#[derive(Resource)]
struct CrateMaterial(Handle<StandardMaterial>);

pub struct GigCratesPlugin;

impl Plugin for GigCratesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (stacks, in_hands)
                .after(BridgeSet::Scene)
                .before(crate::furniture::apply_view),
        );
    }
}

/// Startup, nach `furniture::spawn`.
pub fn spawn(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    light: Res<LightMap>,
) {
    let material = materials.add(light.lit(StandardMaterial {
        base_color: COLOR,
        perceptual_roughness: 0.9,
        reflectance: 0.1,
        ..default()
    }));
    commands.insert_resource(CrateMaterial(material));
}

fn has_tag(registry: &Registry, object_type: &str, tag: &str) -> bool {
    let found = registry.objects.get(object_type);
    found.is_some_and(|o| o.tags.iter().any(|t| t == tag))
}

/// Kisten im Bestand eines Objekts.
fn count(sim: &SimWorld, registry: &Registry, district: &str, object: &str) -> u32 {
    let items = sim.world().resource::<Items>();
    let is_crate = |good: &str| {
        let good = registry.goods.get(good);
        good.is_some_and(|g| g.tags.iter().any(|t| t == GIG_CRATE_TAG))
    };
    let held = items.in_object(object_id(district, object));
    held.filter(|(_, item)| is_crate(&item.good))
        .map(|(_, item)| item.qty)
        .sum()
}

/// `n` Kisten auf der Palette, im Raster und geschichtet.
fn on_pallet(p: &Placement, n: u32) -> Vec<Cuboid> {
    let Some(area) = p.footprint else {
        return Vec::new();
    };
    let m = |mm: i32| mm as f32 / 1000.0;
    let (x0, z0) = (m(area.x0), m(area.y0));
    let (w, d) = (m(area.x1) - x0, m(area.y1) - z0);
    let columns = ((w / (SIZE.x + GAP)) as u32).max(1);
    let rows = ((d / (SIZE.z + GAP)) as u32).max(1);
    let floor = m(floor_elevation_mm(p.floor) + p.height_mm);
    let step = Vec2::new(w / columns as f32, d / rows as f32);
    (0..n)
        .map(|i| {
            let (layer, i) = (i / (columns * rows), i % (columns * rows));
            let middle = Vec2::new((i % columns) as f32 + 0.5, (i / columns) as f32 + 0.5) * step;
            let bottom = floor + layer as f32 * (SIZE.y + 0.005);
            cuboid(x0 + middle.x, bottom, z0 + middle.y, SIZE)
        })
        .collect()
}

/// `n` Kisten im Regal: Sie schauen vorn aus dem Quader heraus.
fn in_rack(p: &Placement, front: Side, n: u32) -> Vec<Cuboid> {
    let Some(area) = p.footprint else {
        return Vec::new();
    };
    let m = |mm: i32| mm as f32 / 1000.0;
    let along_x = matches!(front, Side::North | Side::South);
    let (from, to) = if along_x {
        (m(area.x0), m(area.x1))
    } else {
        (m(area.y0), m(area.y1))
    };
    let edge = match front {
        Side::North => m(area.y0) - SHELF_OUT,
        Side::South => m(area.y1) + SHELF_OUT,
        Side::West => m(area.x0) - SHELF_OUT,
        Side::East => m(area.x1) + SHELF_OUT,
    };
    // Vorderkante, die Kiste liegt dahinter.
    let inward = match front {
        Side::North | Side::West => 0.5,
        Side::South | Side::East => -0.5,
    };
    let columns = (((to - from) / (SIZE.x + GAP)) as u32).max(1);
    let step = (to - from) / columns as f32;
    let floor = m(floor_elevation_mm(p.floor));
    (0..n)
        .map(|i| {
            let along = from + step * ((i % columns) as f32 + 0.5);
            let bottom = floor + SHELF + SHELF_STEP * (i / columns) as f32;
            let deep = edge + inward * SIZE.z;
            if along_x {
                cuboid(along, bottom, deep, SIZE)
            } else {
                cuboid(deep, bottom, along, Vec3::new(SIZE.z, SIZE.y, SIZE.x))
            }
        })
        .collect()
}

/// Quader über seiner Unterkante.
fn cuboid(x: f32, bottom: f32, z: f32, size: Vec3) -> Cuboid {
    let half = size / 2.0;
    [
        [x - half.x, bottom, z - half.z],
        [x + half.x, bottom + size.y, z + half.z],
    ]
}

/// Zeichnet die Kisten eines Möbels neu, wenn sich ihre Zahl ändert.
#[allow(clippy::too_many_arguments)]
fn stacks(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    (sim, content): (Res<Sim>, Res<Content>),
    furniture: Res<Furniture>,
    (light, material): (Res<LightMap>, Res<CrateMaterial>),
    (view, cut): (Res<FurnitureView>, Res<ViewCut>),
    shown: Query<(Entity, &Stack)>,
) {
    let registry = &content.registry;
    for p in &furniture.0.placements {
        let is = |tag| has_tag(registry, &p.object_type, tag);
        let rack = is(GIG_RACK_TAG);
        if !rack && !is(GIG_PALLET_TAG) {
            continue;
        }
        let now = count(&sim.0, registry, &content.district, &p.object);
        let old = shown.iter().find(|(_, s)| s.object == p.object);
        if old.map_or(0, |(_, s)| s.count) == now {
            continue;
        }
        if let Some((entity, _)) = old {
            commands.entity(entity).despawn();
        }
        if now == 0 {
            continue;
        }
        let boxes = if rack {
            let mut boxes = furniture.0.boxes.iter();
            let front = boxes.find(|b| b.object == p.object).map(|b| b.front);
            in_rack(p, front.unwrap_or(Side::South), now)
        } else {
            on_pallet(p, now)
        };
        let item = FurnitureItem {
            building: p.building.clone(),
            floor: p.floor,
            marker: false,
        };
        let mesh = light.cuboids_mesh(boxes.into_iter().map(|b| (b, Some(p.place))));
        commands.spawn((
            Name::new(format!("kisten {}", p.object)),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material.0.clone()),
            view.visibility(&cut, &item),
            item,
            Stack {
                object: p.object.clone(),
                count: now,
            },
        ));
    }
}

/// Hängt die getragene Kiste vor die Kamera, nur zu Fuß.
fn in_hands(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    (sim, mode): (Res<Sim>, Res<ViewMode>),
    (light, material): (Res<LightMap>, Res<CrateMaterial>),
    cam: Single<Entity, With<FlyCam>>,
    shown: Query<(Entity, &InHands)>,
) {
    let carries = *mode == ViewMode::FirstPerson && sim.0.player_carries_crate();
    let now = carries.then(|| InHands(place(&sim.0)));
    let old = shown.iter().next();
    if old.map(|(_, held)| *held) == now {
        return;
    }
    if let Some((entity, _)) = old {
        commands.entity(entity).despawn();
    }
    let Some(held) = now else {
        return;
    };
    let shape = cuboid(0.0, -SIZE.y / 2.0, 0.0, SIZE);
    let mesh = light.cuboids_mesh([(shape, held.0)]);
    commands.spawn((
        Name::new("kiste in der hand"),
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(material.0.clone()),
        Transform::from_translation(IN_HANDS),
        // Einen Schatten ohne Träger sähe er vor sich herlaufen.
        NotShadowCaster,
        held,
        ChildOf(*cam),
    ));
}

/// Raum des Spielers.
fn place(sim: &SimWorld) -> Option<PlaceId> {
    let index = sim.world().resource::<city_sim::scheduler::AgentIndex>();
    let &entity = index.0.get(&sim.player()?)?;
    sim.world().get::<Location>(entity).map(|l| l.place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::ScenarioDef;

    /// Alle Kisten passen auf die Palette und vor das Regal, keine zwei stecken ineinander.
    #[test]
    fn kisten_ueberlappen_nicht() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut registry = Registry::load_dir(dir).unwrap();
        let scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.apply(&mut registry).unwrap();
        let (_, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
        let of = |key: &str| {
            let placement = furn.placements.iter().find(|p| p.object == key).unwrap();
            let shape = furn.boxes.iter().find(|b| b.object == key).unwrap();
            (placement, shape)
        };
        let n = registry.balance.gigs.crates;
        let (pallet, slab) = of("kiosk_pallet");
        let (rack, body) = of("kiosk_rack");
        let on_pallet = on_pallet(pallet, n);
        let in_rack = in_rack(rack, body.front, n);
        for (boxes, shape) in [(&on_pallet, slab), (&in_rack, body)] {
            assert_eq!(boxes.len(), n as usize);
            for (i, a) in boxes.iter().enumerate() {
                for b in &boxes[..i] {
                    let apart = (0..3).any(|k| a[1][k] <= b[0][k] || b[1][k] <= a[0][k]);
                    assert!(apart, "{a:?} in {b:?}");
                }
                // Etwas davon ist außerhalb des Möbels, also zu sehen.
                let vec = |p: city_core::Vec3| [p.x, p.y, p.z];
                let (min, max) = (vec(shape.min()), vec(shape.max()));
                let inside = (0..3).all(|k| a[0][k] >= min[k] && a[1][k] <= max[k]);
                assert!(!inside, "{a:?}");
            }
        }
        for a in &on_pallet {
            assert!(a[0][0] >= slab.min().x && a[1][0] <= slab.max().x);
            assert!(a[0][2] >= slab.min().z && a[1][2] <= slab.max().z);
            assert!(a[0][1] >= slab.max().y - 1e-4);
        }
    }
}
