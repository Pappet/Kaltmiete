//! Beobachterkamera: kleine Flugkamera und benannte Kamerapunkte. In
//! First-Person steuert `player` dieselbe Kamera, die Systeme hier ruhen dann.
//!
//! Tasten (Entwurf §1.6, Entscheidung E7: eigene Kamera statt Bevys
//! `FreeCamera`, kein neues Feature):
//!
//! - rechte Maustaste halten und Maus bewegen: umsehen;
//! - W A S D: fliegen in Blickrichtung, Q/E: ab und auf, Umschalt: 4× so
//!   schnell, Mausrad: Grundtempo;
//! - F1–F6: Kamerapunkte aus [`named_points`], auch `--cam NAME`. Die
//!   Ziffern 1–5 schalten den Zeitfaktor (`bridge::clock_keys`, Entwurf
//!   §2.3).
//!
//! - `--cam folge:VORNAME[@dx,dy,dz]`: Die Kamera folgt einem Bewohner
//!   ([`Follow`]), schräg von oben; jede Flug- oder Punkt-Taste beendet das.
//!
//! Winkel wie `PlayerPose` (Notiz 0033, §1.2 des Entwurfs): `yaw` 0° = Blick
//! entlang −Z (Norden), positiv gegen den Uhrzeigersinn von oben; `pitch`
//! positiv nach oben.

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
};
use city_core::AgentId;
use city_sim::{Identity, SimWorld, scheduler::AgentIndex};

use crate::bridge::CurrentScene;
use crate::graybox::ViewCut;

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

/// Bewohner nach Nummer der `AgentId`, `Vorname_Nachname` oder Vorname
/// (der erste nach `AgentId`; Vornamen sind nicht eindeutig, in `mini` mit
/// Seed 1 gibt es zwei „Peter“).
pub fn find_agent(sim: &SimWorld, name: &str) -> Option<AgentId> {
    let index = &sim.world().resource::<AgentIndex>().0;
    if let Ok(n) = name.parse::<u32>() {
        return index.contains_key(&AgentId(n)).then_some(AgentId(n));
    }
    let matches = |i: &Identity| match name.split_once('_') {
        Some((first, last)) => i.first_name == first && i.last_name == last,
        None => i.first_name == name,
    };
    index
        .iter()
        .find(|&(_, &e)| sim.world().get::<Identity>(e).is_some_and(matches))
        .map(|(&id, _)| id)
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
/// Tempo-Schritt je Raste des Mausrads.
const WHEEL_FACTOR: f32 = 1.2;
const SPEED_RANGE: (f32, f32) = (1.0, 120.0);
const FAST: f32 = 4.0;

const POINT_KEYS: [KeyCode; 6] = [
    KeyCode::F1,
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
];

/// Steuert die Flugkamera; ohne Fenster (Aufnahme) kommt keine Eingabe an.
pub fn fly(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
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
        if buttons.pressed(MouseButton::Right) && motion.delta != Vec2::ZERO {
            cam.yaw_deg = (cam.yaw_deg - motion.delta.x * MOUSE_DEG_PER_PX).rem_euclid(360.0);
            cam.pitch_deg = (cam.pitch_deg - motion.delta.y * MOUSE_DEG_PER_PX).clamp(-89.0, 89.0);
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
        let forward = tf.forward().as_vec3();
        let right = tf.right().as_vec3();
        let mut dir = Vec3::ZERO;
        for (key, d) in [
            (KeyCode::KeyW, forward),
            (KeyCode::KeyS, -forward),
            (KeyCode::KeyD, right),
            (KeyCode::KeyA, -right),
            (KeyCode::KeyE, Vec3::Y),
            (KeyCode::KeyQ, Vec3::NEG_Y),
        ] {
            if keys.pressed(key) {
                dir += d;
            }
        }
        if dir != Vec3::ZERO {
            let fast = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
                FAST
            } else {
                1.0
            };
            tf.translation += dir.normalize() * cam.speed * fast * time.delta_secs();
        }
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
