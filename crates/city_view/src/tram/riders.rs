//! Wer mit der Tram fährt, im Bild (Notiz 0087).
//!
//! In der Simulation ist die Fahrt eine Kante mit fester Dauer: Wer abfährt, ist ab der Ankunft
//! an der Haltestelle fort; wer zurückkommt, steht am Ende der Kante dort. Solange jemand auf
//! der Kante ist, nennt der Zustand beides, auch nach dem Laden. Daraus folgt hier, mit welcher
//! Tram er fährt:
//!
//! - **Abfahrt:** Er wartet an seinem Platz auf die nächste Tram und steigt ein.
//! - **Ankunft:** Er steigt aus einer Tram davor und steht an seinem Platz, wenn die Kante endet.
//!   Von dort geht die Simulation weiter.
//!
//! Das hängt nur am Zustand und an der Zeit. Wer auszieht (Notiz 0080), steigt in dieselbe Tram,
//! aber ihn vergisst der Zustand, sobald er die Haltestelle erreicht. Ihn merkt sich [`Leaving`];
//! wer erst danach lädt, sieht ihn nicht mehr warten.

use bevy::prelude::*;
use city_core::{AgentId, PlaceId};
use city_nav::motion::splitmix64;
use city_nav::{EdgeKind, WALK_TICKS_PER_METER};
use city_scene::{
    AgentVisual, Posture, SceneLayout, VisualState, display_name, role_color, yaw_of,
};
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, Identity, Location, Role, SimWorld, TaskPhase};
use std::collections::BTreeMap;

use super::HALF_WIDTH;
use super::line::{DWELL, GRID, Line, halt_at};
use crate::agents::CAPSULE_RADIUS;

/// So lange nach dem Anhalten gehen die Türen auf, und so lange vor der Abfahrt sind sie zu.
pub const DOORS_AFTER: f64 = 12.0;
/// Die Türen brauchen so lange für ihren Weg.
pub const DOORS_SLIDE: f64 = 12.0;
/// Abstand zwischen zweien an derselben Tür und wie viele Plätze es dafür gibt.
const TURN: f64 = 24.0;
const TURNS: u64 = 4;
/// Der Schritt durch die Tür: Weg (Meter) und Stufe hinauf.
const STEP_IN: f32 = 0.75;
const STEP_UP: f32 = 0.35;
/// So viele Halte vor und nach seinem Tick kommen infrage.
const MAX_SLOTS: u64 = 3;

/// Eine Fahrt mit der Tram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ride {
    pub agent: AgentId,
    /// Verlässt er das Viertel? Sonst kommt er an.
    pub leaves: bool,
    /// Tick, in dem ihn die Simulation einsteigen oder ankommen lässt.
    pub at: u64,
    /// Sein Platz an der Haltestelle.
    pub spot: Vec3,
}

/// Mit welcher Tram und wann genau.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boarding {
    /// Halt ([`halt_at`]).
    pub slot: u64,
    /// Dann ist er an der Tür, beim Aussteigen auf dem Weg nach draußen.
    pub door_at: f64,
    /// Nummer der Tür.
    door: usize,
}

/// Alle, die gerade auf einer Tram-Kante sind, nach `AgentId`. Den Spieler bringt niemand hin.
pub fn rides(sim: &SimWorld, layout: &SceneLayout, line: &Line) -> Vec<Ride> {
    let world = sim.world();
    let on_edge = |(&agent, &entity)| {
        let here = world.get::<Location>(entity)?.place;
        let TaskPhase::Travelling {
            next, leg_arrival, ..
        } = &world.get::<CurrentTask>(entity)?.phase
        else {
            return None;
        };
        let edge = layout.edge(here, *next)?;
        let leaves = here == line.stop;
        if edge.kind != EdgeKind::Tram || !(leaves || *next == line.stop) {
            return None;
        }
        let spot = layout.standpoint(agent, line.stop)?;
        Some(Ride {
            agent,
            leaves,
            at: match leaves {
                true => leg_arrival.ticks().checked_sub(edge.cost_ticks)?,
                false => leg_arrival.ticks(),
            },
            spot: Vec3::new(spot.x, spot.y, spot.z),
        })
    };
    let all = world.resource::<AgentIndex>().0.iter();
    let all = all.filter(|(agent, _)| sim.player() != Some(**agent));
    all.filter_map(on_edge).collect()
}

/// Ausgezogene, die zur Haltestelle gehen oder dort auf die Tram warten: wann sie ankommen und
/// wie sie zuletzt zu sehen waren.
#[derive(Resource, Clone, Debug, Default)]
pub struct Leaving(BTreeMap<AgentId, (u64, AgentVisual)>);

impl Leaving {
    /// So lange nach seiner Ankunft ist jeder abgefahren.
    const WAITS: f64 = (2 * GRID) as f64;

    /// Merkt sich, wer auf seiner letzten Kante zur Haltestelle ist.
    pub fn follow(&mut self, sim: &SimWorld, agents: &[AgentVisual], stop: PlaceId, t: f64) {
        for (agent, departure) in sim.departures().iter() {
            let last = departure.leg.filter(|l| l.next == stop && l.exit == stop);
            match last.zip(agents.iter().find(|v| v.agent == agent)) {
                Some((leg, v)) => {
                    self.0.insert(agent, (leg.arrival.ticks(), v.clone()));
                }
                None => {
                    self.0.remove(&agent);
                }
            }
        }
        // Wer vor seiner Ankunft fehlt, hat die Frist nicht geschafft.
        self.0.retain(|&agent, (at, _)| {
            let at = *at as f64;
            sim.departures().get(agent).is_some() || (at..at + Self::WAITS).contains(&t)
        });
    }

    /// Die Fahrten derer, die schon an der Haltestelle sind.
    pub fn rides(&self, sim: &SimWorld, layout: &SceneLayout, line: &Line) -> Vec<Ride> {
        let there = self.0.iter();
        let there = there.filter(|(agent, _)| sim.departures().get(**agent).is_none());
        let ride = |(&agent, &(at, _)): (&AgentId, &(u64, AgentVisual))| {
            let spot = layout.standpoint(agent, line.stop)?;
            Some(Ride {
                agent,
                leaves: true,
                at,
                spot: Vec3::new(spot.x, spot.y, spot.z),
            })
        };
        there.filter_map(ride).collect()
    }
}

/// Weg vom Platz über den Bordstein bis vor die Tür.
fn way(line: &Line, ride: &Ride, door: usize) -> [Vec2; 3] {
    let edge = line.z + HALF_WIDTH + CAPSULE_RADIUS + 0.1;
    [
        Vec2::new(ride.spot.x, ride.spot.z),
        line.curb.into(),
        Vec2::new(line.halt + line.doors[door], edge),
    ]
}

fn length(way: &[Vec2; 3]) -> f32 {
    way[0].distance(way[1]) + way[1].distance(way[2])
}

/// Dauer eines Wegs im Nenntempo der Bewohner.
fn walking(meters: f32) -> f64 {
    f64::from(meters) * WALK_TICKS_PER_METER as f64
}

impl Ride {
    /// Mit welcher Tram er fährt. `None`, wenn keine passt; dann bleibt er unsichtbar wie ohne
    /// Tram.
    ///
    /// Einsteigen kann er in eine, die nach Fahrplan kommt und noch offen ist, sonst in die
    /// erste, die erst nach ihm losfährt: Vorher weiß die Ansicht nichts von ihm, und die Tram
    /// erschiene mitten auf der Straße. Umgekehrt ist beim Ankommen eine Fahrt außer der Reihe
    /// vorbei, bevor die Kante endet und der Zustand sie vergisst.
    pub fn boarding(&self, line: &Line) -> Option<Boarding> {
        let mix = splitmix64(u64::from(self.agent.raw()) ^ self.at);
        let door = (mix % line.doors.len() as u64) as usize;
        let turn = (mix >> 32) % TURNS;
        let opens = DOORS_AFTER + DOORS_SLIDE + turn as f64 * TURN;
        let needs = walking(length(&way(line, self, door)));
        let (at, near) = (self.at as f64, self.at / GRID);
        let board = |slot, door_at| Boarding {
            slot,
            door_at,
            door,
        };
        if self.leaves {
            let closes = DWELL - DOORS_AFTER - 2.0 * DOORS_SLIDE;
            let fits = |slot: u64| {
                let halt = halt_at(slot);
                let door_at = (halt + opens).max(at + needs);
                let known = line.scheduled(slot) || halt - line.arriving() >= at;
                (known && door_at <= halt + closes).then(|| board(slot, door_at))
            };
            (near..near + MAX_SLOTS).find_map(fits)
        } else {
            let fits = |slot: u64| {
                let halt = halt_at(slot);
                let there = halt + opens + walking(STEP_IN) + needs <= at;
                let known = line.scheduled(slot) || halt + line.leaving() <= at;
                (there && known).then(|| board(slot, halt + opens))
            };
            (near.saturating_sub(MAX_SLOTS)..=near).rev().find_map(fits)
        }
    }

    /// Wo er zur Zeit `t` zu sehen ist.
    fn shown(&self, line: &Line, boarding: &Boarding, t: f64) -> Option<Shown> {
        let way = way(line, self, boarding.door);
        let (all, step) = (length(&way), walking(STEP_IN));
        // Strecke vom Platz aus; über `all` hinaus geht es durch die Tür.
        let walked = if self.leaves {
            (t - boarding.door_at) / WALK_TICKS_PER_METER as f64 + f64::from(all)
        } else {
            let since = t - boarding.door_at - step;
            f64::from(all) - since / WALK_TICKS_PER_METER as f64
        };
        let walked = walked as f32;
        if walked > all + STEP_IN || (!self.leaves && t >= self.at as f64) {
            return None;
        }
        let ground = self.spot.y;
        let to_tram = if self.leaves { 1.0 } else { -1.0 };
        let gone = if self.leaves {
            walked
        } else {
            all + STEP_IN - walked
        };
        let face = |from: Vec2, to: Vec2| {
            let way = (to - from) * to_tram;
            yaw_of(city_core::Vec3::new(way.x, 0.0, way.y)).unwrap_or(0.0)
        };
        let first = way[0].distance(way[1]);
        let (at, lift, yaw) = if walked <= 0.0 {
            // Beim Warten blickt er auf die Gleise; nach dem Aussteigen, wohin er ging.
            let yaw = match self.leaves {
                true => 0.0,
                false => face(way[0], way[1]),
            };
            (way[0], 0.0, yaw)
        } else if walked < first {
            let at = way[0].lerp(way[1], walked / first);
            (at, 0.0, face(way[0], way[1]))
        } else if walked < all {
            let at = way[1].lerp(way[2], (walked - first) / (all - first));
            (at, 0.0, face(way[1], way[2]))
        } else {
            let share = (walked - all) / STEP_IN;
            let inside = way[2] - Vec2::Y * STEP_IN;
            (
                way[2].lerp(inside, share),
                STEP_UP * share,
                face(way[2], inside),
            )
        };
        Some(Shown {
            position: Vec3::new(at.x, ground + lift, at.y),
            yaw,
            walked: (walked > 0.0).then_some(gone.max(0.0)),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    position: Vec3,
    yaw: f32,
    walked: Option<f32>,
}

/// Hält bei `slot` eine Tram?
pub fn runs(line: &Line, rides: &[Ride], slot: u64) -> bool {
    let wanted = |r: &Ride| r.boarding(line).is_some_and(|b| b.slot == slot);
    line.scheduled(slot) || rides.iter().any(wanted)
}

/// Die Fahrgäste, die zur Zeit `t` zu sehen sind, nach `AgentId`.
pub fn visuals(
    sim: &SimWorld,
    layout: &SceneLayout,
    (line, rides, leaving): (&Line, &[Ride], &Leaving),
    t: f64,
) -> Vec<AgentVisual> {
    if rides.is_empty() {
        return Vec::new();
    }
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    let mut first_names: BTreeMap<&str, u32> = BTreeMap::new();
    for id in index.values().filter_map(|&e| world.get::<Identity>(e)) {
        *first_names.entry(&id.first_name).or_default() += 1;
    }
    let visual = |ride: &Ride| {
        let shown = ride.shown(line, &ride.boarding(line)?, t)?;
        let p = shown.position;
        let position = city_core::Vec3::new(p.x, p.y, p.z);
        if let Some((_, last)) = leaving.0.get(&ride.agent) {
            return Some(AgentVisual {
                position,
                yaw: shown.yaw,
                walked: shown.walked,
                floor: 0,
                building: None,
                place: line.stop,
                state: VisualState::Waiting,
                slot_step: None,
                ..last.clone()
            });
        }
        let entity = *index.get(&ride.agent)?;
        let identity = world.get::<Identity>(entity);
        let name = identity.map_or_else(
            || ride.agent.to_string(),
            |i| display_name(i, first_names.get(i.first_name.as_str()) > Some(&1)),
        );
        let bound_for = world.get::<CurrentTask>(entity).map(|task| task.place);
        let target = bound_for.and_then(|p| layout.place_name(p));
        let activity = match (shown.walked, target) {
            (None, _) if ride.leaves => "wartet auf die Tram".to_owned(),
            (_, Some(target)) => format!("unterwegs → {target}"),
            _ => "unterwegs".to_owned(),
        };
        Some(AgentVisual {
            agent: ride.agent,
            position,
            yaw: shown.yaw,
            posture: Posture::Standing,
            floor: 0,
            building: None,
            place: line.stop,
            bound_for,
            color: role_color(world.get::<Role>(entity).map(|r| r.role_id.as_str())),
            label: format!("{name} · {activity}"),
            state: VisualState::Waiting,
            asleep: false,
            gender: identity.map(|i| i.gender),
            action: None,
            walked: shown.walked,
            slot_step: None,
            luggage: false,
        })
    };
    rides.iter().filter_map(visual).collect()
}
