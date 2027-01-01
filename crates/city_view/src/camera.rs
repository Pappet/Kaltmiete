//! Beobachterkamera: kleine Flugkamera und benannte Kamerapunkte. In
//! First-Person steuert `player` dieselbe Kamera, die Systeme hier ruhen dann.
//!
//! Tasten (Entwurf §1.6, Entscheidung E7: eigene Kamera statt Bevys
//! `FreeCamera`, kein neues Feature):
//!
//! - Pfeiltasten: umsehen ([`arrow_turn`]), auch im Flug;
//! - rechte Maustaste halten und Maus bewegen: umsehen;
//! - W A S D: waagerecht über das Viertel, W dorthin, wohin man sieht, auch
//!   beim Blick nach unten; je höher, desto schneller ([`height_factor`]);
//! - Q/E: ab und auf, als Einzige ändern sie die Höhe;
//! - Umschalt: 4× so schnell, Mausrad: Grundtempo;
//! - F1–F6: Kamerapunkte aus [`named_points`], auch `--cam NAME`. Die
//!   Ziffern 1–5 schalten den Zeitfaktor (`bridge::clock_keys`, Entwurf
//!   §2.3).
//!
//! - `F` oder `--cam folge:VORNAME[@dx,dy,dz]`: Die Kamera folgt einem Bewohner
//!   ([`Follow`]), schräg von oben; `F` ([`follow_key`]) und jede Flug- oder
//!   Punkt-Taste beendet das.
//!
//! Winkel wie `PlayerPose` (Notiz 0033, §1.2 des Entwurfs): `yaw` 0° = Blick
//! entlang −Z (Norden), positiv gegen den Uhrzeigersinn von oben; `pitch`
//! positiv nach oben.

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
    window::PrimaryWindow,
};
use city_core::AgentId;
use city_physics::prelude::walk::wish_from_yaw;
use city_sim::{Identity, SimWorld, scheduler::AgentIndex};

use crate::bridge::CurrentScene;
use crate::graybox::ViewCut;
use crate::inspect::Inspected;

/// Position und Blickrichtung der Kamera (Meter, Grad).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamPoint {
    pub pos: Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
}

impl CamPoint {
    /// Kamera bei `eye` mit Blick auf `target`.
    pub fn looking(eye: Vec3, target: Vec3) -> Self {
        let d = (target - eye).normalize();
        Self {
            pos: eye,
            yaw_deg: (-d.x).atan2(-d.z).to_degrees(),
            pitch_deg: d.y.asin().to_degrees(),
        }
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_euler(
            EulerRot::YXZ,
            self.yaw_deg.to_radians(),
            self.pitch_deg.to_radians(),
            0.0,
        )
    }

    pub fn transform(&self) -> Transform {
        Transform::from_translation(self.pos).with_rotation(self.rotation())
    }
}

/// Benannte Kamerapunkte in fester Reihenfolge (F1 … F6; F1–F4 wie im
/// Entwurf §2.3: Übersicht, Haus A, Straße, Bäckerei). Koordinaten nach
/// `content/districts/README.md`: Häuser A–C bei Z −12…0, Straße Z 3…10,
/// Bäckerei, Kiosk und Gemeindezentrum bei Z 13…26.
pub fn named_points() -> Vec<(&'static str, CamPoint)> {
    vec![
        (
            "uebersicht",
            CamPoint::looking(Vec3::new(52.0, 64.0, 58.0), Vec3::new(32.0, 0.0, 1.0)),
        ),
        (
            "haus_a",
            CamPoint::looking(Vec3::new(10.0, 24.0, 17.0), Vec3::new(10.0, 1.0, -6.0)),
        ),
        (
            "strasse",
            CamPoint::looking(Vec3::new(1.0, 1.7, 6.5), Vec3::new(40.0, 1.2, 6.5)),
        ),
        (
            "baeckerei",
            CamPoint::looking(Vec3::new(17.0, 19.0, 37.0), Vec3::new(7.0, 0.0, 19.0)),
        ),
        (
            "hof",
            CamPoint::looking(Vec3::new(26.0, 30.0, -40.0), Vec3::new(22.0, 0.0, -13.0)),
        ),
        // Senkrecht von oben über dem Treppenhaus von Haus A (beide Läufe
        // und das Podest; mit `--floor 0` die Treppe EG → 1. OG).
        (
            "treppenhaus",
            CamPoint {
                pos: Vec3::new(10.7, 14.0, -6.0),
                yaw_deg: 0.0,
                pitch_deg: -89.0,
            },
        ),
    ]
}

/// Versatz der Folgekamera vom Fußpunkt (Meter): 13 m hoch, 9,5 m südlich,
/// Blick schräg nach Norden; so sieht sie über die Wände des Stockwerks und
/// zeigt die Nachbarräume mit.
pub const FOLLOW_OFFSET: Vec3 = Vec3::new(0.0, 13.0, 9.5);

/// Kamera aus `--cam` oder einer Zeile von `--shots`.
#[derive(Clone, Debug, PartialEq)]
pub enum CamSpec {
    Point(CamPoint),
    /// Folgt dem Bewohner `name` (Vorname oder Nummer der `AgentId`).
    Follow {
        name: String,
        offset: Vec3,
    },
    /// Augen eines Spielers, mit seinem Sichtfeld und Decken (nur in Serien).
    FirstPerson(CamPoint),
}

/// Name, `x,y,z,yaw,pitch`, `folge:VORNAME[@dx,dy,dz]` oder
/// `fp:x,y,z,yaw,pitch` mit dem **Fußpunkt** eines Spielers.
pub fn parse_cam_spec(text: &str) -> Result<CamSpec, String> {
    if let Some(rest) = text.strip_prefix("fp:") {
        let mut p = parse_cam(rest)?;
        p.pos.y += crate::player::EYE_HEIGHT;
        return Ok(CamSpec::FirstPerson(p));
    }
    let Some(rest) = text.strip_prefix("folge:") else {
        return parse_cam(text).map(CamSpec::Point);
    };
    let (name, offset) = match rest.split_once('@') {
        None => (rest, FOLLOW_OFFSET),
        Some((name, v)) => {
            let xyz: Vec<f32> = v
                .split(',')
                .map(|x| x.trim().parse::<f32>())
                .collect::<Result<_, _>>()
                .map_err(|_| format!("--cam `{text}`: Versatz dx,dy,dz erwartet"))?;
            let [x, y, z] = xyz[..] else {
                return Err(format!("--cam `{text}`: Versatz dx,dy,dz erwartet"));
            };
            (name, Vec3::new(x, y, z))
        }
    };
    if name.is_empty() {
        return Err(format!("--cam `{text}`: Vorname fehlt"));
    }
    Ok(CamSpec::Follow {
        name: name.to_owned(),
        offset,
    })
}

/// `Spieler` oder ein Bewohner nach Nummer der `AgentId`, `Vorname_Nachname` oder Vorname
/// (der erste nach `AgentId`; Vornamen sind nicht eindeutig, in `mini` mit
/// Seed 1 gibt es zwei „Peter“). Wer ausgezogen und auf dem Weg zur Tram ist, kommt zuletzt.
pub fn find_agent(sim: &SimWorld, name: &str) -> Option<AgentId> {
    if name == "Spieler" {
        return sim.player();
    }
    let index = &sim.world().resource::<AgentIndex>().0;
    let leaving = sim.departures();
    if let Ok(n) = name.parse::<u32>() {
        let id = AgentId(n);
        return (index.contains_key(&id) || leaving.get(id).is_some()).then_some(id);
    }
    let matches = |i: &Identity| match name.split_once('_') {
        Some((first, last)) => i.first_name == first && i.last_name == last,
        None => i.first_name == name,
    };
    index
        .iter()
        .find(|&(_, &e)| sim.world().get::<Identity>(e).is_some_and(matches))
        .map(|(&id, _)| id)
        .or_else(|| {
            let mut leaving = leaving.iter();
            let found = leaving.find(|(_, d)| d.identity.as_ref().is_some_and(matches));
            found.map(|(id, _)| id)
        })
}

/// Ziel der Folgekamera.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Follow {
    pub agent: Option<AgentId>,
    pub offset: Vec3,
    /// Stockwerk-Schnitt auf das Stockwerk des Bewohners setzen.
    pub auto_floor: bool,
}

/// Kamerapunkt der Folgekamera für den Fußpunkt `foot`.
pub fn follow_point(foot: Vec3, offset: Vec3) -> CamPoint {
    CamPoint::looking(foot + offset, foot + Vec3::Y)
}

/// `F` folgt dem Bewohner unter der Maus und beendet das Folgen, wenn dort
/// niemand oder schon der Verfolgte ist. Es gilt die Auswahl des letzten Frames,
/// denn die war zu sehen. Der Schnitt geht mit dem Bewohner, die Tasten für das
/// Stockwerk wirken solange nicht.
pub fn follow_key(
    keys: Res<ButtonInput<KeyCode>>,
    inspected: Res<Inspected>,
    mut follow: ResMut<Follow>,
) {
    if !keys.just_pressed(KeyCode::KeyF) {
        return;
    }
    let target = inspected.agent.filter(|_| inspected.hit);
    if target.is_none() || target == follow.agent {
        info!("Folgekamera aus");
        follow.agent = None;
    } else {
        info!("Folgekamera an");
        *follow = Follow {
            agent: target,
            offset: FOLLOW_OFFSET,
            auto_floor: true,
        };
    }
}

/// Stellt die Kamera hinter den verfolgten Bewohner. Ist er gerade
/// unsichtbar (Außenwelt, Tram), bleibt sie stehen.
pub fn follow(
    scene: Res<CurrentScene>,
    follow: Res<Follow>,
    mut cut: ResMut<ViewCut>,
    mut cams: Query<(&mut FlyCam, &mut Transform)>,
) {
    let Some(agent) = follow.agent else {
        return;
    };
    let Some(v) = scene.0.agents.iter().find(|v| v.agent == agent) else {
        return;
    };
    let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
    let p = follow_point(foot, follow.offset);
    for (mut cam, mut tf) in &mut cams {
        cam.yaw_deg = p.yaw_deg;
        cam.pitch_deg = p.pitch_deg;
        *tf = p.transform();
    }
    if follow.auto_floor && cut.floor != Some(v.floor) {
        cut.floor = Some(v.floor);
    }
}

/// Flugkamera; Winkel in Grad wie [`CamPoint`].
#[derive(Component, Clone, Debug, PartialEq)]
pub struct FlyCam {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    /// Grundtempo in m/s.
    pub speed: f32,
}

impl FlyCam {
    pub const fn new(p: &CamPoint) -> Self {
        Self {
            yaw_deg: p.yaw_deg,
            pitch_deg: p.pitch_deg,
            speed: 8.0,
        }
    }
}

/// Grad je Pixel Mausbewegung.
pub const MOUSE_DEG_PER_PX: f32 = 0.15;
/// Grad je Sekunde mit den Pfeiltasten, waagerecht und senkrecht.
const ARROW_DEG_PER_S: Vec2 = Vec2::new(90.0, 60.0);
/// Tempo-Schritt je Raste des Mausrads.
const WHEEL_FACTOR: f32 = 1.2;
const SPEED_RANGE: (f32, f32) = (1.0, 120.0);
const FAST: f32 = 4.0;
/// Bis zu dieser Höhe (Meter) gilt für W A S D das Grundtempo.
const PAN_HEIGHT: f32 = 12.0;
/// Höchstens so viel schneller wird W A S D mit der Höhe.
const PAN_MAX: f32 = 4.0;

const POINT_KEYS: [KeyCode; 6] = [
    KeyCode::F1,
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
];

/// Fenster der Ansicht; `None` ohne Fenster.
pub type ViewWindow<'w, 's> = Option<Single<'w, 's, &'static Window, With<PrimaryWindow>>>;

/// Hat ein anderes Fenster die Tastatur? Dann ruhen alle Tasten. Ohne Fenster nicht.
pub fn unfocused(window: &ViewWindow) -> bool {
    window.as_ref().is_some_and(|w| !w.focused)
}

/// 1, −1 oder 0, wenn `plus`, `minus` oder keine von beiden gedrückt ist.
fn axis(keys: &ButtonInput<KeyCode>, plus: KeyCode, minus: KeyCode) -> f32 {
    f32::from(i8::from(keys.pressed(plus)) - i8::from(keys.pressed(minus)))
}

/// Drehung durch die Pfeiltasten in `seconds` (Grad): x nach links (Yaw), y
/// nach oben (Neigung). Damit sieht man sich auch ohne Maus im Gehen um: Viele
/// Laptops sperren das Touchpad, solange man tippt. Ohne Fokus dreht nichts.
pub fn arrow_turn(keys: &ButtonInput<KeyCode>, window: &ViewWindow, seconds: f32) -> Vec2 {
    if unfocused(window) {
        return Vec2::ZERO;
    }
    let left = axis(keys, KeyCode::ArrowLeft, KeyCode::ArrowRight);
    let up = axis(keys, KeyCode::ArrowUp, KeyCode::ArrowDown);
    Vec2::new(left, up) * ARROW_DEG_PER_S * seconds
}

/// Faktor für W A S D in der Höhe `y` über dem Boden des Erdgeschosses. Von
/// oben sieht man mehr vom Viertel und will entsprechend weiter.
pub fn height_factor(y: f32) -> f32 {
    (y / PAN_HEIGHT).clamp(1.0, PAN_MAX)
}

/// Weg der Flugkamera in einem Frame, `way` Meter lang vor dem
/// [`height_factor`]. `ahead`, `right` und `up` je −1 bis 1. Der Blick zählt nur
/// waagerecht (`yaw_deg`), schräg ist nicht schneller als gerade.
fn fly_step(yaw_deg: f32, height: f32, [ahead, right, up]: [f32; 3], way: f32) -> Vec3 {
    let dir = (wish_from_yaw(yaw_deg, ahead, right) + Vec3::Y * up).normalize_or_zero();
    let factor = height_factor(height);
    dir * Vec3::new(factor, 1.0, factor) * way
}

/// Steuert die Flugkamera; ohne Fenster (Aufnahme) kommt keine Eingabe an. In der
/// Folgekamera bleibt Umsehen ohne Wirkung, [`follow`] richtet sie danach aus.
#[allow(clippy::too_many_arguments)]
pub fn fly(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    window: ViewWindow,
    mut follow: ResMut<Follow>,
    mut cams: Query<(&mut FlyCam, &mut Transform)>,
) {
    if follow.agent.is_some()
        && keys.any_just_pressed(POINT_KEYS.into_iter().chain([
            KeyCode::KeyW,
            KeyCode::KeyA,
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::KeyQ,
            KeyCode::KeyE,
        ]))
    {
        info!("Folgekamera aus");
        follow.agent = None;
    }
    let points = named_points();
    for (mut cam, mut tf) in &mut cams {
        if let Some((name, p)) = POINT_KEYS
            .iter()
            .zip(&points)
            .find(|(key, _)| keys.just_pressed(**key))
            .map(|(_, point)| point)
        {
            info!("Kamerapunkt {name}");
            *cam = FlyCam {
                speed: cam.speed,
                ..FlyCam::new(p)
            };
            *tf = p.transform();
            continue;
        }
        let mut turn = arrow_turn(&keys, &window, time.delta_secs());
        if buttons.pressed(MouseButton::Right) {
            turn -= motion.delta * MOUSE_DEG_PER_PX;
        }
        if turn != Vec2::ZERO {
            cam.yaw_deg = (cam.yaw_deg + turn.x).rem_euclid(360.0);
            cam.pitch_deg = (cam.pitch_deg + turn.y).clamp(-89.0, 89.0);
        }
        if scroll.delta.y != 0.0 {
            cam.speed = (cam.speed * WHEEL_FACTOR.powf(scroll.delta.y.signum()))
                .clamp(SPEED_RANGE.0, SPEED_RANGE.1);
        }
        let point = CamPoint {
            pos: tf.translation,
            yaw_deg: cam.yaw_deg,
            pitch_deg: cam.pitch_deg,
        };
        tf.rotation = point.rotation();
        let axes = [
            axis(&keys, KeyCode::KeyW, KeyCode::KeyS),
            axis(&keys, KeyCode::KeyD, KeyCode::KeyA),
            axis(&keys, KeyCode::KeyE, KeyCode::KeyQ),
        ];
        let fast = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
            FAST
        } else {
            1.0
        };
        let way = cam.speed * fast * time.delta_secs();
        let step = fly_step(cam.yaw_deg, tf.translation.y, axes, way);
        tf.translation += step;
    }
}

/// Name oder `x,y,z,yaw,pitch` (Meter, Grad).
pub fn parse_cam(text: &str) -> Result<CamPoint, String> {
    if let Some((_, p)) = named_points().into_iter().find(|(n, _)| *n == text) {
        return Ok(p);
    }
    let v: Vec<f32> = text
        .split(',')
        .map(|x| x.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| unknown_cam(text))?;
    match v[..] {
        [x, y, z, yaw_deg, pitch_deg] => Ok(CamPoint {
            pos: Vec3::new(x, y, z),
            yaw_deg,
            pitch_deg,
        }),
        _ => Err(unknown_cam(text)),
    }
}

fn unknown_cam(text: &str) -> String {
    let names: Vec<_> = named_points().into_iter().map(|(n, _)| n).collect();
    format!(
        "--cam `{text}`: unbekannt; erlaubt sind {} oder x,y,z,yaw,pitch",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use city_core::PlaceId;
    use city_scene::{AgentVisual, Posture, VisualState, role_color};
    use std::time::Duration;

    #[test]
    fn yaw_zero_looks_north() {
        let p = CamPoint {
            pos: Vec3::ZERO,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
        };
        assert!((p.transform().forward().as_vec3() - Vec3::NEG_Z).length() < 1e-5);
        // 90° gegen den Uhrzeigersinn von oben: Blick nach Westen (−X).
        let west = CamPoint { yaw_deg: 90.0, ..p };
        assert!((west.transform().forward().as_vec3() - Vec3::NEG_X).length() < 1e-5);
    }

    #[test]
    fn looking_hits_target() {
        let eye = Vec3::new(10.0, 20.0, 30.0);
        let target = Vec3::new(-5.0, 0.0, 2.0);
        let p = CamPoint::looking(eye, target);
        let dir = p.transform().forward().as_vec3();
        assert!((dir - (target - eye).normalize()).length() < 1e-4);
    }

    /// Vom Blick zählt nur die Himmelsrichtung, auch beim Blick fast senkrecht
    /// nach unten; W A S D ändern die Höhe nie, Q und E nur sie.
    #[test]
    fn wasd_bleibt_waagerecht() {
        for yaw_deg in [0.0, 37.0, 90.0, 200.0, 359.0] {
            let level = CamPoint {
                pos: Vec3::ZERO,
                yaw_deg,
                pitch_deg: 0.0,
            }
            .transform();
            let (north, east) = (level.forward().as_vec3(), level.right().as_vec3());
            for (axes, want) in [
                ([1.0, 0.0, 0.0], north),
                ([-1.0, 0.0, 0.0], -north),
                ([0.0, 1.0, 0.0], east),
                ([0.0, -1.0, 0.0], -east),
                ([1.0, 1.0, 0.0], (north + east).normalize()),
                ([0.0, 0.0, 1.0], Vec3::Y),
                ([0.0, 0.0, -1.0], Vec3::NEG_Y),
            ] {
                let step = fly_step(yaw_deg, 5.0, axes, 2.0);
                assert!((step - want * 2.0).length() < 1e-5, "{yaw_deg}°, {axes:?}");
                assert_eq!(step.y, 2.0 * axes[2]);
            }
        }
        assert_eq!(fly_step(30.0, 5.0, [0.0; 3], 2.0), Vec3::ZERO);
    }

    /// Aus der Höhe geht es schneller über das Viertel, höchstens viermal; auf
    /// und ab bleibt gleich schnell.
    #[test]
    fn hoehe_macht_nur_wasd_schneller() {
        for (height, want) in [
            (-3.0, 1.0),
            (1.7, 1.0),
            (12.0, 1.0),
            (24.0, 2.0),
            (64.0, 4.0),
        ] {
            assert_eq!(height_factor(height), want, "{height} m");
            let ahead = fly_step(0.0, height, [1.0, 0.0, 0.0], 0.5);
            assert_eq!(ahead, Vec3::NEG_Z * 0.5 * want);
            let up = fly_step(0.0, height, [0.0, 0.0, 1.0], 0.5);
            assert_eq!(up, Vec3::Y * 0.5);
        }
    }

    /// Flug- und Folgekamera mit Tasten, ohne Fenster, 60 Bilder je Sekunde.
    fn key_app(cam: &CamPoint, follow: Follow) -> App {
        key_app_at(60.0, cam, follow)
    }

    fn key_app_at(hz: f64, cam: &CamPoint, follow: Follow) -> App {
        let frame = Duration::from_secs_f64(1.0 / hz);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<CurrentScene>()
            .insert_resource(ViewCut {
                floor: None,
                covers: false,
                levels: vec![0],
            })
            .insert_resource(follow)
            .add_systems(Update, (super::fly, super::follow).chain());
        app.world_mut().spawn((cam.transform(), FlyCam::new(cam)));
        // Der erste Frame hat noch keine Dauer.
        app.update();
        app
    }

    fn cam_pos(app: &mut App) -> Vec3 {
        let mut cams = app.world_mut().query_filtered::<&Transform, With<FlyCam>>();
        cams.single(app.world()).unwrap().translation
    }

    /// Weg der Kamera in einer Sekunde mit gehaltenen Tasten.
    fn held(cam: &CamPoint, codes: &[KeyCode]) -> Vec3 {
        let mut app = key_app(cam, Follow::default());
        for &code in codes {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(code);
        }
        for _ in 0..60 {
            app.update();
        }
        cam_pos(&mut app) - cam.pos
    }

    /// Über Tasten: Bei steilem Blick bleibt W auf seiner Höhe und zeigt nach
    /// `yaw`, E und Q gehen nur senkrecht.
    #[test]
    fn tasten_bei_steilem_blick() {
        for pitch_deg in [0.0, -55.0, -89.0, 89.0] {
            let cam = CamPoint {
                pos: Vec3::new(30.0, 24.0, 5.0),
                yaw_deg: 90.0,
                pitch_deg,
            };
            // 90° ist Westen; 24 m hoch, also doppelt so schnell wie 8 m/s.
            let near = |way: Vec3, want: Vec3| (way - want).length() < 0.01;
            let way = held(&cam, &[KeyCode::KeyW]);
            assert!(near(way, Vec3::NEG_X * 16.0) && way.y == 0.0, "{way}");
            let way = held(&cam, &[KeyCode::KeyD, KeyCode::ShiftLeft]);
            assert!(near(way, Vec3::NEG_Z * 64.0) && way.y == 0.0, "{way}");
            for (code, want) in [(KeyCode::KeyE, 8.0), (KeyCode::KeyQ, -8.0)] {
                let way = held(&cam, &[code]);
                assert!(near(way, Vec3::Y * want), "{way}");
                assert_eq!((way.x, way.z), (0.0, 0.0));
            }
        }
    }

    /// Pfeiltasten drehen im Flug gleichmäßig nach Echtzeit, bei jeder Bildrate
    /// und mit Umschalt gleich schnell, die Neigung endet bei ±89°. Ohne Fokus
    /// drehen sie nicht.
    #[test]
    fn pfeile_drehen_im_flug() {
        let cam = CamPoint {
            pos: Vec3::new(30.0, 5.0, 5.0),
            yaw_deg: 10.0,
            pitch_deg: -20.0,
        };
        let turned = |hz: f64, codes: &[KeyCode], focused: Option<bool>| {
            let mut app = key_app_at(hz, &cam, Follow::default());
            if let Some(focused) = focused {
                let window = Window {
                    focused,
                    ..default()
                };
                app.world_mut().spawn((window, PrimaryWindow));
            }
            for &code in codes {
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(code);
            }
            for _ in 0..(hz / 2.0) as u32 {
                app.update();
            }
            let mut cams = app.world_mut().query::<(&Transform, &FlyCam)>();
            let (tf, cam) = cams.single(app.world()).unwrap();
            (cam.yaw_deg, cam.pitch_deg, tf.translation)
        };
        use KeyCode::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, KeyW, ShiftLeft};
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        for hz in [30.0, 144.0] {
            for focused in [None, Some(true)] {
                let (yaw, pitch, pos) = turned(hz, &[ArrowLeft, ArrowUp], focused);
                assert!(near(yaw, 55.0) && near(pitch, 10.0), "{yaw}, {pitch}");
                assert_eq!(pos, cam.pos);
                let (yaw, pitch, _) = turned(hz, &[ArrowRight, ShiftLeft], focused);
                assert!(near(yaw, 325.0) && pitch == -20.0, "{yaw}, {pitch}");
            }
            let (yaw, pitch, _) = turned(hz, &[ArrowLeft, ArrowUp], Some(false));
            assert_eq!((yaw, pitch), (10.0, -20.0), "ohne Fokus");
            // Im Flug beschreibt der Weg einen Bogen nach links.
            let (yaw, _, pos) = turned(hz, &[KeyW, ArrowLeft], None);
            let way = pos - cam.pos;
            assert!(near(yaw, 55.0) && way.y == 0.0, "{yaw}, {way}");
            let bow = Vec3::NEG_Z.angle_between(way).to_degrees();
            assert!((bow - 32.5).abs() < 2.0 && way.x < 0.0, "{bow}°");
        }
        let mut app = key_app(&cam, Follow::default());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(ArrowDown);
        for _ in 0..120 {
            app.update();
        }
        let mut cams = app.world_mut().query::<&FlyCam>();
        assert_eq!(cams.single(app.world()).unwrap().pitch_deg, -89.0);
    }

    /// W beendet die Folgekamera; sie fliegt von dort los, wo sie stand. Die
    /// Pfeile beenden sie nicht, wie die rechte Maustaste.
    #[test]
    fn folgekamera_endet_ohne_sprung() {
        let start = named_points()[0].1;
        let follow = Follow {
            agent: Some(AgentId(7)),
            offset: FOLLOW_OFFSET,
            auto_floor: false,
        };
        let mut app = key_app(&start, follow);
        let visual = AgentVisual {
            agent: AgentId(7),
            position: city_core::Vec3::new(4.0, 6.0, -2.0),
            yaw: 0.0,
            posture: Posture::Standing,
            floor: 2,
            building: None,
            place: PlaceId(1),
            bound_for: None,
            color: role_color(None),
            label: String::new(),
            state: VisualState::Idle,
            asleep: false,
            gender: None,
            action: None,
            walked: None,
            slot_step: None,
            luggage: false,
        };
        let mut scene = app.world_mut().resource_mut::<CurrentScene>();
        scene.0.agents.push(visual);
        app.update();
        let followed = Vec3::new(4.0, 6.0, -2.0) + FOLLOW_OFFSET;
        assert_eq!(cam_pos(&mut app), followed);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ArrowLeft);
        app.update();
        assert_eq!(app.world().resource::<Follow>().agent, Some(AgentId(7)));
        let mut cams = app.world_mut().query::<&FlyCam>();
        assert_eq!(cams.single(app.world()).unwrap().yaw_deg, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ArrowLeft);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.update();
        assert_eq!(app.world().resource::<Follow>().agent, None);
        let step = cam_pos(&mut app) - followed;
        let way = 8.0 * height_factor(followed.y) / 60.0;
        assert!((step - Vec3::NEG_Z * way).length() < 1e-4, "{step}");
    }

    #[test]
    fn named_points_are_unique_and_keyed() {
        let points = named_points();
        assert_eq!(points.len(), POINT_KEYS.len());
        let mut names: Vec<_> = points.iter().map(|(n, _)| *n).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), points.len());
        let order: Vec<_> = points.iter().map(|(n, _)| *n).collect();
        assert_eq!(order[..4], ["uebersicht", "haus_a", "strasse", "baeckerei"]);
    }

    #[test]
    fn parse_follow_specs() {
        assert_eq!(
            parse_cam_spec("folge:Peter").unwrap(),
            CamSpec::Follow {
                name: "Peter".into(),
                offset: FOLLOW_OFFSET
            }
        );
        assert_eq!(
            parse_cam_spec("folge:17@0,5,-3").unwrap(),
            CamSpec::Follow {
                name: "17".into(),
                offset: Vec3::new(0.0, 5.0, -3.0)
            }
        );
        assert_eq!(
            parse_cam_spec("haus_a").unwrap(),
            CamSpec::Point(parse_cam("haus_a").unwrap())
        );
        assert_eq!(
            parse_cam_spec("fp:11,3,-8,-90,5").unwrap(),
            CamSpec::FirstPerson(parse_cam("11,4.65,-8,-90,5").unwrap())
        );
        assert!(parse_cam_spec("fp:1,2").is_err());
        assert!(parse_cam_spec("folge:").is_err());
        assert!(parse_cam_spec("folge:Peter@1,2").is_err());
    }

    #[test]
    fn follow_camera_looks_at_the_agent() {
        let foot = Vec3::new(4.0, 6.0, -2.0);
        let p = follow_point(foot, FOLLOW_OFFSET);
        assert_eq!(p.pos, foot + FOLLOW_OFFSET);
        let dir = p.transform().forward().as_vec3();
        let want = (foot + Vec3::Y - p.pos).normalize();
        assert!((dir - want).length() < 1e-4);
        assert!(p.pitch_deg < -45.0, "{}", p.pitch_deg);
    }

    #[test]
    fn parse_names_and_numbers() {
        for (name, p) in named_points() {
            assert_eq!(parse_cam(name).unwrap(), p);
        }
        let p = parse_cam("1,2,3,45,-10").unwrap();
        assert_eq!(p.pos, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!((p.yaw_deg, p.pitch_deg), (45.0, -10.0));
        assert!(parse_cam("nirgendwo").is_err());
        assert!(parse_cam("1,2,3").is_err());
    }
}
