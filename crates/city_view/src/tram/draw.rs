//! Wagen, Türen und Schienen.
//!
//! Der Wagen ist das Modell aus dem Katalog, ein Mesh je Oberfläche, und bewegt sich nur über
//! die Lage seiner Wurzel. Ohne GLB ist er ein Kasten. Die Schienen sind ein Mesh.

use bevy::{camera::visibility::RenderLayers, light::NotShadowCaster, prelude::*};
use city_graybox::lit::Facing;
use city_materials::Shared;

use super::line::DWELL;
use super::riders::{DOORS_AFTER, DOORS_SLIDE};
use super::{HALF_LENGTH, HALF_WIDTH, OnStreet, Track};
use crate::graybox::{Cuboid, GROUND_TOP_MM, Occluders, SHADOW_LAYER};
use crate::light::LightMap;
use crate::models::{Model, ModelSet, Paints, Surface, TRAM_INSIDE, shadow_material};
use crate::wear::{DECOR_ROW, owner};

/// Mitte einer Schiene neben der Gleismitte, halbe Breite und Höhe über der Fahrbahn.
const RAIL: [f32; 3] = [0.72, 0.035, 0.012];
/// So weit reichen sie über die Straße hinaus, bis an den Rand des Geländes.
const BEYOND: f32 = 12.0;
/// Öffnung einer Tür am Modell: halbe Breite, Unter- und Oberkante, Abstand von der Wagenmitte.
const DOORWAY: [f32; 4] = [0.53, 0.54, 2.58, 1.118];

/// Wagenkasten ohne Spiegel und Dachaufbau, um die Wagenmitte.
const BODY: Cuboid = [
    [-HALF_LENGTH, 0.35, -HALF_WIDTH + 0.12],
    [HALF_LENGTH, 3.16, HALF_WIDTH - 0.12],
];

/// Der Wagen.
#[derive(Component)]
pub struct Car;

/// Blick in den Wagen an einer Tür; so breit, wie sie gerade offen steht.
#[derive(Component)]
pub struct Doorway;

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    track: Option<Res<Track>>,
    models: Option<Res<ModelSet>>,
    light: Option<Res<LightMap>>,
    content: Res<crate::bridge::Content>,
) {
    let (Some(track), Some(light)) = (track, light) else {
        return;
    };
    let line = &track.0;
    let plain = |color, roughness| StandardMaterial {
        base_color: color,
        perceptual_roughness: roughness,
        ..default()
    };
    let outside = |boxes: Vec<Cuboid>| light.cuboids_mesh(boxes.into_iter().map(|b| (b, None)));

    let streets = content.layout.places().filter(|p| {
        p.building.is_none() && p.floor == 0 && p.rect.min_z < line.z && p.rect.max_z > line.z
    });
    let ends = streets.fold([f32::MAX, f32::MIN], |[a, b], p| {
        [a.min(p.rect.min_x), b.max(p.rect.max_x)]
    });
    let ground = GROUND_TOP_MM as f32 / 1_000.0;
    let pieces = [
        ([ends[0] - BEYOND, ends[0]], ground),
        (ends, 0.0),
        ([ends[1], ends[1] + BEYOND], ground),
    ];
    let [off, half, height] = RAIL;
    let rails = pieces.iter().flat_map(|&([x0, x1], y)| {
        [-off, off].map(|side| {
            let z = line.z + side;
            [[x0, y - 0.02, z - half], [x1, y + height, z + half]]
        })
    });
    commands.spawn((
        Name::new("schienen"),
        Mesh3d(meshes.add(outside(rails.collect()))),
        MeshMaterial3d(materials.add(light.lit(plain(Color::srgb(0.47, 0.46, 0.45), 0.45)))),
        Shared("steel".into()),
        NotShadowCaster,
    ));

    let root = commands
        .spawn((
            Name::new("tram"),
            Car,
            Transform::from_xyz(line.halt, 0.0, line.z),
            Visibility::Hidden,
        ))
        .id();
    let mut paints = Paints::default();
    let (mut triangles, mut shadows, mut parts) = (0, 0, 0);
    let mut build = |root: Entity, model: &Model, commands: &mut Commands| {
        let lamp = |surface: &Surface| models.as_ref()?.tram_lamp(surface);
        for (surface, name, mesh) in
            model.surface_meshes(owner(DECOR_ROW, 0), |s, facing| match lamp(s) {
                Some(lamp) => light.lamp_uv(lamp, None, facing),
                None => light.uv(None, facing),
            })
        {
            let material = match lamp(&surface) {
                Some(lamp) => materials.add(light.lamp_material(lamp)),
                None => paints.of(&surface, &mut materials, &light),
            };
            triangles += mesh.indices().map_or(0, |i| i.len() / 3);
            parts += 1;
            commands.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                name,
                NotShadowCaster,
                ChildOf(root),
            ));
        }
        let shadow = model.shadow_mesh();
        shadows += shadow.indices().map_or(0, |i| i.len() / 3);
        commands.spawn((
            Mesh3d(meshes.add(shadow)),
            MeshMaterial3d(materials.add(shadow_material())),
            RenderLayers::layer(SHADOW_LAYER),
            ChildOf(root),
        ));
    };
    if let Some(model) = models.as_ref().and_then(|m| m.gate()) {
        for (x, rot) in line.gates.into_iter().zip([90, 270]) {
            let at = Transform::from_xyz(x, ground, line.z);
            let gate = commands.spawn((Name::new("durchfahrt"), at, Visibility::Inherited));
            build(gate.id(), &model.turned(rot), &mut commands);
        }
    }
    if let Some(model) = models.as_ref().and_then(|m| m.tram()) {
        // Gespiegelt liegen die Türen in Fahrtrichtung rechts, auf der Seite der Haltestelle.
        build(root, &model.mirrored().turned(270), &mut commands);
    } else {
        commands.spawn((
            Mesh3d(meshes.add(outside(vec![BODY]))),
            MeshMaterial3d(materials.add(light.lit(plain(Color::srgb(0.76, 0.56, 0.18), 0.6)))),
            Shared::default(),
            ChildOf(root),
        ));
    }
    let [wide, low, high, side] = DOORWAY;
    // Ohne Modell leuchtet er nicht.
    let lamp = models.as_ref().and_then(|m| m.tram_lamp(&TRAM_INSIDE));
    let mut doorway = crate::graybox::sides_mesh([(
        [[-wide, low, side - 0.01], [wide, high, side]],
        Facing::ALL.map(|f| f == Facing::South),
    )]);
    let (uv, inside) = match lamp {
        Some(lamp) => (
            light.lamp_uv(lamp, None, Facing::South),
            light.lamp_material(lamp),
        ),
        None => (
            light.uv(None, Facing::South),
            light.lit(plain(Color::srgb(0.24, 0.22, 0.19), 0.9)),
        ),
    };
    doorway.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![uv; 4]);
    let (doorway, inside) = (meshes.add(doorway), materials.add(inside));
    for &x in &line.doors {
        commands.spawn((
            Doorway,
            Mesh3d(doorway.clone()),
            MeshMaterial3d(inside.clone()),
            NotShadowCaster,
            Transform::from_xyz(x, 0.0, 0.0),
            Visibility::Hidden,
            ChildOf(root),
        ));
    }
    info!(
        "Tram mit beiden Durchfahrten: {triangles} Dreiecke in {parts} Meshes, {shadows} für die \
         Schatten"
    );
}

/// Wie weit die Türen `since` Ticks nach dem Anhalten offen sind, von 0 bis 1.
pub fn doors_open(since: f64) -> f32 {
    let opening = (since - DOORS_AFTER) / DOORS_SLIDE;
    let closing = (DWELL - DOORS_AFTER - since) / DOORS_SLIDE;
    opening.min(closing).clamp(0.0, 1.0) as f32
}

/// Lage und Sichtbarkeit des Wagens und der Türen.
type Placed = (&'static mut Transform, &'static mut Visibility);

/// Stellt den Wagen an seinen Platz. Er verdeckt auch Namensschilder.
pub fn drive(
    street: Res<OnStreet>,
    mut occluders: Option<ResMut<Occluders>>,
    mut cars: Query<Placed, (With<Car>, Without<Doorway>)>,
    mut doorways: Query<Placed, With<Doorway>>,
) {
    if !street.is_changed() {
        return;
    }
    for (mut at, mut shown) in &mut cars {
        shown.set_if_neq(match street.car {
            Some(_) => Visibility::Inherited,
            None => Visibility::Hidden,
        });
        if let Some((x, _)) = street.car {
            at.translation.x = x;
        }
    }
    if let Some(occluders) = &mut occluders {
        occluders.tram = street.car.map(|(x, _)| {
            let [min, max] = BODY.map(Vec3::from);
            let at = Vec3::new(x, 0.0, street.z);
            (min + at, max + at)
        });
    }
    let open = street.car.map_or(0.0, |(_, since)| doors_open(since));
    for (mut at, mut shown) in &mut doorways {
        shown.set_if_neq(match open > 0.0 {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
        at.scale.x = open.max(0.01);
    }
}
