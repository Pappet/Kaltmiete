//! Die Kisten des Kistenjobs (Issue #170) als Kartons: auf der Palette, im Regal und vor der
//! Kamera, wenn der Spieler eine trägt. So sieht er, was fehlt, ohne neue Anzeige. Ohne das
//! GLB sind sie Quader.
//!
//! Alles kommt aus dem Bestand der Simulation und ändert sich nur mit ihm. Einen Körper haben
//! die Kisten nicht; das Fadenkreuz kennt sie über [`Stack`] und meldet das Möbel, in dem sie
//! stehen (Notiz 0066).

use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_content::{GIG_CRATE_TAG, GIG_PALLET_TAG, GIG_RACK_TAG, Registry};
use city_core::PlaceId;
use city_graybox::Placement;
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_materials::Shared;
use city_sim::{Items, Location, SimWorld, object_id};

use crate::bridge::{BridgeSet, Content, Sim, ticked};
use crate::camera::FlyCam;
use crate::furniture::{Furniture, FurnitureItem, FurnitureView};
use crate::graybox::{Cuboid, SHADOW_LAYER, ViewCut};
use crate::light::LightMap;
use crate::models::{Model, ModelSet, Paints, Surface, shadow_material, turn};
use crate::player::ViewMode;

const COLOR: Color = Color::srgb(0.72, 0.53, 0.32);
/// Größe des Kartons im Modell (Meter) und wie viel kleiner er hier ist: Sechs passen so auf
/// die Palette, zwei nebeneinander ins Regal.
pub const CARTON: Vec3 = Vec3::new(0.54, 0.38, 0.36);
pub const SCALE: f32 = 0.68;
/// Breite, Höhe und Tiefe einer Kiste (Meter).
const SIZE: Vec3 = Vec3::new(CARTON.x * SCALE, CARTON.y * SCALE, CARTON.z * SCALE);
/// Lücke zwischen zwei Kisten.
const GAP: f32 = 0.03;
/// Oberkante der drei mittleren Böden des Regals (`shelving_rack.sculta`).
const SHELVES: [f32; 3] = [0.519, 0.939, 1.359];
/// So weit hinter der Vorderkante stehen sie im Modell. Den Kasten ohne Modell überragen sie
/// nach vorn, sonst sähe man sie nicht.
const SHELF_INSET: f32 = 0.05;
const SHELF_OUT: f32 = 0.12;
/// Mitte der getragenen Kiste vor der Kamera.
const IN_HANDS: Vec3 = Vec3::new(0.0, -0.36, -0.55);

/// Kisten in einem Möbel: Objekt und Hüllquader.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Stack {
    pub object: String,
    pub boxes: Vec<Cuboid>,
}

/// Die Kiste in seinen Händen, mit dem Licht dieses Raums.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct InHands(Option<PlaceId>);

/// Womit eine Kiste gezeichnet wird.
#[derive(Resource)]
struct CrateLook {
    /// Für den Quader, ohne Modell.
    plain: Handle<StandardMaterial>,
    shadow: Handle<StandardMaterial>,
    paints: Paints,
}

pub struct GigCratesPlugin;

impl Plugin for GigCratesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (stacks.run_if(ticked), in_hands)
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
    commands.insert_resource(CrateLook {
        plain: material,
        shadow: materials.add(shadow_material()),
        paints: Paints::default(),
    });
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

/// Mitte der Grundfläche auf dem Boden, Breite und Tiefe (Meter), vor der Drehung.
fn area(p: &Placement) -> Option<(Vec3, f32, f32)> {
    let area = p.footprint?;
    let m = |a: i32, b: i32| mm_to_meters(b - a);
    let (w, d) = (m(area.x0, area.x1), m(area.y0, area.y1));
    let middle = |a: i32, b: i32| (mm_to_meters(a) + mm_to_meters(b)) / 2.0;
    let center = Vec3::new(
        middle(area.x0, area.x1),
        mm_to_meters(floor_elevation_mm(p.floor)),
        middle(area.y0, area.y1),
    );
    let (w, d) = if p.pose.rot.is_multiple_of(180) {
        (w, d)
    } else {
        (d, w)
    };
    Some((center, w, d))
}

/// `n` Kisten auf der Palette, im Raster und geschichtet: Mitte ihrer Unterseite.
fn on_pallet(p: &Placement, n: u32) -> Vec<Vec3> {
    let Some((center, w, d)) = area(p) else {
        return Vec::new();
    };
    let columns = ((w / (SIZE.x + GAP)) as u32).max(1);
    let rows = ((d / (SIZE.z + GAP)) as u32).max(1);
    let step = Vec2::new(w / columns as f32, d / rows as f32);
    let top = mm_to_meters(p.height_mm);
    (0..n)
        .map(|i| {
            let (layer, i) = (i / (columns * rows), i % (columns * rows));
            let x = ((i % columns) as f32 + 0.5) * step.x - w / 2.0;
            let z = ((i / columns) as f32 + 0.5) * step.y - d / 2.0;
            let y = top + layer as f32 * (SIZE.y + 0.005);
            center + turn(p.pose.rot, Vec3::new(x, y, z))
        })
        .collect()
}

/// `n` Kisten im Regal, von unten nach oben. `open`: Es ist das Modell, sie stehen darin.
fn in_rack(p: &Placement, open: bool, n: u32) -> Vec<Vec3> {
    let Some((center, w, d)) = area(p) else {
        return Vec::new();
    };
    let columns = ((w / (SIZE.x + GAP)) as u32).max(1);
    let step = w / columns as f32;
    let front = d / 2.0 + if open { -SHELF_INSET } else { SHELF_OUT };
    (0..n)
        .map(|i| {
            let x = ((i % columns) as f32 + 0.5) * step - w / 2.0;
            // Mehr, als Böden da sind, gibt es nicht (`balance.ron`, `gigs.crates`).
            let shelf = ((i / columns) as usize).min(SHELVES.len() - 1);
            center
                + turn(
                    p.pose.rot,
                    Vec3::new(x, SHELVES[shelf], front - SIZE.z / 2.0),
                )
        })
        .collect()
}

/// Hüllquader einer Kiste, die mit der Mitte ihrer Unterseite bei `at` steht.
fn hull(at: Vec3, rot: u16) -> Cuboid {
    let half = turn(rot, SIZE / 2.0).abs();
    [
        [at.x - half.x, at.y, at.z - half.z],
        [at.x + half.x, at.y + SIZE.y, at.z + half.z],
    ]
}

/// Der Quader ohne Modell altert wie das Modell.
fn cardboard() -> Shared {
    Shared("cardboard".into())
}

/// Ein Mesh je Material des Kartons, für Kisten bei `at` im Licht von `place`.
fn cartons(
    model: &Model,
    light: &LightMap,
    (at, rot): (&[Vec3], u16),
    place: Option<PlaceId>,
) -> Vec<(Surface, Shared, Mesh)> {
    model.copies(rot, at, |facing| light.uv(place, facing))
}

/// Zeichnet die Kisten eines Möbels neu, wenn sich ihre Zahl ändert.
#[allow(clippy::too_many_arguments)]
fn stacks(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (sim, content): (Res<Sim>, Res<Content>),
    furniture: Res<Furniture>,
    (light, mut look, models): (Res<LightMap>, ResMut<CrateLook>, Option<Res<ModelSet>>),
    (view, cut): (Res<FurnitureView>, Res<ViewCut>),
    shown: Query<(Entity, &Stack)>,
) {
    let registry = &content.registry;
    let models = models.as_deref();
    for p in &furniture.0.placements {
        let is = |tag| has_tag(registry, &p.object_type, tag);
        let rack = is(GIG_RACK_TAG);
        if !rack && !is(GIG_PALLET_TAG) {
            continue;
        }
        let now = count(&sim.0, registry, &content.district, &p.object);
        let old = shown.iter().find(|(_, s)| s.object == p.object);
        if old.map_or(0, |(_, s)| s.boxes.len()) == now as usize {
            continue;
        }
        if let Some((entity, _)) = old {
            commands.entity(entity).despawn();
        }
        if now == 0 {
            continue;
        }
        let at = if rack {
            in_rack(p, models.is_some_and(|m| m.has(&p.object_type)), now)
        } else {
            on_pallet(p, now)
        };
        let item = FurnitureItem {
            building: p.building.clone(),
            floor: p.floor,
            marker: false,
        };
        let boxes: Vec<Cuboid> = at.iter().map(|&at| hull(at, p.pose.rot)).collect();
        let quaders = light.cuboids_mesh(boxes.iter().map(|&b| (b, Some(p.place))));
        let mut stack = commands.spawn((
            Name::new(format!("kisten {}", p.object)),
            Transform::default(),
            Mesh3d(meshes.add(quaders)),
            view.visibility(&cut, &item),
            item,
            Stack {
                object: p.object.clone(),
                boxes,
            },
        ));
        let Some(model) = models.and_then(ModelSet::carton) else {
            stack.insert((MeshMaterial3d(look.plain.clone()), cardboard()));
            continue;
        };
        // Dann werfen die Quader nur den Schatten, wie bei den Möbeln.
        let shadow = MeshMaterial3d(look.shadow.clone());
        stack.insert((shadow, RenderLayers::layer(SHADOW_LAYER)));
        let parts = cartons(model, &light, (&at, p.pose.rot), Some(p.place));
        stack.with_children(|stack| {
            for (surface, name, mesh) in parts {
                stack.spawn((
                    Name::new("karton"),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(look.paints.of(&surface, &mut materials, &light)),
                    name,
                    NotShadowCaster,
                ));
            }
        });
    }
}

/// Hängt die getragene Kiste vor die Kamera, nur zu Fuß.
#[allow(clippy::too_many_arguments)]
fn in_hands(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (sim, mode): (Res<Sim>, Res<ViewMode>),
    (light, mut look, models): (Res<LightMap>, ResMut<CrateLook>, Option<Res<ModelSet>>),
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
    let at = Vec3::NEG_Y * (SIZE.y / 2.0);
    let parts: Vec<(Handle<StandardMaterial>, Shared, Mesh)> =
        match models.as_deref().map(ModelSet::carton) {
            Some(Some(model)) => cartons(model, &light, (&[at], 0), held.0)
                .into_iter()
                .map(|(surface, name, mesh)| {
                    (look.paints.of(&surface, &mut materials, &light), name, mesh)
                })
                .collect(),
            _ => {
                let mesh = light.cuboids_mesh([(hull(at, 0), held.0)]);
                vec![(look.plain.clone(), cardboard(), mesh)]
            }
        };
    commands
        .spawn((
            Name::new("kiste in der hand"),
            Transform::from_translation(IN_HANDS),
            Visibility::Inherited,
            held,
            ChildOf(*cam),
        ))
        .with_children(|hands| {
            for (material, name, mesh) in parts {
                hands.spawn((
                    Name::new("karton"),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(material),
                    name,
                    // Einen Schatten ohne Träger sähe er vor sich herlaufen.
                    NotShadowCaster,
                ));
            }
        });
}

/// Raum des Spielers.
pub fn place(sim: &SimWorld) -> Option<PlaceId> {
    let index = sim.world().resource::<city_sim::scheduler::AgentIndex>();
    let &entity = index.0.get(&sim.player()?)?;
    sim.world().get::<Location>(entity).map(|l| l.place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::ScenarioDef;

    /// Alle Kisten passen auf die Palette und ins Regal, keine zwei stecken ineinander. Im
    /// Modell stehen sie auf den Böden, vom Kasten ohne Modell sieht man sie.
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
            let vec = |p: city_core::Vec3| [p.x, p.y, p.z];
            (placement, [vec(shape.min()), vec(shape.max())])
        };
        let n = registry.balance.gigs.crates;
        let (pallet, slab) = of("kiosk_pallet");
        let (rack, body) = of("kiosk_rack");
        let hulls = |at: Vec<Vec3>, p: &Placement| -> Vec<Cuboid> {
            at.into_iter().map(|at| hull(at, p.pose.rot)).collect()
        };
        let on_pallet = hulls(on_pallet(pallet, n), pallet);
        let in_front = hulls(in_rack(rack, false, n), rack);
        let inside = hulls(in_rack(rack, true, n), rack);
        for boxes in [&on_pallet, &in_front, &inside] {
            assert_eq!(boxes.len(), n as usize);
            for (i, a) in boxes.iter().enumerate() {
                for b in &boxes[..i] {
                    let apart = (0..3).any(|k| a[1][k] <= b[0][k] || b[1][k] <= a[0][k]);
                    assert!(apart, "{a:?} in {b:?}");
                }
            }
        }
        let within = |a: &Cuboid, [min, max]: Cuboid, k: usize, by: f32| {
            a[0][k] >= min[k] + by && a[1][k] <= max[k] - by
        };
        for a in &on_pallet {
            assert!(within(a, slab, 0, 0.0) && within(a, slab, 2, 0.0), "{a:?}");
            assert!(a[0][1] >= slab[1][1] - 1e-4);
        }
        for a in &in_front {
            assert!(!within(a, body, 2, 0.0), "nicht zu sehen: {a:?}");
        }
        for a in &inside {
            // Zwischen den Pfosten, hinten frei, und unter dem nächsten Boden.
            assert!(
                within(a, body, 0, 0.04) && within(a, body, 2, 0.02),
                "{a:?}"
            );
            let shelf = SHELVES.iter().find(|&&y| (a[0][1] - y).abs() < 1e-3);
            assert!(shelf.is_some(), "schwebt: {a:?}");
            const { assert!(SIZE.y < SHELVES[1] - SHELVES[0] - 0.05) };
        }
    }
}
