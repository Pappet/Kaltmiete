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
    app::PluginsState,
    audio::AudioPlugin,
    camera::RenderTarget,
    log::LogPlugin,
    mesh::VertexAttributeValues,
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
use city_graybox::{GrayBox, Graybox, Space, lit_faces};

use crate::camera::{CamPoint, named_points};
use crate::graybox::{GrayPart, Look, ViewCut, segment_hits_box};
use crate::walk_tests::registry;

const ROOM: &str = "a_flat_4_living";
const SIZE: UVec2 = UVec2::new(640, 360);

/// Graubox von `mini` mit Räumen und Außenzonen.
fn mini() -> (Graybox, Vec<Space>) {
    let reg = registry();
    let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
    let (def, layout) = (def.unwrap(), layout.unwrap());
    let (spaces, _) = city_graybox::spaces(def, layout);
    (city_graybox::build(def, layout), spaces)
}

fn rooms(spaces: &[Space]) -> impl Iterator<Item = PlaceId> {
    spaces.iter().filter(|s| !s.is_outdoor()).map(|s| s.place)
}

fn uvs(mesh: &Mesh) -> &[[f32; 2]] {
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
    assert_eq!(sorted.len(), 64);
    let texel = |place: Option<PlaceId>, row: usize| {
        let room = place.and_then(|p| sorted.iter().position(|&s| s == p));
        let column = room.map_or(0, |i| i + 1);
        [(column as f32 + 0.5) / 65.0, (row as f32 + 0.5) / 6.0]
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
    assert_eq!(seen.len(), 65);

    // Quader am Stück: die Zeile passt zur Normalen. Außenzonen sind draußen.
    let street = spaces.iter().find(|s| s.is_outdoor()).unwrap().place;
    for (place, want) in [(Some(sorted[7]), Some(sorted[7])), (Some(street), None)] {
        let mesh = map.cuboids_mesh(&[[[0.0; 3], [1.0; 3]], [[2.0; 3], [3.0; 3]]], place);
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
    let at = UVec2::new((u * 65.0) as u32, (v * 6.0) as u32);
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
struct Studio {
    app: App,
    camera: Entity,
    target: Handle<Image>,
    map: Option<LightMap>,
}

#[derive(Resource, Default)]
struct Captured(Option<Image>);

/// Bild als Pixel, zeilenweise.
type Pixels = Vec<[u8; 3]>;

impl Studio {
    /// `textured`: mit Lichttextur, sonst wie im Spiel bisher. `bindless`: die
    /// Materialien teilen sich Bindungen, soweit die Grafikkarte das kann.
    fn new(textured: bool, bindless: bool, ambient: GlobalAmbientLight) -> Self {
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
        .insert_resource(ClearColor(crate::SKY))
        .insert_resource(ambient)
        .init_resource::<Captured>()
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
                )
            })
        });
        world.insert_resource(cut);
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

    fn paint(&mut self, light: impl Fn(Option<PlaceId>, Facing) -> LinearRgba) -> bool {
        let mut images = self.app.world_mut().resource_mut::<Assets<Image>>();
        self.map.as_ref().unwrap().paint(&mut images, light)
    }

    fn look(&mut self, view: &View) {
        let world = self.app.world_mut();
        *world.get_mut::<Transform>(self.camera).unwrap() = view.cam.transform();
        let mut cut = world.resource_mut::<ViewCut>();
        (cut.floor, cut.covers) = (view.floor, view.covers);
    }

    /// Ein Bild nach ein paar Frames, `name` ist die Datei in `LICHT_BILDER`.
    fn shoot(&mut self, name: &str) -> Pixels {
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

struct View {
    name: &'static str,
    cam: CamPoint,
    floor: Option<i8>,
    covers: bool,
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
const DARK: GlobalAmbientLight = GlobalAmbientLight {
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

/// Weiße Texel sind so hell wie weißes Umgebungslicht, Texel in seiner Farbe so
/// hell wie das Umgebungslicht des Spiels. Auch Scheiben.
#[test]
#[ignore = "zeichnet, braucht Grafikkarte oder Lavapipe"]
fn weisses_texel_ist_so_hell_wie_umgebungslicht() {
    let mut textured = Studio::new(true, true, DARK);
    for (label, color) in [("weiss", Color::WHITE), ("spiel", AMBIENT_COLOR)] {
        let ambient = GlobalAmbientLight {
            color,
            brightness: AMBIENT_BRIGHTNESS,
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
