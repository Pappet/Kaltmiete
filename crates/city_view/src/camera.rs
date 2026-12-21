//! Beobachterkamera: benannte Kamerapunkte (`--cam`).
//!
//! Winkel wie `PlayerPose` (Notiz 0033, §1.2 des Entwurfs): `yaw` 0° = Blick
//! entlang −Z (Norden), positiv gegen den Uhrzeigersinn von oben; `pitch`
//! positiv nach oben.

use bevy::prelude::*;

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

/// Benannte Kamerapunkte in fester Reihenfolge. Koordinaten nach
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
    ]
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
