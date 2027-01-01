//! Niemand wird überfahren (Notiz 0087).
//!
//! Die Simulation rechnet die Bewohner ohne Tram. Liegt ihr Weg gerade im Gleis, zeigt die
//! Ansicht sie etwas anders:
//!
//! - **Wer hinübergehen will**, bleibt vor dem Gleis stehen, sobald die Tram ihn erreichen
//!   könnte, bevor er drüben ist. Danach geht er denselben Weg schneller nach ([`Delay`]).
//! - **Wer im Gleis steht**, tritt zur Seite und danach zurück.
//!
//! Der Spieler ist kein Bewohner: Ihn schiebt die Tram aus dem Gleis ([`push_out`]), früh genug,
//! dass sie ihn nie berührt. Sie selbst bremst für niemanden, sonst hinge ihre Lage nicht mehr
//! nur an der Zeit.

use std::collections::{BTreeMap, VecDeque};

use bevy::prelude::*;
use city_core::AgentId;
use city_scene::{AgentVisual, VisualState};

use super::{HALF_LENGTH, HALF_WIDTH};
use crate::agents::CAPSULE_RADIUS;

/// Halbe Breite des Gleises für die Füße: Wagen, Körper und etwas Luft (Meter).
pub const CLEAR: f32 = HALF_WIDTH + CAPSULE_RADIUS + 0.05;
/// So lange vor der Tram betritt niemand mehr das Gleis (Ticks). Hinüber sind es 3,1 m, im
/// Nenntempo 50 Ticks.
pub const WAITS: f64 = 75.0;
/// So lange vorher tritt zur Seite, wer darin steht.
const YIELDS: f64 = 25.0;
/// Tempo zur Seite (Meter je Tick), knapp das Doppelte vom Gehen.
const SIDESTEP: f32 = 0.11;
/// Wer wartete, geht danach um so viel schneller, bis er wieder dort ist, wo er sein soll.
const CATCH_UP: f64 = 1.5;
/// Schneller holt niemand auf (Meter je Tick), auch wenn sein Weg einen Übergang von
/// [`crate::glide`] enthält.
const HURRY: f32 = 0.2;
/// Weiter zurück merkt sich niemand seinen Weg (Ticks).
const MEMORY: f64 = 1_200.0;
/// So nah am Gleis beginnt das Merken (Meter).
const NEAR: f32 = 2.0;
/// Weiter springt niemand von Bild zu Bild: Es ist ein neuer Weg (Meter je Tick, dazu fest).
const JUMP: (f32, f32) = (0.3, 1.0);

/// Stück der Straße (x), das die Tram belegt oder gleich erreicht.
pub type Reach = Option<[f32; 2]>;

/// Was ein Bewohner am Gleis noch vor sich hat.
#[derive(Clone, Debug, Default)]
struct Delay {
    /// Sein Weg in der Szene, das Letzte zuletzt.
    path: VecDeque<(f64, AgentVisual)>,
    /// Zeitpunkt auf diesem Weg, den das Bild zeigt.
    shown: f64,
    /// Seitlicher Schritt (Meter).
    aside: f32,
}

/// Gedächtnis je Bewohner am Gleis.
#[derive(Resource, Clone, Debug, Default)]
pub struct Aside {
    time: f64,
    all: BTreeMap<AgentId, Delay>,
}

fn foot(v: &AgentVisual) -> Vec3 {
    Vec3::new(v.position.x, v.position.y, v.position.z)
}

fn within(x: f32, reach: Reach) -> bool {
    reach.is_some_and(|[from, to]| (from - CAPSULE_RADIUS..=to + CAPSULE_RADIUS).contains(&x))
}

impl Delay {
    /// Der Weg zur Zeit `t`.
    fn at(&self, t: f64) -> AgentVisual {
        let i = self.path.partition_point(|(time, _)| *time < t);
        let (t1, b) = &self.path[i.min(self.path.len() - 1)];
        let Some((t0, a)) = i.checked_sub(1).map(|i| &self.path[i]) else {
            return b.clone();
        };
        let share = if t1 > t0 {
            ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        let mut out = b.clone();
        let p = foot(a).lerp(foot(b), share);
        out.position = city_core::Vec3::new(p.x, p.y, p.z);
        if let (Some(from), Some(to)) = (a.walked, b.walked)
            && to >= from
        {
            out.walked = Some(from + (to - from) * share);
        }
        out
    }
}

impl Aside {
    /// Zeigt die Bewohner zur Zeit `t` neben der Tram. `reach` nennt das Stück, das sie bis
    /// in so vielen Ticks belegt.
    pub fn apply<'a>(
        &mut self,
        agents: impl Iterator<Item = &'a mut AgentVisual>,
        z: f32,
        t: f64,
        reach: impl Fn(f64) -> Reach,
    ) {
        let ticks = (t - self.time).max(0.0);
        self.time = t;
        let (waits, yields, now) = (reach(WAITS), reach(YIELDS), reach(0.0));
        let mut old = std::mem::take(&mut self.all);
        for v in agents {
            let last = old.remove(&v.agent).filter(|d| {
                let (_, before) = &d.path[d.path.len() - 1];
                foot(before).distance(foot(v)) < JUMP.0 * ticks as f32 + JUMP.1
            });
            let near = v.building.is_none() && (v.position.z - z).abs() < CLEAR + NEAR;
            if !near && last.is_none() {
                continue;
            }
            let mut delay = last.unwrap_or_else(|| Delay {
                shown: t,
                ..Delay::default()
            });
            delay.path.push_back((t, v.clone()));
            // Erster Blick: Davor gibt es keinen Weg.
            let first = delay.path.len() == 1;
            let before = delay.shown.max(delay.path[0].0);
            let from = delay.at(before);
            let mut want = (before + ticks * (1.0 + CATCH_UP)).min(t);
            let mut to = delay.at(want);
            let late = t - before > ticks + 1e-6;
            let way = foot(&from).distance(foot(&to));
            if late && way > HURRY * ticks as f32 {
                want = before + (want - before) * f64::from(HURRY * ticks as f32 / way);
                to = delay.at(want);
            }
            let in_track = |v: &AgentVisual| (v.position.z - z).abs() < CLEAR;
            // Auch wer bei 20× in einem Bild ganz hinüberkäme, betritt es.
            let crosses = |a: &AgentVisual, b: &AgentVisual| {
                in_track(b) || (a.position.z - z) * (b.position.z - z) < 0.0
            };
            let blocked = |v: &AgentVisual| within(v.position.x, waits);
            let holds = !first
                && !in_track(&from)
                && crosses(&from, &to)
                && (blocked(&from) || blocked(&to))
                && t - before < MEMORY;
            let mut shown = if holds {
                delay.shown = before;
                let mut stands = from;
                stands.walked = None;
                stands.state = VisualState::Waiting;
                stands
            } else {
                delay.shown = want;
                to
            };
            // Wer trotzdem darin steht, tritt zur nächsten Seite.
            let off = shown.position.z - z;
            let side = if delay.aside != 0.0 {
                delay.aside.signum()
            } else if off < 0.0 {
                -1.0
            } else {
                1.0
            };
            let yields = off.abs() < CLEAR && within(shown.position.x, yields);
            let target = if yields { side * CLEAR - off } else { 0.0 };
            let step = match first || within(shown.position.x, now) {
                // Neben der Tram gibt es keinen halben Schritt.
                true => f32::MAX,
                false => SIDESTEP * ticks as f32,
            };
            delay.aside += (target - delay.aside).clamp(-step, step);
            shown.position.z += delay.aside;
            let label = std::mem::take(&mut v.label);
            *v = shown;
            v.label = label;
            while delay.path.len() > 2 && delay.path[1].0 <= delay.shown {
                delay.path.pop_front();
            }
            if near || delay.shown < t || delay.aside != 0.0 {
                self.all.insert(v.agent, delay);
            }
        }
    }

    /// Ein anderer Spielstand, oder die Tram ist nicht zu sehen.
    pub fn restart(&mut self) {
        *self = Self::default();
    }

    /// So viele Ticks hinkt ein Bewohner seinem Weg hinterher.
    #[cfg(test)]
    pub fn lag(&self, agent: AgentId) -> f64 {
        self.all.get(&agent).map_or(0.0, |d| self.time - d.shown)
    }
}

/// Wohin der Fuß des Spielers muss, damit ihn die Tram nicht trifft. `reach` ist das Stück, das
/// sie gleich belegt, `now` das, auf dem sie steht; `radius` der Spieler mit etwas Luft.
pub fn push_out(foot: Vec3, z: f32, radius: f32, reach: Reach, now: Reach) -> Option<[Vec3; 2]> {
    let [from, to] = reach?;
    let (half, off) = (HALF_WIDTH + radius, foot.z - z);
    if off.abs() >= half || foot.x <= from - radius || foot.x >= to + radius {
        return None;
    }
    let side = |sign: f32| foot.with_z(z + sign * half);
    let near = if off < 0.0 { -1.0 } else { 1.0 };
    // Hinter dem Heck oder vor dem Bug der stehenden Tram geht es kürzer.
    if let Some([tail, nose]) = now {
        let ends = [
            (tail - radius, foot.x - tail),
            (nose + radius, nose - foot.x),
        ];
        for (x, depth) in ends {
            let free = x <= from - radius || x >= to + radius;
            if free && depth < radius && depth < half - off.abs() {
                return Some([foot.with_x(x), side(near)]);
            }
        }
    }
    Some([side(near), side(-near)])
}

/// Stück der Straße unter dem Wagen mit der Mitte `center`.
pub fn under(center: f32) -> [f32; 2] {
    [center - HALF_LENGTH, center + HALF_LENGTH]
}
