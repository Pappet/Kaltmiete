use super::*;
use crate::camera::CamPoint;
use crate::graybox;
use crate::light::tests::{DARK, Pixels, Studio, View, mini, rooms};
use bevy::light::NotShadowCaster;
use city_graybox::lit::Facing;

const RED: [f32; 3] = [0.7, 0.02, 0.02];
const WHITE: [f32; 3] = [1.0; 3];
const BLACK: [f32; 3] = [0.01; 3];
const ROUGHNESS: f32 = 0.55;

/// Zwei Räume mit verschiedenem Licht, die übrigen sind schwarz.
fn two_rooms() -> (Assets<Image>, LightMap, [Option<PlaceId>; 2]) {
    let (_, spaces) = mini();
    let mut images = Assets::default();
    let map = LightMap::new(&mut images, rooms(&spaces));
    let places: Vec<PlaceId> = rooms(&spaces).collect();
    let [warm, cold] = [Some(places[3]), Some(places[40])];
    map.paint(&mut images, |place, facing| {
        room_light(place == warm, place == cold, facing)
    });
    (images, map, [warm, cold])
}

fn room_light(warm: bool, cold: bool, facing: Facing) -> LinearRgba {
    let shade = if facing == Facing::Up { 1.0 } else { 0.6 };
    let color = match (warm, cold) {
        (true, _) => LinearRgba::rgb(0.9, 0.6, 0.3),
        (_, true) => LinearRgba::rgb(0.03, 0.04, 0.06),
        _ => LinearRgba::BLACK,
    };
    color * shade
}

/// Was die Grafikkarte an einer Ecke aus der Textur liest, mal `emissive`.
pub(crate) fn glow(images: &Assets<Image>, material: &StandardMaterial, uv: [f32; 2]) -> Vec3 {
    let image = images.get(material.emissive_texture.as_ref().unwrap());
    let image = image.unwrap();
    let uv = material.uv_transform.transform_point2(Vec2::from(uv));
    let at = (uv * image.size_f32()).floor().as_uvec2();
    let texel = image.get_color_at(at.x, at.y).unwrap().to_linear();
    texel.to_vec3() * material.emissive.to_vec3()
}

/// Jede Farbe leuchtet in jedem Raum und in jeder Höhe wie eine Kapsel dieser Farbe.
#[test]
fn farbe_leuchtet_wie_die_kapsel() {
    let (mut images, map, places) = two_rooms();
    let mut light = FigureLight::new(&mut images, 5);
    let palette = [RED, WHITE, BLACK];
    let colors = Reflections::new(&palette, ROUGHNESS);
    let mut seen = Vec::new();
    for place in places {
        let column = light.claim().unwrap();
        assert!(light.show(&mut images, (&map, place), column, &colors));
        let figure = light.material(column, ROUGHNESS, false);
        for (i, color) in palette.iter().enumerate() {
            let capsule = map.lit(StandardMaterial {
                base_color: LinearRgba::from_f32_array_no_alpha(*color).into(),
                perceptual_roughness: ROUGHNESS,
                ..default()
            });
            for height in [-0.1, 0.0, 0.03, 0.31, 0.5, 0.77, 1.0, 1.2] {
                let want = glow(&images, &capsule, map.body_uv(place, height));
                let got = glow(&images, &figure, FigureLight::uv(i, height));
                // Kommazahlen mit 16 Bit sind auf gut 1 Promille genau.
                let off = ((got - want) / want).abs().max_element();
                assert!(off < 2e-3, "{color:?} bei {height}: {got} statt {want}");
                seen.push(got);
            }
        }
    }
    // Rot und Weiß im selben Raum sind verschieden, ebenso Weiß in zwei Räumen.
    let [red, white, other] = [7, 15, 24 + 15].map(|i| seen[i]);
    assert!(
        white.x > 1.2 * red.x && white.y > 5.0 * red.y,
        "{red} {white}"
    );
    assert!(white.x > 10.0 * other.x, "{white} {other}");
}

/// Ein Raumwechsel malt nur die eigene Spalte, und nur bei anderem Licht.
#[test]
fn malt_nur_die_eigene_spalte() {
    let (mut images, map, [warm, cold]) = two_rooms();
    let mut light = FigureLight::new(&mut images, 3);
    let colors = Reflections::new(&[WHITE, RED], ROUGHNESS);
    let all: Vec<usize> = (0..3).map(|_| light.claim().unwrap()).collect();
    assert_eq!(all, [0, 1, 2]);
    assert_eq!(light.claim(), None);
    // Ohne Licht bleibt es schwarz.
    assert!(light.show(&mut images, (&map, None), 0, &colors));
    let id = light.image.clone();
    let column = |images: &Assets<Image>, x: u32| -> Vec<Vec3> {
        let image = images.get(&id).unwrap();
        let texel = |y| image.get_color_at(x, y).unwrap().to_linear().to_vec3();
        (0..ROWS).map(texel).collect()
    };
    for x in 0..3 {
        assert!(column(&images, x).iter().all(|c| *c == Vec3::ZERO));
    }
    assert!(light.show(&mut images, (&map, warm), 1, &colors));
    assert!(!light.show(&mut images, (&map, warm), 1, &colors));
    let before = column(&images, 1);
    // Zwei Farben, zwei Blöcke.
    let used = before.iter().filter(|c| **c != Vec3::ZERO).count();
    assert_eq!(used, 2 * BODY_ROWS as usize);
    for x in [0, 2] {
        assert!(column(&images, x).iter().all(|c| *c == Vec3::ZERO));
    }
    assert!(light.show(&mut images, (&map, cold), 1, &colors));
    assert_ne!(column(&images, 1), before);
    // Wer die Spalte danach bekommt, malt sie auch bei gleichem Licht neu.
    light.release(1);
    assert_eq!(light.claim(), Some(1));
    let other = Reflections::new(&[RED], ROUGHNESS);
    assert!(light.show(&mut images, (&map, cold), 1, &other));
}

/// Im Arbeitslicht ist die [`LightMap`] schwarz und Bevys Umgebungslicht an. Bliebe hier
/// etwas stehen, zählte es doppelt.
#[test]
fn arbeitslicht_loescht_die_spalte() {
    let (mut images, map, [warm, _]) = two_rooms();
    let mut light = FigureLight::new(&mut images, 1);
    let colors = Reflections::new(&[WHITE], ROUGHNESS);
    let column = light.claim().unwrap();
    assert!(light.show(&mut images, (&map, warm), column, &colors));
    map.paint(&mut images, |_, _| LinearRgba::BLACK);
    assert!(light.show(&mut images, (&map, warm), column, &colors));
    let material = light.material(column, ROUGHNESS, false);
    assert_eq!(
        glow(&images, &material, FigureLight::uv(0, 1.0)),
        Vec3::ZERO
    );
}

/// Gezeichnet: Vier Körper als Kapseln im Licht der [`LightMap`] und dieselben als ein
/// Mesh mit Vertexfarben und eigener Textur. Jeder Punkt ist gleich hell, im Schatten wie
/// in der Sonne, mit und ohne geteilte Bindungen.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn figur_ist_so_hell_wie_die_kapsel() {
    let (_, spaces) = mini();
    let places: Vec<PlaceId> = rooms(&spaces).collect();
    let [warm, cold] = [Some(places[3]), Some(places[40])];
    // Je Körper der Raum und die Farbe der unteren und der oberen Hälfte.
    let bodies = [
        (warm, [RED, WHITE]),
        (warm, [BLACK, RED]),
        (cold, [RED, WHITE]),
        (cold, [WHITE, BLACK]),
    ];
    let palette = [WHITE, BLACK, RED];
    for bindless in [true, false] {
        for (sun, double_sided) in [(0.0, false), (8_000.0, true)] {
            let shoot = |figures: bool| -> Pixels {
                let mut studio = Studio::new(true, bindless, DARK);
                studio.paint(|p, facing| room_light(p == warm, p == cold, facing));
                studio.look(&View {
                    name: "",
                    cam: CamPoint::looking(Vec3::new(5.0, 21.0, 5.0), Vec3::new(5.0, 20.0, 0.0)),
                    floor: None,
                    covers: true,
                });
                let map = studio.map.clone().unwrap();
                let world = studio.app.world_mut();
                world.spawn((
                    DirectionalLight {
                        illuminance: sun,
                        ..default()
                    },
                    Transform::from_xyz(2.0, 3.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
                ));
                let mut light = {
                    let mut images = world.resource_mut::<Assets<Image>>();
                    FigureLight::new(&mut images, 7)
                };
                for (i, (place, halves)) in bodies.into_iter().enumerate() {
                    let boxes = [-0.9, 0.0].map(|y| [[-0.3, y, -0.2], [0.3, y + 0.9, 0.2]]);
                    let at = Transform::from_xyz(2.6 + 1.6 * i as f32, 20.0, 0.0)
                        .with_rotation(Quat::from_rotation_y(0.5));
                    let mut spawn = |mesh: Mesh, material: StandardMaterial| {
                        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
                        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
                        let material = materials.add(material);
                        let looks = (Mesh3d(mesh), MeshMaterial3d(material), NotShadowCaster);
                        world.spawn((looks, at));
                    };
                    let quads = boxes.map(|b| graybox::cuboids_mesh(&[b]));
                    if !figures {
                        for (mesh, color) in quads.into_iter().zip(halves) {
                            let double = light.material(0, ROUGHNESS, double_sided);
                            let material = map.lit(StandardMaterial {
                                base_color: LinearRgba::from_f32_array_no_alpha(color).into(),
                                perceptual_roughness: ROUGHNESS,
                                double_sided,
                                cull_mode: double.cull_mode,
                                ..default()
                            });
                            spawn(map.body_mesh(mesh, [-0.9, 0.9], place), material);
                        }
                        continue;
                    }
                    let (mut colors, mut uvs) = (Vec::new(), Vec::new());
                    for (mesh, color) in quads.iter().zip(halves) {
                        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
                        let block = palette.iter().position(|c| *c == color).unwrap();
                        for p in points.as_float3().unwrap() {
                            let [r, g, b] = color;
                            colors.push([r, g, b, 1.0]);
                            uvs.push(FigureLight::uv(block, (p[1] + 0.9) / 1.8));
                        }
                    }
                    let mesh = graybox::cuboids_mesh(&boxes)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
                    // Eine Spalte bleibt frei, damit niemand zufällig in Spalte 0 richtig liegt.
                    let column = [1, 2, 4, 6][i];
                    light.columns[column] = Some(None);
                    spawn(mesh, light.material(column, ROUGHNESS, double_sided));
                    let mut images = world.resource_mut::<Assets<Image>>();
                    let colors = Reflections::new(&palette, ROUGHNESS);
                    assert!(light.show(&mut images, (&map, place), column, &colors));
                }
                let what = if figures { "figur" } else { "kapsel" };
                studio.shoot(&format!("licht_{what}_{bindless}_{sun}"))
            };
            let (capsule, figure) = (shoot(false), shoot(true));
            let off = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).map(|i| a[i].abs_diff(b[i])).max();
            let off: Vec<u8> = capsule.iter().zip(&figure).filter_map(off).collect();
            let sky = capsule[0];
            let drawn = capsule.iter().filter(|p| **p != sky).count();
            let count = |n: u8| off.iter().filter(|d| **d == n).count();
            let max = off.iter().max().copied().unwrap();
            println!(
                "bindless {bindless}, Sonne {sun}: {drawn} Punkte, größter Abstand {max} von 255, \
                 {} Punkte um 1",
                count(1)
            );
            assert!(drawn > 10_000, "{drawn}");
            assert!(max <= 1, "{max}");
        }
    }
}
