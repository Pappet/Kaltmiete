//! Tests der Lichttextur. Die mit `#[ignore]` zeichnen wirklich und brauchen eine
//! Grafikkarte oder Lavapipe:
//!
//! ```text
//! LICHT_BILDER=DIR cargo test -p city_view light:: -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `LICHT_BILDER` ist freiwillig: ein vorhandenes Verzeichnis für die Bilder.

use super::*;
use std::time::{Duration, Instant};

use bevy::{
    animation::AnimationPlugin,
    app::PluginsState,
    audio::AudioPlugin,
    camera::{RenderTarget, visibility::RenderLayers},
    log::LogPlugin,
    mesh::{VertexAttributeValues, skinning::SkinnedMesh},
    render::{
        RenderApp, RenderPlugin,
        erased_render_asset::ExtractedAssets,
        material_bind_groups::material_uses_bindless_resources,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_asset::RenderAssets,
        render_resource::WgpuFeatures,
        renderer::RenderDevice,
        settings::{RenderCreation, WgpuSettings},
        texture::GpuImage,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use city_graybox::windows::{panes, view_boxes};
use city_graybox::{GrayBox, Graybox, Space, drawn_faces, lit_faces};

use city_content::Registry;
use city_core::{SimTime, TimeScale};
use city_graybox::coords::meters_to_mm;
use city_sim::SimWorld;

use crate::agents::{AgentsPlugin, Capsules};
use crate::args::Args;
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::camera::{CamPoint, FlyCam, named_points};
use crate::daylight::{DaylightPlugin, LightMode, ShownLight};
use crate::doors::{Doors, DoorsPlugin, Leaf};
use crate::figures::{FigureSet, show::FiguresPlugin};
use crate::furniture::Furniture;
use crate::graybox::{GrayPart, Look, SHADOW_LAYER, ViewCut, segment_hits_box};
use crate::models::ModelSet;
use crate::models::windows::Frames;
use crate::player::tests::view_app_with;
use crate::player::{Player, ViewMode};
use crate::walk_tests::registry;

const ROOM: &str = "a_flat_4_living";
const SIZE: UVec2 = UVec2::new(640, 360);

/// Graubox von `mini` mit Räumen und Außenzonen.
pub(crate) fn mini() -> (Graybox, Vec<Space>) {
    let reg = registry();
    let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
    let (def, layout) = (def.unwrap(), layout.unwrap());
    let (spaces, _) = city_graybox::spaces(def, layout);
    (city_graybox::build(def, layout), spaces)
}

pub(crate) fn rooms(spaces: &[Space]) -> impl Iterator<Item = PlaceId> {
    spaces.iter().filter(|s| !s.is_outdoor()).map(|s| s.place)
}

pub(crate) fn uvs(mesh: &Mesh) -> &[[f32; 2]] {
    match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(uvs)) => uvs,
        other => panic!("{other:?}"),
    }
}

/// Jede Ecke zeigt auf die Mitte des Texels ihres Raums und ihrer Richtung.
#[test]
fn uv_liegt_auf_der_mitte_des_texels() {
    let (gb, spaces) = mini();
    let map = LightMap::new(&mut Assets::default(), rooms(&spaces));
    let mut sorted: Vec<PlaceId> = rooms(&spaces).collect();
    sorted.sort();
    assert_eq!(sorted.len(), 65);
    let texel = |place: Option<PlaceId>, row: usize| {
        let room = place.and_then(|p| sorted.iter().position(|&s| s == p));
        let column = room.map_or(0, |i| i + 1);
        [
            (column as f32 + 0.5) / 66.0,
            (row as f32 + 0.5) / ROWS as f32,
        ]
    };
    let row = |n: [f32; 3]| {
        let normals = Facing::ALL.map(|f| f.normal().map(|n| n as f32));
        normals.iter().position(|&m| m == n).unwrap()
    };
    let mut seen = std::collections::BTreeSet::new();
    for b in view_boxes(&gb).iter().chain(&panes(&gb)) {
        let faces = lit_faces(b, &spaces);
        let mesh = map.faces_mesh(&faces);
        for (corners, face) in uvs(&mesh).chunks(4).zip(&faces) {
            let want = texel(face.place, row(face.facing.normal().map(|n| n as f32)));
            assert_eq!(corners, [want; 4], "{face:?}");
            seen.insert(face.place);
        }
    }
    // Alle Räume kommen vor, und draußen.
    assert_eq!(seen.len(), 66);

    // Quader am Stück: die Zeile passt zur Normalen. Außenzonen sind draußen.
    let street = spaces.iter().find(|s| s.is_outdoor()).unwrap().place;
    for (place, want) in [(Some(sorted[7]), Some(sorted[7])), (Some(street), None)] {
        let boxes = [[[0.0; 3], [1.0; 3]], [[2.0; 3], [3.0; 3]]];
        let mesh = map.cuboids_mesh(boxes.map(|b| (b, place)));
        let Some(VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("Normalen fehlen");
        };
        assert_eq!(uvs(&mesh).len(), 48);
        for (uv, n) in uvs(&mesh).iter().zip(normals) {
            assert_eq!(*uv, texel(want, row(*n)));
        }
    }
}

/// Achse der Normalen und Ausdehnung eines Stücks.
fn extent(f: &LitFace) -> (usize, [i32; 3], [i32; 3]) {
    let axis = f.facing.normal().iter().position(|n| *n != 0).unwrap();
    let corner = |pick: fn(i32, i32) -> i32| {
        std::array::from_fn(|k| f.quad.iter().map(|c| c[k]).reduce(pick).unwrap())
    };
    (axis, corner(i32::min), corner(i32::max))
}

/// Die eingesparten Flächen fehlen nirgends: Was bei irgendeinem Schnitt frei liegt,
/// hat genau eine Fläche, im Licht seines Raums. Seiten zur Sonne bleiben geschlossen,
/// auch verdeckt, sonst fällt an den Fugen Licht in die Räume.
#[test]
fn gezeichnet_ist_alles_was_frei_liegt() {
    let (gb, spaces) = mini();
    let boxes = view_boxes(&gb);
    let zones = BTreeMap::new();
    let mut cuts = Vec::new();
    for floor in [None, Some(-1), Some(0), Some(1), Some(2), Some(3)] {
        cuts.extend([true, false].map(|covers| ViewCut {
            floor,
            covers,
            levels: Vec::new(),
        }));
    }
    // Je Box ein Bit für jeden Schnitt, der sie zeigt.
    let shown = |b: &GrayBox| -> u32 {
        let part = GrayPart {
            building: b.building.clone(),
            floor: b.floor,
            look: graybox::look_of(b, &zones),
        };
        let bits = cuts.iter().enumerate();
        bits.map(|(i, cut)| u32::from(cut.shows(&part)) << i).sum()
    };
    let masks: Vec<u32> = boxes.iter().map(shown).collect();
    let (mut lit, mut drawn, mut open, mut covered) = (0, 0, 0, 0);
    for (b, &mask) in boxes.iter().zip(&masks) {
        let (all, used) = (lit_faces(b, &spaces), drawn_faces(b, &spaces, &boxes));
        (lit, drawn) = (lit + all.len(), drawn + used.len());
        for facing in [Facing::East, Facing::West, Facing::Up, Facing::South] {
            let area = |faces: &[LitFace]| -> i64 {
                let side = faces.iter().filter(|f| f.facing == facing);
                side.map(|f| {
                    let (n, lo, hi) = extent(f);
                    let across = (0..3).filter(|k| *k != n);
                    across.map(|k| i64::from(hi[k] - lo[k])).product::<i64>()
                })
                .sum()
            };
            assert_eq!(area(&used), area(&all), "{b:?} {facing:?}");
        }
        for f in &used {
            // Von außen gegen den Uhrzeigersinn, sonst zeichnet Bevy die Fläche nicht.
            let [p, q, _, r] = f.quad.map(|c| Vec3::from(c.map(mm_to_meters)));
            let normal = Vec3::from(f.facing.normal().map(|n| n as f32));
            assert!((q - p).cross(r - p).dot(normal) > 0.0, "{b:?} {f:?}");
        }
        for f in &all {
            let (n, mut lo, mut hi) = extent(f);
            // 1 mm vor der Fläche.
            lo[n] = lo[n].min(lo[n] + f.facing.normal()[n]);
            hi[n] = lo[n] + 1;
            let near = boxes.iter().zip(&masks).filter(|(o, _)| {
                (0..3).all(|k| o.min_mm[k] <= hi[k] && lo[k] <= o.max_mm[k])
                    && (o.min_mm[n] <= lo[n] && hi[n] <= o.max_mm[n])
            });
            let near: Vec<_> = near.collect();
            // Zwischen zwei Kanten von Nachbarn ist alles gleich.
            let [us, vs] = match n {
                0 => [1, 2],
                1 => [0, 2],
                _ => [0, 1],
            }
            .map(|k| {
                let edges = near.iter().flat_map(|(o, _)| [o.min_mm[k], o.max_mm[k]]);
                let mut at: Vec<i32> = edges.chain([lo[k], hi[k]]).collect();
                at.retain(|x| (lo[k]..=hi[k]).contains(x));
                at.sort_unstable();
                at.dedup();
                at.windows(2)
                    .map(|w| (k, (w[0] + w[1]) / 2))
                    .collect::<Vec<_>>()
            });
            for (&(u, x), &(v, y)) in us.iter().flat_map(|a| vs.iter().map(move |b| (a, b))) {
                let holds = |lo: [i32; 3], hi: [i32; 3]| {
                    lo[u] < x + 1 && x < hi[u] && lo[v] < y + 1 && y < hi[v]
                };
                let over = near.iter().filter(|(o, _)| holds(o.min_mm, o.max_mm));
                if mask & !over.fold(0, |all, (_, m)| all | **m) == 0 {
                    covered += 1;
                    continue;
                }
                open += 1;
                let here = used.iter().filter(|g| {
                    let (_, lo, hi) = extent(g);
                    g.facing == f.facing && holds(lo, hi)
                });
                let places: Vec<_> = here.map(|g| g.place).collect();
                assert_eq!(places, [f.place], "{b:?} {f:?} bei {x} {y}");
            }
        }
    }
    println!("{lit} Flächen, gezeichnet {drawn}; {open} Stellen frei, {covered} verdeckt");
    assert!(open > 1_000 && covered > 1_000);
    // Der Mehraufwand der Teilung an den Räumen ist fast weg.
    let whole = 6 * boxes.len();
    assert!(drawn < whole + (lit - whole) / 5, "{drawn}");
}

/// `mini` ab `at` mit allem, was `setup` und die Kapseln anlegen, ohne zu zeichnen.
pub(crate) fn town(at: SimTime, scale: TimeScale) -> App {
    town_with(at, scale, |_| ModelSet::default())
}

/// Wie [`town`], mit Möbelmodellen.
pub(crate) fn town_with(at: SimTime, scale: TimeScale, models: fn(&Registry) -> ModelSet) -> App {
    town_of(at, scale, models, FigureSet::default())
}

/// Wie [`town_with`], dazu mit Figuren.
pub(crate) fn town_of(
    at: SimTime,
    scale: TimeScale,
    models: fn(&Registry) -> ModelSet,
    figures: FigureSet,
) -> App {
    town_swapped(at, scale, models, figures, |_, sim| sim)
}

/// Wie [`town_of`]; `swap` darf die Simulation austauschen, bevor das erste Bild entsteht.
pub(crate) fn town_swapped(
    at: SimTime,
    scale: TimeScale,
    models: fn(&Registry) -> ModelSet,
    figures: FigureSet,
    swap: impl FnOnce(&Registry, SimWorld) -> SimWorld,
) -> App {
    view_app_with(60.0, false, false, |app| {
        // `setup` bringt seine eigene Kamera mit.
        let mut cams = app.world_mut().query_filtered::<Entity, With<FlyCam>>();
        let old = cams.single(app.world()).unwrap();
        app.world_mut().despawn(old);
        let loaded = crate::load_with(&Args::default(), at, models);
        let (content, sim, _, models) = loaded.unwrap();
        let mut sim = swap(&content.registry, sim);
        let mut clock = Clockwork::new(scale);
        clock.set_scale(&mut sim, scale);
        app.add_plugins(AnimationPlugin)
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_resource(content)
            .insert_resource(models)
            .insert_resource(figures)
            .insert_resource(Sim(sim))
            .insert_resource(clock)
            .insert_resource(crate::Start {
                args: Args::default(),
                cam: CamPoint::looking(Vec3::new(50.0, 60.0, 50.0), Vec3::ZERO),
            })
            .add_plugins((DoorsPlugin, AgentsPlugin, FiguresPlugin, DaylightPlugin))
            .add_systems(
                Startup,
                (crate::setup, crate::hud::spawn, crate::furniture::spawn).chain(),
            );
    })
}

/// Ort und Zeile, auf die eine Ecke zeigt. Sie liegt auf der Mitte des Texels.
fn texel_at(map: &LightMap, [u, v]: [f32; 2]) -> (Option<PlaceId>, usize) {
    let on_center = |x: f32| ((x - 0.5) - (x - 0.5).round()).abs() < 1e-3;
    let (x, y) = (u * map.places().count() as f32, v * ROWS as f32);
    assert!(on_center(x) && on_center(y), "{x} {y}");
    (map.places().nth(x as usize).unwrap(), y as usize)
}

/// Die fertigen Meshes der Graubox bestehen genau aus den Flächen, die der Test oben
/// prüft: die Wände mit ihren Fensterlöchern, die Scheiben ganz.
#[test]
fn graubox_zeichnet_die_geprueften_flaechen() {
    let (gb, spaces) = mini();
    let solid = view_boxes(&gb);
    let mut app = town(SimTime::at(1, 3, 30), TimeScale::X1);
    let world = app.world_mut();
    let mut parts = world.query::<(&Name, &GrayPart, &Mesh3d)>();
    let map = world.resource::<LightMap>();
    let meshes = world.resource::<Assets<Mesh>>();
    let key = |quad: &[[f32; 3]], uv: [f32; 2]| -> Vec<u32> {
        let values = quad.iter().flatten().chain(&uv);
        values.map(|x| x.to_bits()).collect()
    };
    let mut drawn = Vec::new();
    for (name, part, mesh) in parts.iter(world) {
        // Türen, Fensterrahmen und das Gelände kommen nicht aus der Graubox.
        if matches!(part.look, Look::Door | Look::Window | Look::Ground) {
            continue;
        }
        let mesh = meshes.get(&mesh.0).unwrap();
        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let points = points.as_float3().unwrap();
        for (quad, uvs) in points.chunks(4).zip(uvs(mesh).chunks(4)) {
            assert!(uvs.iter().all(|uv| *uv == uvs[0]), "{name}");
            drawn.push(key(quad, uvs[0]));
        }
    }
    let walls = solid.iter().flat_map(|b| drawn_faces(b, &spaces, &solid));
    let panes = panes(&gb);
    let glass = panes.iter().flat_map(|b| lit_faces(b, &spaces));
    let quad = |f: LitFace| {
        key(
            &f.quad.map(|c| c.map(mm_to_meters)),
            map.uv(f.place, f.facing),
        )
    };
    let mut want: Vec<_> = walls.chain(glass).map(quad).collect();
    want.sort_unstable();
    drawn.sort_unstable();
    assert!(want.len() > 5_000, "{}", want.len());
    assert!(drawn == want, "{} statt {}", drawn.len(), want.len());
}

/// Möbel, Leisten, Zargen, Blätter und Lichtschalter liegen im Licht des Raums, in dem sie stehen.
/// Der Ort kommt hier aus der Lage der fertigen Quader.
#[test]
fn texel_je_raum() {
    let mut app = town(SimTime::at(1, 3, 30), TimeScale::X1);
    let world = app.world_mut();
    let mut things = world.query::<(
        &Name,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
        &Transform,
        Has<Leaf>,
    )>();
    let map = world.resource::<LightMap>();
    let layout = &world.resource::<Content>().layout;
    let meshes = world.resource::<Assets<Mesh>>();
    let materials = world.resource::<Assets<StandardMaterial>>();
    let room_at = |p: Vec3| {
        let mm = p.to_array().map(|m| meters_to_mm(f64::from(m)));
        map.room(layout.place_at_mm(mm))
    };
    let mut seen = std::collections::BTreeMap::<&str, usize>::new();
    for (name, mesh, material, at, leaf) in things.iter(world) {
        let mesh = meshes.get(&mesh.0).unwrap();
        if materials.get(&material.0).unwrap().unlit {
            continue;
        }
        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let points = points.as_float3().unwrap();
        // Ohne UVs leuchtete es voll.
        assert_eq!(uvs(mesh).len(), points.len(), "{name}");
        let what = name.split(' ').next().unwrap();
        if what == "graubox" {
            continue;
        }
        // Hier fehlen Seiten, es sind also keine ganzen Quader.
        if ["zargen", "schalter", "fenster"].contains(&what) {
            // Kurz hinter der Fläche liegt die Hälfte, zu der sie gehört.
            let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap();
            let normals = normals.as_float3().unwrap();
            let quads = points
                .chunks(4)
                .zip(normals.chunks(4))
                .zip(uvs(mesh).chunks(4));
            for ((quad, normal), uvs) in quads {
                let middle = quad.iter().copied().map(Vec3::from).sum::<Vec3>() / 4.0;
                let normal = Vec3::from(normal[0]);
                let (place, row) = texel_at(map, uvs[0]);
                assert!(uvs.iter().all(|uv| *uv == uvs[0]), "{name}");
                assert_eq!(place, room_at(middle - 0.01 * normal), "{name}");
                // Davor auch: Zwischen den Hälften steckt keine Fläche.
                assert_eq!(place, room_at(middle + 0.01 * normal), "{name}");
                let facing = Facing::ALL[row].normal().map(|n| n as f32);
                assert_eq!(normal, Vec3::from(facing), "{name}");
                *seen.entry(what).or_default() += 1;
            }
            continue;
        }
        let world_points: Vec<Vec3> = points
            .iter()
            .map(|&p| at.transform_point(Vec3::from(p)))
            .collect();
        for (corners, uvs) in world_points.chunks(24).zip(uvs(mesh).chunks(24)) {
            let middle = corners.iter().sum::<Vec3>() / 24.0;
            for (quad, uvs) in corners.chunks(4).zip(uvs.chunks(4)) {
                let outward = (quad.iter().sum::<Vec3>() / 4.0 - middle).normalize();
                // Ein Blatt steht in der Wand; seine Seiten zeigen in die Räume.
                let want = match leaf {
                    true => room_at(middle.with_y(middle.y - 1.0) + outward * 0.3),
                    false => room_at(middle),
                };
                let (place, row) = texel_at(map, uvs[0]);
                assert!(uvs.iter().all(|uv| *uv == uvs[0]), "{name}");
                let normal = Facing::ALL[row].normal().map(|n| n as f32);
                assert!((outward - Vec3::from(normal)).length() < 1e-3, "{name}");
                // Oben, unten und an den Kanten liegt das Blatt in der Zarge.
                let edge = leaf && at.rotation.inverse().mul_vec3(outward).z.abs() < 0.5;
                assert!(edge || place == want, "{name}: {place:?} statt {want:?}");
            }
            *seen.entry(what).or_default() += 1;
        }
    }
    let seen: Vec<_> = seen.into_iter().collect();
    let furn = &world.resource::<Furniture>().0;
    let boxes = furn.boxes.len();
    // Ohne GLBs ist von der Kulisse nur zu sehen, was im Weg ist.
    let in_the_way = furn.decor.iter().filter(|d| d.blocks).count();
    let decor = (in_the_way > 0).then_some(("kulisse", in_the_way));
    let rest = seen.iter().filter(|(what, _)| *what != "kulisse");
    let rest: Vec<_> = rest.copied().collect();
    let first: Vec<_> = (seen.iter().copied())
        .filter(|(what, _)| *what == "kulisse")
        .collect();
    let frames = &world.resource::<Frames>().0;
    let bars: usize = frames.iter().map(|f| f.boxes().count()).sum();
    assert!(bars > 119 * 2 * 4, "{bars}");
    assert_eq!(first, Vec::from_iter(decor));
    assert_eq!(
        rest,
        [
            // Je Leiste zwei Hälften mit je fünf Seiten.
            ("fenster", bars * 5),
            ("moebel", boxes),
            ("moebel-leisten", boxes),
            // Platte und Wippe mit je fünf Seiten.
            ("schalter", 51 * 2 * 5),
            ("tür", 61),
            ("zargen", 61 * (4 * 4 + 2 * 5)),
        ]
    );
}

/// Jedes beleuchtete Material nimmt sein Umgebungslicht aus der Lichttextur, auch
/// das von Türen, Scheiben und Kapseln. Sonst wäre es bei Tag nur in der Sonne hell.
/// Figuren haben ihre eigene, und nur sie. Ihre Schattenform braucht keines: Die Kamera
/// zeigt deren Ebene nicht.
#[test]
fn jedes_material_hat_die_lichttextur() {
    for figures in [false, true] {
        let set = match figures {
            true => crate::figures::tests::mini_set(),
            false => FigureSet::default(),
        };
        let at = SimTime::at(1, 6, 25);
        let mut app = town_of(at, TimeScale::X1, |_| ModelSet::default(), set);
        app.update();
        let world = app.world_mut();
        let mut used = world.query::<(
            &MeshMaterial3d<StandardMaterial>,
            Option<&Name>,
            Has<SkinnedMesh>,
            Option<&RenderLayers>,
        )>();
        let map = world.resource::<LightMap>();
        let of_figures = world.get_resource::<figure::FigureLight>();
        assert_eq!(of_figures.is_some(), figures);
        let materials = world.resource::<Assets<StandardMaterial>>();
        let (mut count, mut skinned, mut shadows) = (0, 0, 0);
        for (material, name, skin, layers) in used.iter(world) {
            if skin && layers == Some(&RenderLayers::layer(SHADOW_LAYER)) {
                shadows += 1;
                continue;
            }
            let material = materials.get(&material.0).unwrap();
            if !material.unlit {
                let want = match skin {
                    true => of_figures.unwrap().image(),
                    false => &map.image,
                };
                assert_eq!(material.emissive_texture.as_ref(), Some(want), "{name:?}");
                assert_ne!(material.emissive, LinearRgba::BLACK, "{name:?}");
                count += 1;
                skinned += usize::from(skin);
            }
        }
        let capsules = world.resource::<Capsules>().0.len();
        assert!(
            capsules > 5 && count > 150 + 2 * capsules,
            "{count}, {capsules}"
        );
        assert_eq!(skinned > 3, figures, "{skinned}");
        assert_eq!(shadows, skinned, "je Figur eine Schattenform");
    }
}

/// Farbe eines Bodens in der fertigen Textur; `None` ist draußen.
pub(crate) fn painted(app: &App, key: Option<&str>) -> [u8; 3] {
    let world = app.world();
    let map = world.resource::<LightMap>();
    let registry = &world.resource::<Content>().registry;
    let place = key.map(|k| registry.place_id("mini", k).unwrap());
    let [u, v] = map.uv(place, Facing::Up);
    let image = world.resource::<Assets<Image>>().get(&map.image).unwrap();
    let at = UVec3::new((u * 66.0) as u32, (v * ROWS as f32) as u32, 0);
    let bytes = image.pixel_bytes(at).unwrap();
    [bytes[0], bytes[1], bytes[2]]
}

/// Das Raumlicht kommt im richtigen Texel an: Am Dienstag um 06:20 steht der Bäcker
/// in der Backstube, und Jasmin schläft. Mittags sind Räume dunkler als draußen,
/// auch hinter Fenstern.
#[test]
fn raumlicht_kommt_in_der_textur_an() {
    let mut app = town(SimTime::at(1, 6, 20), TimeScale::X1);
    app.update();
    let night = painted(&app, None);
    let warm = |[r, _, b]: [u8; 3]| r > b && r > 2 * night[0];
    assert!(night[0] < night[2] && night[0] > 80, "{night:?}");
    assert!(warm(painted(&app, Some("bakehouse"))));
    for dark in ["a_flat_4_bedroom", "a_flat_4_living", "a_cellar"] {
        assert_eq!(painted(&app, Some(dark)), night, "{dark}");
    }

    let mut app = town(SimTime::at(1, 12, 0), TimeScale::X1);
    app.update();
    let outside = painted(&app, None);
    // Eine Wohnung, in der niemand ist, und der Keller ohne Fenster.
    let [room, cellar] = ["a_flat_2_room", "a_cellar"].map(|k| painted(&app, Some(k)));
    for i in 0..3 {
        assert!(outside[i] > room[i] + 60 && room[i] > cellar[i] + 20);
    }
    assert_eq!(cellar, night);
}

/// Wer in First-Person in einem dunklen Raum steht, macht dort Licht. Im Spiel blendet
/// die Lampe auf, in Aufnahmen brennt sie im ersten Bild ganz.
#[test]
fn spieler_macht_licht() {
    let (_, spaces) = mini();
    let cellar = spaces.iter().find(|s| s.key == "a_cellar").unwrap();
    let (r, floor) = (&cellar.rect, f32::from(cellar.floor));
    let mid = |a, b| mm_to_meters((a + b) / 2);
    let foot = Vec3::new(mid(r.x0, r.x1), 3.0 * floor, mid(r.y0, r.y1));
    let mut seen = Vec::new();
    for held in [false, true] {
        let mut app = town(SimTime::at(1, 12, 0), TimeScale::X1);
        app.update();
        let dark = painted(&app, Some("a_cellar"));
        app.world_mut().resource_mut::<Clockwork>().held = held;
        if held {
            app.world_mut().resource_mut::<Doors>().viewer = Some(foot);
        } else {
            app.insert_resource(ViewMode::FirstPerson);
            app.world_mut().resource_mut::<Player>().walk.foot = foot;
        }
        app.update();
        let first = painted(&app, Some("a_cellar"));
        assert!(first[0] > dark[0], "{held}: {first:?}");
        crate::player::tests::frames(&mut app, 200);
        let last = painted(&app, Some("a_cellar"));
        assert_eq!(first == last, held, "{first:?} {last:?}");
        assert!(last[0] > last[2] && last[0] > 2 * dark[0], "{last:?}");
        seen.push(last);
    }
    assert_eq!(seen[0], seen[1]);
}

/// An der Tür wechseln Kapsel und Nase in das Licht des nächsten Raums, in dem
/// Frame, in dem ihre gezeigte Mitte die Wandlinie quert. Auch im Gleiten nach
/// einem Sprung, bei Zeitraffer und nach einem Tempowechsel.
#[test]
fn kapsel_wechselt_das_licht_an_der_tuer() {
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X1);
    let mut last = std::collections::BTreeMap::new();
    let mut changes = 0;
    let paces = [
        TimeScale::X5,
        TimeScale::X20,
        TimeScale::X120,
        TimeScale::X1,
    ];
    for i in 0..4 * 400 {
        if i % 400 == 0 {
            let scale = paces[i / 400];
            app.world_mut()
                .resource_scope(|world, mut clock: Mut<Clockwork>| {
                    clock.set_scale(&mut world.resource_mut::<Sim>().0, scale);
                });
        }
        app.update();
        let world = app.world();
        let map = world.resource::<LightMap>();
        let layout = &world.resource::<Content>().layout;
        let meshes = world.resource::<Assets<Mesh>>();
        let column = |e: Entity| {
            let mesh = meshes.get(&world.get::<Mesh3d>(e).unwrap().0).unwrap();
            let u = uvs(mesh)[0][0];
            let places = map.places().count() as f32;
            assert!(uvs(mesh).iter().all(|uv| uv[0] == u));
            map.places().nth((u * places) as usize).unwrap()
        };
        for v in &world.resource::<CurrentScene>().0.agents {
            let e = world.resource::<Capsules>().0[&v.agent].capsule;
            let p = [v.position.x, v.position.y, v.position.z];
            let foot = p.map(|m| meters_to_mm(f64::from(m)));
            let here = map.room(layout.place_at_mm(foot));
            assert_eq!(column(e), here, "{} in {}", v.label, v.place.0);
            for nose in world.get::<Children>(e).unwrap() {
                assert_eq!(column(*nose), here, "Nase von {}", v.label);
            }
            let before = last.insert(v.agent, here);
            changes += usize::from(before.is_some_and(|b| b != here));
        }
    }
    assert!(changes > 40, "nur {changes} Wechsel");
}

/// Der Verlauf runder Körper läuft von oben nach unten und bleibt in den Zeilen
/// unter denen der Flächen.
#[test]
fn koerper_sind_oben_hell_und_unten_dunkel() {
    let (_, spaces) = mini();
    let mut images = Assets::default();
    let map = LightMap::new(&mut images, rooms(&spaces));
    map.paint(&mut images, |_, facing| match facing {
        Facing::Up => LinearRgba::WHITE,
        Facing::Down => LinearRgba::rgb(0.6, 0.6, 0.6),
        _ => LinearRgba::RED,
    });
    let image = images.get(&map.image).unwrap();
    let place = Some(spaces[3].place);
    let at = |height| {
        let [u, v] = map.body_uv(place, height);
        let (x, y) = (u * 66.0, v * ROWS as f32);
        let bytes = image.pixel_bytes(UVec3::new(x as u32, y as u32, 0));
        let [r, g, ..] = *bytes.unwrap() else {
            panic!()
        };
        assert_eq!(r, g, "Zeile einer Fläche");
        r
    };
    let shades: Vec<u8> = (0..=100).map(|i| at(i as f32 / 100.0)).collect();
    assert!(shades.is_sorted(), "{shades:?}");
    assert_eq!((shades[0], shades[100]), (203, 255));
    // Eine Stufe ist nicht zu sehen.
    let step = shades.windows(2).map(|w| w[1] - w[0]).max();
    assert!(step < Some(5), "{step:?}");
}

/// `paint` trifft das richtige Texel und meldet nur echte Änderungen.
#[test]
fn paint_schreibt_nur_aenderungen() {
    let (_, spaces) = mini();
    let mut images = Assets::default();
    let map = LightMap::new(&mut images, rooms(&spaces));
    let room = spaces.iter().find(|s| s.key == ROOM).unwrap().place;
    let one = |place, facing| match (place, facing) {
        (Some(p), Facing::Down) if p == room => AMBIENT_COLOR.to_linear(),
        _ => LinearRgba::BLACK,
    };
    assert!(!map.paint(&mut images, |_, _| LinearRgba::BLACK));
    assert!(map.paint(&mut images, one));
    assert!(!map.paint(&mut images, one));
    let image = images.get(&map.image).unwrap();
    let [u, v] = map.uv(Some(room), Facing::Down);
    let at = UVec2::new((u * 66.0) as u32, (v * ROWS as f32) as u32);
    for y in 0..6 {
        for x in 0..65 {
            let want = match UVec2::new(x, y) == at {
                true => [217, 230, 255, 255],
                false => [0, 0, 0, 255],
            };
            let bytes = image.pixel_bytes(UVec3::new(x, y, 0)).unwrap();
            assert_eq!(bytes, want, "{x} {y}");
        }
    }
}

/// Die Graubox von `mini` in einer App, die ohne Fenster zeichnet. Kein Licht
/// außer dem Umgebungslicht, damit nur dieses zählt.
pub(crate) struct Studio {
    pub(crate) app: App,
    camera: Entity,
    target: Handle<Image>,
    pub(crate) map: Option<LightMap>,
}

#[derive(Resource, Default)]
struct Captured(Option<Image>);

/// Bild als Pixel, zeilenweise.
pub(crate) type Pixels = Vec<[u8; 3]>;

impl Studio {
    /// `textured`: mit Lichttextur, sonst wie im Spiel bisher. `bindless`: die
    /// Materialien teilen sich Bindungen, soweit die Grafikkarte das kann.
    pub(crate) fn new(textured: bool, bindless: bool, ambient: GlobalAmbientLight) -> Self {
        let without = WgpuFeatures::TEXTURE_BINDING_ARRAY | WgpuFeatures::BUFFER_BINDING_ARRAY;
        let settings = WgpuSettings {
            disabled_features: (!bindless).then_some(without),
            ..default()
        };
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    render_creation: RenderCreation::Automatic(Box::new(settings)),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>()
                .disable::<LogPlugin>()
                .disable::<AudioPlugin>()
                // Die Render-Welt bleibt so nach jedem Frame lesbar.
                .disable::<PipelinedRenderingPlugin>(),
        )
        .insert_resource(ClearColor(crate::daylight::SKY_DAY))
        .insert_resource(ambient)
        .init_resource::<Captured>()
        // Hier leuchtet nur die Textur, ohne Sonne wirft auch nichts Schatten.
        .insert_resource(ShownLight(LightMode::Fixed))
        .add_systems(Update, graybox::apply_cut);

        let reg = registry();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let (def, layout) = (def.unwrap(), layout.unwrap());
        let (gb, spaces) = mini();
        let world = app.world_mut();
        let map = textured.then(|| {
            let mut images = world.resource_mut::<Assets<Image>>();
            LightMap::new(&mut images, rooms(&spaces))
        });
        let cut = ViewCut {
            floor: None,
            covers: false,
            levels: Vec::new(),
        };
        let cut = world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|world, mut materials: Mut<Assets<StandardMaterial>>| {
                let commands = &mut world.commands();
                let (meshes, materials) = (&mut meshes, &mut materials);
                graybox::spawn(
                    commands,
                    meshes,
                    materials,
                    def,
                    layout,
                    &gb,
                    cut,
                    map.as_ref(),
                    None,
                )
            })
        });
        world.insert_resource(cut);
        // Ohne den Schein der Scheiben (`graybox::glass_mesh`): Er macht sie durchsichtiger, und
        // hier zählt das Licht auf einer Scheibe mit der vollen Deckkraft ihres Materials.
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        for (_, mesh) in meshes.iter_mut() {
            mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR);
        }
        let format = TextureFormat::Rgba8UnormSrgb;
        let image = Image::new_target_texture(SIZE.x, SIZE.y, format, None);
        let target = world.resource_mut::<Assets<Image>>().add(image);
        let camera = world.spawn((
            Camera3d::default(),
            Msaa::Off,
            RenderTarget::Image(target.clone().into()),
        ));
        let camera = camera.id();
        while app.plugins_state() == PluginsState::Adding {
            bevy::tasks::tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        let device = app.sub_app(RenderApp).world().resource::<RenderDevice>();
        let shared = material_uses_bindless_resources::<StandardMaterial>(device);
        assert!(bindless || !shared);
        println!("Gemeinsame Bindungen der Materialien: {shared}");
        Self {
            app,
            camera,
            target,
            map,
        }
    }

    pub(crate) fn paint(&mut self, light: impl Fn(Option<PlaceId>, Facing) -> LinearRgba) -> bool {
        let mut images = self.app.world_mut().resource_mut::<Assets<Image>>();
        self.map.as_ref().unwrap().paint(&mut images, light)
    }

    pub(crate) fn look(&mut self, view: &View) {
        let world = self.app.world_mut();
        *world.get_mut::<Transform>(self.camera).unwrap() = view.cam.transform();
        let mut cut = world.resource_mut::<ViewCut>();
        (cut.floor, cut.covers) = (view.floor, view.covers);
    }

    /// Ein Bild nach ein paar Frames, `name` ist die Datei in `LICHT_BILDER`.
    pub(crate) fn shoot(&mut self, name: &str) -> Pixels {
        for _ in 0..5 {
            self.app.update();
        }
        let shot = Screenshot::image(self.target.clone());
        self.app.world_mut().spawn(shot).observe(
            |shot: On<ScreenshotCaptured>, mut captured: ResMut<Captured>| {
                captured.0 = Some(shot.image.clone());
            },
        );
        for _ in 0..100 {
            self.app.update();
            if let Some(image) = self.app.world_mut().resource_mut::<Captured>().0.take() {
                let image = image.try_into_dynamic().unwrap().to_rgb8();
                if let Some(dir) = std::env::var_os("LICHT_BILDER") {
                    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
                    image.save(path).unwrap();
                }
                return image.pixels().map(|p| p.0).collect();
            }
        }
        panic!("kein Bild nach 100 Frames");
    }
}

pub(crate) struct View {
    pub(crate) name: &'static str,
    pub(crate) cam: CamPoint,
    pub(crate) floor: Option<i8>,
    pub(crate) covers: bool,
}

/// Schnitt durch Haus A im 1. OG, dazu aus dem Wohnzimmer durch ein Fenster nach
/// Norden.
fn views() -> [View; 2] {
    let cams = named_points();
    let house = cams.iter().find(|(name, _)| *name == "haus_a").unwrap().1;
    [
        View {
            name: "haus_a",
            cam: house,
            floor: Some(1),
            covers: false,
        },
        View {
            name: "fenster",
            cam: CamPoint::looking(Vec3::new(16.0, 4.6, -7.0), Vec3::new(15.0, 4.4, -12.0)),
            floor: None,
            covers: true,
        },
    ]
}

/// Nichts als die Lichttextur, und das Umgebungslicht aus.
pub(crate) const DARK: GlobalAmbientLight = GlobalAmbientLight {
    color: Color::WHITE,
    brightness: 0.0,
    affects_lightmapped_meshes: true,
};

/// Was ein Pixel zeigt: die Fläche am Ende des Blicks und davor die Scheiben.
struct Seen {
    solid: Option<(Option<PlaceId>, Facing)>,
    panes: Vec<(Option<PlaceId>, Facing)>,
}

/// Rechnet ohne Bevys Zeichnen aus, welche Flächen jeder Pixel zeigt.
fn trace(view: &View, gb: &Graybox, spaces: &[Space]) -> Vec<Seen> {
    let cut = ViewCut {
        floor: view.floor,
        covers: view.covers,
        levels: Vec::new(),
    };
    let shown = |b: &GrayBox, look| {
        cut.shows(&GrayPart {
            building: b.building.clone(),
            floor: b.floor,
            look,
        })
    };
    let zones = BTreeMap::new();
    let boxes = view_boxes(gb)
        .into_iter()
        .filter(|b| shown(b, graybox::look_of(b, &zones)))
        .map(|b| (false, b));
    let glass = panes(gb).into_iter().filter(|b| shown(b, Look::Glass));
    let boxes: Vec<_> = boxes
        .chain(glass.map(|b| (true, b)))
        .map(|(glass, b)| {
            let [min, max] = [b.min_mm, b.max_mm].map(|p| Vec3::from(p.map(mm_to_meters)));
            (glass, min, max, lit_faces(&b, spaces))
        })
        .collect();
    let lens = PerspectiveProjection::default();
    let tan = (lens.fov / 2.0).tan();
    let size = SIZE.as_vec2();
    let eye = view.cam.transform();
    let mut out = Vec::new();
    for y in 0..SIZE.y {
        for x in 0..SIZE.x {
            let p = (Vec2::new(x as f32, y as f32) + 0.5) / size * 2.0 - 1.0;
            let dir = eye.rotation * Vec3::new(p.x * tan * size.x / size.y, -p.y * tan, -1.0);
            let (from, to) = (eye.translation, eye.translation + dir * 200.0);
            let mut hits: Vec<(f32, bool, (Option<PlaceId>, Facing))> = Vec::new();
            for (glass, min, max, faces) in &boxes {
                if !segment_hits_box(from, to, *min, *max) {
                    continue;
                }
                for f in faces {
                    let n = Vec3::from(f.facing.normal().map(|n| n as f32));
                    let corner = |i: usize| Vec3::from(f.quad[i].map(mm_to_meters));
                    let t = (corner(0) - from).dot(n) / dir.dot(n);
                    if dir.dot(n) >= 0.0 || t <= 0.1 {
                        continue;
                    }
                    let at = from + dir * t;
                    let (lo, hi) = (corner(0).min(corner(2)), corner(0).max(corner(2)));
                    let near = Vec3::splat(1e-4);
                    if at.cmpge(lo - near).all() && at.cmple(hi + near).all() {
                        hits.push((t, *glass, (f.place, f.facing)));
                    }
                }
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            let solid = hits.iter().find(|h| !h.1).copied();
            let end = solid.map_or(f32::MAX, |h| h.0);
            let panes = hits.iter().filter(|h| h.1 && h.0 < end).map(|h| h.2);
            out.push(Seen {
                panes: panes.collect(),
                solid: solid.map(|h| h.2),
            });
        }
    }
    out
}

/// Zwei Bilder, dazwischen ein geändertes Texel: Es ändern sich genau die Pixel,
/// die eine Fläche dieses Raums mit dieser Blickrichtung zeigen, auch auf einer
/// Scheibe. Danach dasselbe mit der ganzen Spalte des Raums.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn ein_texel_aendert_genau_einen_raum() {
    let (gb, spaces) = mini();
    let room = spaces.iter().find(|s| s.key == ROOM).unwrap().place;
    let base = |place: Option<PlaceId>, facing| {
        let side = match facing {
            Facing::Up => 1.0,
            Facing::South | Facing::North => 0.8,
            Facing::East | Facing::West | Facing::Down => 0.65,
        };
        AMBIENT_COLOR.to_linear() * side * if place.is_some() { 0.3 } else { 1.0 }
    };
    let warm = LinearRgba::rgb(1.0, 0.72, 0.42);
    for bindless in [true, false] {
        let mut studio = Studio::new(true, bindless, DARK);
        for view in views() {
            let seen = trace(&view, &gb, &spaces);
            // Im Schnitt der Boden, durchs Fenster die Wand mit der Scheibe.
            let facing = match view.covers {
                false => Facing::Up,
                true => Facing::South,
            };
            studio.look(&view);
            studio.paint(base);
            let name = |what: &str| {
                let kind = if bindless { "" } else { "_ohne_bindless" };
                format!("{}_{what}{kind}", view.name)
            };
            let before = studio.shoot(&name("1_vorher"));
            for (what, only) in [("2_ein_texel", Some(facing)), ("3_ganzer_raum", None)] {
                let hit = |(place, side): (Option<PlaceId>, Facing)| {
                    place == Some(room) && only.is_none_or(|f| f == side)
                };
                assert!(studio.paint(|place, side| match hit((place, side)) {
                    true => warm,
                    false => base(place, side),
                }));
                let after = studio.shoot(&name(what));
                let want: Vec<bool> = seen
                    .iter()
                    .map(|s| s.solid.into_iter().chain(s.panes.iter().copied()).any(hit))
                    .collect();
                let got: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a != b).collect();
                let count = |v: &[bool]| v.iter().filter(|&&b| b).count();
                let wrong: Vec<usize> = (0..got.len()).filter(|&i| got[i] != want[i]).collect();
                let on_glass = (0..got.len())
                    .filter(|&i| got[i] && seen[i].panes.iter().copied().any(hit))
                    .count();
                println!(
                    "{}: {} von {} Pixeln geändert, erwartet {}, abweichend {}, auf Scheiben {on_glass}",
                    name(what),
                    count(&got),
                    got.len(),
                    count(&want),
                    wrong.len(),
                );
                assert!(count(&want) > 2_000);
                assert_eq!(on_glass > 1_000, view.covers);
                // Nur auf Kanten darf das Zeichnen anders runden als die Rechnung.
                let width = SIZE.x as usize;
                for &i in &wrong {
                    let around = [i.wrapping_sub(1), i + 1, i.wrapping_sub(width), i + width];
                    let edge = around.iter().any(|&j| want.get(j) == Some(&got[i]));
                    assert!(edge, "Pixel {} {}", i % width, i / width);
                }
                assert!(wrong.len() < got.len() / 500);
            }
        }
    }
}

/// Werte von Hand nach Bevys Formel (`pbr_ambient.wesl`): Ohne Metall bleibt es beim
/// matten Anteil, Metall spiegelt in seiner Farbe.
#[test]
fn umgebungslicht_auf_metall() {
    for (color, metallic, roughness, want) in [
        ([0.5, 0.25, 0.125], 0.0, 0.75, [0.24981, 0.13671, 0.08016]),
        ([0.5, 0.25, 0.125], 1.0, 0.25, [0.4332, 0.21853, 0.11119]),
        ([0.8, 0.8, 0.8], 0.5, 0.5, [0.48652, 0.48652, 0.48652]),
    ] {
        let got = ambient_reflection(&StandardMaterial {
            base_color: LinearRgba::from_f32_array_no_alpha(color).into(),
            metallic,
            perceptual_roughness: roughness,
            ..default()
        });
        let off = (got.to_vec3() - Vec3::from_array(want)).abs().max_element();
        assert!(off < 1e-4, "{metallic}: {got:?}");
    }
}

/// Weiße Texel sind so hell wie weißes Umgebungslicht der Stärke
/// [`TEXEL_BRIGHTNESS`], Texel in der Farbe des Spiels wie solches in dieser Farbe.
/// Auch Scheiben.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn weisses_texel_ist_so_hell_wie_umgebungslicht() {
    let mut textured = Studio::new(true, true, DARK);
    for (label, color) in [("weiss", Color::WHITE), ("spiel", AMBIENT_COLOR)] {
        let ambient = GlobalAmbientLight {
            color,
            brightness: TEXEL_BRIGHTNESS,
            ..default()
        };
        let mut plain = Studio::new(false, true, ambient);
        textured.paint(|_, _| color.to_linear());
        for view in views() {
            plain.look(&view);
            textured.look(&view);
            let old = plain.shoot(&format!("{}_{label}_umgebungslicht", view.name));
            let new = textured.shoot(&format!("{}_{label}_textur", view.name));
            let off =
                |(a, b): (&[u8; 3], &[u8; 3])| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
            let off: Vec<u8> = old.iter().zip(&new).map(off).collect();
            let over = |n: u8| off.iter().filter(|&&d| d > n).count();
            println!(
                "{} {label}: größte Abweichung {} von 255, {} Pixel über 0, {} über 1",
                view.name,
                off.iter().max().unwrap(),
                over(0),
                over(1),
            );
            // Geteilte Flächen dürfen einzelne Kantenpixel verschieben.
            assert!(over(1) < off.len() / 1_000);
        }
    }
}

/// Eine Änderung schreibt in dieselbe GPU-Textur und baut kein Material neu.
/// Dazu die Kosten, nur zur Ansicht.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn aendern_baut_kein_material_neu() {
    type Materials = ExtractedAssets<MeshMaterial3d<StandardMaterial>>;
    let mut studio = Studio::new(true, true, DARK);
    // Blick in den Himmel: Sonst übertönt das Zeichnen alles.
    let [mut view, _] = views();
    view.cam.pitch_deg = 89.0;
    studio.look(&view);
    for _ in 0..5 {
        studio.app.update();
    }
    let id = studio.map.as_ref().unwrap().image.id();
    let gpu = |studio: &Studio| {
        let world = studio.app.sub_app(RenderApp).world();
        let image = world.resource::<RenderAssets<GpuImage>>().get(id).unwrap();
        let rebuilt = world.resource::<Materials>().added.len();
        ((image.texture.id(), image.texture_view.id()), rebuilt)
    };
    let (first, _) = gpu(&studio);
    let grey = |i: u32| LinearRgba::gray((i % 2) as f32);
    studio.paint(|_, _| grey(0));
    studio.app.update();
    let count = {
        let world = studio.app.world();
        world.resource::<Assets<StandardMaterial>>().len()
    };

    let frames = 300;
    let mut time = |what: &str, change: &mut dyn FnMut(&mut Studio, u32), rebuilt: usize| {
        let (mut total, mut own): (Vec<Duration>, Duration) = (Vec::new(), Duration::ZERO);
        for i in 1..=frames {
            let start = Instant::now();
            change(&mut studio, i);
            own += start.elapsed();
            studio.app.update();
            total.push(start.elapsed());
            assert_eq!(gpu(&studio), (first, rebuilt), "{what}");
        }
        total.sort();
        println!(
            "{what}: Median {:?} je Frame, davon Hauptwelt {:?}",
            total[total.len() / 2],
            own / frames
        );
    };
    for _ in 0..2 {
        time("nichts", &mut |_, _| {}, 0);
        let same = &mut |s: &mut Studio, _| assert!(!s.paint(|_, _| grey(0)));
        time("gleiche Texel", same, 0);
        // Endet wieder bei Schwarz.
        let all = &mut |s: &mut Studio, i| assert!(s.paint(|_, _| grey(i)));
        time("alle Texel", all, 0);
        // Zum Vergleich: Die Materialien selbst zu ändern baut sie neu.
        let mut touch = |s: &mut Studio, _| {
            let mut materials = s.app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let all: Vec<_> = materials.ids().collect();
            for id in all {
                materials.get_mut(id).unwrap().emissive.alpha = 1.0;
            }
        };
        time("alle Materialien", &mut touch, count);
    }
}

/// Dicht vor einer Wand im Haus ändert die Sonne nichts. Die Kamera steht wie der
/// Spieler, 0,3 m davor, wo kein Fenster und keine offene Tür im Bild ist: auf dem
/// Podest von Haus A und im Hausflur an der Nordwand. Beginnt der Schatten erst vor
/// dem Auge, liegt dort ein heller Keil.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn wand_vor_dem_auge_bleibt_im_schatten() {
    use crate::daylight::{self, Fill, Lighting, Sun};
    /// Ab so vielen von 255 Stufen sieht man es. In Wandecken ist die Schattenkarte
    /// um bis zu 5 Stufen unscharf.
    const VISIBLE: u8 = 10;
    let mut studio = Studio::new(true, true, DARK);
    let world = studio.app.world_mut();
    daylight::spawn(&mut world.commands(), true);
    world.flush();
    // Das Gegenlicht wirft keine Schatten und ist bei Tag aus.
    let mut fill = world.query_filtered::<Entity, With<Fill>>();
    let fill = fill.single(world).unwrap();
    world.despawn(fill);
    *world.get_mut::<Projection>(studio.camera).unwrap() = crate::player::projection();
    studio.paint(|_, _| LinearRgba::gray(0.2));
    let mut sunlit = |name: String, cam: CamPoint, at: SimTime| {
        let light = Lighting::at(LightMode::Day, at);
        studio.look(&View {
            name: "",
            cam,
            floor: None,
            covers: true,
        });
        let [without, with] = [0.0, light.sun_lux].map(|lux| {
            let world = studio.app.world_mut();
            let mut suns =
                world.query_filtered::<(&mut DirectionalLight, &mut Transform), With<Sun>>();
            let (mut sun, mut turn) = suns.single_mut(world).unwrap();
            sun.illuminance = lux;
            *turn = light.sun;
            let kind = if lux > 0.0 { "sonne" } else { "ohne" };
            studio.shoot(&format!("nah_{name}_{kind}"))
        });
        let differs = |(a, b): &(&[u8; 3], &[u8; 3])| (0..3).any(|k| a[k].abs_diff(b[k]) > VISIBLE);
        without.iter().zip(&with).filter(differs).count()
    };
    let cam = |[x, y, z]: [f32; 3], yaw_deg, pitch_deg| CamPoint {
        pos: Vec3::new(x, y, z),
        yaw_deg,
        pitch_deg,
    };
    // Auf dem Gehweg scheint sie.
    let street = cam([5.0, 1.65, 1.5], -75.0, 0.0);
    assert!(sunlit("strasse".into(), street, SimTime::at(1, 9, 58)) > 10_000);
    let walls = [
        ("west", [9.91, 3.15, -4.9], [60.0, 90.0, 120.0]),
        ("ost", [11.59, 3.15, -4.9], [-60.0, -90.0, -120.0]),
        ("nord", [8.6, 1.65, -11.59], [15.0, 30.0, 45.0]),
    ];
    let mut wrong = Vec::new();
    for (name, at, yaws) in walls {
        for (hour, minute) in [(9, 58), (14, 0)] {
            for (yaw, pitch) in yaws.into_iter().zip([10.0, 0.0, -10.0]) {
                let name = format!("{name}_{hour}_{yaw}");
                let count = sunlit(
                    name.clone(),
                    cam(at, yaw, pitch),
                    SimTime::at(1, hour, minute),
                );
                if count > 0 {
                    wrong.push((name, count));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "besonnte Pixel: {wrong:?}");
}

impl LightMap {
    /// Byte-Texel an dieser Stelle, linear.
    fn read(&self, images: &Assets<Image>, uv: [f32; 2]) -> Vec3 {
        let image = images.get(&self.image).unwrap();
        let at = (Vec2::from(uv) * image.size().as_vec2()).as_uvec2();
        let [r, g, b, _] = *image.pixel_bytes(at.extend(0)).unwrap() else {
            panic!()
        };
        Color::srgb_u8(r, g, b).to_linear().to_vec3()
    }

    /// Wie stark Lampe Nr. `lamp` in `place` selbst leuchtet, von 0 bis 1, und das Licht des
    /// Raums auf einer Fläche nach oben, beides aus der Textur gelesen.
    pub(crate) fn seen(
        &self,
        images: &Assets<Image>,
        lamp: usize,
        place: Option<PlaceId>,
    ) -> (f32, LinearRgba) {
        let room = self.read(images, self.uv(place, Facing::Up));
        let own = self.read(images, self.lamp_uv(lamp, place, Facing::Up));
        let shade = &self.shades[lamp];
        let level = (own - shade.room * room).x / shade.glow.x;
        (level, LinearRgba::rgb(room.x, room.y, room.z))
    }
}

/// Aus liegt der Schirm im Raumlicht wie jedes andere Ding derselben Farbe. An kommt genau das
/// Leuchten aus dem Modell dazu. Andere Räume und Lampen ändern sich nicht.
#[test]
fn lampe_aus_ist_wie_ohne_leuchten() {
    let (_, spaces) = mini();
    let mut images = Assets::default();
    let glow = LinearRgba::rgb(0.65, 0.572, 0.403);
    let shade = StandardMaterial {
        base_color: Color::srgb(0.96, 0.94, 0.88),
        perceptual_roughness: 0.28,
        emissive: glow,
        ..default()
    };
    let other = StandardMaterial {
        emissive: LinearRgba::rgb(2.2, 1.87, 1.21),
        ..shade.clone()
    };
    let lamps = [shade.clone(), other];
    let map = LightMap::with_lamps(&mut images, rooms(&spaces), lamps);
    let mut inside = rooms(&spaces).map(Some);
    let (here, there) = (inside.next().unwrap(), inside.next().unwrap());
    let plain = map.lit(StandardMaterial {
        emissive: LinearRgba::BLACK,
        ..shade
    });
    for level in [0.0, 0.5, 1.0] {
        let light = |place, facing| match place == here {
            true => crate::daylight::texel(0, Some((0, level)), facing),
            false => crate::daylight::texel(0, Some((0, 0.0)), facing),
        };
        let lamp = |place| if place == here { level } else { 0.0 };
        map.paint_lamps(&mut images, |_| true, light, lamp);
        for (place, level) in [(here, level), (there, 0.0), (None, 0.0)] {
            for facing in Facing::ALL {
                let room = map.read(&images, map.uv(place, facing));
                let own = map.read(&images, map.lamp_uv(0, place, facing));
                let exposure = Exposure::default().exposure();
                let shown = own * map.lamp_material(0).emissive.to_vec3() * exposure;
                let want = room * plain.emissive.to_vec3() * exposure + glow.to_vec3() * level;
                let off = (shown - want).abs().max_element();
                assert!(off < 0.01, "{place:?} {facing:?}: {shown} statt {want}");
            }
        }
    }
    // Im Arbeitslicht ist jede Lampe aus.
    map.paint(&mut images, |_, _| LinearRgba::BLACK);
    assert_eq!(map.seen(&images, 0, here), (0.0, LinearRgba::BLACK));
}

/// Nur die genannten Orte ändern sich, auch in den Zeilen der Lampen; die anderen werden
/// gar nicht erst gefragt.
#[test]
fn nur_geaenderte_orte_werden_gerechnet() {
    let (_, spaces) = mini();
    let mut images = Assets::<Image>::default();
    let lamp = StandardMaterial {
        emissive: LinearRgba::rgb(2.2, 1.87, 1.21),
        ..default()
    };
    let map = LightMap::with_lamps(&mut images, rooms(&spaces), [lamp]);
    let places: Vec<_> = map.places().collect();
    let white = |place, _| {
        assert_eq!(place, places[2]);
        LinearRgba::WHITE
    };
    assert!(map.paint_lamps(&mut images, |i| i == 2, white, |_| 1.0));
    for (i, &place) in places.iter().enumerate() {
        let want = if i == 2 { Vec3::ONE } else { Vec3::ZERO };
        for facing in Facing::ALL {
            let [room, lamp] = [map.uv(place, facing), map.lamp_uv(0, place, facing)]
                .map(|uv| map.read(&images, uv));
            assert!(
                (room - want).abs().max_element() < 1e-3,
                "{place:?}: {room}"
            );
            assert!(
                (lamp - want).abs().max_element() < 1e-3,
                "{place:?}: {lamp}"
            );
        }
    }
    assert!(!map.paint_lamps(&mut images, |i| i == 2, white, |_| 1.0));
}
