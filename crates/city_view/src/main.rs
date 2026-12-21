//! 3D-Frontend: das Mini-Viertel als Graubox mit der laufenden Simulation
//! (Aufgaben 3.1a und 3.3).
//!
//! Lädt Content und Szenario wie `city_monitor` (`Registry::load_dir`,
//! `ScenarioDef::load` oder `ad_hoc("mini", 1, 1)`), baut mit `city_graybox`
//! die Geometrie und zeigt sie im Beobachtermodus: ohne Decken und Dächer,
//! mit Stockwerk-Schnitt (siehe [`graybox`]). Die Simulation läuft als
//! Ressource und wird nach Zeitfaktor getaktet ([`bridge`]).
//!
//! Aufnahme aus dem Container (Lavapipe, ohne X-Server):
//! `city_view --headless --screenshot bild.png --cam uebersicht --size 1280x720`.

mod agents;
mod args;
mod bridge;
mod camera;
mod capture;
mod graybox;
mod hud;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap},
    prelude::*,
    render::{RenderPlugin, render_resource::TextureFormat},
    time::TimeUpdateStrategy,
    window::{ExitCondition, WindowResolution},
    winit::WinitPlugin,
};
use city_content::{Registry, ScenarioDef};
use city_physics::prelude::*;
use city_scene::SceneLayout;
use city_sim::SimWorld;

use args::Args;
use bridge::{BridgePlugin, BridgeSet, Clockwork, Content, Sim};
use camera::CamPoint;
use capture::{CapturePlugin, CaptureRequest, OffscreenTarget};

/// Himmel: hell, damit Kanten der Häuser vor ihm gut zu sehen sind.
const SKY: Color = Color::srgb(0.70, 0.80, 0.90);

/// Startparameter für `setup`.
#[derive(Resource)]
struct Start {
    args: Args,
    cam: CamPoint,
}

/// Content-Verzeichnis: `--content`, sonst `content` im Workspace (damit
/// `cargo run -p city_view` aus jedem Verzeichnis läuft), sonst `content`.
fn content_dir(args: &Args) -> PathBuf {
    if let Some(dir) = &args.content {
        return dir.clone();
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    if workspace.is_dir() {
        workspace
    } else {
        PathBuf::from("content")
    }
}

/// Content, Szenario und Simulation laden und bis zum Start vorspulen.
fn load(args: &Args) -> Result<(Content, SimWorld), String> {
    let dir = content_dir(args);
    let mut registry = Registry::load_dir(&dir)
        .map_err(|e| format!("Content-Fehler in {}: {e}", dir.display()))?;
    let scenario = match &args.scenario {
        Some(path) => ScenarioDef::load(path)
            .map_err(|e| format!("Szenario-Fehler in {}: {e}", path.display()))?,
        None => ScenarioDef::ad_hoc("mini", 1, 1),
    };
    scenario
        .apply(&mut registry)
        .map_err(|e| format!("Szenario-Fehler: {e}"))?;
    let district = scenario.district.clone();
    let layout = SceneLayout::from_registry(&registry, &district)
        .ok_or_else(|| format!("Viertel `{district}` fehlt im Content"))?;
    let mut sim = SimWorld::new(scenario.seed, &registry);
    for d in scenario.districts() {
        sim.populate_district(&registry, &d)
            .map_err(|e| format!("Viertel `{d}`: {e}"))?;
    }
    let start = args.start_time();
    let t0 = std::time::Instant::now();
    sim.run_until(start, true);
    eprintln!(
        "Szenario `{}`, Seed {}, vorgespult bis {} in {:?}",
        scenario.name,
        scenario.seed,
        city_scene::clock_text(sim.now()),
        t0.elapsed()
    );
    Ok((
        Content {
            registry,
            district,
            layout,
        },
        sim,
    ))
}

fn main() -> ExitCode {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let cam = match args.cam.as_deref() {
        Some(text) => match camera::parse_cam(text) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        },
        None => camera::named_points()[0].1,
    };
    let (content, mut sim) = match load(&args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    // Im Aufnahme-Modus steht die Simulation (Entwurf §1.7): kein Takt und
    // kein Intent. Sonst geht der Start-Zeitfaktor als Intent an die
    // Simulation.
    let mut clock = Clockwork::new(args.scale);
    if args.screenshot.is_some() {
        clock.held = true;
    } else {
        clock.set_scale(&mut sim, args.scale);
    }
    // Ein altes Bild darf nicht als neues durchgehen.
    if let Some(path) = &args.screenshot {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            eprintln!("Verzeichnis {} nicht anlegbar: {e}", dir.display());
            return ExitCode::from(2);
        }
        if path.exists()
            && let Err(e) = std::fs::remove_file(path)
        {
            eprintln!("Altes Bild {} nicht löschbar: {e}", path.display());
            return ExitCode::from(2);
        }
    }

    let mut app = App::new();
    // Immer synchron kompilieren: Mit asynchroner Kompilierung zeigen die
    // ersten Frames ohne Fehlermeldung ein Schwarz- oder Leerbild (render.md).
    let render = RenderPlugin {
        synchronous_pipeline_compilation: true,
        ..default()
    };
    if args.headless {
        app.add_plugins(
            DefaultPlugins
                .set(render)
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO))
        // Feste Schrittweite statt Wanduhr: Ohne Fenster hängt so kein Bild
        // davon ab, wie schnell Lavapipe rendert.
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
            16_666_667,
        )));
    } else {
        app.add_plugins(DefaultPlugins.set(render).set(WindowPlugin {
            primary_window: Some(Window {
                title: "Kaltmiete – Graubox".into(),
                resolution: WindowResolution::new(args.width, args.height),
                ..default()
            }),
            ..default()
        }));
    }
    if let Some(path) = &args.screenshot {
        app.add_plugins(CapturePlugin(CaptureRequest {
            path: path.clone(),
            min_frames: args.frames,
            started: std::time::Instant::now(),
            sky: SKY,
        }));
    }
    let shot = args.screenshot.clone();
    app.add_plugins(CityPhysicsPlugin)
        .insert_resource(ClearColor(SKY))
        // 2048 statt 4096, mit Blick auf 60 FPS auf der integrierten
        // Radeon 890M; für die Graubox reicht die Auflösung.
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.85, 0.90, 1.0),
            brightness: 500.0,
            ..default()
        })
        .insert_resource(Sim(sim))
        .insert_resource(content)
        .insert_resource(clock)
        .add_plugins((BridgePlugin, agents::AgentsPlugin, hud::HudPlugin))
        .insert_resource(Start { args, cam })
        .add_systems(Startup, (setup, hud::spawn).chain())
        .add_systems(
            Update,
            (
                bridge::clock_keys.in_set(BridgeSet::Input),
                (graybox::cut_keys, graybox::apply_cut).chain(),
                camera::fly,
            ),
        );
    let exit = app.run();

    match shot {
        Some(path) => finish_capture(&path, &exit),
        None if exit.is_success() => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

/// Exit-Code der Aufnahme: nur mit geschriebenem, nicht leerem Bild 0.
fn finish_capture(path: &Path, exit: &AppExit) -> ExitCode {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match (exit.is_success(), size) {
        (true, n) if n > 0 => ExitCode::SUCCESS,
        (true, _) => {
            eprintln!(
                "Kein Bild in {} (Render-Fehler oder nicht schreibbar)",
                path.display()
            );
            ExitCode::from(3)
        }
        (false, _) => {
            eprintln!("Aufnahme fehlgeschlagen ({exit:?})");
            ExitCode::from(3)
        }
    }
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    start: Res<Start>,
    content: Res<Content>,
) {
    let reg = &content.registry;
    let district = content.district.as_str();
    let (Some(def), Some(layout)) = (reg.district(district), reg.district_layout(district)) else {
        unreachable!("in `load` geprüft");
    };
    let gb = city_graybox::build(def, layout);
    let cut = graybox::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        def,
        layout,
        &gb,
        graybox::ViewCut {
            floor: start.args.floor,
            covers: start.args.covers,
            levels: Vec::new(),
        },
    );
    commands.insert_resource(cut);

    // Sonne steil aus Westsüdwest, nicht achsparallel, damit Wände beider
    // Richtungen verschieden hell sind und Schatten in die Räume fallen.
    commands.spawn((
        DirectionalLight {
            illuminance: 4_000.0,
            shadow_maps_enabled: start.args.shadows,
            ..default()
        },
        Transform::from_xyz(-28.0, 80.0, 18.0).looking_at(Vec3::new(0.0, 0.0, 0.0), Vec3::Y),
        // Das ganze Viertel (etwa 66 × 46 m) liegt aus jedem Kamerapunkt
        // innerhalb von 180 m; zwei Stufen reichen.
        CascadeShadowConfigBuilder {
            num_cascades: 2,
            minimum_distance: 0.5,
            first_cascade_far_bound: 60.0,
            maximum_distance: 180.0,
            ..default()
        }
        .build(),
    ));
    // Schwaches Gegenlicht aus Nordost ohne Schatten, damit Nordwände
    // (Hofseite, Südseite der Straße) nicht nur vom Umgebungslicht leben.
    commands.spawn((
        DirectionalLight {
            illuminance: 1_200.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(20.0, 30.0, -40.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let msaa = match start.args.msaa {
        1 => Msaa::Off,
        _ => Msaa::Sample4,
    };
    let mut cam = commands.spawn((
        Camera3d::default(),
        msaa,
        start.cam.transform(),
        camera::FlyCam::new(&start.cam),
    ));
    if start.args.headless {
        let image = Image::new_target_texture(
            start.args.width,
            start.args.height,
            TextureFormat::Rgba8UnormSrgb,
            None,
        );
        let handle = images.add(image);
        cam.insert(RenderTarget::Image(handle.clone().into()));
        commands.insert_resource(OffscreenTarget(handle));
    }
}
