//! First-Person-Ansicht (Notiz 0041): Eingabe, Kamera und Pose des Spielers.
//!
//! `Tab` wechselt zwischen Beobachter und Spieler ([`ViewMode`]); beide steuern
//! dieselbe Kamera. Der Spieler ist kein Körper, sondern der Zustand von
//! `city_physics::walk`. Die Simulation erfährt nur seine Pose
//! ([`OutgoingPose`]), die der Takt mit jedem Tick bei 1× sendet.
//!
//! **Ablauf je Frame**
//!
//! | Zeitpunkt | System |
//! | --- | --- |
//! | vor den festen Schritten | [`toggle`], [`grab`], [`look`], [`input`] |
//! | `FixedUpdate`, 64 Hz | [`step`] |
//! | nach den festen Schritten | [`camera`] |
//! | `Update` | der Takt liest die Pose, die Beobachter-Tasten ruhen |
//!
//! Der Blick folgt Maus und Pfeiltasten in jedem Frame, der Ort liegt zwischen den letzten
//! beiden Schritten. `just_pressed` lesen nur Systeme, die je Frame laufen: In
//! `FixedUpdate` ginge ein Druck verloren oder zählte doppelt.
//!
//! `Tab` im Fall hält ihn in der Luft an; nach der Rückkehr fällt er weiter.
//!
//! **Schneller als 1×** steht der Spieler; ein neuer Druck auf W, A, S oder D
//! geht auf 1× zurück und beendet damit Warten und Schlafen (`lapse`). Bei Pause steht
//! er, bis die Leertaste sie beendet. Umsehen geht immer.
//!
//! **Während einer Interaktion** steht er auch, umsehen geht (`act::Doing`). Eine
//! Gehtaste geht auch hier auf 1×, die Interaktion läuft weiter.
//!
//! **Im Autopilot** folgt er seinem Körper aus der Simulation (`autopilot`).
//!
//! **Tempo:** je Tick so weit wie die Bewohner ([`walk_config`]), auch wenn
//! `--x1` andere Ticks je Echtsekunde wählt (Notiz 0038).

use bevy::app::RunFixedMainLoop;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use city_core::{AgentId, TimeScale};
use city_nav::WALK_TICKS_PER_METER;
use city_physics::prelude::walk::{
    WalkConfig, WalkInput, WalkState, fits, player_shape, shove, walk_step, wish_from_yaw,
};
use city_physics::prelude::*;

use crate::act::Doing;
use crate::args::PlayerChoice;
use crate::bridge::Clockwork;
use crate::camera::{
    CamPoint, FlyCam, Follow, MOUSE_DEG_PER_PX, ViewWindow, arrow_turn, unfocused,
};
use crate::furniture::FurnitureView;
use crate::graybox::ViewCut;
use crate::intent_log::{OutgoingPose, ViewPose};
use crate::lapse::Resting;
use crate::letting::Lettings;
use crate::post::Post;
use crate::till::Desk;
use crate::tram::{self, OnStreet};

/// Höhe der Augen über dem Fuß (Meter).
pub const EYE_HEIGHT: f32 = 1.65;
/// Startpunkt des Fußes ohne Spieler-Agenten: Treppenhaus von Haus A, vor der
/// Bruchbude `a_flat_2`.
pub const START_FOOT: Vec3 = Vec3::new(11.3, 0.0, -8.5);
/// Blick dabei: auf die Wohnungstür (Osten).
pub const START_YAW: f32 = -90.0;
/// Startpunkt des Spielers: in der Bruchbude, frei von Möbeln.
pub const HOME_FOOT: Vec3 = Vec3::new(15.5, 0.0, -8.5);
/// Blick dabei: nach Südosten zu Herd und Kühlschrank.
pub const HOME_YAW: f32 = -135.0;
/// Sichtfeld waagerecht bei 16:9 (Grad). Noch nicht einstellbar.
const FOV_DEG: f32 = 85.0;
/// Vordere Grenze der Kamera (Meter). Unter der Treppe kam das Auge im
/// Irrlauf bis auf 44 mm an eine sichtbare Stufe heran. Die Ecken des Bilds
/// liegen bei 16:9 beim 1,45-Fachen, also 43,5 mm; mit mehr schnitte die Kamera
/// die Stufe auf. In breiteren Fenstern kann das an den Ecken noch vorkommen.
const NEAR: f32 = 0.03;
/// Größte Neigung des Blicks, wie in `Intent::quantized`.
const MAX_PITCH: f32 = 89.0;
/// Nach so vielen Sekunden ohne Boden unter dem Startpunkt kommt eine Warnung.
const GROUND_TIMEOUT: f32 = 5.0;

/// Fuß und Blick beim Start.
pub fn start_point(player: PlayerChoice) -> (Vec3, f32) {
    match player {
        PlayerChoice::None => (START_FOOT, START_YAW),
        PlayerChoice::Game | PlayerChoice::Scenario => (HOME_FOOT, HOME_YAW),
    }
}

/// Wer die Kamera steuert.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Observer,
    FirstPerson,
}

/// Bedingung: Beobachter.
pub fn observer(mode: Res<ViewMode>) -> bool {
    *mode == ViewMode::Observer
}

/// Bedingung: First-Person.
pub fn first_person(mode: Res<ViewMode>) -> bool {
    *mode == ViewMode::FirstPerson
}

/// Was der Beobachter beim Wechsel zurücklässt und wiederbekommt.
#[derive(Clone, Debug)]
struct SavedObserver {
    transform: Transform,
    projection: Projection,
    floor: Option<i8>,
    covers: bool,
    furniture: bool,
    follow: Option<AgentId>,
}

/// Der Spieler. Bleibt beim Wechsel in den Beobachter stehen, wo er ist.
#[derive(Resource, Clone, Debug)]
pub struct Player {
    pub walk: WalkState,
    /// Fuß vor dem letzten Schritt, für die Interpolation.
    pub prev: Vec3,
    /// Blick wie in `Intent::PlayerPose` (Grad), Yaw in −180…180.
    pub yaw: f32,
    pub pitch: f32,
    /// Unter dem Startpunkt ist Boden. Der Kollider-Baum ist in den ersten
    /// Schritten leer; bis dahin steht der Spieler und sendet keine Pose.
    pub ready: bool,
    /// Eingabe für den nächsten Schritt.
    pub input: WalkInput,
    /// Ein anderer bewegt ihn (`autopilot`): Gehtasten und Schritte ruhen.
    pub carried: bool,
    /// Zeit ohne Boden (Sekunden).
    waited: f32,
    /// Beim nächsten Frame wechseln, ohne Taste.
    enter: bool,
    /// Der Zeiger soll gefangen sein.
    capture: bool,
    /// Der Zeiger ist gefangen.
    captured: bool,
    saved: Option<SavedObserver>,
}

impl Player {
    pub fn at(foot: Vec3, yaw: f32) -> Self {
        Self {
            walk: WalkState::at(foot),
            prev: foot,
            yaw,
            pitch: 0.0,
            ready: false,
            input: WalkInput::default(),
            carried: false,
            waited: 0.0,
            enter: false,
            capture: false,
            captured: false,
            saved: None,
        }
    }

    /// Fuß, wie ihn das Bild zeigt: `overstep` nach dem vorletzten Schritt.
    fn shown_foot(&self, overstep: f32) -> Vec3 {
        // Nicht `lerp`: Das rundet auch im Stand und ließe die Pose zittern.
        self.prev + (self.walk.foot - self.prev) * overstep
    }

    /// Stellt ihn still an einen Ort, für ein Bild aus seinen Augen.
    pub fn place(&mut self, foot: Vec3, yaw: f32, pitch: f32) {
        (self.walk, self.prev) = (WalkState::at(foot), foot);
        (self.yaw, self.pitch) = (yaw, pitch);
    }

    /// Ein anderer Spielstand: Er steht still an einem neuen Ort, zu Fuß. `observes`: Die
    /// Ansicht ist gerade im Beobachter und wechselt im nächsten Bild zu ihm.
    pub fn restart(&mut self, (foot, yaw, pitch): (Vec3, f32, f32), observes: bool) {
        *self = Self {
            pitch,
            enter: observes,
            capture: self.capture,
            captured: self.captured,
            saved: self.saved.take(),
            ..Self::at(foot, yaw)
        };
    }

    /// Bleibt im Beobachter, auch wenn ein neues Spiel gerade zu ihm wechseln wollte.
    pub fn stay_outside(&mut self) {
        self.enter = false;
    }

    /// Soll das Spiel den Zeiger fangen? Gibt zurück, was vorher galt.
    pub fn capture_pointer(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.capture, on)
    }

    /// Hält ihn auf der Stelle an, genau dort, wo das Bild ihn zeigt und die letzte Pose
    /// ihn meldet. Am Fuß des letzten Schritts wäre er bis zu 6 cm weiter, vielleicht
    /// schon im nächsten Raum. Wer fällt, fällt weiter.
    pub fn halt(&mut self, overstep: f32) {
        let foot = self.shown_foot(overstep);
        (self.walk.foot, self.prev) = (foot, foot);
        self.walk.velocity = match self.walk.ground {
            Some(_) => Vec3::ZERO,
            None => Vec3::Y * self.walk.velocity.y,
        };
        self.input = WalkInput::default();
    }
}

/// Form des Spielers.
#[derive(Resource)]
struct PlayerBody(Collider);

/// Kennwerte des Spielers bei `x1` Ticks je Echtsekunde: 62,5 mm je Tick wie das
/// Nenntempo der Bewohner, rennend das Doppelte. Anlaufen und Fallen bleiben
/// Echtzeit.
pub fn walk_config(x1: u32) -> WalkConfig {
    let speed = x1 as f32 / WALK_TICKS_PER_METER as f32;
    WalkConfig {
        speed,
        run_speed: 2.0 * speed,
        ..WalkConfig::default()
    }
}

/// First-Person-Ansicht. Braucht die Ressourcen von Takt, Schnitt, Möbeln und
/// Folgekamera, `CityPhysicsPlugin` und Bevys Eingabe; läuft ohne Fenster.
pub struct PlayerPlugin {
    /// Beginnt in First-Person.
    pub start: bool,
    /// Fuß und Blick (Yaw, Pitch), siehe `entry::start_point`.
    pub at: (Vec3, f32, f32),
}

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ViewMode>()
            .init_resource::<OutgoingPose>()
            .insert_resource(Player {
                enter: self.start,
                pitch: self.at.2,
                ..Player::at(self.at.0, self.at.1)
            })
            .insert_resource(PlayerBody(player_shape()))
            .add_systems(
                RunFixedMainLoop,
                (
                    (toggle, (grab, look, input).chain().run_if(first_person))
                        .chain()
                        .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
                    camera
                        .run_if(first_person)
                        .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
                ),
            )
            .add_systems(FixedUpdate, step.run_if(first_person));
    }
}

/// Kamera des Spielers. Bevys `fov` ist das senkrechte Sichtfeld.
pub fn projection() -> Projection {
    let half_width = (FOV_DEG.to_radians() / 2.0).tan();
    Projection::Perspective(PerspectiveProjection {
        fov: 2.0 * (half_width * 9.0 / 16.0).atan(),
        near: NEAR,
        ..default()
    })
}

/// Winkel nach −180…180.
fn fold(deg: f32) -> f32 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

type MainWindow<'w, 's> =
    Option<Single<'w, 's, (&'static Window, &'static mut CursorOptions), With<PrimaryWindow>>>;

/// `Tab`: Beobachter und Spieler wechseln. In First-Person sind Decken, Möbel
/// und alle Stockwerke zu sehen, denn ihre Kollider sind immer da.
#[allow(clippy::too_many_arguments)]
pub fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    mut mode: ResMut<ViewMode>,
    mut player: ResMut<Player>,
    mut clock: ResMut<Clockwork>,
    mut cut: ResMut<ViewCut>,
    mut furniture: ResMut<FurnitureView>,
    mut follow: ResMut<Follow>,
    mut pose: ResMut<OutgoingPose>,
    cam: Single<(&mut Transform, &mut Projection), With<FlyCam>>,
    window: MainWindow,
) {
    let enter = std::mem::take(&mut player.enter);
    // Alt+Tab gehört dem Fenstersystem.
    let tab =
        keys.just_pressed(KeyCode::Tab) && !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    // In Aufnahmen steht die Kamera, wo die Serie sie haben will.
    if !(tab || enter) || clock.held {
        return;
    }
    let (mut transform, mut lens) = cam.into_inner();
    if *mode == ViewMode::Observer {
        info!("First-Person");
        *mode = ViewMode::FirstPerson;
        player.saved = Some(SavedObserver {
            transform: *transform,
            projection: lens.clone(),
            floor: cut.floor,
            covers: cut.covers,
            furniture: furniture.furniture,
            follow: follow.agent.take(),
        });
        (cut.floor, cut.covers) = (None, true);
        furniture.furniture = true;
        *lens = projection();
        clock.request = Some(TimeScale::X1);
        player.capture = true;
        return;
    }
    info!("Beobachter");
    *mode = ViewMode::Observer;
    // Die letzte Pose bleibt in der Simulation, es kommen nur keine neuen.
    pose.0 = None;
    player.input = WalkInput::default();
    player.prev = player.walk.foot;
    if player.walk.ground.is_some() {
        player.walk.velocity = Vec3::ZERO;
    }
    player.capture = false;
    if std::mem::take(&mut player.captured)
        && let Some(window) = window
    {
        release(&mut window.into_inner().1);
    }
    if let Some(saved) = player.saved.take() {
        *transform = saved.transform;
        *lens = saved.projection;
        (cut.floor, cut.covers) = (saved.floor, saved.covers);
        furniture.furniture = saved.furniture;
        follow.agent = saved.follow;
    }
}

fn release(cursor: &mut CursorOptions) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
}

/// Zeiger fangen und freigeben: `Esc` gibt ihn frei, ein Linksklick fängt ihn
/// wieder. Ohne Fokus ist er immer frei.
fn grab(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut player: ResMut<Player>,
    window: MainWindow,
) {
    if keys.just_pressed(KeyCode::Escape) {
        player.capture = false;
    } else if buttons.just_pressed(MouseButton::Left) {
        player.capture = true;
    }
    let Some(window) = window else {
        player.captured = player.capture;
        return;
    };
    let (window, mut cursor) = window.into_inner();
    let want = player.capture && window.focused;
    if want && !player.captured {
        // Kann das System den Zeiger nicht festhalten, sperrt `bevy_winit` ihn
        // ersatzweise ins Fenster.
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
        player.captured = true;
    } else if player.captured && !want {
        release(&mut cursor);
        player.captured = false;
    } else if player.captured && cursor.grab_mode == CursorGrabMode::None {
        // `bevy_winit` meldet einen Fehlschlag nur so; der Zeiger bliebe
        // unsichtbar.
        warn!(
            "Zeiger lässt sich nicht fangen: ins Fenster klicken oder mit der rechten \
             Maustaste umsehen"
        );
        release(&mut cursor);
        (player.capture, player.captured) = (false, false);
    }
}

/// Maus und Pfeiltasten zu Blick, je Frame. Die Maus zählt bei freiem Zeiger nur
/// mit der rechten Taste, die Pfeile immer. Pfeil hoch und runter gelten dem Postfach, der
/// Vermietung oder der Weckzeit, solange deren Kasten offen ist, und alle vier der Kasse, solange jemand
/// bezahlt.
pub fn look(
    time: Res<Time>,
    (keys, buttons): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    motion: Res<AccumulatedMouseMotion>,
    (window, desk): (ViewWindow, Option<Res<Desk>>),
    (post, resting): (Option<Res<Post>>, Option<Res<Resting>>),
    lettings: Option<Res<Lettings>>,
    mut player: ResMut<Player>,
) {
    let mut turn = arrow_turn(&keys, &window, time.delta_secs());
    if desk.is_some_and(|d| d.busy()) {
        turn = Vec2::ZERO;
    }
    if post.is_some_and(|p| p.open)
        || lettings.is_some_and(|l| l.open)
        || resting.is_some_and(|r| r.panel.is_some())
    {
        turn.y = 0.0;
    }
    if player.captured || buttons.pressed(MouseButton::Right) {
        turn -= motion.delta * MOUSE_DEG_PER_PX;
    }
    if turn != Vec2::ZERO {
        player.yaw = fold(player.yaw + turn.x);
        player.pitch = (player.pitch + turn.y).clamp(-MAX_PITCH, MAX_PITCH);
    }
}

pub const MOVE_KEYS: [KeyCode; 4] = [KeyCode::KeyW, KeyCode::KeyA, KeyCode::KeyS, KeyCode::KeyD];

/// Tasten zu Wunschrichtung. Steht der Takt oder läuft er schneller als 1×,
/// steht auch der Spieler; er fällt aber zu Ende. Ein neuer Druck geht dann auf 1×, auch
/// während einer Interaktion. Gehen kann er erst nach ihr.
pub fn input(
    keys: Res<ButtonInput<KeyCode>>,
    doing: Option<Res<Doing>>,
    mut clock: ResMut<Clockwork>,
    mut player: ResMut<Player>,
    window: ViewWindow,
) {
    player.input = WalkInput::default();
    if unfocused(&window) {
        return;
    }
    if clock.scale != TimeScale::X1 {
        // Eine gehaltene Taste zählt nicht, sonst spränge die Wahl einer
        // anderen Stufe sofort zurück.
        // In der Pause schaltet sie auch den Autopilot nicht aus.
        let waits = player.carried && clock.paused;
        if !waits && keys.any_just_pressed(MOVE_KEYS) {
            clock.request = Some(TimeScale::X1);
        }
        return;
    }
    if clock.paused || player.carried || doing.is_some_and(|d| d.holds()) {
        return;
    }
    let axis =
        |plus, minus| f32::from(i8::from(keys.pressed(plus)) - i8::from(keys.pressed(minus)));
    let forward = axis(KeyCode::KeyW, KeyCode::KeyS);
    let right = axis(KeyCode::KeyD, KeyCode::KeyA);
    player.input = WalkInput {
        wish: wish_from_yaw(player.yaw, forward, right),
        run: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
    };
}

/// So schnell schiebt ihn die Tram aus dem Gleis (m/s). Quer hinüber sind es höchstens 3,1 m, und
/// sie kommt frühestens nach einer Sekunde ([`tram`]).
const PUSH_SPEED: f32 = 4.5;
/// Radius, mit dem er neben der Tram steht: Kapsel, Haut und etwas Luft (Meter).
pub const BESIDE_TRAM: f32 = 0.33;

/// Ein Schritt neben der Tram. Steht er in dem Stück, das sie gleich erreicht, schiebt sie ihn
/// zur nächsten Seite, an der Platz ist, und seine Tasten zählen nicht. Kommt er ihr gehend zu
/// nah, hält sie ihn auf wie eine Wand. Mitten in ihr steht er nur, wenn sie ohne Vorlauf
/// erscheint, nach dem Laden oder nach 120×: Dann ist er im selben Schritt draußen.
pub fn step_by_tram(
    mas: &MoveAndSlide,
    shape: &Collider,
    state: &mut WalkState,
    input: WalkInput,
    dt: std::time::Duration,
    cfg: &WalkConfig,
    street: &OnStreet,
) -> bool {
    let now = street.now();
    let inside = tram::push_out(state.foot, street.z, BESIDE_TRAM, now, now).is_some();
    let step = PUSH_SPEED * dt.as_secs_f32();
    let way = if inside { f32::MAX } else { step };
    let out = |state: &WalkState| {
        let spots = tram::push_out(state.foot, street.z, BESIDE_TRAM, street.ahead, now)?;
        let free = spots.into_iter().find(|&at| fits(mas, shape, at, cfg));
        Some(free.unwrap_or(spots[0]) - state.foot)
    };
    if let Some(by) = out(state).filter(|by| by.length() > step) {
        state.velocity = state.velocity.with_x(0.0).with_z(0.0);
        shove(mas, shape, state, by.clamp_length_max(way), cfg);
        return false;
    }
    let report = walk_step(mas, shape, state, input, dt, cfg);
    if let Some(by) = out(state) {
        shove(mas, shape, state, by.clamp_length_max(way), cfg);
        // Nur das Tempo, das in die Tram ginge.
        let against = by.with_y(0.0).normalize_or_zero();
        let into = state.velocity.dot(against).min(0.0);
        state.velocity -= against * into;
    }
    report.reset
}

/// Ein fester Schritt. Vor dem ersten Boden unter dem Startpunkt geschieht
/// nichts.
fn step(
    time: Res<Time>,
    (clock, street): (Res<Clockwork>, Option<Res<OnStreet>>),
    mas: MoveAndSlide,
    body: Res<PlayerBody>,
    mut player: ResMut<Player>,
) {
    if player.carried {
        return;
    }
    if !player.ready {
        let from = player.walk.foot + Vec3::Y * 0.5;
        let filter = SpatialQueryFilter::default();
        let ground = mas
            .spatial_query
            .cast_ray(from, Dir3::NEG_Y, 1.0, true, &filter);
        if ground.is_none() {
            let before = player.waited;
            player.waited += time.delta_secs();
            if before < GROUND_TIMEOUT && player.waited >= GROUND_TIMEOUT {
                warn!("Kein Boden unter dem Spieler bei {}", player.walk.foot);
            }
            return;
        }
        player.ready = true;
    }
    let input = player.input;
    player.prev = player.walk.foot;
    let reset = step_by_tram(
        &mas,
        &body.0,
        &mut player.walk,
        input,
        time.delta(),
        &walk_config(clock.x1),
        street.as_deref().unwrap_or(&OnStreet::default()),
    );
    if reset {
        // Sonst zöge die Kamera in einem Schritt durch die Welt.
        player.prev = player.walk.foot;
    }
}

/// Setzt die Kamera zwischen die letzten beiden Schritte und stellt dieselbe
/// Pose für den Takt bereit.
pub fn camera(
    time: Res<Time<Fixed>>,
    player: Res<Player>,
    mut pose: ResMut<OutgoingPose>,
    mut cam: Single<&mut Transform, With<FlyCam>>,
) {
    let foot = player.shown_foot(time.overstep_fraction());
    let view = CamPoint {
        pos: foot + Vec3::Y * EYE_HEIGHT,
        yaw_deg: player.yaw,
        pitch_deg: player.pitch,
    };
    **cam = view.transform();
    pose.0 = player.ready.then_some(ViewPose {
        eye: view.pos,
        yaw_deg: view.yaw_deg,
        pitch_deg: view.pitch_deg,
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::args::{Args, X1_STEPS};
    use crate::bridge::{BridgePlugin, Content, CurrentScene, Sim};
    use crate::focus::{FocusPlugin, followed_foot};
    use crate::inspect::Inspected;
    use crate::keys::KeysPlugin;
    use crate::recorder::{self, Recorder, RecorderPlugin};
    use crate::walk_tests::{physics_app, registry, spawn_mini};
    use bevy::app::OnAppExitSystems;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::mouse::{MouseButtonInput, MouseMotion};
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::time::TimeUpdateStrategy;
    use city_core::SimTime;
    use city_save::replay::{ReplayEntry, ReplayReader};
    use city_scene::SceneLayout;
    use city_sim::SimWorld;
    use city_sim::scheduler::AgentIndex;
    use std::time::Duration;

    /// Mitten auf der Straße, weit weg von Möbeln und Wänden.
    const STREET: Vec3 = Vec3::new(5.0, 0.0, 6.5);

    /// Takt, Tasten und Spieler des Spiels ohne Fenster und ohne Bild. Ohne
    /// `ground` fehlen die Kollider.
    fn view_app(hz: f64, ground: bool) -> App {
        view_app_from(hz, ground, false)
    }

    /// Wie [`view_app`]; `start` wie mit `--fp`.
    fn view_app_from(hz: f64, ground: bool, start: bool) -> App {
        view_app_with(hz, ground, start, |_| {})
    }

    /// Wie [`view_app_from`]; `more` ergänzt die App vor dem ersten Frame.
    pub(crate) fn view_app_with(
        hz: f64,
        ground: bool,
        start: bool,
        more: impl FnOnce(&mut App),
    ) -> App {
        let registry = registry();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let layout = SceneLayout::from_registry(&registry, "mini").unwrap();
        let mut app = physics_app();
        app.add_plugins((
            InputPlugin,
            BridgePlugin,
            KeysPlugin,
            FocusPlugin,
            PlayerPlugin {
                start,
                at: (START_FOOT, START_YAW, 0.0),
            },
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / hz,
        )))
        .insert_resource(Clockwork::new(TimeScale::X1))
        .insert_resource(Sim(sim))
        .insert_resource(ViewCut {
            floor: Some(1),
            covers: false,
            levels: vec![-1, 0, 1, 2],
        })
        .insert_resource(FurnitureView {
            furniture: false,
            slots: true,
        })
        .insert_resource(Follow {
            agent: Some(AgentId(3)),
            ..default()
        })
        .init_resource::<ColliderGizmos>();
        let cam = CamPoint::looking(Vec3::new(50.0, 60.0, 50.0), Vec3::ZERO);
        app.world_mut()
            .spawn((cam.transform(), FlyCam::new(&cam), Projection::default()));
        let built = city_graybox::furnish_registry(&registry, "mini").unwrap();
        if ground {
            spawn_mini(&mut app, &built.0, &built.1);
        }
        app.insert_resource(Content {
            registry,
            district: "mini".into(),
            layout,
            built: std::sync::Arc::new(built),
        });
        more(&mut app);
        app.finish();
        app.cleanup();
        // Der erste Frame hat noch keine Dauer.
        app.update();
        app
    }

    fn add_ground(app: &mut App, registry: &city_content::Registry) {
        let (gb, furn) = city_graybox::furnish_registry(registry, "mini").unwrap();
        spawn_mini(app, &gb, &furn);
    }

    pub(crate) fn key(app: &mut App, key_code: KeyCode, down: bool) {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: Key::Character("x".into()),
            state: if down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    }

    /// Drückt eine Taste für einen Frame.
    pub(crate) fn tap(app: &mut App, code: KeyCode) {
        key(app, code, true);
        app.update();
        key(app, code, false);
        app.update();
    }

    fn mouse(app: &mut App, delta: Vec2) {
        app.world_mut().write_message(MouseMotion { delta });
    }

    pub(crate) fn frames(app: &mut App, n: u32) {
        for _ in 0..n {
            app.update();
        }
    }

    fn player(app: &App) -> &Player {
        app.world().resource()
    }

    fn clock(app: &App) -> &Clockwork {
        app.world().resource()
    }

    fn now(app: &App) -> u64 {
        app.world().resource::<Sim>().0.now().ticks()
    }

    fn poses(app: &App) -> Vec<city_core::Intent> {
        let is_pose = |i: &city_core::Intent| matches!(i, city_core::Intent::PlayerPose { .. });
        let sent = clock(app).log.entries.iter().filter_map(|e| match e {
            crate::intent_log::LogEntry::Intent(_, i) => Some(i.clone()),
            crate::intent_log::LogEntry::Hash(..) => None,
        });
        sent.filter(is_pose).collect()
    }

    /// Punkte aller gesendeten Fokusse.
    fn focuses(app: &App) -> Vec<Vec3> {
        let sent = clock(app).log.entries.iter().filter_map(|e| match e {
            crate::intent_log::LogEntry::Intent(_, city_core::Intent::SetFocus { position }) => {
                Some(Vec3::new(position.x, position.y, position.z))
            }
            _ => None,
        });
        sent.collect()
    }

    /// Setzt den Spieler auf die Straße, mit Blick nach Osten.
    fn on_street(app: &mut App) {
        app.insert_resource(Player::at(STREET, -90.0));
        tap(app, KeyCode::Tab);
        frames(app, 10);
        assert!(player(app).ready && player(app).walk.ground.is_some());
    }

    /// Zahl der festen Schritte mit Wunschrichtung.
    #[derive(Resource, Default)]
    struct Pushed(u32);

    /// Die Bildrate ändert den Weg nicht: gleich viele feste Schritte mit
    /// Taste ergeben bitgleiche Orte, und die Schrittzahl weicht höchstens um
    /// einen Schritt ab.
    #[test]
    fn bildrate_egal() {
        for run in [false, true] {
            let mut ends = Vec::new();
            for (hz, held) in [(30.0, 65), (60.0, 130), (144.0, 312)] {
                let mut app = view_app(hz, true);
                app.init_resource::<Pushed>().add_systems(
                    FixedUpdate,
                    |p: Res<Player>, mut n: ResMut<Pushed>| {
                        n.0 += u32::from(p.input.wish != Vec3::ZERO);
                    },
                );
                on_street(&mut app);
                if run {
                    key(&mut app, KeyCode::ShiftLeft, true);
                }
                key(&mut app, KeyCode::KeyW, true);
                frames(&mut app, held);
                key(&mut app, KeyCode::KeyW, false);
                frames(&mut app, (hz * 0.5) as u32);
                let p = player(&app);
                assert_eq!(p.walk.velocity, Vec3::ZERO, "steht wieder");
                let steps = app.world().resource::<Pushed>().0;
                eprintln!("{hz} Hz, rennt {run}: {steps} Schritte, {}", p.walk.foot);
                assert!((138..=139).contains(&steps), "{steps}");
                ends.push((steps, p.walk.foot));
            }
            let game = WalkConfig::default();
            let speed = if run { game.run_speed } else { game.speed };
            let (n0, first) = ends[0];
            assert!(first.x - STREET.x > speed * 2.0, "{first}");
            for &(n, foot) in &ends[1..] {
                if n == n0 {
                    assert_eq!(foot, first);
                } else {
                    let off = foot.distance(first);
                    assert!(off <= speed / 64.0 + 0.001, "{off} m bei {n} statt {n0}");
                }
            }
        }
    }

    /// Ohne `--x1` geht der Spieler bitgleich wie immer.
    #[test]
    fn kennwerte_ohne_vergleich() {
        assert_eq!(
            walk_config(Clockwork::new(TimeScale::X1).x1),
            WalkConfig::default()
        );
    }

    /// Die Stufe ändert nur Gehen und Rennen; Anlaufen, Bremsen und Fallen bleiben
    /// Echtzeit.
    #[test]
    fn stufe_aendert_nur_das_tempo() {
        for x1 in X1_STEPS {
            let speed = x1 as f32 / 16.0;
            let want = WalkConfig {
                speed,
                run_speed: 2.0 * speed,
                ..WalkConfig::default()
            };
            assert_eq!(walk_config(x1), want, "{x1} Ticks/s");
        }
    }

    /// Die Taste `X` wirkt auch in der Pause, bei 5× und bei „Max“: Sie wählt die
    /// Stufe, ändert dort aber weder Uhr noch Ort noch Protokoll. Sobald 1× läuft,
    /// gilt die neue Stufe.
    #[test]
    fn taste_x_in_pause_und_zeitraffer() {
        let mut app = view_app(60.0, true);
        app.world_mut().resource_mut::<Clockwork>().compare(20);
        on_street(&mut app);
        frames(&mut app, 7);
        let entries = |app: &App| clock(app).log.entries.len();
        // Ticks in zehn Echtsekunden.
        let ten_seconds = |app: &mut App| {
            let from = now(app);
            frames(app, 600);
            now(app) - from
        };

        tap(&mut app, KeyCode::Space);
        assert!(clock(&app).paused);
        let state = |app: &App| {
            let c = clock(app);
            (c.fraction(), now(app), entries(app), player(app).walk.foot)
        };
        let before = state(&app);
        key(&mut app, KeyCode::KeyW, true);
        tap(&mut app, KeyCode::KeyX);
        frames(&mut app, 30);
        assert_eq!(clock(&app).x1, 24, "X in der Pause");
        assert_eq!(state(&app), before);
        key(&mut app, KeyCode::KeyW, false);
        tap(&mut app, KeyCode::Space);
        let ticks = ten_seconds(&mut app);
        assert!(ticks.abs_diff(240) <= 1, "nach der Pause {ticks}");

        tap(&mut app, KeyCode::Digit2);
        let sent = entries(&app);
        tap(&mut app, KeyCode::KeyX);
        assert_eq!(clock(&app).x1, 30, "X bei 5×");
        assert_eq!(entries(&app), sent, "die Stufe ist kein Intent");
        let ticks = ten_seconds(&mut app);
        let want = 10 * u64::from(TimeScale::X5.ticks_per_real_second().unwrap());
        assert!(ticks.abs_diff(want) <= 1, "bei 5× {ticks}");

        tap(&mut app, KeyCode::Digit5);
        tap(&mut app, KeyCode::KeyX);
        assert_eq!(clock(&app).scale, TimeScale::Headless);
        assert_eq!(clock(&app).x1, 20, "X bei Max");
        tap(&mut app, KeyCode::Digit1);
        assert_eq!(clock(&app).scale, TimeScale::X1);
        let ticks = ten_seconds(&mut app);
        assert!(ticks.abs_diff(200) <= 1, "nach Max {ticks}");
    }

    /// In jeder Vergleichsstufe legt der Spieler je gerechnetem Tick denselben
    /// Weg zurück wie das Nenntempo der Bewohner, rennend das Doppelte. Die Taste
    /// `X` wirkt mitten im Gehen.
    #[test]
    fn spieler_folgt_der_stufe() {
        for (run, want) in [(false, 0.0625), (true, 0.125)] {
            let mut app = view_app(60.0, true);
            app.world_mut().resource_mut::<Clockwork>().compare(20);
            on_street(&mut app);
            if run {
                key(&mut app, KeyCode::ShiftLeft, true);
            }
            key(&mut app, KeyCode::KeyW, true);
            for x1 in X1_STEPS {
                assert_eq!(clock(&app).x1, x1);
                // Zurück an den Anfang, damit die Straße reicht; Tempo bleibt.
                app.world_mut().resource_mut::<Player>().walk.foot = STREET;
                frames(&mut app, 60);
                let (foot, tick) = (player(&app).walk.foot, now(&app));
                frames(&mut app, 8 * 60);
                let way = player(&app).walk.foot.distance(foot);
                let ticks = now(&app) - tick;
                let per_tick = way / ticks as f32;
                eprintln!("{x1} Ticks/s, rennt {run}: {way:.3} m in {ticks} Ticks");
                assert!((per_tick / want - 1.0).abs() < 0.01, "{per_tick} m je Tick");
                assert!(ticks.abs_diff(8 * u64::from(x1)) <= 1, "{ticks}");
                tap(&mut app, KeyCode::KeyX);
            }
            assert_eq!(clock(&app).x1, X1_STEPS[0], "nach 1:15 wieder 1:10");
        }
    }

    /// Das Auge gleitet: Auch zwischen den festen Schritten legt es in jedem
    /// Frame denselben Weg zurück, im Bild wie in der Pose. Die Flugkamera
    /// rührt es trotz `W` nicht an.
    #[test]
    fn auge_gleitet_bei_jeder_bildrate() {
        for hz in [30.0_f32, 60.0, 144.0, 240.0] {
            let mut app = view_app(hz.into(), true);
            let mut cams = app
                .world_mut()
                .query_filtered::<(&Transform, &FlyCam), With<Projection>>();
            on_street(&mut app);
            key(&mut app, KeyCode::KeyW, true);
            frames(&mut app, (hz * 0.5) as u32);
            let fly = cams.single(app.world()).unwrap().1.clone();
            let mut eye = |app: &App| {
                let eye = app.world().resource::<OutgoingPose>().0.unwrap().eye;
                let (cam, now) = cams.single(app.world()).unwrap();
                assert_eq!((cam.translation, now), (eye, &fly), "{hz} Hz");
                eye
            };
            let mut last = eye(&app);
            let (mut slowest, mut fastest) = (f32::MAX, 0.0_f32);
            for _ in 0..hz as u32 {
                app.update();
                let next = eye(&app);
                let speed = next.distance(last) * hz;
                (slowest, fastest) = (slowest.min(speed), fastest.max(speed));
                last = next;
            }
            eprintln!("{hz} Hz: Auge {slowest:.4}..{fastest:.4} m/s je Frame");
            let speed = WalkConfig::default().speed;
            assert!(
                slowest > speed - 0.01 && fastest < speed + 0.01,
                "{slowest}..{fastest}"
            );
        }
    }

    /// `--fp` beginnt ohne Taste beim Spieler im Treppenhaus, ohne `--fp` beim
    /// Beobachter.
    #[test]
    fn start_mit_fp() {
        for start in [false, true] {
            let mut app = view_app_from(60.0, true, start);
            frames(&mut app, 10);
            let mode = *app.world().resource::<ViewMode>();
            assert_eq!(mode == ViewMode::FirstPerson, start);
            assert_eq!(player(&app).ready, start);
            assert_eq!(app.world().resource::<OutgoingPose>().0.is_some(), start);
            assert!(player(&app).walk.foot.distance(START_FOOT) < 0.001);
        }
    }

    /// Der Blick endet bei ±89°: Weiter oben kippte er auf den Rücken, und
    /// Kamera und gerundete Pose gingen auseinander.
    #[test]
    fn neigung_endet_vor_der_senkrechten() {
        let mut app = view_app(60.0, true);
        on_street(&mut app);
        for (pull, want) in [(-5_000.0, MAX_PITCH), (10_000.0, -MAX_PITCH)] {
            mouse(&mut app, Vec2::Y * pull);
            app.update();
            assert_eq!(player(&app).pitch, want);
        }
    }

    /// Ohne Kollider bleibt der Spieler stehen und sendet nichts. Sobald Boden
    /// da ist, beginnen die Posen, eine je Tick, auf Augenhöhe.
    #[test]
    fn wartet_auf_boden() {
        let mut app = view_app(60.0, false);
        app.world_mut().resource_mut::<Clockwork>().log.full = true;
        tap(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::KeyW, true);
        frames(&mut app, 60);
        assert_eq!(player(&app).walk, WalkState::at(START_FOOT));
        assert!(!player(&app).ready);
        assert!(poses(&app).is_empty());
        key(&mut app, KeyCode::KeyW, false);
        add_ground(&mut app, &registry());
        frames(&mut app, 10);
        assert!(player(&app).ready);
        app.world_mut()
            .resource_mut::<Clockwork>()
            .log
            .entries
            .clear();
        let start = now(&app);
        frames(&mut app, 60);
        let sent = poses(&app);
        assert_eq!(sent.len() as u64, now(&app) - start);
        let city_core::Intent::PlayerPose {
            position,
            yaw,
            pitch,
        } = sent[0]
        else {
            unreachable!()
        };
        assert_eq!((position.y, yaw, pitch), (1.65, -90.0, 0.0));
        assert!((position.x - START_FOOT.x).abs() < 0.3 && position.z == START_FOOT.z);
    }

    /// Tab hin und zurück: Kamera, Schnitt, Decken, Möbel und Folgeziel sind
    /// wieder da. In First-Person ist alles zu sehen, und C, M, V und F ruhen. Beim
    /// nächsten Tab steht der Spieler, wo er zuletzt war.
    #[test]
    fn tab_stellt_wieder_her() {
        let mut app = view_app(60.0, true);
        app.world_mut().resource_mut::<Clockwork>().log.full = true;
        app.world_mut().resource_mut::<Clockwork>().request = Some(TimeScale::X5);
        let mut cams = app
            .world_mut()
            .query_filtered::<(&Transform, &Projection), With<FlyCam>>();
        let lens = |p: &Projection| match p {
            Projection::Perspective(p) => (p.fov, p.near),
            _ => panic!("keine Perspektive"),
        };
        app.update();
        let (before, before_lens) = {
            let (t, p) = cams.single(app.world()).unwrap();
            (*t, lens(p))
        };
        let cut = app.world().resource::<ViewCut>().clone();
        assert_eq!(clock(&app).scale, TimeScale::X5);

        on_street(&mut app);
        assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::FirstPerson);
        assert_eq!(clock(&app).scale, TimeScale::X1);
        // `C`, `M`, `V` und `F` ruhen, auch über einem Bewohner.
        app.insert_resource(Inspected {
            agent: Some(AgentId(3)),
            hit: true,
        });
        for code in [
            KeyCode::KeyC,
            KeyCode::KeyM,
            KeyCode::KeyV,
            KeyCode::KeyF,
            KeyCode::KeyN,
        ] {
            tap(&mut app, code);
        }
        let inside = app.world().resource::<ViewCut>();
        assert_eq!((inside.floor, inside.covers), (None, true));
        let view = *app.world().resource::<FurnitureView>();
        assert_eq!((view.furniture, view.slots), (true, false));
        assert_eq!(app.world().resource::<Follow>().agent, None);
        key(&mut app, KeyCode::KeyW, true);
        frames(&mut app, 60);
        let foot = player(&app).walk.foot;
        assert!(foot.x > STREET.x + 1.0);
        let (eye, fov) = {
            let (t, p) = cams.single(app.world()).unwrap();
            (t.translation, lens(p))
        };
        assert!((eye - foot - Vec3::Y * EYE_HEIGHT).length() < 0.03, "{eye}");
        assert!((fov.0.to_degrees() - 54.5).abs() < 0.1 && fov.1 == NEAR);

        // Zurück mitten im Lauf: Der Spieler bleibt stehen, die Posen enden. Mit
        // gehaltenem W flöge der Beobachter gleich los.
        assert!(player(&app).walk.velocity.length() > 1.4);
        key(&mut app, KeyCode::KeyW, false);
        tap(&mut app, KeyCode::Tab);
        let (after, after_lens) = {
            let (t, p) = cams.single(app.world()).unwrap();
            (*t, lens(p))
        };
        assert_eq!((after, after_lens), (before, before_lens));
        assert_eq!(*app.world().resource::<ViewCut>(), cut);
        let view = *app.world().resource::<FurnitureView>();
        assert_eq!((view.furniture, view.slots), (false, false), "N bleibt");
        assert_eq!(app.world().resource::<Follow>().agent, Some(AgentId(3)));
        assert_eq!(clock(&app).scale, TimeScale::X1);
        let (stand, sent) = (player(&app).walk, poses(&app).len());
        let ticks = now(&app);
        frames(&mut app, 60);
        assert!(now(&app) > ticks);
        assert_eq!((player(&app).walk, poses(&app).len()), (stand, sent));

        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 5);
        assert!(player(&app).walk.foot.distance(stand.foot) < 0.001);
        // Alt+Tab wechselt die Ansicht nicht.
        key(&mut app, KeyCode::AltLeft, true);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::FirstPerson);
    }

    /// Nach Tab liegt der Fokus noch im selben Frame am Auge, die Simulation
    /// kennt ihn nach ihrem nächsten Tick. Ein anderes Haus und Tab zurück setzen
    /// ihn neu.
    #[test]
    fn fokus_am_spieler() {
        let mut app = view_app(60.0, true);
        app.world_mut().resource_mut::<Follow>().agent = None;
        // Senkrecht über einer Wohnung von Haus B, Schnitt auf dem Erdgeschoss.
        let over_b = CamPoint {
            pos: Vec3::new(26.0, 20.0, -6.0),
            yaw_deg: 0.0,
            pitch_deg: -89.0,
        };
        let mut cams = app.world_mut().query::<(&mut Transform, &mut FlyCam)>();
        let (mut transform, mut fly) = cams.single_mut(app.world_mut()).unwrap();
        (*transform, *fly) = (over_b.transform(), FlyCam::new(&over_b));
        app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
        app.update();
        let seen = *focuses(&app).last().unwrap();
        assert!(seen.distance(Vec3::new(26.0, 0.0, -6.0)) < 0.5, "{seen}");

        let known = |app: &App| {
            let focus = app.world().resource::<Sim>().0.inputs().focus;
            focus.map(|p| Vec3::new(p.x, p.y, p.z))
        };
        let eye = START_FOOT + Vec3::Y * EYE_HEIGHT;
        // Gleich nach einem Tick; der nächste Frame rechnet dann keinen.
        let ticks = now(&app);
        while now(&app) == ticks {
            app.update();
        }
        let (sent, ticks) = (focuses(&app).len(), now(&app));
        key(&mut app, KeyCode::Tab, true);
        app.update();
        key(&mut app, KeyCode::Tab, false);
        assert_eq!(focuses(&app)[sent..], [eye]);
        assert_eq!(now(&app), ticks, "dieser Frame rechnet keinen Tick");
        assert_ne!(known(&app), Some(eye));
        while now(&app) == ticks {
            app.update();
        }
        assert_eq!(known(&app), Some(eye));
        frames(&mut app, 60);
        assert_eq!(focuses(&app).len(), sent + 1, "im Stand kein neuer");

        // Hinaus auf die Straße.
        app.world_mut().resource_mut::<Player>().walk = WalkState::at(STREET);
        frames(&mut app, 10);
        assert_eq!(focuses(&app).len(), sent + 2);
        let street = STREET + Vec3::Y * EYE_HEIGHT;
        assert!(focuses(&app)[sent + 1].distance(street) < 0.02);
        tap(&mut app, KeyCode::Tab);
        assert_eq!(focuses(&app)[sent + 2..], [seen]);
    }

    /// Der Fokus des Beobachters folgt Schnitt und Folgeziel. Ein Verfolgter gilt
    /// vom ersten Frame an: Der Blickpunkt der Startkamera geht nie hinaus.
    #[test]
    fn fokus_des_beobachters() {
        let mut app = view_app(60.0, false);
        app.world_mut().resource_mut::<Follow>().agent = None;
        // Senkrecht über Haus B, das bis zum 3. OG reicht.
        let over_b = CamPoint {
            pos: Vec3::new(26.0, 20.0, -6.0),
            yaw_deg: 0.0,
            pitch_deg: -89.0,
        };
        let mut cams = app.world_mut().query::<(&mut Transform, &mut FlyCam)>();
        let (mut transform, mut fly) = cams.single_mut(app.world_mut()).unwrap();
        (*transform, *fly) = (over_b.transform(), FlyCam::new(&over_b));
        for (floor, y) in [(None, 9.0), (Some(0), 0.0), (Some(1), 3.0)] {
            app.world_mut().resource_mut::<ViewCut>().floor = floor;
            app.update();
            let wish = clock(&app).focus.as_ref().unwrap().position;
            assert_eq!(wish.y, y, "{floor:?}");
        }

        let mut foot = None;
        let app = view_app_with(60.0, false, false, |app| {
            let world = app.world();
            let (sim, content) = (&world.resource::<Sim>().0, world.resource::<Content>());
            let scene = CurrentScene::at(sim, content, 0.0);
            let agents = sim.world().resource::<AgentIndex>().0.keys();
            let follow = agents
                .map(|&agent| Follow {
                    agent: Some(agent),
                    ..default()
                })
                .find(|follow| followed_foot(&scene.0, follow).is_some())
                .expect("ein sichtbarer Bewohner");
            foot = followed_foot(&scene.0, &follow);
            app.insert_resource(follow).insert_resource(scene);
        });
        let sent = focuses(&app);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(
            sent[0].distance(foot.unwrap()) < 0.001,
            "{sent:?}, {foot:?}"
        );
    }

    /// `F` folgt dem Bewohner unter der Maus, schräg von oben und mit seinem
    /// Stockwerk; noch einmal `F`, `F` ohne Treffer und W A S D beenden es. Zeigen
    /// allein setzt keinen Fokus, das Folgen schon. Das Stockwerk hinunter geht
    /// `V`.
    #[test]
    fn f_toggles_follow() {
        let mut app = view_app(60.0, false);
        app.insert_resource(Follow::default());
        app.update();
        let people = |app: &App| -> Vec<(AgentId, i8, Vec3)> {
            let scene = &app.world().resource::<CurrentScene>().0.agents;
            let foot =
                |v: &city_scene::AgentVisual| Vec3::new(v.position.x, v.position.y, v.position.z);
            scene.iter().map(|v| (v.agent, v.floor, foot(v))).collect()
        };
        let all = people(&app);
        let (first, floor, _) = all[0];
        let &(second, other_floor, _) = all.iter().find(|p| p.1 != floor).unwrap();
        let point = |app: &mut App, agent, hit| {
            app.insert_resource(Inspected { agent, hit });
        };
        let followed = |app: &App| app.world().resource::<Follow>().agent;
        let cut = |app: &App| app.world().resource::<ViewCut>().floor;

        // Zeigen allein ändert nichts.
        let sent = focuses(&app).len();
        point(&mut app, Some(first), true);
        frames(&mut app, 30);
        assert_eq!((followed(&app), focuses(&app).len()), (None, sent));
        tap(&mut app, KeyCode::KeyV);
        assert_eq!(cut(&app), Some(0));
        tap(&mut app, KeyCode::KeyR);
        assert_eq!(cut(&app), Some(1));

        tap(&mut app, KeyCode::KeyF);
        assert_eq!((followed(&app), cut(&app)), (Some(first), Some(floor)));
        // Er kann inzwischen losgegangen sein.
        let foot = people(&app)[0].2;
        let mut cams = app.world_mut().query_filtered::<&Transform, With<FlyCam>>();
        let cam = cams.single(app.world()).unwrap().translation;
        assert!(
            cam.distance(foot + crate::camera::FOLLOW_OFFSET) < 0.2,
            "{cam}"
        );
        frames(&mut app, 30);
        let last = *focuses(&app).last().unwrap();
        assert!(focuses(&app).len() > sent && last.distance(foot) < 1.0);
        // Der Schnitt gehört solange dem Bewohner.
        tap(&mut app, KeyCode::PageUp);
        assert_eq!(cut(&app), Some(floor));

        // Auf einem anderen: dem folgen. Danach auf ihm selbst: Schluss.
        point(&mut app, Some(second), true);
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(
            (followed(&app), cut(&app)),
            (Some(second), Some(other_floor))
        );
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(followed(&app), None);

        // Neben allen: Das Feld zeigt den Verfolgten, `F` beendet trotzdem.
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(followed(&app), Some(second));
        point(&mut app, Some(second), false);
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(followed(&app), None);
        for agent in [None, Some(first)] {
            point(&mut app, agent, false);
            tap(&mut app, KeyCode::KeyF);
            assert_eq!(followed(&app), None, "kein Treffer");
        }

        for code in [KeyCode::KeyW, KeyCode::KeyQ, KeyCode::F1] {
            point(&mut app, Some(first), true);
            tap(&mut app, KeyCode::KeyF);
            assert_eq!(followed(&app), Some(first));
            tap(&mut app, code);
            assert_eq!(followed(&app), None, "{code:?}");
        }
    }

    /// Folgt die Kamera jemandem, der in die Tram steigt, bleibt sie stehen und
    /// `F` beendet das Folgen. Kommt er wieder, geht es weiter.
    #[test]
    fn follow_waits_while_he_is_away() {
        let mut app = view_app(60.0, false);
        let away = SimTime::at(1, 9, 0);
        app.world_mut()
            .resource_mut::<Sim>()
            .0
            .run_until(away, true);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        app.update();
        let sim = &app.world().resource::<Sim>().0;
        let scene = &app.world().resource::<CurrentScene>().0;
        let mut ids = sim.world().resource::<AgentIndex>().0.keys().copied();
        let gone = ids
            .find(|id| scene.agents.iter().all(|v| v.agent != *id))
            .expect("jemand arbeitet auswärts");
        app.insert_resource(Follow {
            agent: Some(gone),
            offset: crate::camera::FOLLOW_OFFSET,
            auto_floor: true,
        });
        let mut cams = app.world_mut().query_filtered::<&Transform, With<FlyCam>>();
        let before = *cams.single(app.world()).unwrap();
        frames(&mut app, 10);
        assert_eq!(*cams.single(app.world()).unwrap(), before);
        // Das Stockwerk lässt sich solange wählen.
        assert_eq!(app.world().resource::<ViewCut>().floor, Some(1));
        tap(&mut app, KeyCode::PageDown);
        assert_eq!(app.world().resource::<ViewCut>().floor, Some(0));
        let back = SimTime::at(1, 20, 0);
        app.world_mut()
            .resource_mut::<Sim>()
            .0
            .run_until(back, true);
        frames(&mut app, 2);
        assert_ne!(*cams.single(app.world()).unwrap(), before);
        assert_eq!(app.world().resource::<Follow>().agent, Some(gone));
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(app.world().resource::<Follow>().agent, None);
    }

    /// Schneller als 1× steht der Spieler. Eine gehaltene Taste und die Maus
    /// ändern das nicht, eine neu gedrückte geht auf 1× zurück. Pause beendet
    /// nur die Leertaste.
    #[test]
    fn zeitraffer_endet_mit_wasd() {
        let mut app = view_app(60.0, true);
        on_street(&mut app);
        key(&mut app, KeyCode::KeyW, true);
        frames(&mut app, 30);
        tap(&mut app, KeyCode::Digit3);
        frames(&mut app, 30);
        assert_eq!(clock(&app).scale, TimeScale::X20);
        let stand = player(&app).walk;
        assert_eq!(stand.velocity, Vec3::ZERO);
        mouse(&mut app, Vec2::new(100.0, -20.0));
        frames(&mut app, 30);
        assert_eq!(clock(&app).scale, TimeScale::X20);
        assert_eq!(player(&app).walk, stand);
        assert!((player(&app).yaw - -105.0).abs() < 0.01);
        assert!((player(&app).pitch - 3.0).abs() < 0.01);

        key(&mut app, KeyCode::KeyW, false);
        app.update();
        key(&mut app, KeyCode::KeyA, true);
        app.update();
        assert_eq!(clock(&app).scale, TimeScale::X1);
        frames(&mut app, 30);
        // Links von Südost ist Nordost.
        let way = player(&app).walk.foot - stand.foot;
        assert!(way.x > 0.0 && way.z < -0.4, "{way}");

        tap(&mut app, KeyCode::Space);
        key(&mut app, KeyCode::KeyA, false);
        frames(&mut app, 30);
        let stand = player(&app).walk;
        key(&mut app, KeyCode::KeyD, true);
        frames(&mut app, 30);
        assert!(clock(&app).paused);
        assert_eq!(player(&app).walk, stand);
        tap(&mut app, KeyCode::Space);
        frames(&mut app, 30);
        assert_ne!(player(&app).walk, stand);
    }

    /// Beendet die Fahrt am Ende des nächsten Frames, wie wenn das Fenster zugeht.
    #[derive(Resource, Default)]
    struct Quit(bool);

    /// Die Aufnahme endet im selben Frame wie die App: Danach gibt es keinen
    /// mehr. Die letzte Zeile ist der Hash des letzten Ticks.
    #[test]
    fn aufnahme_endet_mit_der_app() {
        let path = std::env::temp_dir().join(format!("fahrt-ende-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut app = view_app_with(60.0, true, false, |app| {
            let scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 1);
            let header = recorder::header(&scenario, 0, SimTime::ZERO).unwrap();
            let out = Box::new(recorder::create(&path).unwrap());
            let command = recorder::replay_command(&path, None);
            let recorder = app
                .world_mut()
                .resource_scope(|world, mut clock: Mut<Clockwork>| {
                    let sim = &mut world.resource_mut::<Sim>().0;
                    Recorder::begin(&path, command, out, &header, &mut clock, sim).unwrap()
                });
            let quit = |quit: Res<Quit>, mut exit: MessageWriter<AppExit>| {
                if quit.0 {
                    exit.write(AppExit::Success);
                }
            };
            app.insert_resource(recorder)
                .add_plugins(RecorderPlugin)
                .init_resource::<Quit>()
                .add_systems(Last, quit.before(OnAppExitSystems));
        });
        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 30);
        app.world_mut().resource_mut::<Quit>().0 = true;
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::Success));

        let file = std::io::BufReader::new(std::fs::File::open(&path).unwrap());
        let (lines, _) = ReplayReader::new(file).unwrap();
        let lines: Vec<_> = lines.collect::<Result<_, _>>().unwrap();
        let sent = lines
            .iter()
            .filter(|l| {
                matches!(
                    l.entry,
                    ReplayEntry::Intent(city_core::Intent::PlayerPose { .. })
                )
            })
            .count();
        assert!(sent > 8, "{sent} Posen");
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let last = lines.last().unwrap();
        assert_eq!(last.tick, sim.now());
        assert_eq!(last.entry, ReplayEntry::Hash(sim.state_hash()));
        std::fs::remove_file(&path).unwrap();
    }

    /// Eine Fahrt mit `--x1` und Wechseln per Taste `X` spielt sich aus der Datei
    /// genauso nach: Im Protokoll stehen nur Ticks, die Stufe kommt darin nicht
    /// vor. Auf der Straße, mit Bewohnern in LOD 0 und einem Hash unterwegs.
    #[test]
    fn aufnahme_mit_x1_replay() {
        let start = SimTime::at(1, 7, 38) + 20 * SimTime::TICKS_PER_SECOND;
        let args = Args::default();
        let checksum = city_content::content_checksum(crate::content_dir(&args)).unwrap();
        let name = format!("fahrt-x1-{}.jsonl", std::process::id());
        let path = std::env::temp_dir().join(name);
        for x1 in [20, 30] {
            let _ = std::fs::remove_file(&path);
            let mut app = view_app_with(60.0, true, false, |app| {
                // Die Welt des Spiels, mit Navigation.
                let (content, mut sim, scenario) = crate::load(&args, start).unwrap();
                let mut clock = Clockwork::new(TimeScale::X1);
                clock.compare(x1);
                let header = recorder::header(&scenario, checksum, start).unwrap();
                let out = Box::new(recorder::create(&path).unwrap());
                let command = recorder::replay_command(&path, None);
                let recorder =
                    Recorder::begin(&path, command, out, &header, &mut clock, &mut sim).unwrap();
                clock.focus = crate::focus::FocusWish::at(STREET, &content.layout);
                clock.set_scale(&mut sim, TimeScale::X1);
                app.insert_resource(recorder)
                    .insert_resource(clock)
                    .insert_resource(content)
                    .insert_resource(Sim(sim))
                    .add_plugins(RecorderPlugin);
            });
            on_street(&mut app);
            key(&mut app, KeyCode::KeyW, true);
            let mut seen = Vec::new();
            for _ in 0..4 {
                let (from, per_second) = (now(&app), clock(&app).x1);
                frames(&mut app, 150);
                let ticks = now(&app) - from;
                assert!(
                    ticks.abs_diff(5 * u64::from(per_second) / 2) <= 1,
                    "{ticks}"
                );
                seen.push(per_second);
                tap(&mut app, KeyCode::KeyX);
            }
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen, X1_STEPS);
            // `Last` läuft noch in diesem Frame, dort endet die Aufnahme.
            app.world_mut().write_message(AppExit::Success);
            app.update();
            assert_eq!(app.should_exit(), Some(AppExit::Success));

            let sim = &app.world().resource::<Sim>().0;
            assert!(sim.lod_stats().promotions > 0, "niemand in LOD 0");
            let text = std::fs::read_to_string(&path).unwrap();
            let report =
                city_headless::replay::replay(text.as_bytes(), registry(), checksum).unwrap();
            assert_eq!(report.divergence, None);
            assert_eq!(report.hashes, 3, "Anfang, 07:40 und Ende");
            assert_eq!(report.last_equal, Some(sim.now()));
        }
        std::fs::remove_file(&path).unwrap();
    }

    /// Wer unter die Welt fällt, steht sofort wieder oben: Die Kamera zieht
    /// nicht durch die Häuser.
    #[test]
    fn zuruecksetzen_ohne_kamerafahrt() {
        let mut app = view_app(144.0, true);
        on_street(&mut app);
        let safe = player(&app).walk.foot;
        let mut p = app.world_mut().resource_mut::<Player>();
        p.walk.foot = Vec3::new(5.0, -7.9, 80.0);
        p.walk.ground = None;
        p.walk.velocity = Vec3::NEG_Y * 10.0;
        let mut lowest = f32::MAX;
        for _ in 0..20 {
            app.update();
            let eye = app.world().resource::<OutgoingPose>().0.unwrap().eye;
            if player(&app).walk.foot == safe {
                lowest = lowest.min(eye.y);
                assert_eq!(eye, safe + Vec3::Y * EYE_HEIGHT);
            }
        }
        assert!(lowest < f32::MAX, "nicht zurückgesetzt");
    }

    /// Der Zeiger ist nur in First-Person und nur mit Fokus gefangen; ohne
    /// Fokus bleibt der Spieler stehen.
    #[test]
    fn zeiger_folgt_fokus_und_esc() {
        let mut app = view_app(60.0, true);
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow));
        let window = window.id();
        let state = |app: &App| {
            let c = app.world().get::<CursorOptions>(window).unwrap();
            (c.grab_mode, c.visible)
        };
        let (free, caught) = (
            (CursorGrabMode::None, true),
            (CursorGrabMode::Locked, false),
        );
        assert_eq!(state(&app), free);
        on_street(&mut app);
        assert_eq!(state(&app), caught);

        key(&mut app, KeyCode::KeyW, true);
        frames(&mut app, 10);
        assert!(player(&app).walk.velocity.length() > 1.0);
        let focus = |app: &mut App, on| {
            app.world_mut().get_mut::<Window>(window).unwrap().focused = on;
        };
        focus(&mut app, false);
        frames(&mut app, 30);
        assert_eq!(state(&app), free);
        assert_eq!(player(&app).walk.velocity, Vec3::ZERO);
        focus(&mut app, true);
        app.update();
        assert_eq!(state(&app), caught);

        // Frei nach Esc: umsehen nur mit der rechten Taste.
        tap(&mut app, KeyCode::Escape);
        assert_eq!(state(&app), free);
        let button = |app: &mut App, button, down| {
            app.world_mut().write_message(MouseButtonInput {
                button,
                state: if down {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
                window,
            });
        };
        mouse(&mut app, Vec2::X * 100.0);
        app.update();
        assert_eq!(player(&app).yaw, -90.0);
        button(&mut app, MouseButton::Right, true);
        mouse(&mut app, Vec2::X * 100.0);
        app.update();
        assert!((player(&app).yaw - -105.0).abs() < 0.01);
        button(&mut app, MouseButton::Left, true);
        app.update();
        assert_eq!(state(&app), caught);

        // Fehlschlag wie in `bevy_winit`: Der Zeiger wird wieder sichtbar.
        let mut cursor = app.world_mut().get_mut::<CursorOptions>(window).unwrap();
        cursor.grab_mode = CursorGrabMode::None;
        app.update();
        assert_eq!(state(&app), free);
        assert!(!player(&app).captured);
    }

    #[test]
    fn winkel_werden_gefaltet() {
        for (deg, want) in [(0.0, 0.0), (180.0, -180.0), (270.0, -90.0), (-190.0, 170.0)] {
            assert_eq!(fold(deg), want);
        }
    }

    /// Mit den Pfeiltasten sieht man sich im Gehen um, auch bei freiem Zeiger. Bei
    /// 30 und 144 Bildern je Sekunde dreht man gleich weit und kommt gleich weit.
    #[test]
    fn pfeile_drehen_im_gehen() {
        let mut ends = Vec::new();
        for hz in [30.0, 144.0] {
            let mut app = view_app(hz, true);
            on_street(&mut app);
            tap(&mut app, KeyCode::Escape);
            assert!(!player(&app).captured);
            for code in [KeyCode::KeyW, KeyCode::ArrowLeft, KeyCode::ArrowUp] {
                key(&mut app, code, true);
            }
            frames(&mut app, hz as u32);
            let p = player(&app);
            assert!((p.yaw - 0.0).abs() < 0.01, "{}", p.yaw);
            assert!((p.pitch - 60.0).abs() < 0.01, "{}", p.pitch);
            assert!(p.walk.velocity.length() > 1.4, "geht dabei weiter");
            // Von Ost nach Nord: ein Viertelkreis.
            let way = p.walk.foot - STREET;
            assert!(way.x > 0.6 && way.z < -0.6, "{way}");
            ends.push(p.walk.foot);
        }
        let off = ends[0].distance(ends[1]);
        assert!(off < 0.05, "{off} m Unterschied");
    }

    /// Umsehen mit den Pfeilen beendet den Zeitraffer nicht, Pause und freier
    /// Zeiger hindern es nicht. Ohne Fokus dreht sich nichts.
    #[test]
    fn pfeile_im_zeitraffer_und_ohne_fokus() {
        let mut app = view_app(60.0, true);
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow));
        let window = window.id();
        on_street(&mut app);
        tap(&mut app, KeyCode::Digit3);
        let stand = player(&app).walk;
        key(&mut app, KeyCode::ArrowRight, true);
        frames(&mut app, 30);
        assert_eq!(clock(&app).scale, TimeScale::X20);
        assert_eq!(player(&app).walk, stand);
        assert!((player(&app).yaw - -135.0).abs() < 0.01);
        tap(&mut app, KeyCode::Space);
        let yaw = player(&app).yaw;
        frames(&mut app, 10);
        assert!(clock(&app).paused && player(&app).yaw < yaw - 14.0);

        let yaw = player(&app).yaw;
        app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
        frames(&mut app, 30);
        assert_eq!(player(&app).yaw, yaw);
    }
}
