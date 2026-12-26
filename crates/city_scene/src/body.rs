//! Pose einer Kapsel aus einem [`Body`]: dem eines Agenten in LOD 0 (Issue #119)
//! oder dem am Slot, den ein Ruhender in LOD 2 bekäme.
//!
//! Die Simulation kennt die Lage nur zu ganzen Ticks (30 je Echtsekunde bei
//! 1×); hier wird der Weg zur gebrochenen Zeit des Frames ausgewertet. Nur
//! Ansicht, deshalb mit Gleitkomma und Winkeln.

use crate::{Posture, SceneLayout, yaw_of};
use city_core::Vec3;
use city_sim::body::mm_to_world;
use city_sim::{Body, LegPath};

/// Festes Stück eines Wegs zwischen einem Slot und dem Netz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece {
    /// Zum Slot an diesem Punkt.
    Arriving(Vec3),
    Leaving,
}

/// Lage, Blick in Grad ([`crate::AgentVisual::yaw`]), Haltung,
/// [`crate::AgentVisual::walked`] und das Stück am Slot.
pub(crate) struct Pose {
    pub position: Vec3,
    pub yaw: f32,
    pub posture: Posture,
    pub walked: Option<f32>,
    pub piece: Option<Piece>,
}

/// Pose zur Darstellungszeit `t` (Ticks). Unterwegs blickt der Körper in
/// Laufrichtung, am Slot wie dieser. `yaw_cdeg` ändert sich nur am Slot und
/// wäre überall sonst der Blick vom letzten; dort gilt `rest_yaw`, der Blick
/// aus LOD 2. Liegen und Sitzen gibt es erst am Slot: Auf dem Weg dorthin geht
/// der Körper aufrecht.
pub(crate) fn pose(body: &Body, layout: &SceneLayout, rest_yaw: f32, t: f64) -> Pose {
    let standing_yaw = match body.at_slot {
        Some(_) => (body.yaw_cdeg as f32 / 100.0).rem_euclid(360.0),
        None => rest_yaw,
    };
    match &body.leg {
        Some(leg) => {
            let (position, yaw) = on_leg(leg, t);
            Pose {
                position,
                yaw: yaw.unwrap_or(standing_yaw),
                posture: Posture::Standing,
                walked: walked(leg, t),
                piece: piece(leg, t),
            }
        }
        None => Pose {
            position: mm_to_world(body.pos_mm),
            yaw: standing_yaw,
            posture: body
                .at_slot
                .map_or(Posture::Standing, |slot| layout.posture(slot)),
            walked: None,
            piece: None,
        },
    }
}

/// Das Stück am Slot zur Zeit `t`. Nur feste Stücke haben keine Kachel; das letzte führt
/// zum Slot, wenn der Weg dort endet, das erste kommt von einem.
fn piece(leg: &LegPath, t: f64) -> Option<Piece> {
    let (i, _) = segment(leg, t);
    let last = leg.points_mm.len() - 2;
    if leg.tiles[i].is_some() {
        return None;
    }
    match (leg.end_slot, i) {
        (Some(_), i) if i == last => Some(Piece::Arriving(mm_to_world(leg.points_mm[i + 1]))),
        (_, 0) => Some(Piece::Leaving),
        _ => None,
    }
}

/// Stück des Wegs zur Zeit `t` und die Strecke bis dorthin (mm): zwischen Punkt
/// `i` und `i + 1`, am Ende des Wegs das letzte Stück mit Länge.
pub(crate) fn segment(leg: &LegPath, t: f64) -> (usize, f64) {
    let depart = leg.depart.ticks() as f64;
    let duration = (leg.arrive - leg.depart) as f64;
    let s = leg.total_mm() as f64 * ((t - depart) / duration).clamp(0.0, 1.0);
    let i = leg
        .cum_len_mm
        .partition_point(|&c| c as f64 <= s && c < leg.total_mm())
        .saturating_sub(1)
        .min(leg.points_mm.len() - 2);
    (i, s)
}

/// Anteil des Stücks `i` bei der Strecke `s` aus [`segment`].
fn share(leg: &LegPath, i: usize, s: f64) -> f64 {
    let (from, to) = (leg.cum_len_mm[i] as f64, leg.cum_len_mm[i + 1] as f64);
    if to > from {
        (s - from) / (to - from)
    } else {
        1.0
    }
}

/// Waagerechte Strecke bis zur Zeit `t` in Metern; `cum_len_mm` zählt auf
/// Treppen die Schräge. `None`, wenn der Weg auf der Stelle bleibt.
fn walked(leg: &LegPath, t: f64) -> Option<f32> {
    let flat = |i: usize| {
        let [a, b] = [leg.points_mm[i], leg.points_mm[i + 1]];
        f64::from(b[0] - a[0]).hypot(f64::from(b[2] - a[2]))
    };
    let segments = leg.points_mm.len() - 1;
    (0..segments).any(|i| flat(i) > 0.0).then(|| {
        let (i, s) = segment(leg, t);
        let before: f64 = (0..i).map(flat).sum();
        ((before + flat(i) * share(leg, i, s)) / 1000.0) as f32
    })
}

/// Punkt des Wegs und Laufrichtung zur Zeit `t`, wie
/// [`LegPath::position`] zwischen den Ticks. Ohne Richtung nur, wenn der
/// ganze Weg auf einem Punkt bleibt.
fn on_leg(leg: &LegPath, t: f64) -> (Vec3, Option<f32>) {
    let points = &leg.points_mm;
    let (i, s) = segment(leg, t);
    let f = share(leg, i, s);
    let position = std::array::from_fn(|k| {
        let (a, b) = (f64::from(points[i][k]), f64::from(points[i + 1][k]));
        ((a + (b - a) * f) / 1000.0) as f32
    });
    let [x, y, z] = position;
    // Ein Segment ohne waagerechte Länge hat keine Richtung; dann gilt die
    // des nächsten, am Ende die des vorigen.
    let heading = |i: usize| {
        let [a, b] = [points[i], points[i + 1]].map(mm_to_world);
        yaw_of(crate::sub(b, a))
    };
    let segments = points.len() - 1;
    let yaw = (i..segments).chain((0..i).rev()).find_map(heading);
    (Vec3::new(x, y, z), yaw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_core::SimTime;

    fn leg(points: Vec<[i32; 3]>, ticks: u64) -> LegPath {
        let tiles = vec![None; points.len() - 1];
        LegPath::new(SimTime::from_ticks(100), ticks, points, tiles, None, None)
    }

    /// Am Slot zählt dessen Blick, ohne Slot der aus LOD 2 und nicht der alte
    /// aus dem Zustand; unterwegs die Laufrichtung.
    #[test]
    fn yaw_of_the_last_slot_ends_with_the_slot() {
        let registry = city_content::Registry::load_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        )
        .unwrap();
        let layout = SceneLayout::from_registry(&registry, "mini").unwrap();
        let mut body = Body::standing([0, 0, 0], 9_000, None);
        body.at_slot = Some(0);
        assert_eq!(pose(&body, &layout, 200.0, 105.0).yaw, 90.0);
        body.at_slot = None;
        assert_eq!(pose(&body, &layout, 200.0, 105.0).yaw, 200.0);
        body.leg = Some(leg(vec![[0, 0, 0], [1000, 0, 0]], 10));
        assert_eq!(pose(&body, &layout, 200.0, 105.0).yaw, 270.0);
    }

    #[test]
    fn leg_is_evaluated_between_ticks() {
        // 1 m nach Osten, dann 1 m nach Süden, in 20 Ticks.
        let leg = leg(vec![[0, 0, 0], [1000, 0, 0], [1000, 0, 1000]], 20);
        let at = |t: f64| on_leg(&leg, t);
        assert_eq!(at(100.0), (Vec3::new(0.0, 0.0, 0.0), Some(270.0)));
        let (p, yaw) = at(102.5);
        assert!((p.x - 0.25).abs() < 1e-6 && p.z == 0.0, "{p:?}");
        assert_eq!(yaw, Some(270.0));
        // Ab der Ecke gilt die neue Richtung.
        assert_eq!(at(110.0), (Vec3::new(1.0, 0.0, 0.0), Some(180.0)));
        // Davor und danach bleibt der Körper an den Enden.
        assert_eq!(at(99.5).0, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(at(130.0), (Vec3::new(1.0, 0.0, 1.0), Some(180.0)));
        // Zu ganzen Ticks dieselbe Lage wie in der Simulation (bis auf die
        // Rundung auf mm).
        for tick in 100..=121 {
            let want = mm_to_world(leg.position(SimTime::from_ticks(tick)));
            let d = crate::sub(at(tick as f64).0, want);
            assert!(d.x.abs() + d.y.abs() + d.z.abs() < 2e-3, "{tick}: {d:?}");
        }
    }

    /// Auf der Treppe zählt der Grundriss, nicht die Schräge. Wer nur wartet,
    /// geht nicht.
    #[test]
    fn walked_is_horizontal_and_grows_with_time() {
        // 1 m eben, dann 3 m vor und 4 m hinauf (5 m Schräge), in 60 Ticks.
        let stairs = leg(vec![[0, 0, 0], [1000, 0, 0], [1000, 4000, 3000]], 60);
        let at = |t: f64| walked(&stairs, t).unwrap();
        assert_eq!((at(99.0), at(100.0)), (0.0, 0.0));
        assert!((at(105.0) - 0.5).abs() < 1e-6);
        assert!((at(110.0) - 1.0).abs() < 1e-6);
        assert!((at(135.0) - 2.5).abs() < 1e-6);
        assert!((at(160.0) - 4.0).abs() < 1e-6 && at(170.0) == at(160.0));
        assert_eq!(walked(&leg(vec![[5, 0, 5]], 3), 101.0), None);
    }

    #[test]
    fn heading_skips_segments_without_direction() {
        // Doppelter Punkt am Anfang, senkrechter Sprung am Ende.
        let leg = leg(vec![[0, 0, 0], [0, 0, 0], [0, 0, -500], [0, 500, -500]], 10);
        for t in [100.0, 104.0, 107.5, 110.0] {
            assert_eq!(on_leg(&leg, t).1, Some(0.0), "{t}");
        }
        // Wer nur wartet, hat keine Laufrichtung.
        let wait = self::leg(vec![[5, 0, 5]], 3);
        assert_eq!(on_leg(&wait, 101.0).1, None);
    }
}
