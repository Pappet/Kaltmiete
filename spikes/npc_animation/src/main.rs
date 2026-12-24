//! Spike NPC-Animation (Wegwerf-Code): Ein Mann und eine Frau gehen zum
//! Stuhl, drehen sich um, setzen sich, stehen auf und gehen. Eine dritte
//! Figur liegt im Bett.
//!
//! - ohne Argument: Fenster, der Ablauf wiederholt sich
//! - `--shots ORDNER`: ohne Fenster, schreibt eine Bildserie

use std::{f32::consts::PI, path::PathBuf, time::Duration};

use bevy::{
    animation::AnimationPlayer,
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, save_to_disk},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};

/// Gehtempo im Spiel (Notiz 0038).
const SPEED: f32 = 1.875;
/// Tempo, für das `Walk_Loop` gemacht ist: 1,3 m Weg in 1,333 s.
const CLIP_SPEED: f32 = 0.975;
/// Startpunkt vor dem Stuhl (Meter).
const START_Z: f32 = 4.0;
const TURN: f32 = 0.45;
const SIT: f32 = 2.5;
const BLEND: Duration = Duration::from_millis(200);

const CLIPS: [&str; 6] = [
    "Idle_Loop",
    "Walk_Loop",
    "Sitting_Enter",
    "Sitting_Idle_Loop",
    "Sitting_Exit",
    "LayToIdle",
];
const IDLE: usize = 0;
const WALK: usize = 1;
const ENTER: usize = 2;
const SEATED: usize = 3;
const EXIT: usize = 4;
const LAY: usize = 5;

/// Bilder: Zeit im Ablauf, Kameraposition, Blickpunkt.
const SHOTS: [(f32, Vec3, Vec3); 9] = [
    (0.6, WIDE, LOOK),
    (1.35, SIDE, Vec3::new(0.0, 0.9, 2.2)),
    (1.55, WIDE, LOOK),
    (3.0, WIDE, LOOK),
    (3.6, SIDE_NEAR, SEAT),
    (5.2, SIDE_NEAR, SEAT),
    (5.4, WIDE, LOOK),
    (7.2, SIDE_NEAR, SEAT),
    (8.6, Vec3::new(4.6, 2.4, 1.9), Vec3::new(2.6, 0.5, 0.0)),
];
const WIDE: Vec3 = Vec3::new(3.0, 2.2, 5.6);
const LOOK: Vec3 = Vec3::new(0.4, 0.7, 0.8);
const SIDE: Vec3 = Vec3::new(-4.5, 1.2, 2.2);
const SIDE_NEAR: Vec3 = Vec3::new(-2.9, 0.9, 0.3);
const SEAT: Vec3 = Vec3::new(-0.6, 0.65, 0.15);

#[derive(Component)]
struct Figure {
    gltf: Handle<Gltf>,
    x: f32,
    /// Beinlänge relativ zur Clip-Quelle (Ausgabe von `retarget.py`).
    scale: f32,
    /// Abstand des Fußpunkts vor der Stuhlmitte beim Sitzen.
    slot: f32,
    lying: bool,
}

/// Verbindung zum Player, sobald die Szene steht.
#[derive(Component)]
struct Rig {
    player: Entity,
    nodes: Vec<AnimationNodeIndex>,
    current: Option<usize>,
}

#[derive(Resource, Default)]
struct Clock(f32);

#[derive(Resource)]
struct Series {
    dir: PathBuf,
    target: Handle<Image>,
    next: usize,
    idle: u32,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = match args.get(1).map(String::as_str) {
        Some("--shots") => Some(PathBuf::from(args.get(2).expect("--shots ORDNER"))),
        _ => None,
    };
    let assets = AssetPlugin {
        file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/../..").into(),
        ..default()
    };
    let render = RenderPlugin {
        synchronous_pipeline_compilation: true,
        ..default()
    };
    let plugins = DefaultPlugins.set(assets).set(render);
    let mut app = App::new();
    if let Some(dir) = &dir {
        std::fs::create_dir_all(dir).expect("Ordner anlegbar");
        app.add_plugins(
            plugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
            16_666_667,
        )));
    } else {
        app.add_plugins(plugins);
    }
    app.insert_resource(ClearColor(Color::srgb(0.62, 0.68, 0.74)))
        .insert_resource(GlobalAmbientLight {
            brightness: 500.0,
            ..default()
        })
        .init_resource::<Clock>()
        .add_systems(Startup, setup)
        .add_systems(Update, (connect, act, shoot).chain());
    if let Some(dir) = dir {
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    1280,
                    720,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(Series {
            dir,
            target,
            next: 0,
            idle: 0,
        });
    }
    app.run();
}

fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    series: Option<Res<Series>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut cam = commands.spawn((
        Camera3d::default(),
        Transform::from_translation(WIDE).looking_at(LOOK, Vec3::Y),
    ));
    if let Some(series) = series {
        cam.insert(RenderTarget::Image(series.target.clone().into()));
    }
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            illuminance: 7000.0,
            ..default()
        },
        Transform::from_xyz(3.0, 6.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 14.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.55, 0.52, 0.48))),
    ));
    let prop = |name: &str| {
        WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(name.to_owned())))
    };
    for x in [-0.6, 0.6] {
        commands.spawn((
            prop("assets/props/furniture/chair.glb"),
            Transform::from_xyz(x, 0.0, 0.0),
        ));
    }
    commands.spawn((
        prop("assets/props/furniture/bed.glb"),
        Transform::from_xyz(2.6, 0.0, 0.0),
    ));
    for (file, x, scale, lying) in [
        ("man", -0.6, 1.042, false),
        ("woman", 0.6, 1.160, false),
        ("man", 2.6, 1.042, true),
    ] {
        let path = format!("spikes/npc_animation/out/{file}.glb");
        commands.spawn((
            Figure {
                gltf: assets.load(path.clone()),
                x,
                scale,
                slot: 0.25 * scale,
                lying,
            },
            prop(&path),
            Transform::from_xyz(x, 0.0, START_Z),
        ));
    }
}

/// Hängt den Animationsgraphen an, sobald Szene und Clips geladen sind.
fn connect(
    mut commands: Commands,
    figures: Query<(Entity, &Figure), Without<Rig>>,
    children: Query<&Children>,
    players: Query<(), With<AnimationPlayer>>,
    gltfs: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
) {
    for (entity, figure) in &figures {
        let Some(gltf) = gltfs.get(&figure.gltf) else {
            continue;
        };
        let Some(player) = children
            .iter_descendants(entity)
            .find(|e| players.contains(*e))
        else {
            continue;
        };
        let clips = CLIPS.map(|c| gltf.named_animations[c].clone());
        let (graph, nodes) = AnimationGraph::from_clips(clips);
        commands.entity(player).insert((
            AnimationGraphHandle(graphs.add(graph)),
            AnimationTransitions::new(),
        ));
        commands.entity(entity).insert(Rig {
            player,
            nodes,
            current: None,
        });
    }
}

/// Clip, Position vor dem Stuhl und Drehung zum Zeitpunkt `t`. Die Figuren
/// schauen in Ruhe nach +Z.
fn script(t: f32, slot: f32) -> (usize, f32, f32) {
    let walk = (START_Z - slot) / SPEED;
    let mut t = t - 0.5;
    if t < 0.0 {
        return (IDLE, START_Z, PI);
    }
    if t < walk {
        return (WALK, START_Z - SPEED * t, PI);
    }
    t -= walk;
    if t < TURN {
        return (IDLE, slot, PI * (1.0 - t / TURN));
    }
    t -= TURN;
    for (clip, len) in [(ENTER, 1.3), (SEATED, SIT), (EXIT, 1.033)] {
        if t < len {
            return (clip, slot, 0.0);
        }
        t -= len;
    }
    if t < walk {
        return (WALK, slot + SPEED * t, 0.0);
    }
    (IDLE, START_Z, 0.0)
}

fn act(
    time: Res<Time>,
    mut clock: ResMut<Clock>,
    series: Option<Res<Series>>,
    mut figures: Query<(&Figure, &mut Rig, &mut Transform)>,
    mut players: Query<(&mut AnimationPlayer, &mut AnimationTransitions)>,
) {
    if figures.iter().count() < 3 {
        return;
    }
    clock.0 += time.delta_secs();
    if series.is_none() && clock.0 > 11.0 {
        clock.0 = 0.0;
    }
    for (figure, mut rig, mut tf) in &mut figures {
        let Ok((mut player, mut transitions)) = players.get_mut(rig.player) else {
            continue;
        };
        let (clip, z, yaw) = if figure.lying {
            // Liegefläche etwa 0,55 m hoch, Kopf am Kopfteil (−Z).
            tf.translation.y = 0.58;
            (LAY, 0.15, 0.0)
        } else {
            script(clock.0, figure.slot)
        };
        tf.translation.x = figure.x;
        tf.translation.z = z;
        tf.rotation = Quat::from_rotation_y(yaw);
        if rig.current == Some(clip) {
            continue;
        }
        let blend = match (rig.current, clip) {
            (None, _) | (Some(ENTER), SEATED) | (Some(SEATED), EXIT) => Duration::ZERO,
            _ => BLEND,
        };
        let active = transitions.play(&mut player, rig.nodes[clip], blend);
        match clip {
            WALK => {
                active
                    .set_speed(SPEED / (CLIP_SPEED * figure.scale))
                    .repeat();
            }
            IDLE | SEATED => {
                active.repeat();
            }
            LAY => {
                active.set_speed(0.0);
            }
            _ => {}
        }
        rig.current = Some(clip);
    }
}

fn shoot(
    mut commands: Commands,
    clock: Res<Clock>,
    series: Option<ResMut<Series>>,
    mut cam: Single<&mut Transform, With<Camera3d>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut series) = series else {
        return;
    };
    let Some(&(at, pos, look)) = SHOTS.get(series.next) else {
        // Nachlauf, bis die letzten Bilder geschrieben sind.
        series.idle += 1;
        if series.idle > 120 {
            exit.write(AppExit::Success);
        }
        return;
    };
    if clock.0 < at {
        return;
    }
    **cam = Transform::from_translation(pos).looking_at(look, Vec3::Y);
    let path = series.dir.join(format!("{:02}.png", series.next));
    commands
        .spawn(Screenshot::image(series.target.clone()))
        .observe(save_to_disk(path));
    series.next += 1;
}
