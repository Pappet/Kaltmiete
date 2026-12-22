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
/// So nah über dem Boden draußen geht der Beobachter wie ein Spieler umher: Es
/// gilt die Kamera selbst (Meter).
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

/// Worauf der Beobachter sieht. Es gilt das Erste, das zutrifft:
///
/// 1. der verfolgte Bewohner (Fußpunkt);
/// 2. die Kamera, wenn sie in einem gezeigten Stockwerk eines Hauses steht oder
///    dicht über dem Boden draußen;
/// 3. vom höchsten gezeigten Stockwerk abwärts der erste Boden, den der Blick in
///    einem Haus trifft. Die Häuser sind verschieden hoch, und ohne Schnitt sieht
///    man auf das oberste Stockwerk;
/// 4. der Boden draußen, wo der Blick ihn trifft, sonst unter der Kamera.
///
/// `floor` ist der Stockwerk-Schnitt. Der Boden draußen ist der des
/// Erdgeschosses, beim Schnitt auf den Keller der des Kellers.
pub fn observer_point(
    cam: &Transform,
    floor: Option<i8>,
    followed: Option<Vec3>,
    layout: &SceneLayout,
) -> Vec3 {
    if let Some(foot) = followed {
        return foot;
    }
    let in_house = |p: Vec3| {
        let mm = world_to_mm(city_core::Vec3::new(p.x, p.y, p.z));
        layout.building_at(mm).is_some()
    };
    let level = |floor: i8| mm_to_meters(floor_elevation_mm(floor));
    let floors = layout.places().filter(|p| p.building.is_some());
    let highest = floors.map(|p| p.floor).max().unwrap_or(0);
    let top = floor.map_or(highest, |floor| floor.min(highest));
    let lowest = top.min(0);

    let eye = cam.translation;
    let shown = eye.y < level(top + 1);
    if (shown && in_house(eye)) || eye.y - level(lowest) <= NEAR_FLOOR {
        return eye;
    }
    let forward = cam.forward().as_vec3();
    let hit = |floor: i8| {
        let height = eye.y - level(floor);
        let way = forward.xz() * (height / -forward.y);
        let seen = height > 0.0 && forward.y < 0.0 && way.length() <= MAX_VIEW;
        seen.then(|| Vec3::new(eye.x + way.x, level(floor), eye.z + way.y))
    };
    let mut hits = (lowest..=top).rev().filter_map(hit);
    hits.find(|&p| in_house(p))
        .or_else(|| hit(lowest))
        .unwrap_or(eye.with_y(level(lowest)))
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
        ViewMode::Observer => {
            let followed = followed_foot(&scene.0, &follow);
            observer_point(&cam, cut.floor, followed, &content.layout)
        }
    };
    clock.focus = FocusWish::at(point, &content.layout);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CamPoint, named_points};
    use crate::walk_tests::registry;

    fn mini() -> SceneLayout {
        SceneLayout::from_registry(&registry(), "mini").unwrap()
    }

    fn building(p: Vec3, layout: &SceneLayout) -> Option<String> {
        FocusWish::at(p, layout).unwrap().building
    }

    fn cam(pos: Vec3, yaw_deg: f32, pitch_deg: f32) -> Transform {
        let point = CamPoint {
            pos,
            yaw_deg,
            pitch_deg,
        };
        point.transform()
    }

    /// Die benannten Kamerapunkte über einem Haus treffen dieses Haus, obwohl die
    /// Kamera draußen steht, bei jedem Schnitt. Die Bäckerei hat nur ein
    /// Erdgeschoss, sie liegt also tiefer als der Schnitt.
    #[test]
    fn blickpunkt_der_kameras() {
        let layout = mini();
        for (name, cam) in named_points() {
            for floor in [None, Some(0), Some(1), Some(2)] {
                let point = observer_point(&cam.transform(), floor, None, &layout);
                let want = match name {
                    "haus_a" | "treppenhaus" => Some("house_a"),
                    "baeckerei" => Some("bakery_house"),
                    _ => None,
                };
                let what = format!("{name}, Schnitt {floor:?}: {point}");
                assert_eq!(building(point, &layout).as_deref(), want, "{what}");
                // Nur auf der Straße steht die Kamera selbst nah genug am Boden.
                assert_eq!(point.xz() == cam.pos.xz(), name == "strasse", "{what}");
                let y = match (name, floor) {
                    ("strasse", _) => cam.pos.y,
                    ("haus_a" | "treppenhaus", floor) => 3.0 * f32::from(floor.unwrap_or(2)),
                    _ => 0.0,
                };
                assert_eq!(point.y, y, "{what}");
            }
        }
        let above = named_points()[1].1.transform();
        let point = observer_point(&above, Some(-1), None, &layout);
        assert_eq!(point.y, -3.0);
        assert_eq!(building(point, &layout).as_deref(), Some("house_a"));

        // Zum Himmel, waagerecht oder zu flach: unter der Kamera.
        let pos = Vec3::new(10.0, 24.0, -6.0);
        for pitch in [40.0, 0.0, -16.0] {
            let point = observer_point(&cam(pos, 30.0, pitch), None, None, &layout);
            assert_eq!(point, pos.with_y(0.0), "{pitch}");
        }

        let foot = Vec3::new(3.0, 6.0, -4.0);
        for (_, cam) in named_points() {
            let point = observer_point(&cam.transform(), Some(0), Some(foot), &layout);
            assert_eq!(point, foot);
        }
    }

    /// Ohne Schnitt sieht man von außen auf das oberste Stockwerk: Es gilt das
    /// Haus, dessen Boden man dort ansieht. Auch über dem Teil von Haus B, unter
    /// dem im Erdgeschoss kein Ort liegt. Punkte hinter einem anderen Haus zählen
    /// nicht mit.
    #[test]
    fn oberstes_stockwerk_von_aussen() {
        let layout = mini();
        let (mut seen, mut nothing_below) = (0, 0);
        for (x, z) in (0..70).flat_map(|x| (-26..15).map(move |z| (x, z))) {
            let ground = Vec3::new(x as f32 + 0.5, 0.0, -(z as f32) - 0.5);
            let up = |floor: i8| ground.with_y(3.0 * f32::from(floor));
            let mut floors = (0..=3)
                .rev()
                .map(|floor| (up(floor), building(up(floor), &layout)));
            let Some((target, Some(want))) = floors.find(|(_, b)| b.is_some()) else {
                continue;
            };
            nothing_below += u32::from(building(ground, &layout).is_none());
            for (yaw, pitch) in [0.0, 90.0, 180.0, 270.0]
                .into_iter()
                .flat_map(|yaw| [-30.0, -45.0, -75.0].map(|pitch| (yaw, pitch)))
            {
                let mut cam = cam(target, yaw, pitch);
                let forward = cam.forward();
                let mut way = (0..250).map(|i| target - forward * (0.1 * i as f32));
                if way.any(|p| building(p, &layout).is_some_and(|b| b != want)) {
                    continue;
                }
                cam.translation -= forward * 25.0;
                let point = observer_point(&cam, None, None, &layout);
                let what = format!("{target}, {yaw}°, {pitch}°: {point}");
                assert_eq!(building(point, &layout).as_ref(), Some(&want), "{what}");
                seen += 1;
            }
        }
        println!("{seen} Blicke, {nothing_below} Punkte ohne Ort im Erdgeschoss");
        assert!(
            seen > 5_000 && nothing_below > 50,
            "{seen}, {nothing_below}"
        );
    }

    /// Im Haus gilt die Kamera, auf jedem Stockwerk und auch bei Blick aus dem
    /// Fenster. Über dem Schnitt schwebt sie dagegen, dann zählt der Blick.
    /// Draußen gilt sie nur dicht über dem gezeigten Boden.
    #[test]
    fn kamera_im_haus_und_draussen() {
        let layout = mini();
        for storey in 0_i8..=2 {
            let pos = Vec3::new(4.0, f32::from(storey) * 3.0 + 1.65, -6.0);
            for (yaw, pitch) in [(0.0, -10.0), (180.0, -30.0), (180.0, 5.0)] {
                for floor in [None, Some(storey), Some(2)] {
                    let point = observer_point(&cam(pos, yaw, pitch), floor, None, &layout);
                    assert_eq!(point, pos, "{storey}, {floor:?}, {pitch}");
                    assert_eq!(building(point, &layout).as_deref(), Some("house_a"));
                }
            }
        }

        // Im 1. OG von Haus A mit Blick zur Bäckerei.
        let to_bakery = CamPoint::looking(Vec3::new(7.0, 4.65, -1.0), Vec3::new(7.0, 0.0, 16.0));
        for (floor, want) in [(None, "house_a"), (Some(0), "bakery_house")] {
            let point = observer_point(&to_bakery.transform(), floor, None, &layout);
            assert_eq!(building(point, &layout).as_deref(), Some(want), "{floor:?}");
        }

        // Vor Haus A mit Blick auf den Hauseingang: Vom Keller aus steht sie hoch.
        let street = CamPoint::looking(Vec3::new(4.0, 1.65, 1.0), Vec3::new(4.0, -3.0, -6.0));
        let point = |floor| observer_point(&street.transform(), floor, None, &layout);
        assert_eq!(point(None), street.pos);
        assert_eq!(point(Some(2)), street.pos);
        assert!(point(Some(-1)).distance(Vec3::new(4.0, -3.0, -6.0)) < 0.01);
    }

    #[test]
    fn unbrauchbare_punkte_sind_kein_wunsch() {
        let layout = mini();
        for bad in [f32::NAN, f32::INFINITY, 9_000.0] {
            assert_eq!(FocusWish::at(Vec3::new(0.0, bad, 0.0), &layout), None);
        }
    }
}
