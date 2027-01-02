//! Aufnahme-Modus: `--screenshot PFAD.png` und `--shots DATEI`, mit
//! `--headless` ohne Fenster.
//!
//! Nach `render.md` (M3, Machbarkeit im Container):
//!
//! - Headless rendert die Kamera in ein `Image` ([`OffscreenTarget`]); ohne
//!   `--headless` wird das Fenster aufgenommen.
//! - Die Pipelines werden immer synchron kompiliert (`main.rs`), und eine
//!   Aufnahme wird erst ausgelöst, wenn nach dem Einstellen von Zeitpunkt,
//!   Kamera und Schnitt 3 Frames lang keine Pipeline mehr wartet
//!   (Bereitschaftsprüfung). Eine feste Frame-Zahl liefert mit asynchroner
//!   Kompilierung stille Schwarz- oder Leerbilder.
//! - Die Simulation steht (der Takt ist gehalten); für jede Aufnahme spult
//!   der Ablauf sie mit `run_until(…, true)` bis zum Zeitpunkt vor. Die
//!   nächste Aufnahme beginnt erst, wenn das Bild zurückgelesen ist.
//! - In Serien mit Spieler ([`CaptureRequest::player`]) sendet der Ablauf dabei Pose, Wahl,
//!   Abbruch und Mängelmeldung über `Clockwork::send` wie im Spiel. Für ein Bild aus seinen
//!   Augen steht der Spieler dort und die Ansicht ist First-Person: So gelten Fadenkreuz,
//!   Angebot und Sperren wie im Spiel, ohne eigene Bedingung je System. Die Antworten der
//!   Simulation liest der Ablauf selbst. Was nach Echtzeit verblasst, richtet sich im Bild
//!   nach der Spielzeit: die Antwort auf eine Mängelmeldung ([`Note::still`]), die
//!   Einblendung bei neuer Post ([`Toast::still`]) und der Grund, aus dem ein Zeitraffer
//!   endete ([`Resting::still`]). Andere Meldungen gibt es in Bildern nicht. Ein Tempo
//!   sendet der Ablauf nie, für die Haltgründe zählt es nicht.
//! - Nach [`MAX_FRAMES`] Frames ohne Bild endet das Programm mit Exit-Code
//!   ≠ 0. `main` prüft nach dem Ende zusätzlich, ob jede Datei existiert
//!   (ein Render-Fehler beendet Bevy sonst mit Exit 0 ohne Bild).
//! - Grobprüfung (Entwurf §2.5): Zeigen weniger als [`MIN_CONTENT_SHARE`]
//!   der Pixel etwas anderes als den Himmel (`ClearColor` zum Zeitpunkt des
//!   Bildes), endet das Programm nach der
//!   Serie mit Exit-Code ≠ 0. Das Bild bleibt zur Ansicht liegen.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

use bevy::{
    camera::RenderTarget,
    diagnostic::FrameCount,
    ecs::system::{NonSendMarker, SystemParam},
    prelude::*,
    render::{
        Render, RenderApp,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};
use city_core::{AgentId, Intent, SimTime};
use city_sim::player::{PlayerEvent, PlayerEventKind, Stop};
use city_sim::{NavStats, SimWorld};

use crate::act::Note;
use crate::act_text;
use crate::bridge::{BridgeSet, Clockwork, Content, CurrentScene, Sim};
use crate::camera::{CamPoint, FlyCam, Follow};
use crate::carry::{self, Bag};
use crate::doors::Doors;
use crate::graybox::ViewCut;
use crate::intent_log::ViewPose;
use crate::lapse::Resting;
use crate::letting::{self, Lettings};
use crate::menu::Menu;
use crate::player::{self, Player, ViewMode};
use crate::post::{Post, Toast};
use crate::recap::{self, Review};
use crate::shots::{FloorSpec, Grip, LettingKey, MenuShot};
use crate::till::Desk;
use crate::till_flow::Press;

/// Frames je Aufnahme (nach `min_frames` bei der ersten), nach denen ohne
/// Bild abgebrochen wird.
pub const MAX_FRAMES: u32 = 600;

/// Mindestanteil der Pixel, die nicht Himmel sind.
pub const MIN_CONTENT_SHARE: f32 = 0.10;

/// Abweichung je Kanal (0–255), bis zu der ein Pixel als Himmel gilt.
const SKY_TOLERANCE: u8 = 2;

/// So viele Frames hintereinander darf keine Pipeline warten.
const READY_FRAMES: u32 = 3;

/// Ziel der Kamera im Headless-Modus. Bevy findet das Ziel einer Aufnahme nur mit
/// demselben Skalierungsfaktor, das Bild allein genügt nicht.
#[derive(Resource)]
pub struct OffscreenTarget(pub RenderTarget);

/// Kamera einer Aufnahme (Folgekamera schon zum Agenten aufgelöst).
#[derive(Clone, Debug, PartialEq)]
pub enum ShotCam {
    /// Kamera bleibt, wie sie ist (`--screenshot`).
    Keep,
    Point(CamPoint),
    Follow {
        agent: AgentId,
        offset: Vec3,
    },
    /// Blick eines Spielers: dessen Sichtfeld, mit Decken.
    FirstPerson(CamPoint),
}

impl ShotCam {
    /// Fuß des Spielers, aus dessen Augen das Bild ist.
    fn viewer(&self) -> Option<Vec3> {
        match self {
            Self::FirstPerson(p) => Some(p.pos - Vec3::Y * player::EYE_HEIGHT),
            Self::Keep | Self::Point(_) | Self::Follow { .. } => None,
        }
    }
}

/// Eine Aufnahme.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// Zeitpunkt; `None` = wie gestartet.
    pub at: Option<SimTime>,
    pub cam: ShotCam,
    /// `None` = Schnitt wie gestartet.
    pub floor: Option<FloorSpec>,
    pub path: PathBuf,
    /// Was der Spieler davor tut, nach Zeit.
    pub acts: Vec<Act>,
}

/// Eine Handlung des Spielers.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// Zeile der Serie, für Meldungen.
    pub line: usize,
    pub at: SimTime,
    /// Pose vor einer Wahl.
    pub pose: Option<ViewPose>,
    pub what: Deed,
}

/// Was er dabei tut.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Send(Intent),
    /// Nur die Ansicht: Die Simulation erfährt davon nichts.
    OpenPost,
    /// Markiert alles bis zur neuesten Nachricht als gelesen.
    ClosePost,
    /// Öffnet oder schließt den Tagesrückblick, auch nur in der Ansicht.
    Recap(bool),
    /// Greift nach dem, was vor ihm liegt, oder tut etwas mit dem, was er trägt.
    Grip(Grip),
    /// Öffnet oder schließt die Tasche, auch nur in der Ansicht.
    Bag(bool),
    /// Zeigt eine Seite des Menüs, auch nur in der Ansicht.
    Menu(Option<MenuShot>),
    /// Öffnet oder schließt die Vermietung oder drückt dort eine Taste.
    Letting(LettingKey),
    /// Öffnet den Kasten zum Warten und Schlafen, auch nur in der Ansicht.
    OpenRest,
    /// Tippt an der Kasse. Erst der Abschluss geht an die Simulation.
    Till(Vec<Press>),
}

/// Anzeige des Spielers, die eine Aufnahme selbst stellt. Ohne ihn fehlt alles außer dem
/// Content.
#[derive(SystemParam)]
struct Hud<'w> {
    content: Res<'w, Content>,
    note: Option<ResMut<'w, Note>>,
    post: Option<ResMut<'w, Post>>,
    toast: Option<ResMut<'w, Toast>>,
    rest: Option<ResMut<'w, Resting>>,
    desk: Option<ResMut<'w, Desk>>,
    review: Option<ResMut<'w, Review>>,
    menu: Option<ResMut<'w, Menu>>,
    bag: Option<ResMut<'w, Bag>>,
    lettings: Option<ResMut<'w, Lettings>>,
}

impl Hud<'_> {
    /// Rechnet bis `to` und merkt sich unterwegs jedes Ende eines Zeitraffers.
    fn run(&mut self, sim: &mut SimWorld, clock: &Clockwork, to: SimTime) {
        while sim.run_until_halt(to, true) == Stop::Halt {
            if let Some(halt) = sim.last_halt() {
                let at = city_scene::clock_text_seconds(halt.at);
                info!("Zeitraffer endet {at}: {:?}", halt.reason);
            }
            if let Some(rest) = &mut self.rest {
                rest.note_halt(sim, clock, &self.content.registry);
            }
        }
    }

    /// Meldung, Einblendung und Zeitraffer zum Zeitpunkt des Bilds, von außen keine.
    fn set(&mut self, sim: &SimWorld, clock: &Clockwork, eyes: bool, events: &[PlayerEvent]) {
        let registry = &self.content.registry;
        if let Some(note) = &mut self.note {
            **note = Note::default();
            if eyes {
                note.still(sim, events, registry);
            }
        }
        if let (Some(toast), Some(post)) = (&mut self.toast, &self.post) {
            **toast = Toast::default();
            if eyes {
                toast.still(sim, post, registry);
            }
        }
        if let Some(rest) = &mut self.rest {
            rest.still(sim, clock, eyes);
        }
    }
}

/// Was aufgenommen wird.
#[derive(Resource, Clone, Debug)]
pub struct CaptureRequest {
    /// Nach Zeit sortiert.
    pub shots: Vec<Shot>,
    /// Mindestzahl Frames vor der ersten Aufnahme (Messung der Frame-Zeit).
    pub min_frames: u32,
    /// Programmstart, für die Zeitangaben im Log.
    pub started: Instant,
    /// Decken in den Aufnahmen des Beobachters (`--decken`).
    pub covers: bool,
    /// Serie mit Spieler.
    pub player: bool,
}

/// Anteil der Pixel, die nicht die Farbe `sky` haben (±[`SKY_TOLERANCE`] je
/// Kanal, sRGB). `None`, wenn das Bildformat nicht lesbar ist.
pub fn content_share(image: &Image, sky: Color) -> Option<f32> {
    let rgba = image.clone().try_into_dynamic().ok()?.to_rgba8();
    let [r, g, b, _] = sky.to_srgba().to_u8_array();
    let total = rgba.pixels().len();
    if total == 0 {
        return None;
    }
    let near = |a: u8, b: u8| a.abs_diff(b) <= SKY_TOLERANCE;
    let content = rgba
        .pixels()
        .filter(|p| !(near(p[0], r) && near(p[1], g) && near(p[2], b)))
        .count();
    Some(content as f32 / total as f32)
}

/// Anzahl wartender Pipelines aus der Render-Welt (`u32::MAX` = noch unbekannt).
#[derive(Resource, Clone)]
struct PendingPipelines(Arc<AtomicU32>);

/// Ablauf der Serie.
#[derive(Resource, Debug, Default)]
struct CaptureState {
    /// Index der aktuellen Aufnahme.
    index: usize,
    /// Frame, in dem die aktuelle Aufnahme eingestellt wurde.
    prepared_at: Option<u32>,
    ready_since: Option<u32>,
    requested: bool,
    /// Bild der aktuellen Aufnahme zurückgelesen.
    captured: bool,
    /// Aufnahmen, deren Grobprüfung fehlschlug.
    failed: Vec<PathBuf>,
}

/// Bindet den Aufnahme-Modus ein.
pub struct CapturePlugin(pub CaptureRequest);

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        let pending = PendingPipelines(Arc::new(AtomicU32::new(u32::MAX)));
        app.insert_resource(self.0.clone())
            .insert_resource(pending.clone())
            .init_resource::<CaptureState>()
            .add_systems(Update, run_shots.in_set(BridgeSet::Input));
        app.sub_app_mut(RenderApp)
            .insert_resource(pending)
            .add_systems(Render, count_pending_pipelines);
    }
}

fn count_pending_pipelines(cache: Res<PipelineCache>, pending: Res<PendingPipelines>) {
    let n = cache.waiting_pipelines().count() as u32;
    pending.0.store(n, Ordering::Relaxed);
}

/// Pose aus der Kamera eines Bilds.
pub fn view_pose(eyes: &CamPoint) -> ViewPose {
    ViewPose {
        eye: eyes.pos,
        yaw_deg: eyes.yaw_deg,
        pitch_deg: eyes.pitch_deg,
    }
}

/// Führt eine Handlung aus und rechnet den Tick, der sie beantwortet.
fn perform(act: &Act, sim: &mut Sim, clock: &mut Clockwork, hud: &mut Hud) -> Result<(), String> {
    let fail = |why: String| format!("Zeile {}: {why}", act.line);
    let sim = &mut sim.0;
    hud.run(sim, clock, act.at);
    // Der Kasten steht bis zur nächsten Handlung.
    if let Some(rest) = &mut hud.rest {
        rest.posed = act.what == Deed::OpenRest;
    }
    let lets = hud.lettings.as_ref().is_some_and(|l| l.open);
    let wish = match (&act.what, &mut hud.post) {
        // Die Kästen liegen am selben Platz.
        (Deed::OpenRest | Deed::Letting(LettingKey::Open), Some(post)) if post.open => {
            return Err(fail("vorher `postfach … zu`".into()));
        }
        (Deed::OpenRest | Deed::OpenPost, _) if lets => {
            return Err(fail("vorher `vermietung … zu`".into()));
        }
        (Deed::Letting(key), _) => {
            let Some(lettings) = &mut hud.lettings else {
                return Err(fail("ohne Vermietung".into()));
            };
            let press = match key {
                LettingKey::Open if !letting::lets(sim) => {
                    return Err(fail("ihm gehört kein Haus".into()));
                }
                LettingKey::Open => {
                    lettings.show(sim);
                    return Ok(());
                }
                LettingKey::Close => {
                    lettings.close();
                    return Ok(());
                }
                LettingKey::Press(_) if !lets => {
                    return Err(fail("vorher `vermietung … auf`".into()));
                }
                LettingKey::Press(press) => *press,
            };
            match lettings.press(press, sim, false) {
                Some(Ok(wish)) => wish,
                Some(Err(why)) => return Err(fail(why)),
                None => return Ok(()),
            }
        }
        (Deed::OpenRest, _) => return Ok(()),
        (Deed::Till(typed), _) => {
            let Some(desk) = &mut hud.desk else {
                return Err(fail("ohne Kasse".into()));
            };
            desk.sync(sim, &hud.content.registry);
            if !desk.busy() {
                return Err(fail("an seiner Kasse bezahlt gerade niemand".into()));
            }
            let wishes = typed.iter().filter_map(|&press| desk.press(press, act.at));
            let Some(done) = wishes.last() else {
                return Ok(());
            };
            clock
                .send(sim, act.at, done)
                .map_err(|e| fail(format!("nicht gesendet: {e}")))?;
            hud.run(sim, clock, act.at + 1);
            return Ok(());
        }
        (Deed::Recap(open), _) => {
            let Some(review) = &mut hud.review else {
                return Err(fail("ohne Rückblick".into()));
            };
            if *open && recap::data(sim).is_none() {
                return Err(fail("es gibt noch keinen Rückblick".into()));
            }
            review.open = *open;
            return Ok(());
        }
        (Deed::Bag(open), _) => {
            let Some(bag) = &mut hud.bag else {
                return Err(fail("ohne Tasche".into()));
            };
            bag.open = *open;
            return Ok(());
        }
        (Deed::Grip(what), _) => {
            let eyes = act.pose.as_ref().expect("ein Griff hat einen Ort");
            carry::posed(*what, eyes, sim).map_err(fail)?
        }
        (Deed::Menu(page), _) => {
            let Some(menu) = &mut hud.menu else {
                return Err(fail("ohne Menü".into()));
            };
            **menu = page.map_or_else(Menu::default, |page| {
                Menu::sample(page, &hud.content.registry)
            });
            return Ok(());
        }
        (Deed::Send(intent), _) => intent.clone(),
        (Deed::OpenPost | Deed::ClosePost, None) => return Err(fail("ohne Postfach".into())),
        (Deed::OpenPost, Some(post)) => {
            post.show(sim, None);
            return Ok(());
        }
        (Deed::ClosePost, Some(post)) => {
            post.close(sim);
            // Ohne Ungelesenes gibt es nichts zu senden.
            let Some(up_to) = post.to_send(sim) else {
                return Ok(());
            };
            Intent::MarkMessagesRead { up_to }
        }
    };
    sim.drain_player_events();
    let pose = act.pose.as_ref().map(ViewPose::intent);
    for intent in pose.into_iter().chain([wish.clone()]) {
        clock
            .send(sim, act.at, intent)
            .map_err(|e| fail(format!("nicht gesendet: {e}")))?;
    }
    hud.run(sim, clock, act.at + 1);
    let events = sim.drain_player_events();
    if let Intent::ReportDefect { object } = wish {
        // Im selben Tick kann auch etwas anderes fertig werden.
        let answer = events.iter().find_map(|e| match e.kind {
            PlayerEventKind::DefectReported { .. } if e.object == object => Some(Ok(())),
            PlayerEventKind::ReportRejected(why) => Some(Err(why)),
            _ => None,
        });
        return match answer {
            Some(Ok(())) => Ok(()),
            Some(Err(why)) => {
                let why = act_text::not_reported(why);
                Err(fail(format!("Meldung abgelehnt: {why}")))
            }
            // Nach der Räumung gibt es niemanden mehr, der meldet.
            None => Err(fail("Meldung ohne Antwort".into())),
        };
    }
    if let Intent::MarkMessagesRead { .. } = wish {
        return Ok(());
    }
    if let Intent::SetLapse(_) = wish {
        // Er kann im selben Tick schon wieder enden.
        let ended = sim.last_halt().is_some_and(|h| h.at > act.at);
        return match ended || sim.lapse().is_some() {
            true => Ok(()),
            false => Err(fail("der Zeitraffer beginnt nicht".into())),
        };
    }
    // Die erste Antwort zählt: Eine sehr kurze Interaktion könnte schon zu Ende sein.
    match (&wish, events.first().map(|e| &e.kind)) {
        (_, Some(PlayerEventKind::LettingRejected(why))) => {
            Err(fail(format!("Vermietung abgelehnt: {why}")))
        }
        (Intent::ChooseInteraction { interaction, .. }, Some(PlayerEventKind::Rejected(why))) => {
            Err(fail(format!("`{interaction}` abgelehnt: {why}")))
        }
        (Intent::UseItem { .. }, Some(PlayerEventKind::ItemRejected { error, .. })) => {
            Err(fail(format!("Griff abgelehnt: {error}")))
        }
        (_, None) => Err(fail("ohne Antwort, es war nichts zu tun".into())),
        _ => {
            let stand = sim.player_task().map(|t| t.phase);
            info!(
                "Zeile {}, {}: {stand:?}",
                act.line,
                city_scene::clock_text_seconds(sim.now())
            );
            Ok(())
        }
    }
}

/// Alles, was der Spieler bis zu einer Aufnahme tut, und wo er in ihr steht. Seine Pose geht
/// einen Tick vorher hinaus, damit Raum und Angebot zum Blick passen.
fn play(
    shot: &Shot,
    sim: &mut Sim,
    clock: &mut Clockwork,
    mode: &mut ResMut<ViewMode>,
    player: &mut Player,
    hud: &mut Hud,
) -> Result<(), String> {
    let known = sim.0.player_messages().next_back().map(|m| m.id);
    for act in &shot.acts {
        perform(act, sim, clock, hud)?;
    }
    let eyes = match &shot.cam {
        ShotCam::FirstPerson(eyes) => Some(eyes),
        ShotCam::Keep | ShotCam::Point(_) | ShotCam::Follow { .. } => None,
    };
    if let Some(at) = shot.at {
        // Im Autopilot schaltete eine Pose ihn aus; `autopilot` stellt ihn an seinen Körper.
        if let Some(eyes) = eyes.filter(|_| !sim.0.autopilot()) {
            let before = SimTime::from_ticks(at.ticks().saturating_sub(1));
            hud.run(&mut sim.0, clock, before);
            clock
                .send(&mut sim.0, before, view_pose(eyes).intent())
                .map_err(|e| format!("{}: Pose nicht gesendet: {e}", shot.path.display()))?;
        }
        hud.run(&mut sim.0, clock, at);
    }
    // Sonst stünde im Bild als Meldung, was Minuten vorher fertig war.
    let events = sim.0.drain_player_events();
    for m in sim.0.player_messages().filter(|m| Some(m.id) > known) {
        let at = city_scene::clock_text_seconds(m.at);
        info!("Post {at}: {:?}", m.kind);
    }
    hud.set(&sim.0, clock, eyes.is_some(), &events);
    let Some(eyes) = eyes else {
        mode.set_if_neq(ViewMode::Observer);
        return Ok(());
    };
    mode.set_if_neq(ViewMode::FirstPerson);
    player.place(
        eyes.pos - Vec3::Y * player::EYE_HEIGHT,
        eyes.yaw_deg,
        eyes.pitch_deg,
    );
    Ok(())
}

/// Stellt Zeitpunkt, Kamera und Schnitt einer Aufnahme ein, und wer in ihr vor den
/// Türen steht.
#[allow(clippy::too_many_arguments)]
fn prepare(
    shot: &Shot,
    sim: &mut Sim,
    cut: &mut ViewCut,
    follow: &mut Follow,
    cams: &mut Query<(&mut FlyCam, &mut Transform, &mut Projection)>,
    doors: &mut Doors,
    covers: bool,
) {
    if let Some(at) = shot.at
        && at > sim.0.now()
    {
        sim.0.run_until(at, true);
    }
    follow.auto_floor = shot.floor == Some(FloorSpec::Auto);
    doors.viewer = shot.cam.viewer();
    match &shot.cam {
        ShotCam::Keep => {}
        ShotCam::Point(p) | ShotCam::FirstPerson(p) => {
            follow.agent = None;
            for (mut cam, mut tf, _) in cams.iter_mut() {
                cam.yaw_deg = p.yaw_deg;
                cam.pitch_deg = p.pitch_deg;
                *tf = p.transform();
            }
        }
        ShotCam::Follow { agent, offset } => {
            follow.agent = Some(*agent);
            follow.offset = *offset;
        }
    }
    if shot.cam != ShotCam::Keep {
        let player = matches!(shot.cam, ShotCam::FirstPerson(_));
        cut.covers = player || covers;
        for (_, _, mut lens) in cams.iter_mut() {
            *lens = if player {
                player::projection()
            } else {
                Projection::default()
            };
        }
    }
    match shot.floor {
        None | Some(FloorSpec::Auto) => {}
        Some(FloorSpec::All) => cut.floor = None,
        Some(FloorSpec::Level(n)) => cut.floor = Some(n),
    }
}

/// Gingen alle Körper echte Wege und kamen rechtzeitig an? Eine Ersatzstrecke
/// führt gerade durch Wände und Möbel, ein Abgleich ist ein Sprung; beides und
/// eine große Verspätung darf eine Serie nicht zeigen.
fn bodies_walked(stats: &NavStats) -> bool {
    stats.stuck() == 0
}

/// Läuft wie der Takt im Hauptthread, denn [`prepare`] spult die Simulation
/// vor (siehe `bridge::tick`).
#[allow(clippy::too_many_arguments)]
fn run_shots(
    _main_thread: NonSendMarker,
    mut commands: Commands,
    request: Res<CaptureRequest>,
    frames: Res<FrameCount>,
    target: Option<Res<OffscreenTarget>>,
    pending: Res<PendingPipelines>,
    mut state: ResMut<CaptureState>,
    (mut sim, mut clock): (ResMut<Sim>, ResMut<Clockwork>),
    (mut mode, mut player, mut hud): (ResMut<ViewMode>, ResMut<Player>, Hud),
    scene: Res<CurrentScene>,
    mut cut: ResMut<ViewCut>,
    mut follow: ResMut<Follow>,
    mut cams: Query<(&mut FlyCam, &mut Transform, &mut Projection)>,
    mut doors: ResMut<Doors>,
    clear: Res<ClearColor>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(shot) = request.shots.get(state.index) else {
        return;
    };
    if state.captured {
        state.index += 1;
        state.prepared_at = None;
        state.ready_since = None;
        state.requested = false;
        state.captured = false;
        if state.index == request.shots.len() {
            let stats = sim.0.nav_stats();
            if stats != default() {
                info!("Körperwege: {stats:?}");
            }
            let mut ok = state.failed.is_empty();
            if !ok {
                error!("Grobprüfung fehlgeschlagen: {:?}", state.failed);
            }
            if !bodies_walked(&stats) {
                error!(
                    "Ein Bewohner in LOD 0 ging durch Wände, sprang oder kam viel zu spät (siehe Körperwege)"
                );
                ok = false;
            }
            exit.write(if ok {
                AppExit::Success
            } else {
                AppExit::error()
            });
        }
        return;
    }
    let prepared_at = match state.prepared_at {
        Some(f) => f,
        None => {
            if frames.0 < request.min_frames {
                return;
            }
            if request.player
                && let Err(e) = play(shot, &mut sim, &mut clock, &mut mode, &mut player, &mut hud)
            {
                error!("Serie abgebrochen, {e}");
                exit.write(AppExit::error());
                return;
            }
            prepare(
                shot,
                &mut sim,
                &mut cut,
                &mut follow,
                &mut cams,
                &mut doors,
                request.covers,
            );
            state.prepared_at = Some(frames.0);
            frames.0
        }
    };
    if frames.0 > prepared_at.saturating_add(MAX_FRAMES) {
        error!(
            "Kein Bild nach {MAX_FRAMES} Frames für {}, Abbruch",
            shot.path.display()
        );
        exit.write(AppExit::error());
        return;
    }
    if state.requested {
        return;
    }
    if pending.0.load(Ordering::Relaxed) != 0 {
        state.ready_since = None;
        return;
    }
    // Erst ab dem Frame nach dem Einstellen zählen: Szene, Kapseln und
    // Beschriftungen brauchen je einen Frame.
    let since = *state
        .ready_since
        .get_or_insert(frames.0.max(prepared_at + 1));
    if frames.0 < since + READY_FRAMES {
        return;
    }
    state.requested = true;
    // Die Folgekamera bleibt stehen, solange der Bewohner unsichtbar ist
    // (Außenwelt, Tram); das Bild zeigt dann nicht, was verlangt ist. Gilt
    // für `folge:` in der Serie und für `--screenshot --cam folge:NAME`.
    if let Some(agent) = follow.agent
        && !scene.0.agents.iter().any(|v| v.agent == agent)
    {
        error!(
            "{agent} ist zur Aufnahme nicht sichtbar (Außenwelt oder Tram), die \
             Folgekamera steht: {}",
            shot.path.display()
        );
        state.failed.push(shot.path.clone());
    }
    let screenshot = match target {
        Some(t) => Screenshot(t.0.clone()),
        None => Screenshot::primary_window(),
    };
    info!(
        "Aufnahme {}/{} ({}) angefordert bei Frame {} nach {:?}",
        state.index + 1,
        request.shots.len(),
        shot.path.display(),
        frames.0,
        request.started.elapsed()
    );
    // Der Himmel folgt der Uhr. Sie steht seit mehreren Frames, er gehört also schon
    // zu diesem Zeitpunkt.
    let (t0, sky, path) = (request.started, clear.0, shot.path.clone());
    commands
        .spawn(screenshot)
        .observe(save_to_disk(shot.path.clone()))
        .observe(
            move |captured: On<ScreenshotCaptured>,
                  frames: Res<FrameCount>,
                  mut state: ResMut<CaptureState>| {
                info!(
                    "Aufnahme zurückgelesen bei Frame {} nach {:?}",
                    frames.0,
                    t0.elapsed()
                );
                match content_share(&captured.image, sky) {
                    Some(share) if share >= MIN_CONTENT_SHARE => {
                        info!("Bildinhalt: {:.1} % der Pixel nicht Himmel", share * 100.0);
                    }
                    Some(share) => {
                        error!(
                            "Bild fast nur Himmel: {:.1} % Inhalt, mindestens {:.0} % verlangt \
                             (Kamera oder Schnitt prüfen): {}",
                            share * 100.0,
                            MIN_CONTENT_SHARE * 100.0,
                            path.display()
                        );
                        state.failed.push(path.clone());
                    }
                    None => {
                        error!("Bildformat für die Grobprüfung nicht lesbar");
                        state.failed.push(path.clone());
                    }
                }
                state.captured = true;
            },
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::act::{ActPlugin, Offer};
    use crate::aim::{Aim, AimPlugin};
    use crate::args::{Args, PlayerChoice};
    use crate::bridge::Content;
    use crate::camera::{CamSpec, parse_cam_spec};
    use crate::doors::{DoorsPlugin, tests::mini as mini_doors};
    use crate::furniture::Furniture;
    use crate::lapse::{LapsePlugin, What};
    use crate::lapse_text;
    use crate::locks::{Locks, LocksPlugin, tests::game};
    use crate::player::tests::view_app_with;
    use crate::post::PostPlugin;
    use crate::recap::RecapPlugin;
    use crate::recap_text;
    use crate::shots;
    use crate::till::TillPlugin;
    use crate::till_text;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::{asset::RenderAssetUsages, render::render_resource::TextureFormat};
    use city_core::LapseGoal;
    use city_sim::Location;
    use city_sim::player::{PlayerPhase, PlayerTask};
    use city_sim::scheduler::AgentIndex;

    fn image(pixels: &[[u8; 4]]) -> Image {
        Image::new(
            bevy::render::render_resource::Extent3d {
                width: pixels.len() as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            pixels.concat(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }

    #[test]
    fn content_share_counts_non_sky_pixels() {
        let sky = Color::srgb(0.70, 0.80, 0.90);
        let [r, g, b, a] = sky.to_srgba().to_u8_array();
        let s = [r, g, b, a];
        // Leichte Abweichung gilt noch als Himmel.
        let near = [r + 1, g - 1, b, a];
        let wall = [229, 229, 234, 255];
        assert_eq!(content_share(&image(&[s, s, near, s]), sky), Some(0.0));
        assert_eq!(content_share(&image(&[s, wall, wall, s]), sky), Some(0.5));
        let share = content_share(
            &image(&[s; 9].iter().copied().chain([wall]).collect::<Vec<_>>()),
            sky,
        );
        assert_eq!(share, Some(0.1));
    }

    /// Aus Augenhöhe vor der Tür der Bruchbude steht sie offen, wie beim Start mit
    /// `--fp`; in der nächsten Aufnahme von außen ist sie wieder zu.
    #[test]
    fn aus_augenhoehe_ist_die_tuer_offen() {
        let doors = mini_doors();
        let home = |o: &city_graybox::Opening| {
            [&o.a_key, &o.b_key].map(String::as_str) == ["a_flat_2_room", "a_stairs_0"]
        };
        let i = doors.all.iter().position(|d| home(&d.opening)).unwrap();
        let mut app = view_app_with(60.0, false, false, |app| {
            app.insert_resource(doors).add_plugins(DoorsPlugin);
        });
        app.world_mut().resource_mut::<Clockwork>().held = true;
        for (cam, open) in [("fp:11.3,0,-8.5,-90,0", 1.0), ("11.3,1.6,-8.5,-90,0", 0.0)] {
            let cam = match parse_cam_spec(cam).unwrap() {
                CamSpec::FirstPerson(p) => ShotCam::FirstPerson(p),
                CamSpec::Point(p) => ShotCam::Point(p),
                CamSpec::Follow { .. } => unreachable!(),
            };
            let shot = Shot {
                at: None,
                cam,
                floor: None,
                path: PathBuf::new(),
                acts: Vec::new(),
            };
            let set = move |mut sim: ResMut<Sim>,
                            mut cut: ResMut<ViewCut>,
                            mut follow: ResMut<Follow>,
                            mut cams: Query<(&mut FlyCam, &mut Transform, &mut Projection)>,
                            mut doors: ResMut<Doors>| {
                let (cut, follow) = (&mut cut, &mut follow);
                prepare(&shot, &mut sim, cut, follow, &mut cams, &mut doors, false);
            };
            app.world_mut().run_system_once(set).unwrap();
            // Bis zum Bild vergehen mehrere Frames.
            for _ in 0..5 {
                app.update();
                let doors = app.world().resource::<Doors>();
                assert_eq!(doors.all[i].state.open(), open);
            }
        }
    }

    /// Was ein Bild einer Serie mit Spieler zeigt.
    #[derive(Debug)]
    struct Seen {
        /// Möbel im Fadenkreuz.
        aim: String,
        /// Zeilen im Angebot.
        rows: usize,
        /// Laufende Interaktion.
        task: Option<PlayerTask>,
        /// Ort des Spielers in der Simulation.
        place: String,
    }

    /// Stellt die Bilder einer Serie mit Spieler ein wie `run_shots` und gibt zurück, was
    /// `look` in jedem sieht, oder warum die Serie endet.
    fn run_series<T>(
        args: &Args,
        text: &str,
        look: impl Fn(&World) -> T,
    ) -> Result<Vec<T>, String> {
        run_series_with(args, text, |_| {}, look)
    }

    /// Wie [`run_series`]; `more` ergänzt die App vor dem ersten Bild.
    fn run_series_with<T>(
        args: &Args,
        text: &str,
        more: impl FnOnce(&mut App),
        look: impl Fn(&World) -> T,
    ) -> Result<Vec<T>, String> {
        let series = shots::parse(text, std::path::Path::new("")).unwrap();
        let mut app = view_app_with(60.0, true, false, |app| {
            let (content, sim, _) = crate::load(args, SimTime::ZERO).unwrap();
            let (_, furn) = city_graybox::furnish_registry(&content.registry, "mini").unwrap();
            app.insert_resource(content)
                .insert_resource(Sim(sim))
                .insert_resource(Locks::new(true))
                .insert_resource(mini_doors())
                .insert_resource(Furniture(furn))
                .add_plugins((DoorsPlugin, AimPlugin, LocksPlugin, ActPlugin, PostPlugin))
                .init_resource::<Lettings>()
                .add_plugins((LapsePlugin, RecapPlugin { auto: true }, TillPlugin));
            more(app);
        });
        app.world_mut().resource_mut::<Clockwork>().held = true;
        let mut seen = Vec::new();
        for line in &series.shots {
            let cam = match line.cam {
                CamSpec::FirstPerson(p) => ShotCam::FirstPerson(p),
                CamSpec::Point(p) => ShotCam::Point(p),
                CamSpec::Follow { .. } => unreachable!(),
            };
            let shot = Shot {
                at: Some(line.at),
                cam,
                floor: None,
                path: line.path.clone(),
                acts: line.acts.iter().map(|a| crate::act_of(a, "mini")).collect(),
            };
            let viewer = shot.cam.viewer();
            let set = move |mut sim: ResMut<Sim>,
                            mut clock: ResMut<Clockwork>,
                            (mut mode, mut player): (ResMut<ViewMode>, ResMut<Player>),
                            mut cut: ResMut<ViewCut>,
                            mut follow: ResMut<Follow>,
                            mut cams: Query<(&mut FlyCam, &mut Transform, &mut Projection)>,
                            mut doors: ResMut<Doors>,
                            mut hud: Hud| {
                play(
                    &shot,
                    &mut sim,
                    &mut clock,
                    &mut mode,
                    &mut player,
                    &mut hud,
                )?;
                let (cut, follow) = (&mut cut, &mut follow);
                prepare(&shot, &mut sim, cut, follow, &mut cams, &mut doors, false);
                Ok::<_, String>(())
            };
            app.world_mut().run_system_once(set).unwrap()?;
            for _ in 0..5 {
                app.update();
            }
            let world = app.world();
            assert_eq!(world.resource::<Sim>().0.now(), line.at);
            // Die Kamera bleibt, wo das Bild sie haben will.
            if let Some(foot) = viewer {
                let off = world.resource::<Player>().walk.foot.distance(foot);
                assert!(off < 0.02, "{off} m daneben");
            }
            seen.push(look(world));
        }
        Ok(seen)
    }

    /// Was die Bilder einer Serie im ausgelieferten Viertel zeigen. Eine alte Meldung steht
    /// nie da.
    fn play_series(text: &str) -> Result<Vec<Seen>, String> {
        // Als Aufnahme, wie im Programm: Sie beginnt nicht mit dem neuen Spiel.
        let args = Args {
            shots: Some("serie.txt".into()),
            ..game()
        };
        run_series(&args, text, |world| {
            assert_eq!(world.resource::<Note>().text, "");
            let aim = match world.resource::<Aim>() {
                Aim::Object(kind) => kind.clone(),
                other => format!("{other:?}"),
            };
            let sim = &world.resource::<Sim>().0;
            let agent = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
            let place = sim.world().get::<Location>(agent).unwrap().place;
            let (_, plan) = world.resource::<Content>().plan().unwrap();
            Seen {
                aim,
                rows: world.resource::<Offer>().rows.len(),
                task: sim.player_task(),
                place: plan.place_key(place).unwrap().to_owned(),
            }
        })
    }

    /// Eine Serie mit Spieler: Fadenkreuz und Angebot aus seinen Augen, Wahl und Abbruch
    /// wirken, und im Bild von außen gibt es kein Fadenkreuz.
    #[test]
    fn serie_mit_spieler() {
        let text = "\
spieler
1 07:00 fp:19,0,-7.1,-160,-24 alle a.png
wahl 1 07:02 19,0,-7.1,-160,-24 a_flat_2_fridge pantry.take
wahl 1 07:03 18.5,0,-7,-166,-35 a_flat_2_stove stove.cook
1 07:05 fp:18.5,0,-7,-166,-35 alle b.png
abbruch 1 07:06
1 07:06:01 18.5,8,-7,-166,-35 alle c.png
1 07:07 fp:18.5,0,-7,-166,-35 alle d.png
";
        let seen = play_series(text).unwrap();
        let task = |s: &Seen| s.task.as_ref().map(|t| t.interaction.clone());
        let seen: Vec<_> = seen.iter().map(|s| (&*s.aim, s.rows, task(s))).collect();
        assert_eq!(
            seen,
            [
                ("fridge", 3, None),
                ("stove", 1, Some("stove.cook".into())),
                ("Nothing", 0, None),
                ("stove", 1, None),
            ]
        );
    }

    /// Schon das erste Bild stellt ihn dorthin, wo die Kamera steht, ohne eine Handlung
    /// davor: Sein Ort in der Simulation ist der Laden, nicht seine Wohnung.
    #[test]
    fn bild_ohne_handlung_stellt_ihn_hin() {
        let seen = play_series("spieler\n1 07:49:50 fp:2,0,15.4,120,-12 alle a.png\n").unwrap();
        let [one] = &seen[..] else { unreachable!() };
        assert_eq!((&*one.place, &*one.aim), ("bakery_shop", "bakery_display"));
    }

    /// Die mitgelieferte Serie zeigt, was ihre Dateinamen sagen. Sie hängt an Uhrzeiten,
    /// Bestand und Schlange: Ändern sich Tagesabläufe, sind hier ihre Zeiten nachzustellen.
    #[test]
    fn serie_spieler_zeigt_ihren_morgen() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shots/spieler.txt");
        let seen = play_series(&std::fs::read_to_string(path).unwrap()).unwrap();
        let doing = |s: &Seen| match &s.task {
            None => "nichts".to_owned(),
            Some(t) => {
                let phase = match t.phase {
                    PlayerPhase::Running { .. } => "läuft",
                    PlayerPhase::AwaitingPartners { .. } => "wartet",
                    PlayerPhase::Queued { .. } => "steht an",
                };
                format!("{} {phase}", t.interaction)
            }
        };
        let seen: Vec<_> = (seen.iter())
            .map(|s| (&*s.place, &*s.aim, doing(s)))
            .collect();
        let want = [
            ("a_flat_2_room", "Nothing", "nichts"),
            ("a_flat_2_room", "fridge", "nichts"),
            ("a_flat_2_room", "stove", "nichts"),
            ("a_flat_2_room", "stove", "nichts"),
            ("a_flat_2_room", "stove", "stove.cook läuft"),
            ("bakery_shop", "bakery_display", "nichts"),
            ("bakery_shop", "bakery_counter", "nichts"),
            ("bakery_shop", "bakery_counter", "checkout.pay steht an"),
            ("bakery_shop", "bakery_counter", "checkout.pay läuft"),
        ];
        assert_eq!(seen, want.map(|(p, a, d)| (p, a, d.to_owned())));
    }

    /// Lehnt die Simulation ab, endet die Serie mit Zeile und Grund.
    #[test]
    fn abgelehnte_wahl_beendet_die_serie() {
        let stove = "wahl 1 07:03 18.5,0,-7,-166,-35 a_flat_2_stove stove.cook";
        let street = "wahl 1 07:03 5,0,1.5,-75,0 a_flat_2_faucet faucet.drink";
        for (act, want) in [
            (stove, "Zeile 2: `stove.cook` abgelehnt: "),
            (street, "Zeile 2: `faucet.drink` abgelehnt: "),
            ("abbruch 1 07:03", "Zeile 2: ohne Antwort"),
        ] {
            let text = format!("spieler\n{act}\n1 07:05 uebersicht alle a.png\n");
            let e = play_series(&text).unwrap_err();
            assert!(e.starts_with(want) && e.len() > want.len(), "{e}");
        }
    }

    /// Das Szenario der Serie `anzeige`: Der Heizkörper der Startwohnung ist kaputt.
    fn broken_radiator() -> Args {
        series_args("anzeige")
    }

    /// Einblendung, Meldung, offenes Postfach und ungelesene Nachrichten eines Bilds.
    type Shown = (Option<Vec<String>>, String, bool, usize);

    fn shown(world: &World) -> Shown {
        let toast = world.resource::<Toast>().text.as_ref();
        let titles = toast.map(|t| t.titles.iter().map(|l| l.text.clone()).collect());
        let (post, sim) = (world.resource::<Post>(), &world.resource::<Sim>().0);
        let note = world.resource::<Note>().text.clone();
        // Was die Ansicht als gelesen zeigt, weiß auch die Simulation.
        assert_eq!(post.unread_count(sim), sim.player_unread());
        (titles, note, post.open, post.unread_count(sim))
    }

    /// Die mitgelieferte Serie „Vermietung“ kauft, inseriert, fragt und sagt zu, wie ihre
    /// Dateinamen es sagen.
    #[test]
    fn serie_vermietung() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shots/vermietung.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let got = run_series(&series_args("vermietung"), &text, |world| {
            let (sim, content) = (&world.resource::<Sim>().0, world.resource::<Content>());
            let book = world.resource::<Lettings>().book(sim);
            let page = crate::letting_text::page(&book, &content.registry);
            let waiting = book.applicants.iter().filter(|a| a.moves_in_at.is_none());
            (
                page.flats[1].text.clone(),
                waiting.count(),
                book.ask.is_some(),
            )
        });
        let state = |text: &str, waiting, asks| (text.to_owned(), waiting, asks);
        assert_eq!(
            got.unwrap(),
            [
                state("> Wohnung C3 · leer, nicht inseriert", 0, false),
                state("> Wohnung C3 · inseriert, noch kein Bewerber", 0, false),
                state("  Wohnung C3 · inseriert, 9 Bewerber", 9, false),
                state("  Wohnung C3 · inseriert, 9 Bewerber", 9, false),
                state("  Wohnung C3 · inseriert, 9 Bewerber", 9, true),
                state("  Wohnung C3 · zugesagt, Einzug Mo 18:00", 0, false),
                state("> Wohnung C3 · zugesagt, Einzug Mo 18:00", 0, false),
            ]
        );
    }

    /// Einblendung und Antwort stehen im Bild nach der Spielzeit, nicht nach der Zahl der
    /// Frames. Ein Bild von außen zeigt keine von beiden und lässt das Postfach offen; das
    /// Schließen markiert als gelesen.
    #[test]
    fn serie_mit_postfach() {
        let text = "\
spieler
1 00:00:01 fp:15.5,0,-8.5,-135,0 alle a.png
1 00:01:30 fp:15.5,0,-8.5,-135,0 alle b.png
postfach 1 07:02 auf
melden 1 07:03 a_flat_2_radiator
1 07:03:20 15.5,8,-8.5,-135,0 alle c.png
1 07:03:59 fp:15.5,0,-8.5,-135,0 alle d.png
1 07:04 fp:15.5,0,-8.5,-135,0 alle e.png
postfach 1 07:05 zu
postfach 1 07:06 zu
1 07:07 fp:15.5,0,-8.5,-135,0 alle f.png
";
        let got = run_series(&broken_radiator(), text, shown).unwrap();
        let toast = Some(vec!["Heizkörper ist kaputt".to_owned()]);
        let answer = "Mangel gemeldet: Heizkörper\nDie Reparatur wird bis Di 03:05 beauftragt";
        let want: [Shown; 6] = [
            (toast, String::new(), false, 1),
            (None, String::new(), false, 1),
            (None, String::new(), true, 1),
            (None, answer.to_owned(), true, 1),
            (None, String::new(), true, 1),
            (None, String::new(), false, 0),
        ];
        assert_eq!(got, want);

        // Dieselbe Nachricht, noch frisch, aber im offenen Postfach: keine Einblendung.
        let text = "\
spieler
postfach 1 00:00:10 auf
1 00:00:30 fp:15.5,0,-8.5,-135,0 alle a.png
";
        let got = run_series(&broken_radiator(), text, shown).unwrap();
        assert_eq!(got, [(None, String::new(), true, 1)]);
    }

    /// Die ersten zwei Tage der mitgelieferten Serie zeigen, was ihre Dateinamen sagen. Bild 06
    /// hängt am Zeitpunkt der Reparatur: Wird das rot, steht er im Log („Post …“).
    #[test]
    fn serie_anzeige_bis_zur_reparatur() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shots/anzeige.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let end = text.find("anzeige_06_repariert.png").unwrap();
        let end = end + text[end..].find('\n').unwrap();
        let got = run_series(&broken_radiator(), &text[..end], |world| {
            let sick = crate::act_hud::player_status(&world.resource::<Sim>().0);
            (shown(world), sick.len())
        });
        let answer = "Mangel gemeldet: Heizkörper\nDie Reparatur wird bis Di 03:05 beauftragt";
        let still = |text: &str, open, unread| (None, text.to_owned(), open, unread);
        let repaired = Some(vec!["Heizkörper ist repariert".to_owned()]);
        assert_eq!(
            got.unwrap(),
            [
                (still("", false, 1), 0),
                (still("", true, 1), 0),
                (still(answer, true, 1), 0),
                (still("", false, 0), 0),
                (still("", false, 0), 1),
                ((repaired, String::new(), false, 1), 1),
            ]
        );
    }

    /// Zeile unter dem Kompass, Seite des Kastens und Titel der Einblendung eines Bilds.
    type Rested = (Option<String>, Option<(String, String)>, Vec<String>);

    fn rested(world: &World) -> Rested {
        // Auch nicht nach einer Nacht: Bestehende Serien bleiben, wie sie sind.
        assert!(!world.resource::<Review>().open);
        let rest = world.resource::<Resting>();
        let page = rest.panel.as_ref().map(|p| {
            let page = lapse_text::page(p, &world.resource::<Sim>().0);
            (page.title.to_owned(), page.goal)
        });
        (rest.line.clone(), page, shown(world).0.unwrap_or_default())
    }

    fn series_args(name: &str) -> Args {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shots");
        Args {
            scenario: Some(dir.join(format!("{name}.ron"))),
            player: PlayerChoice::Game,
            ..Args::default()
        }
    }

    /// Die mitgelieferte Serie zeigt, was ihre Dateinamen sagen: das Angebot, dann je Bild
    /// den Schritt an der Kasse. Ohne Kunden endet sie mit der Zeile.
    #[test]
    fn serie_kasse_zeigt_ihre_schritte() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let args = Args {
            scenario: Some(dir.join("../../scenarios/start/kasse_uebernehmen.ron")),
            player: PlayerChoice::Scenario,
            ..Args::default()
        };
        let text = std::fs::read_to_string(dir.join("shots/kasse.txt")).unwrap();
        let seen = run_series(&args, &text, |world| {
            let row = world
                .resource::<Offer>()
                .chosen()
                .map(|(_, r)| r.name.clone());
            (row, till_text::page(world.resource::<Desk>()))
        });
        let seen = seen.unwrap();
        assert_eq!(seen[0], (Some("Kasse übernehmen".into()), None));
        let page = |i: usize| seen[i].1.clone().unwrap();
        assert!(page(1).keys.starts_with("Eingabe scannt"));
        assert_eq!(page(1).goods.len(), 1);
        assert!(page(2).pieces.contains("[5 €]"));
        assert_eq!(
            page(2).sums,
            "Summe 25,00 € · Bekommen 40,00 €\nZurück 15,00 €\nHingelegt 15,00 €"
        );
        assert!(
            page(3)
                .sums
                .starts_with("Wechselgeld stimmt · Qualität 100 %")
        );

        let early = "spieler\nkasse 13 07:59 e\n13 08:00 uebersicht alle a.png\n";
        let e = run_series(&args, early, |_| ()).unwrap_err();
        assert!(e.contains("Zeile 2: an seiner Kasse"), "{e}");
    }

    /// Die mitgelieferte Serie zeigt, was ihre Dateinamen sagen: beide Kästen, warten,
    /// schlafen, den Wecker und die Mahnung mit ihrer Einblendung.
    #[test]
    fn serie_zeitraffer_zeigt_kasten_und_grund() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shots/zeitraffer.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let got = run_series(&series_args("zeitraffer"), &text, rested).unwrap();
        let line = |text: &str| (Some(text.to_owned()), None, vec![]);
        let page = |title: &str, goal: &str| {
            let page = (title.to_owned(), goal.to_owned());
            (None, Some(page), vec![])
        };
        let mut post = line("Angehalten:\ndringende Post");
        post.2 = vec!["Mahnung".to_owned()];
        let want: [Rested; 6] = [
            page("Warten", "Bis 08:00 · 40 min"),
            line("Du wartest bis 09:00\n1 beendet"),
            page("Schlafen", "Wecker 07:00 · 7 h 59 min · höchstens 8 h"),
            line("Du schläfst bis 07:00\nF steht auf"),
            line("07:00 – dein Wecker"),
            post,
        ];
        assert_eq!(got, want);
    }

    /// Die mitgelieferte Serie zeigt einen Tag mit Miete und Ereignissen und einen ruhigen.
    /// Dass sie in Aufnahmen nicht von selbst kommt, prüft [`rested`] mit.
    #[test]
    fn serie_rueckblick_zeigt_zwei_tage() {
        let page = |world: &World| {
            let sim = &world.resource::<Sim>().0;
            let open = world.resource::<Review>().open;
            let data = recap::data(sim).filter(|_| open)?;
            Some(recap_text::page(
                &data,
                &world.resource::<Content>().registry,
            ))
        };
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shots/rueckblick.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let got = run_series(&series_args("rueckblick"), &text, page).unwrap();
        println!("{got:#?}");
        let [Some(rent), Some(quiet)] = &got[..] else {
            panic!("zwei Seiten");
        };
        let has = |lines: &[crate::post_text::Line], what: &str| {
            lines.iter().any(|l| l.text.contains(what))
        };
        for kind in ["Sozialleistung", "Miete", "Einkäufe"] {
            assert!(has(&rent.money, kind), "{kind}");
        }
        assert!(has(&rent.events, "Miete gezahlt") && has(&rent.events, "ist repariert"));
        assert_eq!((quiet.money.len(), quiet.events.len()), (1, 1));
        assert!(has(&quiet.events, "Nichts Besonderes"));

        let early = "spieler\nrueckblick 1 07:01 auf\n1 07:02 uebersicht alle a.png\n";
        let e = run_series(&game(), early, |_| ()).unwrap_err();
        assert_eq!(e, "Zeile 2: es gibt noch keinen Rückblick");
    }

    /// Die mitgelieferte Serie zeigt jede Seite des Menüs und danach wieder das Spiel. Ohne
    /// die Ressource endet sie.
    #[test]
    fn serie_menue_zeigt_jede_seite() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/shots/menue.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let page = |world: &World| crate::menu_text::text(world.resource::<Menu>()).title;
        let with = |app: &mut App| _ = app.init_resource::<Menu>();
        let got = run_series_with(&game(), &text, with, page).unwrap();
        assert_eq!(
            got,
            [
                "Kaltmiete",
                "Kaltmiete",
                "Neues Spiel",
                "Spielstand laden",
                "Spielstand laden",
                "Ladebericht",
                ""
            ]
        );
        let e = run_series(&game(), &text, |_| ()).unwrap_err();
        assert!(e.ends_with("ohne Menü"), "{e}");
    }

    /// Der Grund steht so lange im Bild wie bei 1×: sechs Echtsekunden, 180 Ticks. Von außen
    /// steht nichts da. Ein neuer Zeitraffer ersetzt ihn, und der Kasten schließt mit der
    /// nächsten Handlung.
    #[test]
    fn grund_des_endes_nach_spielzeit() {
        let text = "\
spieler
wahl 1 07:02 18.4,0,-11.4,-95,-20 a_flat_2_faucet faucet.drink
wahl 1 07:10 12.6,0,-3.2,0,-30 a_flat_2_toilet toilet.use
warten 1 07:30 1 07:40
1 07:40 fp:15.5,0,-8.5,-135,0 alle a.png
1 07:40:30 15.5,8,-8.5,-135,0 alle b.png
1 07:41:29 fp:15.5,0,-8.5,-135,0 alle c.png
1 07:41:30 fp:15.5,0,-8.5,-135,0 alle d.png
ruhe 1 07:42
1 07:42:10 15.5,8,-8.5,-135,0 alle e.png
1 07:42:20 fp:15.5,0,-8.5,-135,0 alle f.png
warten 1 07:43 1 07:50
1 07:45 fp:15.5,0,-8.5,-135,0 alle g.png
warten 1 07:50:10 offen
1 07:51 fp:15.5,0,-8.5,-135,0 alle h.png
";
        let got = run_series(&game(), text, |world| {
            let (line, page, _) = rested(world);
            (line, page.map(|p| p.0))
        });
        let line = |text: &str| (Some(text.to_owned()), None);
        let panel = || (None, Some("Warten".to_owned()));
        let want = [
            line("07:40 – fertig gewartet"),
            (None, None),
            line("07:40 – fertig gewartet"),
            (None, None),
            panel(),
            panel(),
            line("Du wartest bis 07:50\n1 beendet"),
            line("Du wartest\n1 beendet"),
        ];
        assert_eq!(got.unwrap(), want);
    }

    /// Wer schläft, bekommt mit `ruhe` „Weiterschlafen“, auch am Bett. Der Kasten geht nicht
    /// über einem offenen Postfach auf, und ohne Spieler beginnt kein Zeitraffer.
    #[test]
    fn ruhe_im_schlaf_und_im_postfach() {
        let bed = "12.7,0,-9.1,0,-35";
        let text = format!(
            "\
spieler
wahl 1 07:02 {bed} a_flat_2_bed bed.sleep
ruhe 1 07:03
1 07:04 fp:{bed} alle a.png
"
        );
        let got = run_series(&game(), &text, |world| {
            let panel = world.resource::<Resting>().panel.as_ref();
            panel.map(|p| p.what.clone())
        });
        let interaction = "bed.sleep".to_owned();
        assert_eq!(got.unwrap(), [Some(What::SleepOn { interaction })]);

        let text = "\
spieler
postfach 1 07:02 auf
ruhe 1 07:03
1 07:04 uebersicht alle a.png
";
        let e = run_series(&game(), text, rested).unwrap_err();
        assert_eq!(e, "Zeile 3: vorher `postfach … zu`");
    }

    /// Eine Meldung, die die Simulation nicht annimmt, beendet die Serie wie eine Wahl.
    #[test]
    fn abgelehnte_meldung_beendet_die_serie() {
        let radiator = "melden 1 07:03 a_flat_2_radiator";
        for (acts, want) in [
            (
                "melden 1 07:03 a_flat_2_stove".to_owned(),
                "Zeile 2: Meldung abgelehnt: dort ist nichts kaputt",
            ),
            (
                format!("{radiator}\nmelden 1 07:04 a_flat_2_radiator"),
                "Zeile 3: Meldung abgelehnt: schon gemeldet",
            ),
        ] {
            let text = format!("spieler\n{acts}\n1 07:05 uebersicht alle a.png\n");
            let e = run_series(&broken_radiator(), &text, shown).unwrap_err();
            assert_eq!(e, want);
        }
    }

    /// Nach der Räumung antwortet niemand auf eine Meldung, und kein Zeitraffer beginnt.
    /// Auch dann endet die Serie, statt ein falsches Bild zu zeigen.
    #[test]
    fn ohne_spieler_endet_die_serie() {
        let mut app = view_app_with(60.0, true, false, |app| {
            let (content, sim, _) = crate::load(&broken_radiator(), SimTime::ZERO).unwrap();
            app.insert_resource(content)
                .insert_resource(Sim(sim))
                .add_plugins((ActPlugin, PostPlugin));
        });
        app.world_mut().resource_mut::<Clockwork>().held = true;
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let id = sim.player().unwrap();
        assert!(sim.despawn_agent(id));
        let object = city_sim::object_id("mini", "a_flat_2_radiator");
        let goal = Some(LapseGoal { until: None });
        for (line, intent, want) in [
            (
                7,
                Intent::ReportDefect { object },
                "Zeile 7: Meldung ohne Antwort",
            ),
            (
                8,
                Intent::SetLapse(goal),
                "Zeile 8: der Zeitraffer beginnt nicht",
            ),
        ] {
            let act = Act {
                line,
                at: SimTime::from_ticks(100 * line as u64),
                pose: None,
                what: Deed::Send(intent),
            };
            let send = move |mut sim: ResMut<Sim>, mut clock: ResMut<Clockwork>, mut hud: Hud| {
                perform(&act, &mut sim, &mut clock, &mut hud)
            };
            let answer = app.world_mut().run_system_once(send).unwrap();
            assert_eq!(answer, Err(want.to_owned()));
        }
    }

    /// Der Himmel der Grobprüfung ist der des Bildes: Ein leeres Bild fällt bei Nacht
    /// so auf wie am Tag.
    #[test]
    fn leeres_bild_faellt_auch_nachts_auf() {
        let (day, night) = (Color::srgb(0.70, 0.80, 0.90), Color::srgb(0.07, 0.09, 0.16));
        let name = format!("grobpruefung-{}.png", std::process::id());
        let path = std::env::temp_dir().join(name);
        for (sky, seen, empty) in [(night, night, true), (night, day, false), (day, day, true)] {
            let shot = Shot {
                at: None,
                cam: ShotCam::Keep,
                floor: None,
                path: path.clone(),
                acts: Vec::new(),
            };
            let mut app = view_app_with(60.0, false, false, |app| {
                app.insert_resource(mini_doors())
                    .insert_resource(ClearColor(sky))
                    .insert_resource(CaptureRequest {
                        shots: vec![shot],
                        min_frames: 0,
                        started: Instant::now(),
                        covers: false,
                        player: false,
                    })
                    .insert_resource(PendingPipelines(Arc::new(AtomicU32::new(0))))
                    .init_resource::<CaptureState>()
                    .add_systems(Update, run_shots.in_set(BridgeSet::Input));
            });
            app.world_mut().resource_mut::<Clockwork>().held = true;
            app.world_mut().resource_mut::<Follow>().agent = None;
            let world = app.world_mut();
            let mut shots = world.query_filtered::<Entity, With<Screenshot>>();
            let mut waited = 0;
            let entity = loop {
                app.update();
                if let Ok(entity) = shots.single(app.world()) {
                    break entity;
                }
                waited += 1;
                assert!(waited < 20, "keine Aufnahme angefordert");
            };
            let [r, g, b, a] = seen.to_srgba().to_u8_array();
            let image = image(&[[r, g, b, a]; 8]);
            app.world_mut()
                .trigger(ScreenshotCaptured { entity, image });
            let state = app.world().resource::<CaptureState>();
            assert!(state.captured);
            assert_eq!(!state.failed.is_empty(), empty, "{sky:?} {seen:?}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn replaced_paths_fail_the_series() {
        let stats = |fallbacks, resyncs, late| NavStats {
            edges: 9,
            clamped: 2,
            fallbacks,
            resyncs,
            late,
            ..default()
        };
        assert!(bodies_walked(&NavStats::default()));
        assert!(bodies_walked(&stats(0, 0, 0)));
        assert!(!bodies_walked(&stats(1, 0, 0)));
        assert!(!bodies_walked(&stats(0, 1, 0)));
        assert!(!bodies_walked(&stats(0, 0, 1)));
    }
}
