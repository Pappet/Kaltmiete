//! Testszene des Schichtmaterials (Notiz 0069): Wand mit Fenster und Dach, Gehweg, Mülltonne
//! und ein Herd vom Sperrmüll.
//!
//! ```text
//! ./scripts/build-assets.sh   # einmal, für die beiden Modelle
//! cargo run --release -p city_materials --example schichten
//! cargo run --release -p city_materials --example schichten -- --bilder ORDNER
//! ```
//!
//! Tasten: `1` bis `9` Zustand (1 = verfallen, 9 = gut), `I` `J` `K` `L` schieben die Tonne,
//! `N` neues Zufallsmuster, Pfeile und `W`/`S` bewegen die Kamera, `Q`/`E` ihre Höhe.
//! `--bilder` rendert ohne Fenster eine feste Reihe von Bildern und endet.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bevy::{
    app::ScheduleRunnerPlugin,
    asset::AssetPlugin,
    camera::RenderTarget,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use city_content::materials::MaterialsDef;
use city_materials::{Kind, Layered, LayeredMaterialPlugin, LayeredModel, Source, Zone};

const WALL_HEIGHT: f32 = 3.4;
const BIN_AT: Vec3 = Vec3::new(-1.7, 0.0, 0.6);

/// Ein Bild der Reihe: Name, Kamera, Blickpunkt, Zustand, Ort der Tonne.
type Shot = (&'static str, Vec3, Vec3, f32, Vec3);

const SHOTS: [Shot; 7] = {
    const EYE: Vec3 = Vec3::new(-0.6, 1.7, 6.2);
    const MID: Vec3 = Vec3::new(0.2, 1.75, 0.0);
    [
        ("1_gut", EYE, MID, 0.95, BIN_AT),
        ("2_abgenutzt", EYE, MID, 0.45, BIN_AT),
        ("3_verfallen", EYE, MID, 0.05, BIN_AT),
        (
            "4_tonne",
            Vec3::new(-1.2, 1.9, 3.0),
            Vec3::new(-1.6, 0.2, 0.5),
            0.75,
            BIN_AT,
        ),
        (
            "5_tonne_verschoben",
            Vec3::new(-1.2, 1.9, 3.0),
            Vec3::new(-1.6, 0.2, 0.5),
            0.75,
            Vec3::new(-0.4, 0.0, 1.0),
        ),
        (
            "6_herd",
            Vec3::new(2.0, 1.35, 1.9),
            Vec3::new(2.55, 0.5, 0.4),
            0.25,
            BIN_AT,
        ),
        (
            "7_nah",
            Vec3::new(0.5, 1.2, 1.2),
            Vec3::new(1.0, 0.75, 0.0),
            0.35,
            BIN_AT,
        ),
    ]
};

#[derive(Component)]
struct Bin;

/// Bilder ohne Fenster.
#[derive(Resource)]
struct Series {
    dir: PathBuf,
    target: RenderTarget,
    next: usize,
    /// Frames seit dem Umbau der Szene, vorher seit dem Start.
    waited: u32,
    staged: bool,
    busy: bool,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shots = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => None,
        ["--bilder", dir] => Some(PathBuf::from(dir)),
        _ => {
            eprintln!("Aufruf: schichten [--bilder ORDNER]");
            return ExitCode::from(2);
        }
    };
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let def = match MaterialsDef::load(assets.join("materials/materials.ron")) {
        Ok(def) => def,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    for model in ["props/street/trash_bin.glb", "props/kitchen/stove.glb"] {
        if !assets.join(model).exists() {
            eprintln!("{model} fehlt, zuerst ./scripts/build-assets.sh ausführen");
            return ExitCode::from(2);
        }
    }
    if let Some(dir) = &shots
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("{}: {e}", dir.display());
        return ExitCode::from(2);
    }

    let mut app = App::new();
    let plugins = DefaultPlugins
        .set(RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..default()
        })
        .set(AssetPlugin {
            file_path: assets.to_string_lossy().into_owned(),
            ..default()
        });
    if shots.is_some() {
        app.add_plugins(
            plugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::default());
    } else {
        app.add_plugins(plugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Kaltmiete – Schichtmaterial".into(),
                ..default()
            }),
            ..default()
        }));
    }
    app.add_plugins(LayeredMaterialPlugin(def))
        .insert_resource(ClearColor(Color::srgb(0.20, 0.23, 0.27)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.72, 0.80, 0.92),
            brightness: 420.0,
            ..default()
        })
        .add_systems(Startup, spawn_scene);
    match shots {
        Some(dir) => {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            let format = TextureFormat::Rgba8UnormSrgb;
            let image = images.add(Image::new_target_texture(1280, 720, format, None));
            let target = RenderTarget::Image(image.into());
            app.insert_resource(Series {
                dir,
                target,
                next: 0,
                waited: 0,
                staged: false,
                busy: false,
            })
            .add_systems(Update, take_series);
        }
        None => {
            app.add_systems(Update, controls);
        }
    }
    let exit = app.run();
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

/// Unsichtbarer Quader, der auf seine Umgebung wirkt.
fn source(kind: &str, min: Vec3, max: Vec3) -> (Source, Transform) {
    let kind = kind.into();
    let zone = Zone::default();
    (
        Source {
            kind,
            min,
            max,
            zone,
        },
        Transform::default(),
    )
}

fn spawn_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut plain: ResMut<Assets<StandardMaterial>>,
    assets: Res<AssetServer>,
    series: Option<Res<Series>>,
) {
    let mut block = |min: Vec3, max: Vec3| {
        let size = max - min;
        (
            Mesh3d(meshes.add(Cuboid::new(size.x, size.y, size.z))),
            Transform::from_translation((min + max) / 2.0),
        )
    };
    let v = Vec3::new;

    // Wand aus vier Stücken um das Fenster. Das Raster liegt in der Welt, also ohne Naht.
    let (left, right, sill, lintel) = (0.5, 1.7, 0.95, 2.35);
    for (min, max) in [
        (v(-4.0, 0.0, -0.3), v(left, WALL_HEIGHT, 0.0)),
        (v(right, 0.0, -0.3), v(3.6, WALL_HEIGHT, 0.0)),
        (v(left, 0.0, -0.3), v(right, sill, 0.0)),
        (v(left, lintel, -0.3), v(right, WALL_HEIGHT, 0.0)),
    ] {
        let wall = Layered::new(Kind::Surface("altbau_wall".into()), 0.45, 4);
        commands.spawn((block(min, max), wall));
    }
    let walk = Layered::new(Kind::Surface("sidewalk".into()), 0.45, 2);
    commands.spawn((block(v(-6.0, -0.2, -0.3), v(6.0, 0.0, 5.5)), walk));

    // Dachschräge mit eigenem Raster.
    let roof = Mesh3d(meshes.add(Cuboid::new(8.2, 0.12, 2.6)));
    let slope = Transform::from_xyz(-0.2, WALL_HEIGHT + 0.55, -0.75)
        .with_rotation(Quat::from_rotation_x(0.62));
    let tiles = Layered::new(Kind::TiltedSurface("tiled_roof".into()), 0.45, 6);
    commands.spawn((roof, slope, tiles));

    // Fenster: Rahmen und Blech tragen nur Auflagen, die Scheibe leuchtet matt.
    let mut block = |min: Vec3, max: Vec3| {
        let size = max - min;
        (
            Mesh3d(meshes.add(Cuboid::new(size.x, size.y, size.z))),
            Transform::from_translation((min + max) / 2.0),
        )
    };
    let wood = plain.add(StandardMaterial {
        base_color: Color::srgb(0.46, 0.42, 0.34),
        perceptual_roughness: 0.8,
        ..default()
    });
    let steel = plain.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.43, 0.43),
        perceptual_roughness: 0.6,
        ..default()
    });
    let pane = plain.add(StandardMaterial {
        base_color: Color::srgb(0.10, 0.09, 0.07),
        emissive: LinearRgba::rgb(0.55, 0.30, 0.09),
        perceptual_roughness: 0.2,
        ..default()
    });
    let mid = f32::midpoint(left, right);
    let glass = block(v(left, sill, -0.2), v(right, lintel, -0.18));
    commands.spawn((glass, MeshMaterial3d(pane)));
    for (min, max) in [
        (v(left, sill, -0.2), v(left + 0.07, lintel, -0.12)),
        (v(right - 0.07, sill, -0.2), v(right, lintel, -0.12)),
        (v(left, lintel - 0.07, -0.2), v(right, lintel, -0.12)),
        (v(left, sill, -0.2), v(right, sill + 0.08, -0.12)),
        (v(mid - 0.05, sill, -0.2), v(mid + 0.05, lintel, -0.11)),
        (v(left, 1.85, -0.2), v(right, 1.92, -0.11)),
    ] {
        let frame = Layered::new(Kind::Prop("window_frame".into()), 0.45, 9);
        commands.spawn((block(min, max), MeshMaterial3d(wood.clone()), frame));
    }
    let ledge = Layered::new(Kind::Prop("zinc_steel".into()), 0.45, 9);
    let (min, max) = (
        v(left - 0.06, sill - 0.04, -0.12),
        v(right + 0.06, sill + 0.01, 0.07),
    );
    commands.spawn((block(min, max), MeshMaterial3d(steel), ledge));

    // Was die Umgebung beeinflusst.
    commands.spawn(source("window_sill", min, max));
    commands.spawn(source(
        "roof_edge",
        v(-4.0, WALL_HEIGHT - 0.05, 0.0),
        v(3.6, WALL_HEIGHT, 0.0),
    ));
    commands.spawn(source("roof_drip", v(-4.2, -0.05, 0.42), v(3.8, 0.0, 0.46)));
    commands.spawn(source("wall_base", v(-4.0, -0.1, -0.3), v(3.6, 0.0, 0.0)));
    for x in [-4.0, 3.6] {
        let corner = source("wall_corner", v(x, 0.0, 0.0), v(x, WALL_HEIGHT, 0.0));
        commands.spawn(corner);
    }

    let model =
        |path: &'static str| WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(path)));
    commands.spawn((
        Bin,
        model("props/street/trash_bin.glb"),
        Transform::from_translation(BIN_AT).with_rotation(Quat::from_rotation_y(0.12)),
        LayeredModel {
            condition: 0.45,
            seed: 12,
        },
        Source {
            kind: "trash_bin".into(),
            min: v(-0.29, 0.0, -0.36),
            max: v(0.29, 1.0, 0.36),
            zone: Zone::default(),
        },
    ));
    commands.spawn((
        model("props/kitchen/stove.glb"),
        Transform::from_xyz(2.65, 0.0, 0.5).with_rotation(Quat::from_rotation_y(-0.2)),
        LayeredModel {
            condition: 0.45,
            seed: 21,
        },
        Source {
            kind: "stove".into(),
            min: v(-0.3, 0.0, -0.3),
            max: v(0.3, 0.86, 0.3),
            zone: Zone::default(),
        },
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 2_600.0,
            color: Color::srgb(0.86, 0.90, 1.0),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-4.0, 6.0, 7.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.70, 0.36),
            intensity: 190_000.0,
            range: 9.0,
            ..default()
        },
        Transform::from_xyz(3.0, 3.0, 2.8),
    ));
    let (_, eye, target, ..) = SHOTS[1];
    let mut camera = commands.spawn((
        Camera3d::default(),
        Msaa::Sample4,
        Transform::from_translation(eye).looking_at(target, Vec3::Y),
    ));
    if let Some(series) = series {
        camera.insert(series.target.clone());
    }
}

fn set_condition(
    value: f32,
    parts: &mut Query<&mut Layered>,
    models: &mut Query<&mut LayeredModel>,
) {
    for mut part in parts {
        part.condition = value;
    }
    for mut model in models {
        model.condition = value;
    }
}

fn take_series(
    mut commands: Commands,
    mut series: ResMut<Series>,
    mut parts: Query<&mut Layered>,
    mut models: Query<&mut LayeredModel>,
    mut camera: Single<&mut Transform, (With<Camera3d>, Without<Bin>)>,
    mut bin: Single<&mut Transform, With<Bin>>,
    mut exit: MessageWriter<AppExit>,
) {
    if series.busy {
        return;
    }
    let Some(&(name, eye, target, condition, bin_at)) = SHOTS.get(series.next) else {
        exit.write(AppExit::Success);
        return;
    };
    // Mülltonne und Herd bestehen aus mehreren Teilen, die nach dem Laden erscheinen.
    let loaded = parts
        .iter()
        .filter(|p| matches!(&p.kind, Kind::Prop(n) if n != "window_frame" && n != "zinc_steel"))
        .count();
    if loaded < 6 {
        series.waited += 1;
        if series.waited > 3_000 {
            error!("Die Modelle laden nicht");
            exit.write(AppExit::error());
        }
        return;
    }
    if !series.staged {
        series.staged = true;
        series.waited = 0;
        set_condition(condition, &mut parts, &mut models);
        **camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
        bin.translation = bin_at;
    }
    series.waited += 1;
    if series.waited < 8 {
        return;
    }
    series.busy = true;
    let path = series.dir.join(format!("{name}.png"));
    commands
        .spawn(Screenshot(series.target.clone()))
        .observe(save_to_disk(path))
        .observe(|_: On<ScreenshotCaptured>, mut series: ResMut<Series>| {
            series.busy = false;
            series.staged = false;
            series.next += 1;
        });
}

fn controls(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut parts: Query<&mut Layered>,
    mut models: Query<&mut LayeredModel>,
    mut camera: Single<&mut Transform, (With<Camera3d>, Without<Bin>)>,
    mut bin: Single<&mut Transform, With<Bin>>,
) {
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    if let Some(i) = digits.iter().position(|&k| keys.just_pressed(k)) {
        set_condition(i as f32 / 8.0, &mut parts, &mut models);
    }
    if keys.just_pressed(KeyCode::KeyN) {
        for mut part in &mut parts {
            part.seed = part.seed.wrapping_add(1);
        }
    }
    let axis =
        |plus, minus| f32::from(i8::from(keys.pressed(plus)) - i8::from(keys.pressed(minus)));
    let dt = time.delta_secs();
    let push = Vec3::new(
        axis(KeyCode::KeyL, KeyCode::KeyJ),
        0.0,
        axis(KeyCode::KeyK, KeyCode::KeyI),
    );
    if push != Vec3::ZERO {
        bin.translation += push * dt;
    }
    let turn = axis(KeyCode::ArrowLeft, KeyCode::ArrowRight) * dt;
    camera.rotate_y(turn);
    let ahead = camera.forward() * axis(KeyCode::KeyW, KeyCode::KeyS)
        + camera.right() * axis(KeyCode::KeyD, KeyCode::KeyA)
        + Vec3::Y * axis(KeyCode::KeyE, KeyCode::KeyQ);
    camera.translation += ahead * dt * 2.0;
}
