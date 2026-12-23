//! Weg, der vor einem Bewohner liegt, als Linie (Issue #124).

use crate::{AgentVisual, SceneLayout, VisualState, body};
use city_core::{PlaceId, Vec3};
use city_nav::EdgeKind;
use city_nav::motion::{Leg, point_on_leg};
use city_sim::body::mm_to_world;
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, SimWorld, TaskPhase};

/// Weg ab der gezeigten Lage. Leer ist er, wenn niemand geht.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathAhead {
    /// Rest der laufenden Kante, ab der Kapsel. In LOD 0 der echte Weg des
    /// Körpers, in LOD 2 die Linie Standpunkt → Tür → Standpunkt.
    pub walked: Vec<Vec3>,
    /// Die Kanten danach, immer wie in LOD 2 und deshalb nur ungefähr: Die
    /// Simulation plant am Netz erst, wenn die Kante beginnt.
    pub planned: Vec<Vec3>,
}

/// Hängt die Punkte ohne Wiederholung an.
fn extend(line: &mut Vec<Vec3>, points: impl IntoIterator<Item = Vec3>) {
    for p in points {
        if line.last() != Some(&p) {
            line.push(p);
        }
    }
}

/// Punkte einer Kante. Auf Treppen steigt der Weg gleichmäßig, wie die Kapsel
/// ihn geht, der Knick also auch.
fn points(leg: &Leg) -> [Vec3; 3] {
    let [a, mut bend, b] = leg.points;
    let total = leg.lengths[0] + leg.lengths[1];
    if total > 0.0 {
        bend.y = point_on_leg(leg, leg.lengths[0] / total).position.y;
    }
    [a, bend, b]
}

/// Weg zur Darstellungszeit `t` (Ticks) für einen Bewohner der Szene. Vor der
/// Außenwelt und der Tram endet er am letzten Ort im Viertel.
pub fn path_ahead(sim: &SimWorld, layout: &SceneLayout, v: &AgentVisual, t: f64) -> PathAhead {
    let mut path = PathAhead::default();
    let world = sim.world();
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&v.agent) else {
        return path;
    };
    let leg_of = |from: PlaceId, to: PlaceId| {
        let tram = |kind| kind == EdgeKind::Tram;
        layout.leg(v.agent, from, to).filter(|leg| !tram(leg.kind))
    };
    if let Some(leg) = sim.body(v.agent).and_then(|b| b.leg.as_ref()) {
        let rest = &leg.points_mm[body::segment(leg, t).0 + 1..];
        extend(&mut path.walked, [v.position]);
        extend(&mut path.walked, rest.iter().copied().map(mm_to_world));
    } else if let VisualState::Travelling { next, fraction, .. } = v.state
        && let Some(leg) = leg_of(v.place, next)
    {
        let done = usize::from(point_on_leg(&leg, fraction).segment) + 1;
        extend(&mut path.walked, [v.position]);
        extend(&mut path.walked, points(&leg).into_iter().skip(done));
    }
    let phase = world.get::<CurrentTask>(entity).map(|task| &task.phase);
    if let Some(TaskPhase::Travelling {
        next, remaining, ..
    }) = phase
    {
        let mut from = *next;
        for &to in remaining {
            let Some(leg) = leg_of(from, to) else {
                break;
            };
            if path.planned.is_empty() {
                path.planned.extend(path.walked.last());
            }
            extend(&mut path.planned, points(&leg));
            from = to;
        }
    }
    path
}
