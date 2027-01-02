//! Eine Szene messen: eigenes Programm, eigenes Fenster (`--messszene`).
//!
//! Der Takt steht, bis das Fenster den Fokus hat, sonst wären Treppe und
//! Ladenöffnung schon vorbei. Bekommt es ihn nie, geht es nach [`FOCUS_WAIT`]
//! ohne weiter: Gedrosselt wird auch dann nicht (`WinitSettings::continuous`),
//! und niemand muss etwas anklicken. Hatte es ihn und bekommt ihn nicht zurück,
//! liegt etwas davor; die Szene läuft durch, ist aber ungültig. Nach dem
//! Einlaufen zählt jedes Bild.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::diagnostic::DiagnosticsStore;
use bevy::ecs::system::NonSendMarker;
use bevy::input::InputSystems;
use bevy::input::keyboard::Key;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo};
use bevy::window::{
    Monitor, MonitorSelection, OnMonitor, PresentMode, PrimaryWindow, WindowCloseRequested,
    WindowFocused, WindowMode, WindowOccluded, WindowResolution,
};
use bevy::winit::{WINIT_WINDOWS, WinitSettings};
use city_core::SimTime;
use city_physics::prelude::walk::WalkState;
use city_sim::SimWorld;

use super::drawn::{self, Counting, Drawing};
use super::gpu::{self, GpuSums};
use super::present::{self, Drivers};
use super::record::micros;
use super::rhythm::{self, Began, Timed};
use super::slow::{self, Cause, SlowFrame, Slowest, Tracing};
use super::stroll::Stroll;
use super::{Invalid, MeasureScene, SceneResult, SceneView, ShownDecor, ShownFigures, ShownModels};
use crate::args::{Args, Measure, START_DAY};
use crate::bridge::{Clockwork, CurrentScene, TickSpent};
use crate::doors::Doors;
use crate::figures::cost::{self, FigureCost, FigureLoad};
use crate::frames::FrameTimes;
use crate::furniture::Furniture;
use crate::menu::{self, Menu, Wish};
use crate::models::ModelSet;
use crate::player::{self, Player};

/// Exit-Code nach `Esc` oder geschlossenem Fenster.
pub const ABORTED: u8 = 10;
/// So lange läuft eine Szene ein, bevor die Messung beginnt.
const WARM_UP: Duration = Duration::from_secs(5);
const WARM_UP_FRAMES: u32 = 120;
/// In diesem Bild des Einlaufens zählt [`drawn`].
const COUNT_AT_FRAME: u32 = 60;
/// So lange wartet eine Szene auf den Fokus.
const FOCUS_WAIT: Duration = Duration::from_secs(10);
/// So viele Pixel darf ein Fenster von `--size` abweichen: Bei gebrochener
/// Skalierung rundet das Fenstersystem.
pub const ROUNDING: u32 = 2;
/// So oft verlangt eine Szene ihre Größe noch einmal.
const SIZE_REQUESTS: u32 = 3;
/// Um diese Zeit kommen alle in LOD 0: Fast alle sind zu Hause, und der Haken
/// lehnt Reisende ab.
const RAISE_AT: (u64, u64) = (3, 30);

/// Ein Bild, wie die Messung es sieht.
#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    /// Abstand zum Bild davor.
    dt: Duration,
    /// Neuer Zustand, wenn das Fenstersystem ihn in diesem Bild gemeldet hat.
    /// `Window::focused` taugt nicht: Es ist von Anfang an wahr.
    focused: Option<bool>,
    /// In diesem Bild kam und ging der Fokus, gleich in welcher Reihenfolge.
    focus_flicker: bool,
    covered: Option<bool>,
    /// Fenster und Bildschirm in echten Pixeln.
    size: (u32, u32),
    screen: Option<(u32, u32)>,
    tick: Duration,
    lod0: usize,
    /// Verworfene Ticks seit dem Start.
    dropped: u64,
    figures: Option<FigureLoad>,
}

/// Summen über das Messfenster.
#[derive(Debug, Default)]
struct FigureSums {
    drawn: u64,
    animated: u64,
    triangles: u64,
    shadow_triangles: u64,
    pose: FrameTimes,
}

impl FigureSums {
    fn count(&mut self, f: &FigureLoad) {
        self.drawn += u64::from(f.drawn);
        self.animated += u64::from(f.animated);
        self.triangles += u64::from(f.triangles);
        self.shadow_triangles += u64::from(f.shadow_triangles);
        self.pose.push(1_000.0 * f.pose.as_secs_f32());
    }

    /// Wie viele es zu lesen gab, trägt der Aufrufer ein.
    fn result(&self, frames: u32) -> Option<ShownFigures> {
        let (pose_ms_mean, pose_ms_p99) = self.pose.mean_and_p99()?;
        let mean = |sum: u64| (sum as f64 / f64::from(frames)) as f32;
        Some(ShownFigures {
            loaded: 0,
            wanted: 0,
            drawn: mean(self.drawn),
            animated: mean(self.animated),
            triangles: mean(self.triangles),
            shadow_triangles: mean(self.shadow_triangles),
            pose_ms_mean,
            pose_ms_p99,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Waiting(Duration),
    WarmUp(Duration, u32),
    Measuring(Duration),
    Done,
}

/// Gleich groß bis auf [`ROUNDING`]?
fn near(got: (u32, u32), want: (u32, u32)) -> bool {
    got.0.abs_diff(want.0) <= ROUNDING && got.1.abs_diff(want.1) <= ROUNDING
}

/// Ablauf einer Messung.
#[derive(Debug)]
struct Run {
    /// Länge des Messfensters.
    window: Duration,
    /// Verlangte Größe (`--size`), sonst Vollbild.
    want: Option<(u32, u32)>,
    phase: Phase,
    focused: bool,
    /// Das Fenster hatte den Fokus schon einmal.
    had_focus: bool,
    covered: bool,
    unfocused: bool,
    size: (u32, u32),
    /// So oft wurde die Größe schon noch einmal verlangt, zuletzt bei dieser.
    requests: u32,
    asked_at: Option<(u32, u32)>,
    times: FrameTimes,
    /// Alle Bilder des Messfensters, für [`rhythm::study`].
    timed: Vec<Timed>,
    tick_sum: Duration,
    tick_max: Duration,
    lod0_sum: usize,
    figures: FigureSums,
    slow: Slowest,
    /// Was hinter der Dauer des nächsten Bilds steckt; setzt der Aufrufer, wenn es
    /// [`Run::explains`] verlangt.
    cause: Option<Cause>,
    /// Darin das Warten auf ein freies Bild, für jedes Bild (Millisekunden).
    wait_ms: Option<f32>,
    /// Und der Hauptthread.
    main_ms: Option<f32>,
    main: FrameTimes,
    dropped_before: u64,
    dropped: u64,
    invalid: Option<Invalid>,
}

impl Run {
    fn new(seconds: u32, want: Option<(u32, u32)>) -> Self {
        Self {
            window: Duration::from_secs(seconds.into()),
            want,
            phase: Phase::Waiting(Duration::ZERO),
            focused: false,
            had_focus: false,
            covered: false,
            unfocused: false,
            size: (0, 0),
            requests: 0,
            asked_at: None,
            times: FrameTimes::default(),
            timed: Vec::new(),
            tick_sum: Duration::ZERO,
            tick_max: Duration::ZERO,
            lod0_sum: 0,
            figures: FigureSums::default(),
            slow: Slowest::default(),
            cause: None,
            wait_ms: None,
            main_ms: None,
            main: FrameTimes::default(),
            dropped_before: 0,
            dropped: 0,
            invalid: None,
        }
    }

    /// Der Takt soll stehen.
    fn holds(&self) -> bool {
        matches!(self.phase, Phase::Waiting(_))
    }

    fn frame(&mut self, f: &Frame) {
        let lost = f.focus_flicker || self.focused && f.focused == Some(false);
        self.focused = f.focused.unwrap_or(self.focused);
        self.had_focus |= self.focused || f.focus_flicker;
        self.covered = f.covered.unwrap_or(self.covered);
        match &mut self.phase {
            Phase::Waiting(waited) => {
                *waited += f.dt;
                if self.focused || *waited >= FOCUS_WAIT {
                    self.phase = Phase::WarmUp(Duration::ZERO, 0);
                }
            }
            // Noch ist nichts gemessen, also von vorn.
            Phase::WarmUp(..) if lost => self.phase = Phase::Waiting(Duration::ZERO),
            Phase::WarmUp(time, frames) => {
                *time += f.dt;
                *frames += 1;
                if *time >= WARM_UP && *frames >= WARM_UP_FRAMES {
                    self.phase = Phase::Measuring(Duration::ZERO);
                    self.unfocused = !self.had_focus;
                    self.size = f.size;
                    self.dropped_before = f.dropped;
                    self.invalid = if self.had_focus && !self.focused {
                        Some(Invalid::FocusLost)
                    } else {
                        self.wrong_size(f.screen)
                    };
                }
            }
            Phase::Measuring(time) => {
                *time += f.dt;
                let at = time.as_secs_f32();
                if *time >= self.window {
                    self.phase = Phase::Done;
                }
                self.count(f, at, lost);
            }
            Phase::Done => {}
        }
    }

    /// Größe, die das Fenster noch einmal verlangen soll, vor dem Messfenster und
    /// je falscher Größe `now` einmal. Unter Wayland erfährt ein neues Fenster
    /// die Skalierung oft erst nach dem Anlegen und ist dann zu groß.
    fn size_request(&mut self, now: (u32, u32)) -> Option<(u32, u32)> {
        let want = self.want.filter(|&want| !near(now, want))?;
        let early = matches!(self.phase, Phase::Waiting(_) | Phase::WarmUp(..));
        if !early || self.requests == SIZE_REQUESTS || self.asked_at == Some(now) {
            return None;
        }
        (self.requests, self.asked_at) = (self.requests + 1, Some(now));
        if let Phase::WarmUp(..) = self.phase {
            self.phase = Phase::WarmUp(Duration::ZERO, 0);
        }
        Some(want)
    }

    /// Ist jetzt zu zählen, was gezeichnet wird?
    fn counts_drawing(&self) -> bool {
        matches!(self.phase, Phase::WarmUp(_, COUNT_AT_FRAME))
    }

    /// Kommt ein Bild von `dt` unter die langsamsten?
    fn explains(&self, dt: Duration) -> bool {
        matches!(self.phase, Phase::Measuring(_)) && self.slow.wants(1_000.0 * dt.as_secs_f32())
    }

    /// `at`: Sekunden im Messfenster.
    fn count(&mut self, f: &Frame, at: f32, lost: bool) {
        let ms = 1_000.0 * f.dt.as_secs_f32();
        self.times.push(ms);
        let wait_ms = self.wait_ms.take();
        self.timed.push(Timed { at, ms, wait_ms });
        if let Some(main) = self.main_ms.take() {
            self.main.push(main);
        }
        let cause = self.cause.take();
        self.slow.push(SlowFrame { at, ms, cause });
        self.tick_sum += f.tick;
        self.tick_max = self.tick_max.max(f.tick);
        self.lod0_sum += f.lod0;
        if let Some(figures) = &f.figures {
            self.figures.count(figures);
        }
        self.dropped = f.dropped - self.dropped_before;
        let wrong = [
            (lost, Invalid::FocusLost),
            (self.covered, Invalid::Covered),
            (f.size != self.size, Invalid::Resized),
        ];
        let why = wrong.into_iter().find(|(is, _)| *is).map(|(_, why)| why);
        self.invalid = self.invalid.or(why);
    }

    /// Größer als der Bildschirm darf das Vollbild sein: Manche Systeme zeichnen
    /// größer und verkleinern dann. Hochkant sind die Kanten vertauscht, und
    /// gebrochene Skalierung rundet.
    fn wrong_size(&self, screen: Option<(u32, u32)>) -> Option<Invalid> {
        if let Some(want) = self.want {
            return (!near(self.size, want)).then_some(Invalid::WrongSize { want });
        }
        let screen = screen?;
        let edges = |(w, h): (u32, u32)| (w.min(h) as f32, w.max(h) as f32);
        let (got, full) = (edges(self.size), edges(screen));
        (got.0 < 0.99 * full.0 || got.1 < 0.99 * full.1)
            .then_some(Invalid::NotFullscreen { screen })
    }

    /// `None`, solange die Messung läuft. `adapter`, Bildwiederholrate und
    /// Modelle trägt der Aufrufer ein.
    fn result(&self) -> Option<SceneResult> {
        let stats = self.times.stats().filter(|_| self.phase == Phase::Done)?;
        let frames = stats.frames as f32;
        Some(SceneResult {
            stats,
            sim_ms_mean: 1_000.0 * self.tick_sum.as_secs_f32() / frames,
            sim_ms_max: 1_000.0 * self.tick_max.as_secs_f32(),
            lod0_mean: self.lod0_sum as f32 / frames,
            dropped: self.dropped,
            refused: 0,
            width: self.size.0,
            height: self.size.1,
            gpu: String::new(),
            driver: String::new(),
            backend: String::new(),
            refresh_hz: None,
            unfocused: self.unfocused,
            invalid: self.invalid,
            models: None,
            doors: None,
            decor: None,
            figures: self.figures.result(stats.frames),
            slow: self.slow.list().to_vec(),
            long: None,
            drawing: None,
            main_ms: self.main.mean_and_p99(),
            present: None,
            gpu_times: None,
            frames_us: self.timed.iter().map(|t| micros(t.ms)).collect(),
            waits_us: self.timed.iter().map(|t| t.wait_ms.map(micros)).collect(),
        })
    }
}

/// Beginn des Messfensters, das `seconds` lang war und gerade mit dem Bild von `time` endete.
fn began(time: &Time<Real>, seconds: f32) -> Option<Began> {
    let end = time.last_update()?;
    let clock = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    // Die Bildzeit misst Bevy an einem Zeitstempel, der schon etwas her ist.
    let ago = Duration::from_secs_f32(seconds) + Instant::now().saturating_duration_since(end);
    Some(Began {
        clock: clock.ok()?.checked_sub(ago)?,
        program: time.startup().elapsed().saturating_sub(ago),
    })
}

/// Bis hierhin spult die Ansicht vor, bevor [`prepare`] die Szene einrichtet.
pub fn load_time(args: &Args) -> SimTime {
    if all_lod0(args) {
        SimTime::at(START_DAY - 1, RAISE_AT.0, RAISE_AT.1)
    } else {
        args.start_time()
    }
}

/// Hebt alle Bewohner in LOD 0, wenn die Szene es verlangt, und spult bis zu
/// ihrem Start vor. Gibt zurück, wie viele der Haken ablehnte.
pub fn prepare(args: &Args, sim: &mut SimWorld) -> Result<u32, String> {
    if !all_lod0(args) {
        return Ok(0);
    }
    let refused = raise_all(sim)?;
    sim.run_until(args.start_time(), true);
    Ok(refused)
}

fn all_lod0(args: &Args) -> bool {
    let scene = args.measure.as_ref().and_then(|m| m.scene.as_ref());
    scene.is_some_and(|(scene, _)| scene.all_lod0)
}

#[cfg(feature = "lod0-hook")]
fn raise_all(sim: &mut SimWorld) -> Result<u32, String> {
    use city_sim::scheduler::AgentIndex;
    let ids: Vec<_> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    let refused = ids.iter().filter(|&&id| sim.set_full_for_test(id).is_err());
    Ok(refused.count() as u32)
}

#[cfg(not(feature = "lod0-hook"))]
fn raise_all(_: &mut SimWorld) -> Result<u32, String> {
    Err("Die Szene braucht einen Build mit `--features lod0-hook`".into())
}

/// Fenster der Messung: ohne VSync, im Vollbild oder mit `--size` in echten
/// Pixeln, gleich wie der Bildschirm skaliert ist.
pub fn window(measure: &Measure, base: Window) -> Window {
    let base = Window {
        present_mode: PresentMode::AutoNoVsync,
        ..base
    };
    match measure.size {
        Some((w, h)) => Window {
            resolution: WindowResolution::new(w, h).with_scale_factor_override(1.0),
            ..base
        },
        None => Window {
            mode: WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            ..base
        },
    }
}

/// Misst und beendet das Programm. Eingaben wirken nicht, nur `Esc` und das
/// Schließen des Fensters brechen ab.
pub struct MeasurePlugin {
    pub measure: Measure,
    /// Aus [`prepare`].
    pub refused: u32,
}

#[derive(Resource)]
struct Session {
    run: Run,
    refused: u32,
    out: PathBuf,
    drawing: Option<Drawing>,
    present: Option<String>,
    /// Nur mit `--messen gpu`.
    gpu: Option<GpuSums>,
    /// Das Programm endet schon.
    over: bool,
}

impl Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        let Some((scene, out)) = &self.measure.scene else {
            return;
        };
        let start = |mut clock: ResMut<Clockwork>, mut player: ResMut<Player>| {
            clock.paused = true;
            if let SceneView::FirstPerson { foot, yaw } = scene.view {
                (player.walk, player.prev, player.yaw) = (WalkState::at(foot), foot, yaw);
            }
        };
        app.insert_resource(WinitSettings::continuous())
            .insert_resource(Session {
                run: Run::new(self.measure.seconds, self.measure.size),
                refused: self.refused,
                out: out.clone(),
                drawing: None,
                present: None,
                gpu: self.measure.gpu.then(GpuSums::default),
                over: false,
            })
            .add_systems(Startup, start)
            .add_systems(
                PreUpdate,
                (abort, mute).chain().in_set(Muted).after(InputSystems),
            )
            .add_systems(Last, drive);
        if let Some(game) = scene.game {
            // Vor den Tasten des Menüs, sonst schlösse ein Druck in der ersten Sekunde es.
            app.configure_sets(PreUpdate, Muted.before(menu::keys))
                .add_systems(Startup, new_game)
                .add_systems(PreUpdate, settle_in(scene).after(crate::session::perform));
            if game.walks {
                app.init_resource::<Stroll>().add_systems(
                    RunFixedMainLoop,
                    stroll
                        .after(player::input)
                        .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
                );
            }
        }
        cost::time_animation(app);
        slow::plugin(app);
        drawn::plugin(app);
        if self.measure.gpu {
            gpu::plugin(app);
        }
    }

    fn finish(&self, app: &mut App) {
        present::finish(app);
    }
}

/// Danach ist keine Eingabe mehr zu lesen.
#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct Muted;

/// Beginnt ein Spiel wie „Neues Spiel“ im Menü.
fn new_game(mut menu: ResMut<Menu>) {
    menu.wish = Some(Wish::New("Messung".into()));
}

/// Stellt den Spieler, sobald das Spiel da ist, dorthin, wo die Szene ihn haben will. Jedes
/// neue Spiel beginnt sonst zu Hause, zu Fuß und bei 1×.
fn settle_in(
    scene: &'static MeasureScene,
) -> impl FnMut(Local<bool>, Res<Menu>, ResMut<Player>, ResMut<Clockwork>) {
    move |mut done, menu, mut player, mut clock| {
        if *done || menu.playing.is_none() {
            return;
        }
        *done = true;
        match scene.view {
            SceneView::FirstPerson { foot, yaw } => player.place(foot, yaw, 0.0),
            SceneView::Point { .. } => {
                player.stay_outside();
                clock.request = Some(scene.scale);
            }
        }
    }
}

/// Führt den Spieler im Messfenster den festen Weg entlang, im Gehtempo des Spiels.
fn stroll(
    time: Res<Time<Real>>,
    session: Res<Session>,
    mut clock: ResMut<Clockwork>,
    mut way: ResMut<Stroll>,
    mut player: ResMut<Player>,
) {
    if !matches!(session.run.phase, Phase::Measuring(_)) {
        return;
    }
    let seconds = time.delta_secs();
    let meters = player::walk_config(clock.x1).speed * seconds;
    let (foot, yaw) = way.step(meters, seconds, player.yaw, &mut clock.acts);
    player.place(foot, yaw, 0.0);
}

/// `Esc` und das Schließen des Fensters. Bevy meldete Letzteres als Erfolg.
fn abort(
    keys: Res<ButtonInput<KeyCode>>,
    mut closed: MessageReader<WindowCloseRequested>,
    mut session: ResMut<Session>,
    mut exit: MessageWriter<AppExit>,
) {
    let close = closed.read().count() > 0;
    if (close || keys.just_pressed(KeyCode::Escape)) && !session.over {
        session.over = true;
        exit.write(AppExit::from_code(ABORTED));
    }
}

/// Leert alle Eingaben, bevor die Ansicht sie liest: Eine Hand auf dem Touchpad
/// darf die Kamera nicht drehen.
fn mute(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut letters: ResMut<ButtonInput<Key>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut motion: ResMut<AccumulatedMouseMotion>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
) {
    keys.reset_all();
    letters.reset_all();
    buttons.reset_all();
    motion.delta = Vec2::ZERO;
    scroll.delta = Vec2::ZERO;
}

/// Hauptfenster und sein Bildschirm.
type MainWindow<'w, 's> = Option<
    Single<'w, 's, (Entity, &'static mut Window, Option<&'static OnMonitor>), With<PrimaryWindow>>,
>;

/// Verlangt eine Größe in echten Pixeln direkt beim Fenstersystem. Gibt die neue
/// Größe zurück, wenn sie sofort gilt (Wayland); sonst meldet sie das System.
/// Über [`Window`] ginge es nicht ehrlich: Dort stünde die verlangte Größe auch,
/// wenn das System sie ablehnt. Nur im Hauptthread.
fn request_size(window: Entity, (width, height): (u32, u32)) -> Option<(u32, u32)> {
    WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(window)?;
        let mut size = window.inner_size();
        (size.width, size.height) = (width, height);
        let new = window.request_inner_size(size)?;
        Some((new.width, new.height))
    })
}

/// Angaben zur Grafikkarte; ohne sie fehlen nur Zeilen im Bericht.
type Graphics<'w> = (
    Option<Res<'w, RenderAdapterInfo>>,
    Option<Res<'w, RenderAdapter>>,
    Option<Res<'w, Drivers>>,
);

#[allow(clippy::too_many_arguments)]
fn drive(
    _main_thread: NonSendMarker,
    time: Res<Time<Real>>,
    spent: Res<TickSpent>,
    scene: Res<CurrentScene>,
    (adapter, card, drivers): Graphics,
    gpu_store: Option<Res<DiagnosticsStore>>,
    (models, furniture, doors): (Res<ModelSet>, Option<Res<Furniture>>, Option<Res<Doors>>),
    (figures, mut tracing, counting): (FigureCost, Tracing, Counting),
    window: MainWindow,
    monitors: Query<&Monitor>,
    mut focus: MessageReader<WindowFocused>,
    mut cover: MessageReader<WindowOccluded>,
    mut clock: ResMut<Clockwork>,
    mut session: ResMut<Session>,
    mut exit: MessageWriter<AppExit>,
) {
    let found = tracing.frame(&scene.0.clock, spent.0);
    let Some(window) = window.filter(|_| !session.over) else {
        return;
    };
    let (id, mut window, on) = window.into_inner();
    // Unter Wayland ist der Bildschirm des Fensters nicht immer bekannt.
    let monitor = on
        .and_then(|on| monitors.get(on.0).ok())
        .or_else(|| monitors.single().ok());
    if let Some(want) = session.run.size_request(window.physical_size().into())
        && let Some((width, height)) = request_size(id, want)
    {
        window.resolution.set_physical_resolution(width, height);
    }
    session.run.wait_ms = found.as_ref().map(|f| f.cause.wait_ms);
    session.run.main_ms = found.as_ref().map(|f| f.cause.main_ms);
    if let Some(found) = found.filter(|_| session.run.explains(time.delta())) {
        session.run.cause = Some(tracing.explain(found));
    }
    let focus: Vec<bool> = focus.read().map(|m| m.focused).collect();
    session.run.frame(&Frame {
        dt: time.delta(),
        focused: focus.last().copied(),
        focus_flicker: focus.contains(&true) && focus.contains(&false),
        covered: cover.read().last().map(|m| m.occluded),
        size: (window.physical_width(), window.physical_height()),
        screen: monitor.map(|m| (m.physical_width, m.physical_height)),
        tick: spent.0,
        lod0: scene.0.counters.full,
        dropped: clock.dropped,
        figures: figures.load(),
    });
    clock.paused = session.run.holds();
    if let Some(drawing) = counting.frame(session.run.counts_drawing()) {
        session.drawing = Some(drawing);
    }
    if session.run.counts_drawing()
        && let (Some(drivers), Some(card)) = (drivers, card)
    {
        session.present = present::mode(id, &drivers, &card);
    }
    let counts = matches!(session.run.phase, Phase::Measuring(_));
    if let (Some(sums), Some(store)) = (&mut session.gpu, gpu_store) {
        sums.take(&store, counts);
    }
    let Some(mut result) = session.run.result() else {
        return;
    };
    session.over = true;
    result.refused = session.refused;
    result.drawing = session.drawing.take();
    result.present = session.present.take();
    result.gpu_times = session.gpu.as_ref().and_then(GpuSums::result);
    let timed = &session.run.timed;
    let began = timed.last().and_then(|last| began(&time, last.at));
    result.long = rhythm::study(timed, began.unwrap_or_default());
    result.decor = furniture.as_ref().and_then(|f| {
        let c = models.decor_count(&f.0)?;
        Some(ShownDecor {
            loaded: c.loaded,
            wanted: c.wanted,
            pieces: c.pieces,
            triangles: c.triangles,
        })
    });
    result.models = models.count().map(|(loaded, wanted)| ShownModels {
        loaded,
        wanted,
        triangles: furniture.map_or(0, |f| models.triangles(&f.0)),
    });
    result.doors = models.leaf_count().map(|(loaded, wanted)| {
        let kinds = doors.iter().flat_map(|d| d.all.iter().map(|d| d.kind));
        ShownModels {
            loaded,
            wanted,
            triangles: models.leaf_triangles(kinds),
        }
    });
    if let (Some(shown), Some((loaded, wanted))) = (&mut result.figures, figures.count()) {
        (shown.loaded, shown.wanted) = (loaded, wanted);
    }
    if let Some(info) = adapter {
        result.gpu.clone_from(&info.name);
        result.driver = format!("{} {}", info.driver, info.driver_info);
        result.backend = info.backend.to_string();
    }
    let rate = monitor.and_then(|m| m.refresh_rate_millihertz);
    result.refresh_hz = rate.map(|mhz| mhz as f32 / 1_000.0);
    let written = serde_json::to_vec(&result)
        .map_err(std::io::Error::other)
        .and_then(|json| std::fs::write(&session.out, json));
    exit.write(match written {
        Ok(()) => AppExit::Success,
        Err(e) => {
            eprintln!("Ergebnis nicht geschrieben: {e}");
            AppExit::error()
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{Content, Sim};
    use crate::camera::{CamPoint, CamSpec, find_agent, named_points, parse_cam_spec};
    use crate::figures::cost::{PoseSpent, Triangles};
    use crate::figures::{show::FigurePart, tests::set_without};
    use crate::graybox::{self, Occluders, ViewCut};
    use crate::intent_log::ViewPose;
    use crate::measure::{More, SCENES};
    use crate::player::ViewMode;
    use crate::player::{EYE_HEIGHT, START_FOOT, START_YAW, projection};
    use bevy::app::AnimationSystems;
    use bevy::camera::visibility::SetViewVisibility;
    use bevy::input::InputPlugin;
    use bevy::input::mouse::MouseMotion;
    use bevy::mesh::skinning::SkinnedMesh;
    use bevy::time::TimeUpdateStrategy;
    use bevy::winit::UpdateMode;
    use city_core::TimeScale;
    use city_scene::FIGURES_MALE;
    use std::collections::BTreeSet;

    const SIZE: (u32, u32) = (1_920, 1_080);

    /// Ein Bild von 1/40 s: Das Einlaufen dauert damit 200 Bilder.
    fn frame() -> Frame {
        Frame {
            dt: Duration::from_millis(25),
            size: SIZE,
            screen: Some(SIZE),
            ..default()
        }
    }

    fn with_focus(focused: bool) -> Frame {
        Frame {
            focused: Some(focused),
            ..frame()
        }
    }

    /// Bilder, bis `phase` zutrifft.
    fn frames_until(run: &mut Run, phase: impl Fn(Phase) -> bool) -> u32 {
        (0..10_000)
            .find(|_| {
                let there = phase(run.phase);
                if !there {
                    run.frame(&frame());
                }
                there
            })
            .expect("die Messung geht weiter")
    }

    fn measuring(phase: Phase) -> bool {
        matches!(phase, Phase::Measuring(_))
    }

    /// Mit dem Fokus läuft der Takt sofort los, und gezählt wird genau das
    /// Messfenster.
    #[test]
    fn focus_starts_the_clock() {
        let mut run = Run::new(2, None);
        for _ in 0..100 {
            run.frame(&frame());
            assert!(run.holds());
        }
        run.frame(&with_focus(true));
        assert!(!run.holds());
        assert_eq!(frames_until(&mut run, measuring), 200);
        assert_eq!(run.result(), None);
        // Ein Hänger im Einlaufen zählt nicht, einer im Messfenster schon.
        run.frame(&Frame {
            tick: Duration::from_millis(8),
            lod0: 81,
            dropped: 3,
            ..frame()
        });
        frames_until(&mut run, |p| p == Phase::Done);
        let r = run.result().unwrap();
        assert_eq!((r.stats.frames, r.stats.mean_fps), (80, 40.0));
        assert_eq!((r.sim_ms_mean, r.sim_ms_max), (0.1, 8.0));
        assert!((r.lod0_mean - 81.0 / 80.0).abs() < 1e-6);
        assert_eq!((r.unfocused, r.invalid), (false, None));
    }

    /// Die langsamsten Bilder stammen nur aus dem Messfenster und nennen ihre Sekunde und
    /// ihre eigene Ursache.
    #[test]
    fn langsame_bilder_im_messfenster() {
        let mut run = Run::new(2, None);
        run.frame(&with_focus(true));
        let hitch = Frame {
            dt: Duration::from_millis(100),
            ..frame()
        };
        run.frame(&hitch);
        frames_until(&mut run, measuring);
        assert!(run.explains(hitch.dt));
        for i in 0..10 {
            if i == 4 {
                run.cause = Some(Cause {
                    pipelines: 3,
                    ..default()
                });
                run.frame(&hitch);
            } else {
                run.frame(&frame());
            }
        }
        assert!(run.explains(hitch.dt) && !run.explains(frame().dt));
        frames_until(&mut run, |p| p == Phase::Done);
        assert!(!run.explains(hitch.dt));
        let slow = run.result().unwrap().slow;
        assert_eq!(slow.len(), slow::SLOWEST);
        assert_eq!((slow[0].ms, slow[0].at), (100.0, 0.2));
        assert_eq!(slow[0].cause.as_ref().map(|c| c.pipelines), Some(3));
        assert!(slow[1..].iter().all(|f| f.ms == 25.0 && f.cause.is_none()));
    }

    /// Figuren zählen nur im Messfenster, im Mittel über alle Bilder.
    #[test]
    fn figures_in_the_window() {
        let load = |n: u32| {
            Some(FigureLoad {
                drawn: n,
                animated: 2 * n,
                triangles: 1_000 * n,
                shadow_triangles: 100 * n,
                pose: Duration::from_millis(n.into()),
            })
        };
        let mut run = Run::new(2, None);
        run.frame(&with_focus(true));
        while !measuring(run.phase) {
            run.frame(&Frame {
                figures: load(50),
                ..frame()
            });
        }
        for i in 0..80 {
            run.frame(&Frame {
                figures: load(if i < 20 { 4 } else { 0 }),
                ..frame()
            });
        }
        let r = run.result().unwrap().figures.unwrap();
        assert_eq!((r.drawn, r.animated), (1.0, 2.0));
        assert_eq!((r.triangles, r.shadow_triangles), (1_000.0, 100.0));
        assert_eq!((r.pose_ms_mean, r.pose_ms_p99), (1.0, 4.0));

        // Mit Kapseln gibt es nichts zu zählen.
        let mut run = Run::new(1, None);
        run.frame(&with_focus(true));
        frames_until(&mut run, |p| p == Phase::Done);
        assert_eq!(run.result().unwrap().figures, None);
    }

    /// Bei wenigen Bildern je Sekunde läuft die Szene länger ein.
    #[test]
    fn warm_up_needs_frames() {
        let mut run = Run::new(1, None);
        run.frame(&with_focus(true));
        let slow = Frame {
            dt: Duration::from_millis(500),
            ..frame()
        };
        for _ in 0..119 {
            run.frame(&slow);
        }
        assert!(matches!(run.phase, Phase::WarmUp(..)));
        run.frame(&slow);
        assert!(measuring(run.phase));
    }

    /// Ohne Fokus geht es nach zehn Sekunden trotzdem weiter, mit Vermerk.
    #[test]
    fn no_focus_needs_no_click() {
        let mut run = Run::new(1, None);
        assert_eq!(
            frames_until(&mut run, |p| !matches!(p, Phase::Waiting(_))),
            400
        );
        frames_until(&mut run, |p| p == Phase::Done);
        let r = run.result().unwrap();
        assert_eq!((r.unfocused, r.invalid), (true, None));
    }

    #[test]
    fn lost_focus() {
        // Im Einlaufen: Der Takt steht wieder, dann von vorn.
        let mut run = Run::new(1, None);
        run.frame(&with_focus(true));
        run.frame(&frame());
        run.frame(&with_focus(false));
        assert!(run.holds());
        run.frame(&with_focus(true));
        assert_eq!(frames_until(&mut run, measuring), 200);
        assert_eq!(run.invalid, None);
        // Im Messfenster: ungültig, auch wenn er wiederkommt.
        run.frame(&with_focus(false));
        run.frame(&with_focus(true));
        frames_until(&mut run, |p| p == Phase::Done);
        assert_eq!(run.result().unwrap().invalid, Some(Invalid::FocusLost));
    }

    /// Geht der Fokus im Einlaufen verloren und kommt nicht zurück, liegt etwas vor
    /// dem Fenster: Die Szene läuft durch, ist aber ungültig. Kommt er im zweiten
    /// Einlaufen doch zurück, gilt sie.
    #[test]
    fn focus_lost_for_good() {
        for back in [false, true] {
            let mut run = Run::new(1, None);
            run.frame(&with_focus(true));
            run.frame(&with_focus(false));
            let waits = |p| !matches!(p, Phase::Waiting(_));
            assert_eq!(frames_until(&mut run, waits), 400);
            run.frame(&Frame {
                focused: back.then_some(true),
                ..frame()
            });
            frames_until(&mut run, |p| p == Phase::Done);
            let r = run.result().unwrap();
            let why = (!back).then_some(Invalid::FocusLost);
            assert_eq!((r.unfocused, r.invalid), (false, why));
        }
    }

    /// Kommt und geht der Fokus in einem Bild, zählt auch das: beim Start hatte das
    /// Fenster ihn schon, im Messfenster war er weg.
    #[test]
    fn focus_flickers_within_a_frame() {
        let flicker = |last| Frame {
            focus_flicker: true,
            ..with_focus(last)
        };
        for (start, later) in [(flicker(false), frame()), (with_focus(true), flicker(true))] {
            let mut run = Run::new(1, None);
            run.frame(&start);
            frames_until(&mut run, measuring);
            run.frame(&later);
            frames_until(&mut run, |p| p == Phase::Done);
            let r = run.result().unwrap();
            assert_eq!((r.unfocused, r.invalid), (false, Some(Invalid::FocusLost)));
        }
    }

    #[test]
    fn window_must_fit_and_stay() {
        let run_with = |want, start: Frame, later: Frame| {
            let mut run = Run::new(1, want);
            run.frame(&Frame {
                focused: Some(true),
                ..start
            });
            while !measuring(run.phase) {
                run.frame(&start);
            }
            run.frame(&later);
            while run.phase != Phase::Done {
                run.frame(&later);
            }
            run.result().unwrap().invalid
        };
        let sized = |size, screen| Frame {
            size,
            screen,
            ..frame()
        };
        let ok = frame();
        assert_eq!(run_with(None, ok, ok), None);
        assert_eq!(run_with(Some(SIZE), ok, ok), None);
        // Hochkant, gerundet, größer als der Bildschirm oder dieser unbekannt.
        for (size, screen) in [
            ((1_080, 1_920), Some(SIZE)),
            ((1_919, 1_079), Some(SIZE)),
            ((3_840, 2_160), Some(SIZE)),
            ((1_280, 720), None),
        ] {
            let f = sized(size, screen);
            assert_eq!(run_with(None, f, f), None, "{f:?}");
        }
        let small = sized((1_280, 720), Some(SIZE));
        let screen = SIZE;
        let why = Some(Invalid::NotFullscreen { screen });
        assert_eq!(run_with(None, small, small), why);
        assert_eq!(run_with(Some((1_921, 1_078)), ok, ok), None);
        let want = (2_560, 1_440);
        let why = Some(Invalid::WrongSize { want });
        assert_eq!(run_with(Some(want), ok, ok), why);
        assert_eq!(run_with(None, ok, small), Some(Invalid::Resized));
        let covered = Frame {
            covered: Some(true),
            ..ok
        };
        assert_eq!(run_with(None, ok, covered), Some(Invalid::Covered));
        assert_eq!(run_with(None, covered, ok), Some(Invalid::Covered));
    }

    /// Eine falsche Größe wird vor dem Messfenster noch einmal verlangt, je Größe
    /// einmal und nicht endlos.
    #[test]
    fn wrong_size_is_asked_again() {
        let double = (3_840, 2_160);
        let mut run = Run::new(1, Some(SIZE));
        assert_eq!(run.size_request((1_921, 1_080)), None);
        assert_eq!(run.size_request(double), Some(SIZE));
        assert_eq!(run.size_request(double), None);
        // Im Einlaufen beginnt es von vorn.
        run.frame(&with_focus(true));
        frames_until(&mut run, |p| matches!(p, Phase::WarmUp(_, 150)));
        assert_eq!(run.size_request((960, 540)), Some(SIZE));
        assert_eq!(run.phase, Phase::WarmUp(Duration::ZERO, 0));
        assert_eq!(run.size_request(double), Some(SIZE));
        assert_eq!(run.size_request((960, 540)), None);

        // Im Messfenster nicht mehr, im Vollbild nie.
        let mut run = Run::new(1, Some(SIZE));
        run.frame(&with_focus(true));
        frames_until(&mut run, measuring);
        assert_eq!(run.size_request(double), None);
        assert_eq!(Run::new(1, None).size_request(double), None);
    }

    /// Eine Szene ohne Fenster, mit Startweg und Takt des Spiels.
    struct Stage {
        content: Content,
        sim: SimWorld,
        clock: Clockwork,
        pose: Option<ViewPose>,
    }

    impl Stage {
        fn new(scene: &MeasureScene, x1: u32) -> Self {
            let args = scene.args(Args::default());
            let (content, mut sim, _) = crate::load(&args, args.start_time()).unwrap();
            let cam = args.cam.as_deref().map(|cam| parse_cam_spec(cam).unwrap());
            let cam = match cam {
                Some(CamSpec::Point(cam)) => cam,
                _ => named_points()[0].1,
            };
            let mut clock = Clockwork::new(args.scale);
            clock.x1 = x1;
            clock.focus = crate::first_focus(&args, START_FOOT, &cam, None, &content.layout);
            clock.set_scale(&mut sim, args.scale);
            let pose = match scene.view {
                SceneView::FirstPerson { foot, yaw } => Some(ViewPose {
                    eye: foot + Vec3::Y * EYE_HEIGHT,
                    yaw_deg: yaw,
                    pitch_deg: 0.0,
                }),
                SceneView::Point { .. } => None,
            };
            Self {
                content,
                sim,
                clock,
                pose,
            }
        }

        /// Misst `seconds` lang; `see` bekommt jedes Bild des Messfensters.
        fn play(&mut self, seconds: u32, mut see: impl FnMut(&Self)) -> SceneResult {
            let mut run = Run::new(seconds, None);
            loop {
                self.clock.paused = run.holds();
                let dt = frame().dt;
                self.clock.frame(&mut self.sim, dt, self.pose.as_ref());
                let scene = CurrentScene::at(&self.sim, &self.content, 0.0);
                run.frame(&Frame {
                    lod0: scene.0.counters.full,
                    ..with_focus(true)
                });
                if measuring(run.phase) {
                    see(self);
                }
                if let Some(result) = run.result() {
                    return result;
                }
            }
        }
    }

    const X1: u32 = TimeScale::X1.ticks_per_real_second().unwrap();

    /// In den beiden Szenen im Haus gehen Bewohner echte Wege, sobald die Messung
    /// beginnt.
    #[test]
    fn gate_scenes_have_lod0() {
        for scene in &SCENES[..2] {
            let mean = Stage::new(scene, X1).play(1, |_| {}).lod0_mean;
            println!("{}: {mean} in LOD 0", scene.key);
            assert!(mean >= 1.0, "{}: {mean}", scene.key);
        }
    }

    /// Wände, Decken und Treppen des Viertels, alle sichtbar. Türen fehlen: Im
    /// Treppenhaus stehen sie nicht vor dem Weg und gehen vor jedem auf.
    fn occluders(content: &Content) -> (Occluders, ViewCut) {
        let (reg, mini) = (&content.registry, content.district.as_str());
        let (gb, _) = city_graybox::furnish_registry(reg, mini).unwrap();
        let mut world = World::new();
        let cut = graybox::spawn(
            &mut world.commands(),
            &mut Assets::default(),
            &mut Assets::default(),
            reg.district(mini).unwrap(),
            reg.district_layout(mini).unwrap(),
            &gb,
            ViewCut {
                floor: None,
                covers: true,
                levels: Vec::new(),
            },
            None,
            None,
        );
        world.flush();
        (world.remove_resource().unwrap(), cut)
    }

    /// Peter Schwarz geht im Messfenster als Körper durch das ganze Treppenhaus
    /// und ist mindestens 5 s lang im Bild, nicht hinter Wand oder Treppe. Das
    /// gilt auch, wenn 1× einmal langsamer oder schneller wird.
    #[test]
    fn someone_is_on_the_stairs() {
        let Projection::Perspective(lens) = projection() else {
            panic!("die Kamera des Spielers ist perspektivisch");
        };
        let up = (lens.fov / 2.0).tan();
        for x1 in crate::args::X1_STEPS {
            let mut stage = Stage::new(&SCENES[0], x1);
            let (walls, cut) = occluders(&stage.content);
            let peter = find_agent(&stage.sim, "Peter_Schwarz").unwrap();
            let eye = stage.pose.unwrap();
            let look = CamPoint {
                pos: eye.eye,
                yaw_deg: eye.yaw_deg,
                pitch_deg: eye.pitch_deg,
            };
            let (mut floors, mut in_view) = (BTreeSet::new(), 0);
            stage.play(60, |stage| {
                let scene = CurrentScene::at(&stage.sim, &stage.content, 0.0);
                let Some(v) = scene.0.agents.iter().find(|v| v.agent == peter) else {
                    return;
                };
                let place = stage.content.layout.place(v.place);
                let place = place.filter(|p| p.key.starts_with("a_stairs_"));
                let (Some(place), Some(_)) = (place, stage.sim.body(peter)) else {
                    return;
                };
                floors.insert(place.floor);
                // Die Brust: Sie ist zu sehen, wenn man jemanden erkennt.
                let chest = Vec3::new(v.position.x, v.position.y + 1.2, v.position.z);
                let p = look.rotation().inverse() * (chest - eye.eye);
                let framed =
                    p.z < 0.0 && p.y.abs() < -p.z * up && p.x.abs() < -p.z * up * 16.0 / 9.0;
                in_view += u32::from(framed && !walls.blocks(&cut, eye.eye, chest));
            });
            assert_eq!(floors, BTreeSet::from([0, 1, 2]), "{x1} Ticks je Sekunde");
            println!("{x1} Ticks je Sekunde: {in_view} Bilder zu 25 ms im Bild");
            assert!(in_view > 200, "{x1} Ticks je Sekunde: {in_view}");
        }
    }

    /// Fenster der Messung: ohne VSync, im Vollbild oder in echten Pixeln.
    #[test]
    fn window_settings() {
        let with = |size| {
            let measure = Measure {
                seconds: 60,
                more: More::Nothing,
                field: false,
                gpu: false,
                runs: 1,
                against: None,
                size,
                scene: None,
            };
            window(&measure, Window::default())
        };
        let full = with(None);
        assert_eq!(full.present_mode, PresentMode::AutoNoVsync);
        let borderless = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
        assert_eq!(full.mode, borderless);
        let sized = with(Some(SIZE));
        assert_eq!(sized.present_mode, PresentMode::AutoNoVsync);
        assert_eq!(sized.mode, WindowMode::Windowed);
        assert_eq!(sized.resolution.scale_factor_override(), Some(1.0));
        assert_eq!(sized.physical_size(), UVec2::from(SIZE));
    }

    /// Der Haken hebt alle in LOD 0, und wen er ablehnt, der steht im Ergebnis.
    /// Danach steht die Szene an ihrem Start.
    #[cfg(feature = "lod0-hook")]
    #[test]
    fn everyone_is_raised() {
        use city_sim::scheduler::AgentIndex;
        let measure = Measure {
            seconds: 1,
            more: More::Nothing,
            field: false,
            gpu: false,
            runs: 1,
            against: None,
            size: None,
            scene: Some((&SCENES[4], PathBuf::new())),
        };
        let args = SCENES[4].args(Args {
            measure: Some(measure),
            ..Args::default()
        });
        let (_, mut sim, _) = crate::load(&args, load_time(&args)).unwrap();
        assert_eq!(prepare(&args, &mut sim), Ok(0));
        assert_eq!(sim.now(), args.start_time());
        let ids: Vec<_> = {
            let index = sim.world().resource::<AgentIndex>();
            index.0.keys().copied().collect()
        };
        let bodies = ids.iter().filter(|&&id| sim.body(id).is_some()).count();
        assert_eq!((bodies, ids.len()), (30, 30));
        // Wer unterwegs ist, wird abgelehnt.
        let (_, mut sim, _) = crate::load(&args, SimTime::at(START_DAY - 1, 7, 30)).unwrap();
        assert!(raise_all(&mut sim).unwrap() > 0);
    }

    /// Die Messung, wie `main` sie einhängt, ohne Fenstersystem und Ansicht:
    /// Szene 1 im Treppenhaus, 1 s lang. `out` heißt die Ergebnisdatei.
    fn plugin_app(out: &str) -> (App, PathBuf) {
        let name = format!("messen-{}-{out}.json", std::process::id());
        let out = std::env::temp_dir().join(name);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .add_message::<WindowCloseRequested>()
            .add_message::<WindowFocused>()
            .add_message::<WindowOccluded>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame().dt))
            .insert_resource(Clockwork::new(TimeScale::X1))
            .insert_resource(Player::at(START_FOOT, START_YAW))
            .init_resource::<TickSpent>()
            .init_resource::<ModelSet>()
            .init_resource::<CurrentScene>()
            .add_plugins(MeasurePlugin {
                measure: Measure {
                    seconds: 1,
                    more: More::Nothing,
                    field: false,
                    gpu: false,
                    runs: 1,
                    against: None,
                    size: Some(SIZE),
                    scene: Some((&SCENES[0], out.clone())),
                },
                refused: 4,
            });
        let resolution = WindowResolution::new(SIZE.0, SIZE.1);
        app.world_mut().spawn((
            Window {
                resolution,
                ..default()
            },
            PrimaryWindow,
        ));
        (app, out)
    }

    /// Jede Szene mit Spiel läuft ganz durch: Sie beginnt ein Spiel, der Spieler steht oder geht
    /// dort, wo er soll, und alle Stände landen neben der Ergebnisdatei. Bei 120× ist auch der
    /// Autosave um 04:00 dabei.
    #[test]
    fn spiel_szenen() {
        use crate::reload::tests::program_with;
        use crate::saves::tests::TempDir;
        for scene in &super::super::GAME_SCENES {
            let dir = TempDir::new(scene.key);
            let out = dir.0.join("a.json");
            let list = ["--messen", "4", "--messszene", scene.key, "--messdatei"];
            let list = list.into_iter().chain(out.to_str()).map(str::to_owned);
            let args = crate::args::parse(list).unwrap();
            let measure = args.measure.clone().unwrap();
            let mut app = program_with(&args, default(), |app| {
                app.add_message::<WindowCloseRequested>()
                    .add_message::<WindowFocused>()
                    .add_message::<WindowOccluded>()
                    .init_resource::<TickSpent>()
                    .add_plugins(MeasurePlugin {
                        measure,
                        refused: 0,
                    });
                app.world_mut().spawn((Window::default(), PrimaryWindow));
            });
            assert!(app.world().resource::<Menu>().playing.is_some());
            let (mut way, mut frames, mut opened) = (Vec::new(), 0, false);
            while app.should_exit().is_none() {
                app.update();
                way.push(app.world().resource::<Player>().walk.foot);
                let world = app.world();
                let (_, plan) = world.resource::<Content>().plan().unwrap();
                let door = ["a_flat_2_room", "a_stairs_0"].map(|p| plan.place_id(p).unwrap());
                let sim = &world.resource::<Sim>().0;
                opened |= sim.door_opened_from(door[0], door[1]).is_some();
                frames += 1;
                assert!(frames < 60 * 25, "{}", scene.key);
            }
            // Die Wohnungstür hat er selbst geöffnet.
            assert_eq!(opened, scene.game.unwrap().walks);
            let result: SceneResult =
                serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
            assert!(result.stats.frames > 200);
            let end = app.world().resource::<Sim>().0.now();
            let clock = app.world().resource::<Clockwork>().scale;
            assert_eq!(clock, scene.scale, "{}", scene.key);
            let last = way[way.len() - 1];
            if let SceneView::FirstPerson { foot, .. } = scene.view {
                let moved = last.with_y(0.0).distance(foot);
                let want = if scene.game.unwrap().walks {
                    6.5..7.6
                } else {
                    0.0..0.05
                };
                assert!(want.contains(&moved), "{}: {moved} m", scene.key);
            } else {
                assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::Observer);
                assert!(end.hour() >= 4, "{end}");
            }
            let game = dir.0.join("a.staende/messung-1");
            let has = |name: &str| game.join(name).exists();
            assert!(has("sitzung.kalt") && has("sitzung.jsonl"), "{}", scene.key);
            assert_eq!(has("autosave_1.kalt"), scene.scale == TimeScale::X120);
            // Sonst nirgends: Im Ordner des Spielers gibt es kein Spiel dieses Namens.
            let own = crate::saves::system_dir().map(|d| d.join("messung-1"));
            assert!(own.is_none_or(|d| !d.exists()));
        }
    }

    /// Eine ganze Szene: nie gedrosselt, der Spieler steht und sieht, wie die
    /// Szene es will, der Takt wartet auf den Fokus, und jeder Messwert kommt in
    /// der Datei an.
    #[test]
    fn scene_reaches_the_file() {
        /// Stand der Pause, wenn der Takt an der Reihe ist.
        #[derive(Resource, Default)]
        struct Paused(Vec<bool>);
        let (mut app, out) = plugin_app("ganz");
        let registry = crate::walk_tests::registry();
        app.insert_resource(ModelSet::load(&registry, "/gibt/es/nicht".as_ref()))
            .insert_resource(set_without(FIGURES_MALE[0]))
            .init_resource::<PoseSpent>();
        // Bevys Animation, die je Bild so lange braucht.
        const ANIMATION: Duration = Duration::from_millis(2);
        app.world_mut().spawn(AnimationPlayer::default());
        let animate = || std::thread::sleep(ANIMATION);
        app.add_systems(PostUpdate, animate.in_set(AnimationSystems));
        // Wie im Bild: Bevy entscheidet erst in `PostUpdate`, was zu sehen ist.
        for (part, triangles) in [(FigurePart::Body, 70), (FigurePart::Shadow, 6)] {
            let skin = SkinnedMesh::default();
            let mut part = app.world_mut().spawn((part, Triangles(triangles), skin));
            part.insert(ViewVisibility::HIDDEN);
            part.get_mut::<ViewVisibility>().unwrap().set_visible();
        }
        app.init_resource::<Paused>().add_systems(
            Update,
            |mut seen: ResMut<Paused>, mut clock: ResMut<Clockwork>| {
                seen.0.push(clock.paused);
                clock.dropped += 1;
            },
        );
        app.world_mut().resource_mut::<TickSpent>().0 = Duration::from_millis(3);
        app.world_mut()
            .resource_mut::<CurrentScene>()
            .0
            .counters
            .full = 7;
        for _ in 0..20 {
            app.update();
        }
        let world = app.world_mut();
        let settings = world.resource::<WinitSettings>();
        assert_eq!(settings.focused_mode, UpdateMode::Continuous);
        assert_eq!(settings.unfocused_mode, UpdateMode::Continuous);
        let player = world.resource::<Player>();
        let stands = SceneView::FirstPerson {
            foot: player.walk.foot,
            yaw: player.yaw,
        };
        assert_eq!(stands, SCENES[0].view);
        assert_eq!(player.prev, player.walk.foot);
        assert_eq!(world.resource::<Paused>().0, [true; 20]);

        let window = world.spawn_empty().id();
        world.write_message(WindowFocused {
            window,
            focused: true,
        });
        // Ein Bild noch in Pause, dann 200 zum Einlaufen und 40 im Messfenster.
        for _ in 0..241 {
            assert_eq!(app.should_exit(), None);
            app.update();
        }
        assert_eq!(app.should_exit(), Some(AppExit::Success));
        let seen = &app.world().resource::<Paused>().0;
        assert!(seen[20] && !seen[21..].contains(&true));
        let json = std::fs::read(&out).unwrap();
        std::fs::remove_file(&out).unwrap();
        let r: SceneResult = serde_json::from_slice(&json).unwrap();
        assert_eq!((r.stats.frames, r.stats.mean_fps), (40, 40.0));
        assert!((r.sim_ms_mean - 3.0).abs() < 1e-3 && r.sim_ms_max == 3.0);
        assert_eq!((r.lod0_mean, r.dropped, r.refused), (7.0, 40, 4));
        assert_eq!((r.width, r.height), SIZE);
        assert_eq!((r.unfocused, r.invalid), (false, None));
        let models = r.models.unwrap();
        assert!(models.loaded == 0 && models.wanted > 0);
        let doors = r.doors.unwrap();
        assert_eq!((doors.loaded, doors.wanted, doors.triangles), (0, 3, 0));
        let long = r.long.unwrap();
        assert_eq!((long.from_ms, long.count, long.beat), (37.5, 0, None));
        let figures = r.figures.unwrap();
        assert_eq!((figures.loaded, figures.wanted), (10, 11));
        assert!(figures.pose_ms_mean >= 2.0, "{figures:?}");
        assert_eq!((figures.drawn, figures.animated), (1.0, 0.0));
        let triangles = (figures.triangles, figures.shadow_triangles);
        assert_eq!(triangles, (70.0, 6.0));
    }

    fn press(app: &mut App, key: KeyCode) {
        let window = app.world_mut().spawn_empty().id();
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code: key,
                logical_key: Key::Escape,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            });
    }

    /// Andere Eingaben kommen in der Ansicht nicht an.
    #[test]
    fn inputs_are_muted() {
        let (mut app, _) = plugin_app("eingabe");
        press(&mut app, KeyCode::Tab);
        let delta = Vec2::ONE;
        app.world_mut().write_message(MouseMotion { delta });
        app.update();
        let world = app.world();
        let keys = world.resource::<ButtonInput<KeyCode>>();
        assert!(!keys.just_pressed(KeyCode::Tab) && !keys.pressed(KeyCode::Tab));
        let motion = world.resource::<AccumulatedMouseMotion>();
        assert_eq!(motion.delta, Vec2::ZERO);
        assert_eq!(app.should_exit(), None);
    }

    /// Beides endet mit dem eigenen Code, auch wenn Bevy das Schließen
    /// zusätzlich als Erfolg meldet.
    #[test]
    fn escape_and_close_abort() {
        let (mut app, _) = plugin_app("eingabe");
        press(&mut app, KeyCode::Escape);
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::from_code(ABORTED)));

        let (mut app, _) = plugin_app("eingabe");
        let window = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(AppExit::Success);
        app.world_mut()
            .write_message(WindowCloseRequested { window });
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::from_code(ABORTED)));
    }
}
