//! Beobachterkamera: kleine Flugkamera und benannte Kamerapunkte.
//!
//! Tasten (Entwurf §1.6, Entscheidung E7: eigene Kamera statt Bevys
//! `FreeCamera`, kein neues Feature):
//!
//! - rechte Maustaste halten und Maus bewegen: umsehen;
//! - W A S D: fliegen in Blickrichtung, Q/E: ab und auf, Umschalt: 4× so
//!   schnell, Mausrad: Grundtempo;
//! - F1–F6: Kamerapunkte aus [`named_points`], auch `--cam NAME`. Die
//!   Ziffern bleiben frei; sie schalten ab PR B (3.3) den Zeitfaktor
//!   (Entwurf §2.3).
//!
//! Winkel wie `PlayerPose` (Notiz 0033, §1.2 des Entwurfs): `yaw` 0° = Blick
//! entlang −Z (Norden), positiv gegen den Uhrzeigersinn von oben; `pitch`
//! positiv nach oben.

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
};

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
const MOUSE_DEG_PER_PX: f32 = 0.15;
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
    mut cams: Query<(&mut FlyCam, &mut Transform)>,
) {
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
