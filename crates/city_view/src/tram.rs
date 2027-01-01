//! Die Tram auf der Ackerstraße (Issue #300, Notiz 0087).
//!
//! Nur Bild. Die Simulation kennt die Tram als Kante zwischen Haltestelle und Außenwelt mit
//! fester Fahrzeit, und dabei bleibt es. Hier kommt ein Wagen dazu, der nach dem Fahrplan aus
//! dem Content fährt und außer der Reihe, wenn sonst jemand nicht wegkäme:
//!
//! - [`line`]: Fahrplan und Bewegung, reine Funktionen der Spielzeit;
//! - [`riders`]: wer mit welcher Tram fährt, aus dem Zustand der Simulation; ihre Figuren
//!   kommen zur [`CurrentScene`] dazu;
//! - [`aside`]: Bewohner und Spieler gehen ihr aus dem Weg;
//! - [`draw`]: Wagen, Türen und Schienen.
//!
//! Lage der Tram und Fahrgäste hängen nur an Zustand und Zeit. Nach dem Laden, einem Zeitsprung
//! oder einem Wechsel des Tempos stimmen sie deshalb sofort. Nur wer am Gleis wartet, hat ein
//! Gedächtnis ([`Aside`]).
//!
//! Bei 120× und „Max“ fährt sie nicht ([`shows`]): Eine Fahrt dauerte dort zehn Bilder.

mod aside;
mod draw;
mod line;
mod riders;

use bevy::prelude::*;
use city_core::{AgentId, TimeScale};
use city_scene::scene_time;

pub use aside::{Aside, push_out};
use aside::{Reach, WAITS, under};
use line::{Line, halt_at};
pub use riders::Leaving;
use riders::Ride;

use crate::bridge::{self, BridgeSet, Clockwork, Content, CurrentScene, Sim};
use crate::glide;

/// Halbe Breite mit Spiegeln und halbe Länge (Meter), `street/tram_car`.
const HALF_WIDTH: f32 = 1.22;
const HALF_LENGTH: f32 = 5.4;
/// So lange vorher räumt der Spieler das Gleis (Echtsekunden).
const WARNING: f64 = 1.0;

/// Fährt die Tram bei diesem Zeitfaktor?
fn shows(scale: TimeScale) -> bool {
    !matches!(scale, TimeScale::X120 | TimeScale::Headless)
}

/// Die Strecke des gezeigten Viertels; fehlt in einem ohne Tram.
#[derive(Resource, Clone, Debug)]
pub struct Track(Line);

impl Track {
    pub fn of(content: &Content) -> Option<Self> {
        let tram = content.registry.decor.trams.get(&content.district)?;
        let stop = content.plan()?.1.place_id(&tram.stop)?;
        Some(Self(Line::new(tram, stop)))
    }
}

/// Die Tram dieses Bilds.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct OnStreet {
    /// Gleismitte (z).
    pub z: f32,
    /// Wagenmitte (x) und Ticks seit dem Anhalten.
    pub car: Option<(f32, f64)>,
    /// Stück, das sie gleich erreicht, für den Spieler.
    pub ahead: Reach,
    /// Die Fahrten von jetzt an.
    slots: Vec<u64>,
    /// Ihre Fahrgäste im Bild. Sie gehen zur Tür und nicht zur Seite.
    riders: Vec<AgentId>,
}

impl OnStreet {
    /// `ahead`: so viele Ticks im Voraus kennt sie ihre Fahrten.
    fn new(line: &Line, rides: &[Ride], t: f64, ahead: f64) -> Self {
        let slots = match (line.slot_at(t), line.slot_at(t + ahead)) {
            (first, Some(last)) => (first.unwrap_or_default()..=last)
                .filter(|&slot| riders::runs(line, rides, slot))
                .collect(),
            _ => Vec::new(),
        };
        let mut out = Self {
            z: line.z,
            slots,
            ..Self::default()
        };
        out.car = out.slots.iter().find_map(|&slot| {
            let since = t - halt_at(slot);
            Some((line.center(since)?, since))
        });
        out
    }

    /// Stück unter dem Wagen.
    pub fn now(&self) -> Reach {
        self.car.map(|(x, _)| under(x))
    }

    /// Was sie zwischen `t` und `t + ahead` belegt, vom Heck jetzt bis zum Bug dann.
    fn reach(&self, line: &Line, t: f64, ahead: f64) -> Reach {
        let spots = self.slots.iter().flat_map(|&slot| {
            let (begin, end) = (-line.arriving(), line.leaving());
            let [from, to] = [t, t + ahead].map(|t| t - halt_at(slot));
            let meets = from <= end && to >= begin;
            [from.max(begin), to.min(end)]
                .map(|since| line.center(since).filter(|_| meets).map(under))
        });
        spots
            .flatten()
            .reduce(|[a, b], [from, to]| [a.min(from), b.max(to)])
    }
}

pub struct TramPlugin;

impl Plugin for TramPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OnStreet>()
            .init_resource::<Aside>()
            .init_resource::<Leaving>()
            .add_systems(Startup, (lay, draw::spawn).chain().after(crate::setup))
            .add_systems(Update, systems())
            .add_systems(
                Update,
                draw::drive
                    .after(BridgeSet::Scene)
                    .before(crate::hud::place_labels)
                    .run_if(resource_exists::<Track>),
            );
    }
}

/// Was die Szene um die Tram ergänzt, in dieser Reihenfolge um [`glide::soften`] herum.
fn systems() -> bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::ScheduleSystem> {
    (
        board
            .after(bridge::update_scene)
            .before(crate::figures::motion::seat)
            .before(glide::soften),
        step_aside.after(glide::soften),
    )
        .chain()
        .in_set(BridgeSet::Scene)
        .run_if(resource_exists::<Track>)
}

fn lay(mut commands: Commands, content: Res<Content>) {
    if let Some(track) = Track::of(&content) {
        commands.insert_resource(track);
    }
}

/// Rechnet die Tram des Bilds aus und stellt ihre Fahrgäste in die Szene.
fn board(
    (sim, content, clock): (Res<Sim>, Res<Content>, Res<Clockwork>),
    track: Res<Track>,
    mut current: ResMut<CurrentScene>,
    mut leaving: ResMut<Leaving>,
    mut street: ResMut<OnStreet>,
) {
    let (sim, line) = (&sim.0, &track.0);
    if !shows(clock.scale) {
        *leaving = Leaving::default();
        street.set_if_neq(OnStreet::default());
        return;
    }
    let scene = &mut current.0;
    let t = scene_time(sim.now(), clock.fraction());
    leaving.follow(sim, &scene.agents, line.stop, t);
    let mut rides = riders::rides(sim, &content.layout, line);
    rides.extend(leaving.rides(sim, &content.layout, line));
    let warning = WARNING * f64::from(clock.ticks_per_second().unwrap_or_default());
    let mut next = OnStreet::new(line, &rides, t, warning.max(WAITS));
    // In der Pause steht auch sie.
    if !clock.paused && !clock.held {
        next.ahead = next.reach(line, t, warning);
    }
    let riders = riders::visuals(sim, &content.layout, (line, &rides, &leaving), t);
    next.riders = riders.iter().map(|v| v.agent).collect();
    scene.counters.visible += riders.len();
    scene.counters.outside = scene.counters.outside.saturating_sub(riders.len());
    scene.agents.extend(riders);
    scene.agents.sort_by_key(|v| v.agent);
    street.set_if_neq(next);
}

/// Hält die Bewohner aus dem Gleis, solange die Tram kommt.
fn step_aside(
    (sim, clock): (Res<Sim>, Res<Clockwork>),
    (track, street): (Res<Track>, Res<OnStreet>),
    mut aside: ResMut<Aside>,
    mut current: ResMut<CurrentScene>,
) {
    // Jede Aufnahme zeigt nur ihren Zeitpunkt.
    if clock.held || !shows(clock.scale) {
        aside.restart();
    }
    if !shows(clock.scale) {
        return;
    }
    let line = &track.0;
    let t = scene_time(sim.0.now(), clock.fraction());
    let reach = |ahead| street.reach(line, t, ahead);
    let others = current.0.agents.iter_mut();
    let others = others.filter(|v| !street.riders.contains(&v.agent));
    aside.apply(others, line.z, t, reach);
}

#[cfg(test)]
pub(crate) mod tests;
