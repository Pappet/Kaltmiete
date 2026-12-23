//! Eine Szene messen: eigenes Programm, eigenes Fenster (`--messszene`).
//!
//! Der Takt steht, bis das Fenster den Fokus hat, sonst wären Treppe und
//! Ladenöffnung schon vorbei. Bekommt es ihn nie, geht es nach [`FOCUS_WAIT`]
//! ohne weiter: Gedrosselt wird auch dann nicht (`WinitSettings::continuous`),
//! und niemand muss etwas anklicken. Hatte es ihn und bekommt ihn nicht zurück,
//! liegt etwas davor; die Szene läuft durch, ist aber ungültig. Nach dem
//! Einlaufen zählt jedes Bild.

use std::path::PathBuf;
use std::time::Duration;

use bevy::ecs::system::NonSendMarker;
use bevy::input::InputSystems;
use bevy::input::keyboard::Key;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::window::{
    Monitor, MonitorSelection, OnMonitor, PresentMode, PrimaryWindow, WindowCloseRequested,
    WindowFocused, WindowMode, WindowOccluded, WindowResolution,
};
use bevy::winit::{WINIT_WINDOWS, WinitSettings};
use city_core::SimTime;
use city_physics::prelude::walk::WalkState;
use city_sim::SimWorld;

use super::{Invalid, SceneResult, SceneView};
use crate::args::{Args, Measure, START_DAY};
use crate::bridge::{Clockwork, CurrentScene, TickSpent};
use crate::frames::FrameTimes;
use crate::player::Player;

/// Exit-Code nach `Esc` oder geschlossenem Fenster.
pub const ABORTED: u8 = 10;
/// So lange läuft eine Szene ein, bevor die Messung beginnt.
const WARM_UP: Duration = Duration::from_secs(5);
const WARM_UP_FRAMES: u32 = 120;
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
    covered: Option<bool>,
    /// Fenster und Bildschirm in echten Pixeln.
    size: (u32, u32),
    screen: Option<(u32, u32)>,
    tick: Duration,
    lod0: usize,
    /// Verworfene Ticks seit dem Start.
    dropped: u64,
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
    tick_sum: Duration,
    tick_max: Duration,
    lod0_sum: usize,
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
            tick_sum: Duration::ZERO,
            tick_max: Duration::ZERO,
            lod0_sum: 0,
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
        let lost = self.focused && f.focused == Some(false);
        self.focused = f.focused.unwrap_or(self.focused);
        self.had_focus |= self.focused;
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
                if *time >= self.window {
                    self.phase = Phase::Done;
                }
                self.count(f, lost);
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

    fn count(&mut self, f: &Frame, lost: bool) {
        self.times.push(1_000.0 * f.dt.as_secs_f32());
        self.tick_sum += f.tick;
        self.tick_max = self.tick_max.max(f.tick);
        self.lod0_sum += f.lod0;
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

    /// `None`, solange die Messung läuft. `adapter` und Bildwiederholrate trägt
    /// der Aufrufer ein.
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
        })
    }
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
                over: false,
            })
            .add_systems(Startup, start)
            .add_systems(PreUpdate, (abort, mute).chain().after(InputSystems))
            .add_systems(Last, drive);
    }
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

#[allow(clippy::too_many_arguments)]
fn drive(
    _main_thread: NonSendMarker,
    time: Res<Time<Real>>,
    spent: Res<TickSpent>,
    scene: Res<CurrentScene>,
    adapter: Option<Res<RenderAdapterInfo>>,
    window: MainWindow,
    monitors: Query<&Monitor>,
    mut focus: MessageReader<WindowFocused>,
    mut cover: MessageReader<WindowOccluded>,
    mut clock: ResMut<Clockwork>,
    mut session: ResMut<Session>,
    mut exit: MessageWriter<AppExit>,
) {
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
    session.run.frame(&Frame {
        dt: time.delta(),
        focused: focus.read().last().map(|m| m.focused),
        covered: cover.read().last().map(|m| m.occluded),
        size: (window.physical_width(), window.physical_height()),
        screen: monitor.map(|m| (m.physical_width, m.physical_height)),
        tick: spent.0,
        lod0: scene.0.counters.full,
        dropped: clock.dropped,
    });
    clock.paused = session.run.holds();
    let Some(mut result) = session.run.result() else {
        return;
    };
    session.over = true;
    result.refused = session.refused;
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
    use crate::bridge::Content;
    use crate::camera::{CamPoint, CamSpec, find_agent, named_points, parse_cam_spec};
    use crate::graybox::{self, Occluders, ViewCut};
    use crate::intent_log::ViewPose;
    use crate::measure::{MeasureScene, SCENES};
    use crate::player::{EYE_HEIGHT, projection};
    use bevy::input::InputPlugin;
    use bevy::input::mouse::MouseMotion;
    use city_core::TimeScale;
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
            clock.focus = crate::first_focus(&args, &cam, None, &content.layout);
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

    /// Wände, Decken und Treppen des Viertels, alle sichtbar.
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

    /// App mit den Eingabe-Systemen der Messung.
    fn input_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin))
            .add_message::<WindowCloseRequested>()
            .insert_resource(Session {
                run: Run::new(1, None),
                refused: 0,
                out: PathBuf::new(),
                over: false,
            })
            .add_systems(PreUpdate, (abort, mute).chain().after(InputSystems));
        app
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
        let mut app = input_app();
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
        let mut app = input_app();
        press(&mut app, KeyCode::Escape);
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::from_code(ABORTED)));

        let mut app = input_app();
        let window = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(AppExit::Success);
        app.world_mut()
            .write_message(WindowCloseRequested { window });
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::from_code(ABORTED)));
    }
}
