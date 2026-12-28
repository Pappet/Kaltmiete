//! Der Autopilot in der Ansicht (Issue #167, Notiz 0058): Taste, Zeile unter der Uhr und
//! Kamera.
//!
//! `O` schaltet ihn um, in beiden Ansichten. Zu Fuß schaltet auch ein neuer Druck auf W, A,
//! S oder D aus und geht auf 1×, `F` schaltet aus, bricht ab und geht auch auf 1×. In der
//! Pause geht nichts davon, denn der Takt sendet dann nichts.
//!
//! **Wer den Läufer bewegt**
//!
//! | Wunsch ([`Clockwork::autopilot`]) | Stand (`SimWorld::autopilot_since`) | Läufer |
//! | --- | --- | --- |
//! | aus | aus | Physik und Tasten (`player`) |
//! | an | aus | steht, bis der nächste Tick umschaltet |
//! | an | an | folgt in jedem Bild seinem Körper aus der Szene ([`ride`]) |
//! | aus | an | steht dort, wo er zuletzt war |
//!
//! Kamera, Fokus und Türen lesen den Läufer wie immer. Beim Ausschalten steht er schon, wo
//! sein Körper zuletzt zu sehen war. Tut er dort noch etwas, bleibt er stehen wie bei einer
//! eigenen Interaktion. Danach tritt er aus dem Möbel, falls er in einem steckt ([`leave`]):
//! Der Platz an Bett oder Sofa liegt in ihrem Kollider.
//!
//! Das Plugin gehört nur in Läufe mit Spieler.

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use city_core::{Intent, TimeScale};
use city_graybox::coords::meters_to_mm;
use city_physics::prelude::walk::player_shape;
use city_physics::prelude::*;
use city_scene::{AgentVisual, SceneLayout};
use city_sim::SimWorld;

use crate::act::{self, Doing, NOTE_SECONDS, Note};
use crate::bridge::{BridgeSet, Clockwork, Content, CurrentScene, Sim};
use crate::camera::FlyCam;
use crate::doors::Doors;
use crate::glide;
use crate::hud::{ClockText, LABEL_SIZE, Labels};
use crate::player::{self, EYE_HEIGHT, MOVE_KEYS, Player, ViewMode, toggle};

/// Schaltet um. `P` gehört dem Postfach.
const KEY: KeyCode = KeyCode::KeyO;

/// Beim Einschalten steht der Körper bis zu einem halben Meter neben dem Läufer, über 1× im
/// Raum verteilt. Den Rest holt die Kamera in dieser Zeit auf (Sekunden, Sekunden je Meter).
const EASE_SECONDS: f32 = 0.25;
const EASE_PER_METER: f32 = 0.2;
/// Weiter fliegt sie nicht, sie springt (Meter), wie bei `glide`.
const MAX_EASE: f32 = 6.75;
/// Tempo, mit dem er aus einem Möbel tritt (m/s).
const LEAVE_SPEED: f32 = 2.0;
/// Weiter sucht er keinen freien Platz (Meter).
const LEAVE_REACH: f32 = 1.5;
/// Raster dieser Suche: Abstand der Ringe (Meter) und Richtungen.
const LEAVE_STEP: f32 = 0.1;
const LEAVE_DIRS: u8 = 24;
/// So viel höher prüft [`Room::free`] die Kapsel (Meter). Auf einer Treppe ragt ihr runder
/// Fuß sonst in die Schräge.
const LIFT: f32 = 0.12;

/// Breite der Zeile (logische Pixel), dann bricht sie um: Weiter rechts beginnt in einem
/// 800 Pixel breiten Fenster der Kompass.
const LINE_WIDTH: f32 = (800.0 - crate::compass::WIDTH) / 2.0 - crate::hud::MARGIN - 16.0;

const ON: &str = "Autopilot an · O schaltet aus";
const OFF: &str = "Autopilot aus";

/// Zeile für die Tastenliste; ohne Spieler keine.
pub fn key_row(plays: bool) -> &'static [(&'static str, &'static str)] {
    if plays {
        &[("O", "Autopilot an und aus")]
    } else {
        &[]
    }
}

/// Steuert der Autopilot, oder hat die Simulation das Ausschalten noch nicht gerechnet?
pub fn steers(sim: &SimWorld, clock: &Clockwork) -> bool {
    clock.autopilot() || sim.autopilot_since().is_some()
}

/// Rest des Wegs vom Läufer zum Körper beim Einschalten.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    way: Vec3,
    seconds: f32,
    age: f32,
}

/// Wer den Läufer zuletzt bewegt hat.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Driver {
    /// Vor dem ersten Bild.
    #[default]
    Unknown,
    Player,
    Autopilot(Option<Ease>),
    /// Ausgeschaltet. Er steht noch, bis er weggehen kann, auf dem Weg nach `to`.
    Leaving {
        to: Option<Vec3>,
    },
}

/// Mitfahrt des Läufers in seinem Körper.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Ride {
    driver: Driver,
    /// Was er gerade tut, aus seinem Schild; `None` zwischen zwei Tätigkeiten.
    activity: Option<String>,
}

/// Zeile unter der Uhr.
#[derive(Component)]
struct AutopilotLine;

pub struct AutopilotPlugin;

impl Plugin for AutopilotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Ride>()
            .add_systems(
                RunFixedMainLoop,
                keys.after(toggle)
                    .before(act::keys)
                    .before(player::input)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (ride, leave, show)
                    .chain()
                    .after(glide::soften)
                    .in_set(BridgeSet::Scene),
            );
    }
}

/// `O`, die Gehtasten und `F`. Danach steht fest, ob der Läufer in diesem Bild selbst geht.
#[allow(clippy::too_many_arguments)]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    (mode, fixed): (Res<ViewMode>, Res<Time<Fixed>>),
    (sim, ride): (Res<Sim>, Res<Ride>),
    mut clock: ResMut<Clockwork>,
    mut doing: ResMut<Doing>,
    mut note: ResMut<Note>,
    mut player: ResMut<Player>,
) {
    let leaving = matches!(ride.driver, Driver::Leaving { .. });
    player.carried = leaving || steers(&sim.0, &clock);
    if window.is_some_and(|w| !w.focused) || clock.paused || clock.held || sim.0.player().is_none()
    {
        return;
    }
    let toggles = keys.just_pressed(KEY);
    if !clock.autopilot() {
        if toggles {
            clock.acts.push(Intent::SetAutopilot(true));
            note.show(ON.to_owned(), NOTE_SECONDS);
            // Der Überstand ist noch der des letzten Bilds.
            player.halt(fixed.overstep_fraction());
            player.carried = true;
        }
        return;
    }
    // Im Beobachter fliegt mit W die Kamera, und `F` folgt einem Bewohner.
    let walking = *mode == ViewMode::FirstPerson;
    let goes = walking && keys.any_just_pressed(MOVE_KEYS);
    let aborts = walking && keys.just_pressed(KeyCode::KeyF);
    if !(toggles || goes || aborts) {
        return;
    }
    clock.acts.push(Intent::SetAutopilot(false));
    note.show(OFF.to_owned(), NOTE_SECONDS);
    if goes || aborts {
        clock.request = Some(TimeScale::X1);
    }
    if aborts {
        clock.acts.push(Intent::AbortInteraction);
        doing.quit = Some(sim.0.now());
    }
}

fn foot_of(v: &AgentVisual) -> Vec3 {
    Vec3::new(v.position.x, v.position.y, v.position.z)
}

/// Setzt den Läufer auf seinen Körper und nimmt den in First-Person aus der Szene: Die
/// Kamera steckt in ihm. Ist er nicht zu sehen, bleibt der Läufer stehen.
#[allow(clippy::too_many_arguments)]
fn ride(
    time: Res<Time<Real>>,
    (mode, clock, sim): (Res<ViewMode>, Res<Clockwork>, Res<Sim>),
    mut scene: ResMut<CurrentScene>,
    mut ride: ResMut<Ride>,
    mut player: ResMut<Player>,
    mut doors: Option<ResMut<Doors>>,
    mut cam: Single<&mut Transform, With<FlyCam>>,
) {
    let engaged = sim.0.autopilot_since().is_some();
    let walking = *mode == ViewMode::FirstPerson;
    let me = if !engaged {
        None
    } else if walking {
        scene.take_player(&sim.0)
    } else {
        let agents = scene.0.agents.iter();
        let mut agents = agents.filter(|v| Some(v.agent) == sim.0.player());
        agents.next().cloned()
    };
    if !clock.autopilot() {
        ride.activity = None;
        match ride.driver {
            Driver::Autopilot(_) => ride.driver = Driver::Leaving { to: None },
            Driver::Unknown => ride.driver = Driver::Player,
            Driver::Player | Driver::Leaving { .. } => {}
        }
        return;
    }
    if !engaged {
        return;
    }
    // „Vorname · Tätigkeit“
    let label = me.as_ref().and_then(|v| v.label.split_once(" · "));
    let label = label.filter(|(_, activity)| *activity != "—");
    ride.activity = label.map(|(_, activity)| activity.to_owned());
    let Some(me) = me else {
        ride.driver = Driver::Autopilot(None);
        return;
    };
    let body = foot_of(&me);
    let mut ease = match ride.driver {
        Driver::Autopilot(ease) => ease,
        Driver::Unknown => None,
        Driver::Player | Driver::Leaving { .. } => {
            let way = player.walk.foot - body;
            (!clock.held && way.length() <= MAX_EASE).then(|| Ease {
                way,
                seconds: EASE_SECONDS.max(EASE_PER_METER * way.length()),
                age: 0.0,
            })
        }
    };
    if let Some(e) = &mut ease {
        e.age += time.delta_secs();
    }
    ease = ease.filter(|e| e.age < e.seconds);
    let foot = ease.map_or(body, |e| {
        let x = e.age / e.seconds;
        body + e.way * (1.0 - x * x * (3.0 - 2.0 * x))
    });
    ride.driver = Driver::Autopilot(ease);
    let (yaw, pitch) = (player.yaw, player.pitch);
    player.place(foot, yaw, pitch);
    if walking {
        cam.translation = foot + Vec3::Y * EYE_HEIGHT;
    }
    if clock.held
        && walking
        && let Some(doors) = &mut doors
    {
        doors.viewer = Some(foot);
    }
}

/// Kollider und Räume um den Läufer.
struct Room<'a, 'w, 's> {
    query: &'a SpatialQuery<'w, 's>,
    layout: &'a SceneLayout,
    shape: Collider,
}

impl Room<'_, '_, '_> {
    /// Steckt die Kapsel mit dem Fuß hier in nichts?
    fn free(&self, foot: Vec3) -> bool {
        let half = self
            .shape
            .shape_scaled()
            .compute_local_aabb()
            .half_extents()
            .y;
        let center = foot + Vec3::Y * (half + LIFT);
        let filter = SpatialQueryFilter::default();
        let hits = self
            .query
            .shape_intersections(&self.shape, center, Quat::IDENTITY, &filter);
        hits.is_empty()
    }

    fn place(&self, foot: Vec3) -> Option<city_core::PlaceId> {
        let mm = [foot.x, foot.y, foot.z].map(|m| meters_to_mm(f64::from(m)));
        self.layout.place_at_mm(mm)
    }

    /// Boden unter dem Punkt, höchstens eine Stufe höher oder tiefer.
    fn ground(&self, at: Vec3) -> Option<Vec3> {
        let hit = first_hit(self.query, at + Vec3::Y * 0.3, Dir3::NEG_Y, 0.6)?;
        Some(at.with_y(hit.point.y))
    }

    /// Nächster freier Platz im selben Raum, von dem aus es noch einen halben Meter
    /// weitergeht: Zwischen Bett und Wand wäre er frei und säße fest.
    fn exit(&self, foot: Vec3) -> Option<Vec3> {
        let here = self.place(foot);
        let dirs = || {
            (0..LEAVE_DIRS)
                .map(|i| {
                    Vec2::from_angle(f32::from(i) / f32::from(LEAVE_DIRS) * std::f32::consts::TAU)
                })
                .map(|d| Vec3::new(d.x, 0.0, d.y))
        };
        let open = |at: Vec3| dirs().any(|d| self.free(at + d * 0.25) && self.free(at + d * 0.5));
        let rings = 1..=(LEAVE_REACH / LEAVE_STEP).round() as u8;
        rings
            .flat_map(|ring| dirs().map(move |d| foot + d * f32::from(ring) * LEAVE_STEP))
            .filter(|&at| here.is_none() || self.place(at) == here)
            .filter_map(|at| self.ground(at))
            .find(|&at| self.free(at) && open(at))
    }
}

/// Nach dem Ausschalten: Er steht, solange er noch etwas tut, tritt dann aus dem Möbel und
/// geht danach wieder selbst.
fn leave(
    time: Res<Time<Real>>,
    (clock, sim, content): (Res<Clockwork>, Res<Sim>, Res<Content>),
    doing: Res<Doing>,
    query: SpatialQuery,
    mut ride: ResMut<Ride>,
    mut player: ResMut<Player>,
) {
    let Driver::Leaving { to } = ride.driver else {
        return;
    };
    if steers(&sim.0, &clock) || doing.holds() || clock.paused || clock.held {
        return;
    }
    let foot = player.walk.foot;
    let to = match to {
        Some(to) => to,
        None => {
            let room = Room {
                query: &query,
                layout: &content.layout,
                shape: player_shape(),
            };
            let exit = (!room.free(foot)).then(|| room.exit(foot));
            if exit == Some(None) {
                warn!("Kein freier Platz neben dem Spieler bei {foot}");
            }
            let Some(to) = exit.flatten() else {
                ride.driver = Driver::Player;
                return;
            };
            to
        }
    };
    let foot = foot.move_towards(to, LEAVE_SPEED * time.delta_secs());
    let (yaw, pitch) = (player.yaw, player.pitch);
    player.place(foot, yaw, pitch);
    ride.driver = if foot == to {
        Driver::Player
    } else {
        Driver::Leaving { to: Some(to) }
    };
}

/// Startup (nach `act_hud::spawn`): die Zeile direkt unter der Uhr.
pub fn spawn(
    mut commands: Commands,
    labels: Res<Labels>,
    clock_text: Query<&ChildOf, With<ClockText>>,
) {
    for column in &clock_text {
        let line = commands
            .spawn((
                AutopilotLine,
                Text::new(""),
                TextFont {
                    font: labels.font.clone().into(),
                    font_size: FontSize::Px(LABEL_SIZE),
                    ..default()
                },
                TextColor(Color::WHITE),
                Node {
                    display: Display::None,
                    max_width: px(LINE_WIDTH),
                    ..default()
                },
            ))
            .id();
        commands.entity(column.0).insert_children(1, &[line]);
    }
}

fn line(ride: &Ride) -> String {
    match &ride.activity {
        Some(activity) => format!("Autopilot · {activity}"),
        None => "Autopilot".to_owned(),
    }
}

fn show(
    clock: Res<Clockwork>,
    ride: Res<Ride>,
    mut lines: Query<(&mut Text, &mut Node), With<AutopilotLine>>,
) {
    let on = clock.autopilot();
    let display = if on { Display::Flex } else { Display::None };
    for (mut text, mut node) in &mut lines {
        if node.display != display {
            node.display = display;
        }
        if on && text.0 != line(&ride) {
            text.0 = line(&ride);
        }
    }
}

#[cfg(test)]
mod tests;
