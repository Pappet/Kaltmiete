//! Der feste Gang der Szene „Spiel: Gang“ (Issue #370): von der Wohnung durchs Treppenhaus und
//! über die Straße in die Bäckerei und zurück, bis die Messung endet.
//!
//! Eingaben sind beim Messen stumm, deshalb steht der Weg hier. Der Spieler wird auf ihm
//! entlanggeführt und kann nirgends hängen bleiben; dass er dort auch selbst gehen könnte,
//! prüft `walk_tests`. Türen öffnet und schließt er mit demselben Intent wie mit `E`, die
//! Ladentür geht von selbst auf.

use bevy::ecs::resource::Resource;
use bevy::math::{Vec2, Vec3};
use city_core::Intent;

/// Wegpunkte im Grundriss (x, z), alle auf Straßenhöhe.
pub const WAY: [Vec2; 13] = [
    Vec2::new(16.0, -8.5),
    Vec2::new(12.0, -8.5),
    Vec2::new(11.45, -8.15),
    Vec2::new(9.25, -8.05),
    Vec2::new(9.15, -4.05),
    Vec2::new(10.0, 0.0),
    Vec2::new(10.35, 0.55),
    Vec2::new(11.0, 3.0),
    Vec2::new(11.0, 10.0),
    Vec2::new(9.45, 11.65),
    Vec2::new(4.95, 11.65),
    Vec2::new(4.0, 13.0),
    Vec2::new(5.0, 15.0),
];

/// Türen mit Klinke auf dem Weg: Ort davor, Ort dahinter, Lage.
pub const DOORS: [(&str, &str, Vec2); 2] = [
    ("a_flat_2_room", "a_stairs_0", Vec2::new(12.0, -8.5)),
    ("a_stairs_0", "sidewalk_a", Vec2::new(10.0, 0.0)),
];

/// So nah greift er nach der Klinke, und so weit danach schließt er hinter sich (Meter).
const REACH: f32 = 1.4;
const BEHIND: f32 = 2.0;
/// So weit voraus sieht er (Meter), deshalb geht der Blick weich um die Ecken.
const AHEAD: f32 = 1.0;
/// Schneller dreht er sich nicht (Grad je Sekunde).
const TURN: f32 = 180.0;

/// Wie weit er ist.
#[derive(Resource, Clone, Debug, Default)]
pub struct Stroll {
    walked: f32,
    /// Welche Türen er gerade offen hält.
    open: [bool; DOORS.len()],
}

fn length() -> f32 {
    WAY.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Stelle nach so vielen Metern auf dem Weg.
fn along(meters: f32) -> Vec2 {
    let mut rest = meters;
    for w in WAY.windows(2) {
        let long = w[0].distance(w[1]);
        if rest <= long {
            return w[0].lerp(w[1], rest.max(0.0) / long);
        }
        rest -= long;
    }
    WAY[WAY.len() - 1]
}

/// Hin und zurück: Stelle auf dem Weg und ob es gerade hingeht.
fn leg(walked: f32) -> (f32, bool) {
    let long = length();
    let at = walked.rem_euclid(2.0 * long);
    if at < long {
        (at, true)
    } else {
        (2.0 * long - at, false)
    }
}

impl Stroll {
    /// Geht `meters` weiter und dreht sich höchstens `seconds` lang. Neuer Fuß und Yaw (Grad);
    /// Griffe an Türen kommen zu `acts`.
    pub fn step(
        &mut self,
        meters: f32,
        seconds: f32,
        yaw: f32,
        acts: &mut Vec<Intent>,
    ) -> (Vec3, f32) {
        self.walked += meters;
        let (at, out) = leg(self.walked);
        let foot = along(at);
        for ((here, there, door), open) in DOORS.iter().zip(&mut self.open) {
            let far = foot.distance(*door);
            let wants = if *open { far < BEHIND } else { far < REACH };
            if wants != *open {
                *open = wants;
                // Beim Öffnen steht er davor, beim Schließen dahinter; dann gilt jede Seite.
                let (from, to) = if out { (here, there) } else { (there, here) };
                acts.push(Intent::SetDoor {
                    from: (*from).into(),
                    to: (*to).into(),
                    open: wants,
                });
            }
        }
        let way = along(if out { at + AHEAD } else { at - AHEAD }) - foot;
        let most = TURN * seconds;
        // Am Ende des Wegs gibt es kein Voraus, dann bleibt der Blick.
        let turn = match way.length() > 0.01 {
            true => (-way.x).atan2(-way.y).to_degrees() - yaw,
            false => 0.0,
        };
        let turn = (turn + 180.0).rem_euclid(360.0) - 180.0;
        let yaw = yaw + turn.clamp(-most, most);
        let yaw = (yaw + 180.0).rem_euclid(360.0) - 180.0;
        (Vec3::new(foot.x, 0.0, foot.y), yaw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::PortalKind;

    /// In 60 s bei Gehtempo sieht er jeden Ort mehrmals. Kein Bild springt, und jede Tür
    /// geht abwechselnd auf und zu.
    #[test]
    fn hin_und_zurueck() {
        let (mut stroll, mut acts, mut yaw) = (Stroll::default(), Vec::new(), 90.0);
        let (mut before, mut ends) = (Vec3::new(WAY[0].x, 0.0, WAY[0].y), 0);
        for _ in 0..3_600 {
            let (foot, turned) = stroll.step(1.875 / 60.0, 1.0 / 60.0, yaw, &mut acts);
            assert!(foot.distance(before) < 0.04, "{before} → {foot}");
            let off = (turned - yaw + 180.0).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 3.01, "{yaw} → {turned}");
            assert!((-180.0..=180.0).contains(&turned));
            (before, yaw) = (foot, turned);
            ends += u32::from(Vec2::new(foot.x, foot.z).distance(WAY[WAY.len() - 1]) < 0.02);
        }
        assert!(ends > 0);
        for (here, _, _) in DOORS {
            let mut of = acts.iter().filter_map(|i| match i {
                Intent::SetDoor { from, to, open } if [from, to].iter().any(|p| *p == here) => {
                    Some((from.clone().min(to.clone()), *open))
                }
                _ => None,
            });
            assert!(
                of.any(|(_, open)| open) && of.any(|(_, open)| !open),
                "{here}"
            );
        }
    }

    /// Die Türen stehen im Content dort, wo der Weg sie erwartet.
    #[test]
    fn tueren_gibt_es() {
        let registry = crate::walk_tests::registry();
        let district = registry.district("mini").unwrap();
        for (a, b, at) in DOORS {
            let mut portals = district.portals.iter();
            let door = portals.find(|p| p.a == a && p.b == b).expect(a);
            assert!(matches!(door.kind, PortalKind::Door { .. }));
            assert_eq!(door.position, Some((at.x, at.y)));
        }
    }
}
