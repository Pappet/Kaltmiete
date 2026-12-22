//! Fokus der LOD-Zuweisung aus der Ansicht (Issue #120): In seiner Nähe gehen
//! die Bewohner echte Wege.
//!
//! In First-Person liegt der Fokus am Auge. Der Beobachter setzt ihn dort, wo
//! er hinsieht ([`observer_point`]), denn von oben träfe der Punkt unter der
//! Kamera meist kein Haus. Das System hier setzt nur den Wunsch
//! [`Clockwork::focus`]; gesendet wird im Takt (`bridge`), und dort nur, wenn
//! der Punkt eine Zelle von [`CELL_METERS`] oder das Gebäude wechselt.
//!
//! Beim Beobachter stammen Kamera und Verfolgter aus dem letzten Frame, denn
//! beide bewegen sich erst nach dem Takt.

use bevy::prelude::*;
use city_core::Intent;
use city_core::geom::world_to_mm;
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_scene::SceneLayout;

use crate::bridge::{BridgeSet, Clockwork, Content, CurrentScene};
use crate::camera::{FlyCam, Follow};
use crate::graybox::ViewCut;
use crate::player::ViewMode;

/// Kantenlänge der Zellen im Grundriss (Meter).
pub const CELL_METERS: f32 = 16.0;
/// So nah über dem gezeigten Boden geht der Beobachter wie ein Spieler umher:
/// Es gilt die Kamera selbst (Meter).
const NEAR_FLOOR: f32 = 2.5;
/// So weit vor der Kamera zählt ein Blick auf den Boden noch, im Grundriss
/// (Meter). Die Übersicht trifft ihn in 60,4 m.
const MAX_VIEW: f32 = 80.0;

/// Ein Punkt, um den LOD 0 gelten soll.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusWish {
    /// Gerundet wie in `Intent::quantized`.
    pub position: city_core::Vec3,
    /// Zelle im Grundriss.
    cell: (i32, i32),
    /// Gebäude; `None` draußen.
    building: Option<String>,
}

impl FocusWish {
    /// `None`, wenn die Simulation den Punkt ablehnen würde: nicht endlich oder
    /// zu weit weg.
    pub fn at(point: Vec3, layout: &SceneLayout) -> Option<Self> {
        let position = city_core::Vec3::new(point.x, point.y, point.z);
        let Ok(Intent::SetFocus { position }) = Intent::SetFocus { position }.quantized() else {
            return None;
        };
        let cell = |v: f32| (v / CELL_METERS).floor() as i32;
        Some(Self {
            position,
            cell: (cell(position.x), cell(position.z)),
            building: layout.building_at(world_to_mm(position)).map(str::to_owned),
        })
    }

    /// Gleiche Zelle und gleiches Gebäude: Die Simulation braucht keinen neuen
    /// Fokus.
    pub fn same_spot(&self, other: &Self) -> bool {
        (self.cell, &self.building) == (other.cell, &other.building)
    }
}

/// Worauf der Beobachter sieht: der verfolgte Bewohner (Fußpunkt), sonst dicht
/// über dem gezeigten Boden die Kamera, sonst der Punkt, an dem der Blick diesen
/// Boden trifft. Trifft er ihn nicht oder zu weit weg, gilt der Boden unter der
/// Kamera. `floor` ist der Stockwerk-Schnitt; ohne ihn zählt das Erdgeschoss.
pub fn observer_point(cam: &Transform, floor: Option<i8>, followed: Option<Vec3>) -> Vec3 {
    if let Some(foot) = followed {
        return foot;
    }
    let ground = mm_to_meters(floor_elevation_mm(floor.unwrap_or(0)));
    let eye = cam.translation;
    let height = eye.y - ground;
    if height <= NEAR_FLOOR {
        return eye;
    }
    let forward = cam.forward().as_vec3();
    let way = forward.xz() * (height / -forward.y);
    if forward.y < 0.0 && way.length() <= MAX_VIEW {
        Vec3::new(eye.x + way.x, ground, eye.z + way.y)
    } else {
        eye.with_y(ground)
    }
}

/// Fußpunkt des verfolgten Bewohners; `None`, solange er unsichtbar ist (Tram,
/// Außenwelt). Dann steht auch die Folgekamera.
pub fn followed_foot(scene: &city_scene::Scene, follow: &Follow) -> Option<Vec3> {
    let agent = follow.agent?;
    let v = scene.agents.iter().find(|v| v.agent == agent)?;
    Some(Vec3::new(v.position.x, v.position.y, v.position.z))
}

/// Hält [`Clockwork::focus`] auf dem Stand der Ansicht.
pub struct FocusPlugin;

impl Plugin for FocusPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, set_focus.in_set(BridgeSet::Input));
    }
}

fn set_focus(
    mode: Res<ViewMode>,
    scene: Res<CurrentScene>,
    follow: Res<Follow>,
    cut: Res<ViewCut>,
    content: Res<Content>,
    cam: Single<&Transform, With<FlyCam>>,
    mut clock: ResMut<Clockwork>,
) {
    // In Aufnahmen setzt der Ablauf die Bewohner in LOD 0.
    if clock.held {
        return;
    }
    let point = match *mode {
        // `player::camera` hat die Kamera schon auf das Auge dieses Frames
        // gesetzt.
        ViewMode::FirstPerson => cam.translation,
        ViewMode::Observer => observer_point(&cam, cut.floor, followed_foot(&scene.0, &follow)),
    };
    clock.focus = FocusWish::at(point, &content.layout);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CamPoint, named_points};
    use crate::walk_tests::registry;

    /// Die benannten Kamerapunkte über einem Haus treffen dieses Haus, obwohl die
    /// Kamera draußen steht.
    #[test]
    fn blickpunkt_der_kameras() {
        let layout = SceneLayout::from_registry(&registry(), "mini").unwrap();
        let building = |p: Vec3| FocusWish::at(p, &layout).unwrap().building;
        for (name, cam) in named_points() {
            let point = observer_point(&cam.transform(), None, None);
            println!("{name}: {point}, {:?}", building(point));
            let want = match name {
                "haus_a" | "treppenhaus" => Some("house_a"),
                "baeckerei" => Some("bakery_house"),
                _ => None,
            };
            assert_eq!(building(point).as_deref(), want, "{name}");
            // Nur auf der Straße steht die Kamera selbst nah genug am Boden.
            assert_eq!(point.xz() == cam.pos.xz(), name == "strasse", "{name}");
        }

        // Der Schnitt bestimmt den Boden.
        let above = named_points()[1].1.transform();
        for floor in [-1, 1, 2] {
            let point = observer_point(&above, Some(floor), None);
            assert_eq!(point.y, f32::from(floor) * 3.0);
            assert_eq!(building(point).as_deref(), Some("house_a"), "{floor}");
        }

        // Zum Himmel, waagerecht oder zu flach: unter der Kamera.
        let pos = Vec3::new(10.0, 24.0, -6.0);
        for pitch_deg in [40.0, 0.0, -16.0] {
            let cam = CamPoint {
                pos,
                yaw_deg: 30.0,
                pitch_deg,
            };
            let point = observer_point(&cam.transform(), None, None);
            assert_eq!(point, pos.with_y(0.0), "{pitch_deg}");
        }

        let foot = Vec3::new(3.0, 6.0, -4.0);
        for (_, cam) in named_points() {
            assert_eq!(observer_point(&cam.transform(), Some(0), Some(foot)), foot);
        }
    }

    #[test]
    fn unbrauchbare_punkte_sind_kein_wunsch() {
        let layout = SceneLayout::from_registry(&registry(), "mini").unwrap();
        for bad in [f32::NAN, f32::INFINITY, 9_000.0] {
            assert_eq!(FocusWish::at(Vec3::new(0.0, bad, 0.0), &layout), None);
        }
    }
}
