//! 3D-Frontend: das Mini-Viertel als Graubox mit Möbeln und der laufenden
//! Simulation (Aufgaben 3.1a, 3.1b und 3.3).
//!
//! Lädt Content und Szenario wie `city_monitor` (`Registry::load_dir`,
//! `ScenarioDef::load` oder `ad_hoc("mini", 1, 1)`), baut mit `city_graybox`
//! die Geometrie und zeigt sie im Beobachtermodus: ohne Decken und Dächer,
//! mit Stockwerk-Schnitt (siehe [`graybox`]), dazu Möbel und Slot-Marker
//! ([`furniture`]) und die statischen Kollider ([`colliders`]). Die Simulation läuft als
//! Ressource und wird nach Zeitfaktor getaktet ([`bridge`]). Wo der Spieler ist
//! oder der Beobachter hinsieht, gehen die Bewohner echte Wege ([`focus`]).
//!
//! Ohne Optionen wohnt der Spieler in der Bruchbude und beginnt dort zu Fuß
//! ([`player`], Notiz 0050); `--beobachter` zeigt das Viertel ohne Spieler. Welcher
//! Aufruf wie beginnt, steht in [`args::start_of`]. `Tab` wechselt zwischen First-Person
//! und Beobachter. In First-Person nennt ein Fadenkreuz das Möbel im Blick ([`aim`]), und
//! der Spieler wählt mit Tasten, was er damit tut ([`act`]).
//! Türen öffnen vor jedem, der kommt ([`doors`]); fremde Wohnungen und geschlossene
//! Läden sperren den Spieler aus ([`locks`]). Wer unter der Maus oder im Fadenkreuz
//! steht, den beschreibt ein Feld ([`inspect`]).
//!
//! Ohne Optionen beginnt es mit dem Startmenü ([`menu`]); nur dieses Spiel hat Spielstände
//! ([`session`], [`saves`], Notiz 0074). `--fp` beginnt ohne Menü und ohne Stände.
//!
//! `--record DATEI` schreibt die Fahrt auf, `city_headless --replay` spielt sie
//! nach ([`recorder`]).
//!
//! Aufnahme aus dem Container (Lavapipe, ohne X-Server):
//! `city_view --headless --screenshot bild.png --cam uebersicht --size 1280x720`,
//! Serien mit `--shots crates/city_view/shots/m3.txt --out DIR` ([`shots`]).
//! Möbel erscheinen als Modelle aus `assets/` ([`models`]), ohne GLB oder mit
//! `--kaesten` als Kästen. Bewohner sind Figuren ([`figures`]), ohne GLB oder mit
//! `--kapseln` Kapseln.
//! `--messen` misst die Bildrate in festen Szenen ([`measure`]).

mod act;
mod act_hud;
mod act_text;
mod agents;
mod aim;
mod args;
mod autopilot;
mod bridge;
mod camera;
mod capture;
mod colliders;
mod compass;
mod daylight;
mod doors;
mod entry;
mod figures;
mod focus;
mod frames;
mod furniture;
mod gig_crates;
mod gig_text;
mod glb;
mod glide;
mod graybox;
mod hands;
mod hud;
mod inspect;
mod intent_log;
mod keys;
mod lapse;
mod lapse_hud;
mod lapse_text;
mod light;
mod locks;
mod loose;
mod luggage;
mod measure;
mod menu;
mod menu_hud;
mod menu_text;
mod models;
mod player;
mod post;
mod post_hud;
mod post_text;
mod recap;
mod recap_hud;
mod recap_text;
mod recorder;
mod reload;
mod saves;
mod session;
mod shots;
mod shutter;
mod skin;
mod switches;
#[cfg(test)]
mod tenant_tests;
mod till;
mod till_flow;
mod till_hud;
mod till_text;
mod tram;
#[cfg(test)]
mod walk_tests;

use std::{
    borrow::Borrow,
    path::{Path, PathBuf},
    process::{ExitCode, Termination},
    sync::Arc,
    time::Duration,
};

use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{ImageRenderTarget, RenderTarget},
    light::DirectionalLightShadowMap,
    prelude::*,
    render::{RenderPlugin, render_resource::TextureFormat},
    time::TimeUpdateStrategy,
    window::{ExitCondition, WindowResolution},
    winit::WinitPlugin,
};
use city_content::materials::MaterialsDef;
use city_content::{PlayerStartDef, Registry, ScenarioDef, content_checksum};
use city_core::{Intent, LapseGoal, SimTime};
use city_materials::LayeredMaterialPlugin;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_physics::prelude::*;
use city_scene::SceneLayout;
use city_sim::player::run_up_line;
use city_sim::{SimWorld, object_id};

use args::{Args, PlayerChoice};
use bridge::{BridgePlugin, Clockwork, Content, CurrentScene, Sim};
use camera::{CamPoint, CamSpec, Follow};
use capture::{Act, CapturePlugin, CaptureRequest, Deed, OffscreenTarget, Shot, ShotCam};
use figures::FigureSet;
use measure::run::MeasurePlugin;
use menu::Menu;
use models::ModelSet;
use recorder::{Recorder, RecorderPlugin};
use session::Session;
use shots::{ActLine, ActSpec};

/// Startparameter für `setup`.
#[derive(Resource)]
struct Start {
    args: Args,
    cam: CamPoint,
}

/// Verzeichnis aus der Option, sonst `name` im Workspace (damit
/// `cargo run -p city_view` aus jedem Verzeichnis läuft), sonst `name`.
fn data_dir(given: &Option<PathBuf>, name: &str) -> PathBuf {
    if let Some(dir) = given {
        return dir.clone();
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = workspace.join(name);
    if dir.is_dir() { dir } else { name.into() }
}

fn content_dir(args: &Args) -> PathBuf {
    data_dir(&args.content, "content")
}

/// Wie [`load_with`], alle Möbel als Kästen: Kein Test hängt davon ab, ob in `assets/`
/// gerade GLBs liegen.
#[cfg(test)]
fn load(args: &Args, start: SimTime) -> Result<(Content, SimWorld, ScenarioDef), String> {
    load_with(args, start, |_| ModelSet::default())
        .map(|(content, sim, def, _)| (content, sim, def))
}

/// [`read_scenario`] und [`build`] in einem.
#[cfg(test)]
fn load_with(args: &Args, start: SimTime, models: impl FnOnce(&Registry) -> ModelSet) -> Built {
    build(args, read_scenario(args)?, start, models)
}

/// Modelle nach `--kaesten` und `--assets`.
fn read_models(args: &Args, registry: &Registry) -> ModelSet {
    match args.boxes {
        true => ModelSet::default(),
        false => ModelSet::load(registry, &data_dir(&args.assets, "assets")),
    }
}

/// Schichtmaterial nach `--graubox` und `--assets`. Ohne lesbare Datei bleiben die Flächen
/// einfarbig, und der Grund steht auf stderr.
fn read_materials(args: &Args) -> Option<MaterialsDef> {
    if args.plain {
        return None;
    }
    let path = data_dir(&args.assets, "assets").join("materials/materials.ron");
    MaterialsDef::load(&path)
        .map_err(|e| eprintln!("Kein Schichtmaterial, Flächen bleiben einfarbig: {e}"))
        .ok()
}

/// Figuren nach `--assets`; `None` mit `--kapseln` und wenn es keine einzige gibt.
/// Was fehlt, steht auf stderr, denn das Log von Bevy gibt es hier noch nicht.
fn read_figures(args: &Args) -> Option<FigureSet> {
    let (set, notes) = figures_and_notes(args);
    for line in notes {
        eprintln!("{line}");
    }
    set
}

/// Die Figuren und was der Start dazu meldet. Die Szenen einer Messung melden nichts, das
/// tut schon der Elternprozess.
fn figures_and_notes(args: &Args) -> (Option<FigureSet>, Vec<String>) {
    if args.capsules {
        return (None, Vec::new());
    }
    let assets = data_dir(&args.assets, "assets");
    let (set, mut notes) = FigureSet::load(&assets);
    if args.measure.as_ref().is_some_and(|m| m.scene.is_some()) {
        notes.clear();
    }
    ((set.count().0 > 0).then_some(set), notes)
}

/// Szenario nach `--scenario`, sonst das neue Spiel oder für Beobachter und Aufnahmen
/// `mini` mit Seed 1. Sein Feld `player` sagt danach, ob
/// es einen Spieler gibt; so steht es auch im Kopf einer Aufnahme.
fn read_scenario(args: &Args) -> Result<ScenarioDef, String> {
    let mut scenario = match &args.scenario {
        Some(path) => ScenarioDef::load(path)
            .map_err(|e| format!("Szenario-Fehler in {}: {e}", path.display()))?,
        // Das neue Spiel ist selbst eine Vorlage, damit es denselben Weg geht.
        None if args.player == PlayerChoice::Game && !args.captures() => {
            let path = data_dir(&None, "scenarios").join("start/neues_spiel.ron");
            ScenarioDef::load(&path)
                .map_err(|e| format!("Szenario-Fehler in {}: {e}", path.display()))?
        }
        None => ScenarioDef::ad_hoc("mini", 1, 1),
    };
    match args.player {
        // Eine Serie mit Spieler kann ein Szenario haben, das ihn schon beschreibt.
        PlayerChoice::Game => {
            scenario.player.get_or_insert_with(PlayerStartDef::default);
        }
        PlayerChoice::Scenario => {}
        PlayerChoice::None => {
            scenario.start = None;
            // Erwartungen und Eingaben des Szenarios nutzt die Ansicht nicht. Die des Spielers
            // lehnte `apply` ohne ihn ab.
            scenario.expectations.clear();
            scenario.intents.retain(|i| i.of_player().is_none());
            if scenario.player.take().is_some() {
                eprintln!("Den Spieler des Szenarios gibt es in diesem Lauf nicht");
            }
        }
    }
    Ok(scenario)
}

#[cfg(test)]
type Built = Result<(Content, SimWorld, ScenarioDef, ModelSet), String>;

/// Content eines Szenarios mit Wegen für Körper in LOD 0, noch ohne Simulation.
struct Stage {
    content: Content,
    nav: NavGeometry,
}

/// Lädt den Content, wendet das Szenario an und fragt `models` nach den Modellen dazu.
fn stage<M: Borrow<ModelSet>>(
    args: &Args,
    scenario: &ScenarioDef,
    models: impl FnOnce(&Registry) -> M,
) -> Result<(Stage, M), String> {
    let dir = content_dir(args);
    let mut registry = Registry::load_dir(&dir)
        .map_err(|e| format!("Content-Fehler in {}: {e}", dir.display()))?;
    scenario
        .apply(&mut registry)
        .map_err(|e| format!("Szenario-Fehler: {e}"))?;
    let district = scenario.district.clone();
    let missing = || format!("Viertel `{district}` fehlt im Content");
    let layout = SceneLayout::from_registry(&registry, &district).ok_or_else(missing)?;
    let (gb, furnishing) =
        city_graybox::furnish_registry(&registry, &district).ok_or_else(missing)?;
    let (Some(def), Some(plan)) = (
        registry.district(&district),
        registry.district_layout(&district),
    ) else {
        return Err(missing());
    };
    let geometry = city_graybox::nav_geometry(def, plan, &gb, &furnishing);
    let models = models(&registry);
    let set: &ModelSet = models.borrow();
    let layout = layout.with_nav_on(&geometry, &furnishing, |p, at| set.surface(p, at));
    let content = Content {
        registry,
        district,
        layout,
    };
    let nav = geometry;
    Ok((Stage { content, nav }, models))
}

/// Lädt Content und Modelle, baut die Simulation und spult sie bis `start` vor,
/// mindestens bis zum Einzug des Spielers.
fn build<M: Borrow<ModelSet>>(
    args: &Args,
    scenario: ScenarioDef,
    start: SimTime,
    models: impl FnOnce(&Registry) -> M,
) -> Result<(Content, SimWorld, ScenarioDef, M), String> {
    let (Stage { content, nav }, models) = stage(args, &scenario, models)?;
    let (registry, district) = (&content.registry, &content.district);
    let mut sim = SimWorld::new(scenario.seed, registry);
    for d in scenario.districts() {
        sim.populate_district(registry, &d)
            .map_err(|e| format!("Viertel `{d}`: {e}"))?;
    }
    // Reihenfolge wie `city_headless::build_world`, sonst weicht `--replay` ab.
    let entry = scenario.start_time().map_err(|e| e.to_string())?;
    if let (Some(player), None) = (&scenario.player, entry) {
        sim.spawn_player(registry, district, player)
            .map_err(|e| format!("Spieler: {e}"))?;
    }
    // Navigation für Körper in LOD 0 (Issue #119), nur für das gezeigte
    // Viertel. Solange niemand in LOD 0 ist, ändert sie nichts.
    sim.set_nav(Arc::new(GridBackend), nav)
        .map_err(|e| format!("Navigation in `{district}`: {e}"))?;
    let t0 = std::time::Instant::now();
    if let (Some(player), Some(at)) = (&scenario.player, entry) {
        sim.run_to_entry(registry, district, player, at, |now| {
            eprintln!("{}", run_up_line(now, at));
        })
        .map_err(|e| format!("Spieler: {e}"))?;
    }
    sim.run_until(start.max(sim.now()), true);
    eprintln!(
        "Szenario `{}`, Seed {}, vorgespult bis {} in {:?}",
        scenario.name,
        scenario.seed,
        city_scene::clock_text(sim.now()),
        t0.elapsed()
    );
    if !scenario.intents.is_empty() {
        eprintln!(
            "{} Intent(s) des Szenarios wendet die Ansicht nicht an",
            scenario.intents.len()
        );
    }
    Ok((content, sim, scenario, models))
}

/// Hebt Bewohner in LOD 0 (Zeilen `lod0` einer Serie, Feature `lod0-hook`).
#[cfg(feature = "lod0-hook")]
fn raise_to_lod0(sim: &mut SimWorld, names: &[(usize, String)]) -> Result<(), String> {
    for (line, name) in names {
        let id = camera::find_agent(sim, name)
            .ok_or_else(|| format!("Zeile {line}: kein Bewohner `{name}`"))?;
        sim.set_full_for_test(id).map_err(|e| {
            let now = city_scene::clock_text_seconds(sim.now());
            format!("Zeile {line}: {name} um {now} nicht in LOD 0: {e}")
        })?;
    }
    Ok(())
}

#[cfg(not(feature = "lod0-hook"))]
fn raise_to_lod0(_: &mut SimWorld, names: &[(usize, String)]) -> Result<(), String> {
    match names.first() {
        None => Ok(()),
        Some((line, _)) => Err(format!(
            "Zeile {line}: `lod0` braucht einen Build mit `--features lod0-hook`"
        )),
    }
}

/// Eine Zeile, in der der Spieler handelt.
fn act_of(line: &ActLine, district: &str) -> Act {
    let (pose, what) = match &line.what {
        ActSpec::Choose {
            from,
            object,
            interaction,
        } => {
            let choice = Intent::ChooseInteraction {
                object: object_id(district, object),
                interaction: interaction.clone(),
            };
            (Some(capture::view_pose(from)), Deed::Send(choice))
        }
        ActSpec::Abort => (None, Deed::Send(Intent::AbortInteraction)),
        ActSpec::Report { object } => {
            let object = object_id(district, object);
            (None, Deed::Send(Intent::ReportDefect { object }))
        }
        ActSpec::Post(true) => (None, Deed::OpenPost),
        ActSpec::Post(false) => (None, Deed::ClosePost),
        ActSpec::Rest => (None, Deed::OpenRest),
        ActSpec::Till(typed) => (None, Deed::Till(typed.clone())),
        ActSpec::Recap(open) => (None, Deed::Recap(*open)),
        ActSpec::Menu(page) => (None, Deed::Menu(*page)),
        ActSpec::Lapse(until) => {
            let goal = Some(LapseGoal { until: *until });
            (None, Deed::Send(Intent::SetLapse(goal)))
        }
    };
    Act {
        line: line.line,
        at: line.at,
        pose,
        what,
    }
}

/// Fokus der ersten Ansicht: am Auge des Spielers, der bei `foot` beginnt, oder dort, wohin der
/// Beobachter sieht.
fn first_focus(
    args: &Args,
    foot: Vec3,
    cam: &CamPoint,
    followed: Option<Vec3>,
    layout: &SceneLayout,
) -> Option<focus::FocusWish> {
    let point = if args.first_person {
        foot + Vec3::Y * player::EYE_HEIGHT
    } else {
        focus::observer_point(&cam.transform(), args.floor, followed, layout)
    };
    focus::FocusWish::at(point, layout)
}

fn main() -> ExitCode {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    if let Some(measure) = args.measure.as_ref().filter(|m| m.scene.is_none()) {
        return measure::parent::run_all(&args, measure);
    }
    let cam_spec = match args.cam.as_deref().map(camera::parse_cam_spec) {
        Some(Ok(c)) => c,
        Some(Err(e)) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
        None => CamSpec::Point(camera::named_points()[0].1),
    };
    let series = match &args.shots {
        Some(path) => {
            let out = args.out.clone().unwrap_or_default();
            match std::fs::read_to_string(path)
                .map_err(|e| format!("{}: {e}", path.display()))
                .and_then(|text| shots::parse(&text, &out))
            {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("--shots {}: {e}", path.display());
                    return ExitCode::from(2);
                }
            }
        }
        None => None,
    };
    let args = args::for_series(args, series.as_ref().is_some_and(|s| s.player));
    // Erst das Szenario sagt, ob es einen Spieler gibt und wie es also beginnt.
    let begin = read_scenario(&args)
        .and_then(|mut scenario| Ok((entry::start_of(&args, &mut scenario)?, scenario)));
    let (args, scenario) = match begin {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    // Eine Serie spult selbst vor; mit Bewohnern in LOD 0 schon hier bis zur
    // ersten Aufnahme, denn dann werden sie gehoben. Sonst bis zum Start.
    let start = match &series {
        Some(s) if s.lod0.is_empty() => SimTime::ZERO,
        Some(s) => s.shots[0].at,
        None => measure::run::load_time(&args),
    };
    let (content, mut sim, scenario, models) =
        match build(&args, scenario, start, |r| read_models(&args, r)) {
            Ok(x) => x,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        };
    // Seine Pose geht einen Tick vor dem Bild ein.
    if scenario.start.is_some() && series.as_ref().is_some_and(|s| s.shots[0].at <= sim.now()) {
        eprintln!("--shots: Das erste Bild muss nach dem Einzug des Spielers liegen (`start`)");
        return ExitCode::from(2);
    }
    let start_point = entry::start_point(&args, &scenario, &content);
    let figures = read_figures(&args);
    if let Some(Err(e)) = series.as_ref().map(|s| raise_to_lod0(&mut sim, &s.lod0)) {
        eprintln!("--shots, {e}");
        return ExitCode::from(2);
    }
    let measuring = match measure::run::prepare(&args, &mut sim) {
        Ok(refused) => args
            .measure
            .clone()
            .map(|measure| MeasurePlugin { measure, refused }),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if matches!(cam_spec, CamSpec::FirstPerson(_)) {
        eprintln!("--cam fp:… gibt es nur in Serien (--shots); im Fenster geht --fp");
        return ExitCode::from(2);
    }
    let resolve =
        |spec: &CamSpec| -> Result<(CamPoint, Option<(city_core::AgentId, Vec3)>), String> {
            match spec {
                CamSpec::Point(p) | CamSpec::FirstPerson(p) => Ok((*p, None)),
                CamSpec::Follow { name, offset } => camera::find_agent(&sim, name)
                    .map(|a| (camera::named_points()[0].1, Some((a, *offset))))
                    .ok_or_else(|| {
                        format!("--cam folge:{name}: kein Bewohner mit diesem Vornamen")
                    }),
            }
        };
    let (cam, follow_start) = match resolve(&cam_spec) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut follow = Follow {
        agent: follow_start.map(|(a, _)| a),
        offset: follow_start.map_or(Vec3::ZERO, |(_, o)| o),
        auto_floor: false,
    };
    let shot_list: Option<Vec<Shot>> = match (&args.screenshot, &series) {
        (Some(path), _) => Some(vec![Shot {
            at: None,
            cam: ShotCam::Keep,
            floor: None,
            path: path.clone(),
            acts: Vec::new(),
        }]),
        (None, Some(series)) => {
            let mut list = Vec::new();
            for l in &series.shots {
                let cam = match resolve(&l.cam) {
                    Ok((p, None)) if matches!(l.cam, CamSpec::FirstPerson(_)) => {
                        ShotCam::FirstPerson(p)
                    }
                    Ok((p, None)) => ShotCam::Point(p),
                    Ok((_, Some((agent, offset)))) => ShotCam::Follow { agent, offset },
                    Err(e) => {
                        eprintln!("--shots, Zeile {}: {e}", l.line);
                        return ExitCode::from(2);
                    }
                };
                list.push(Shot {
                    at: Some(l.at),
                    cam,
                    floor: Some(l.floor),
                    path: l.path.clone(),
                    acts: l
                        .acts
                        .iter()
                        .map(|a| act_of(a, &content.district))
                        .collect(),
                });
            }
            Some(list)
        }
        (None, None) => None,
    };
    if shot_list.is_some() {
        // Die Serie stellt die Kamera selbst ein.
        follow.agent = follow.agent.filter(|_| args.screenshot.is_some());
    }
    // Im Aufnahme-Modus steht die Simulation (Entwurf §1.7): kein Takt und
    // kein Intent. Sonst geht der Start-Zeitfaktor als Intent an die
    // Simulation, mit dem Fokus der ersten Ansicht davor.
    let mut clock = Clockwork::new(args.scale);
    if let Some(x1) = args.x1 {
        clock.compare(x1);
    }
    // Vor dem ersten Intent, denn der Hash eines Ticks steht vor seinen Intents.
    let recorder = args.record.as_deref().map(|path| {
        let checksum = content_checksum(content_dir(&args)).map_err(|e| format!("Content: {e}"))?;
        let header = recorder::header(&scenario, checksum, sim.now())?;
        let out = Box::new(recorder::create(path)?);
        let command = recorder::replay_command(path, args.content.as_deref());
        Recorder::begin(path, command, out, &header, &mut clock, &mut sim)
            .map_err(|e| format!("{}: {e}", path.display()))
    });
    let recorder = match recorder.transpose() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("--record: {e}");
            return ExitCode::from(2);
        }
    };
    // Der erste Frame sucht den Verfolgten schon vor dem Takt.
    let first_scene = CurrentScene::at(&sim, &content, 0.0);
    if shot_list.is_some() {
        clock.held = true;
    } else {
        let followed = focus::followed_foot(&first_scene.0, &follow);
        clock.focus = first_focus(&args, start_point.0, &cam, followed, &content.layout);
        clock.set_scale(&mut sim, args.scale);
    }
    // Vor dem Fenster: Ohne Ordner für die Stände beginnt das Spiel nicht.
    let session = match args.menu.then(|| Session::new(&args)).transpose() {
        Ok(session) => session,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    // Dahinter wartet schon das Viertel am ersten Morgen. Es gehört noch zu keinem Spiel.
    clock.paused = session.is_some();
    // Ein altes Bild darf nicht als neues durchgehen.
    for shot in shot_list.iter().flatten() {
        let path = &shot.path;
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
        let window = Window {
            title: "Kaltmiete – Graubox".into(),
            resolution: WindowResolution::new(args.width, args.height),
            ..default()
        };
        app.add_plugins(DefaultPlugins.set(render).set(WindowPlugin {
            primary_window: Some(match &args.measure {
                Some(measure) => measure::run::window(measure, window),
                None => window,
            }),
            ..default()
        }));
    }
    let paths: Vec<PathBuf> = shot_list.iter().flatten().map(|s| s.path.clone()).collect();
    if let Some(shots) = shot_list {
        app.add_plugins(CapturePlugin(CaptureRequest {
            shots,
            min_frames: args.frames,
            started: std::time::Instant::now(),
            covers: args.covers,
            player: series.as_ref().is_some_and(|s| s.player),
        }));
    }
    if let Some(recorder) = recorder {
        app.insert_resource(recorder).add_plugins(RecorderPlugin);
    }
    if let Some(plugin) = measuring {
        app.add_plugins(plugin);
    }
    if let Some(materials) = read_materials(&args) {
        app.add_plugins(LayeredMaterialPlugin(materials));
    }
    let light = series.as_ref().and_then(|s| s.light);
    let plays = args.player != PlayerChoice::None;
    let auto_recap = args.recap;
    app.insert_resource(daylight::LightMode::at_start(args.light, light))
        .insert_resource(ColliderGizmos { on: args.colliders })
        .insert_resource(furniture::FurnitureView {
            furniture: args.furniture,
            slots: args.slots,
        })
        .add_plugins((CityPhysicsPlugin, CityPhysicsDebugPlugin))
        // 2048 statt 4096, mit Blick auf 60 FPS auf der integrierten
        // Radeon 890M; für die Graubox reicht die Auflösung.
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .insert_resource(Sim(sim))
        .insert_resource(models)
        .insert_resource(locks::Locks::new(plays))
        .insert_resource(content)
        .insert_resource(clock)
        .insert_resource(first_scene)
        .insert_resource(follow)
        .add_plugins((BridgePlugin, agents::AgentsPlugin, hud::HudPlugin))
        .add_plugins((luggage::LuggagePlugin, loose::LoosePlugin))
        .add_plugins((
            keys::KeysPlugin,
            compass::CompassPlugin,
            focus::FocusPlugin,
            aim::AimPlugin,
            daylight::DaylightPlugin,
            doors::DoorsPlugin,
            inspect::InspectPlugin(inspect::InspectRules {
                captures: args.info,
                cursor: args.measure.is_none(),
            }),
            inspect::PathPlugin,
            locks::LocksPlugin,
            tram::TramPlugin,
            player::PlayerPlugin {
                start: args.first_person,
                at: start_point,
            },
        ))
        .insert_resource(Start { args, cam })
        .add_systems(
            Startup,
            (
                setup,
                hud::spawn,
                compass::spawn,
                furniture::spawn,
                aim::spawn,
                inspect::spawn,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                graybox::apply_cut,
                furniture::apply_view,
                colliders::apply_cut.before(ColliderGizmoSet),
                furniture::place_labels.after(hud::place_labels),
            )
                .chain()
                .after(keys::KeySet),
        );
    // Beides nur bei Bedarf: Schon ein leerlaufendes Plugin oder eine Ressource mehr
    // (`aim::AimedObject`) änderte in Aufnahmen einzelne Pixel an Schriftkanten.
    if plays {
        app.add_plugins((
            act::ActPlugin,
            act_hud::ActHudPlugin,
            hands::HandsPlugin,
            post::PostPlugin,
            post_hud::PostHudPlugin,
        ))
        .add_systems(
            Startup,
            (act_hud::spawn, post_hud::spawn).chain().after(aim::spawn),
        );
    }
    if plays {
        app.add_plugins(gig_crates::GigCratesPlugin)
            .add_systems(Startup, gig_crates::spawn.after(furniture::spawn));
        app.add_plugins((lapse::LapsePlugin, lapse_hud::LapseHudPlugin))
            .add_systems(Startup, lapse_hud::spawn.after(aim::spawn));
        app.add_plugins((
            recap::RecapPlugin { auto: auto_recap },
            recap_hud::RecapHudPlugin,
        ))
        .add_systems(Startup, recap_hud::spawn.after(hud::spawn));
        app.add_plugins(autopilot::AutopilotPlugin)
            .add_systems(Startup, autopilot::spawn.after(act_hud::spawn));
        app.add_plugins((till::TillPlugin, till_hud::TillHudPlugin))
            .add_systems(Startup, till_hud::spawn.after(act_hud::spawn));
    }
    if let Some(session) = session {
        app.insert_resource(session)
            .insert_resource(Menu::start())
            .add_plugins((menu::MenuPlugin, session::SessionPlugin));
    } else if series.as_ref().is_some_and(|s| s.menu) {
        app.init_resource::<Menu>();
    }
    if app.world().contains_resource::<Menu>() {
        app.add_plugins(menu_hud::MenuHudPlugin)
            .add_systems(Startup, menu_hud::spawn.after(hud::spawn));
    }
    if let Some(figures) = figures {
        app.insert_resource(figures)
            .add_plugins(figures::show::FiguresPlugin);
    }
    let exit = app.run();
    if paths.is_empty() {
        // Eine abgebrochene Messung hat einen eigenen Code.
        return exit.report();
    }
    finish_capture(&paths, &exit)
}

/// Exit-Code der Aufnahme: nur mit allen Bildern geschrieben und nicht leer 0.
fn finish_capture(paths: &[PathBuf], exit: &AppExit) -> ExitCode {
    let missing: Vec<_> = paths
        .iter()
        .filter(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) == 0)
        .collect();
    match (exit.is_success(), missing.is_empty()) {
        (true, true) => ExitCode::SUCCESS,
        (true, false) => {
            for p in missing {
                eprintln!(
                    "Kein Bild in {} (Render-Fehler oder nicht schreibbar)",
                    p.display()
                );
            }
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
    (start, models): (Res<Start>, Option<Res<ModelSet>>),
    skins: Option<Res<city_materials::Materials>>,
    content: Res<Content>,
) {
    let reg = &content.registry;
    let district = content.district.as_str();
    let (Some(def), Some(layout)) = (reg.district(district), reg.district_layout(district)) else {
        unreachable!("in `load` geprüft");
    };
    // Graubox und Möbel in einem Aufruf (`build` und `furnish`).
    let Some((gb, furnishing)) = city_graybox::furnish_registry(reg, district) else {
        unreachable!("in `load` geprüft");
    };
    colliders::spawn_all(&mut commands, &gb, &furnishing);
    let switches = city_graybox::light_switches(layout, &gb, &furnishing);
    let (spaces, _) = city_graybox::spaces(def, layout);
    if let Some(skins) = &skins {
        let known = &skins.def.sources;
        let sources = skin::sources(def, layout, &gb, &spaces, &furnishing, known);
        commands.spawn_batch(sources.into_iter().map(|s| (s, Transform::default())));
    }
    commands.insert_resource(furniture::Furniture(furnishing));
    let rooms = city_graybox::room_daylight(&spaces, &gb.windows);
    let lamps = models.iter().flat_map(|m| m.lamps());
    let light = light::LightMap::with_lamps(&mut images, rooms.iter().map(|r| r.place), lamps);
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
        Some(&light),
        skins.as_deref().map(|s| &s.def.district),
    );
    let doors = doors::Doors::new(def, layout, &gb);
    doors::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        (doors, models.as_deref().unwrap_or(&ModelSet::default())),
        &cut,
        &light,
    );
    switches::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        switches,
        &cut,
        &light,
    );
    commands.insert_resource(cut);
    commands.insert_resource(light);
    commands.insert_resource(daylight::Rooms(rooms));

    daylight::spawn(&mut commands, start.args.shadows);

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
            start.args.width * start.args.density,
            start.args.height * start.args.density,
            TextureFormat::Rgba8UnormSrgb,
            None,
        );
        let target = RenderTarget::Image(ImageRenderTarget {
            handle: images.add(image),
            scale_factor: start.args.density as f32,
        });
        cam.insert(target.clone());
        commands.insert_resource(OffscreenTarget(target));
    }
}
