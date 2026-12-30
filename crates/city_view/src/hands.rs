//! Der Spieler legt Hand an (Issue #247, Notiz 0068): Er schaltet Licht mit `E`, wenn ein
//! Schalter im Fadenkreuz liegt.
//!
//! Was er erreicht, sagt [`Hands`]; `aim` fragt es bei jedem Bild. Gesendet wird die Stellung,
//! die gelten soll, nicht „umschalten“: Die Simulation weiß nicht, wo ein Bewohner Licht
//! gemacht hat.
//!
//! Tut er gerade etwas, ruht das wie das Angebot am Möbel. Steuert der Autopilot oder gibt es
//! keinen Spieler im Lauf, auch.

use bevy::app::RunFixedMainLoop;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use city_core::Intent;
use city_graybox::coords::meters_to_mm;

use crate::act::Doing;
use crate::aim::Aim;
use crate::autopilot;
use crate::bridge::{Clockwork, Content, Sim};
use crate::daylight::Lit;
use crate::lapse::{self, Resting};
use crate::locks::Locks;
use crate::player::{self, Player, first_person, toggle};
use crate::switches::{SwitchHit, Switches};

/// Unter dem Fadenkreuz am Schalter.
pub const SWITCH: &str = "Lichtschalter";

/// Was der Spieler bedienen kann. Die Ressourcen fehlen nur in Tests.
#[derive(SystemParam)]
pub struct Hands<'w> {
    switches: Option<Res<'w, Switches>>,
    locks: Option<Res<'w, Locks>>,
    player: Option<Res<'w, Player>>,
    sim: Option<Res<'w, Sim>>,
    clock: Option<Res<'w, Clockwork>>,
    content: Option<Res<'w, Content>>,
}

impl Hands<'_> {
    /// Bedient er Schalter selbst?
    fn free(&self) -> bool {
        let (Some(sim), Some(clock)) = (&self.sim, &self.clock) else {
            return false;
        };
        self.locks.as_ref().is_some_and(|l| l.active()) && !autopilot::steers(&sim.0, clock)
    }

    /// Schalter auf dem Strahl, höchstens `reach` weit weg. Nur im Raum, in dem er steht:
    /// Durch eine Tür gilt der Griff nicht.
    pub fn switch(&self, eye: Vec3, dir: Dir3, reach: f32) -> Option<(SwitchHit, f32)> {
        let found = self.switches.as_ref()?.hit(eye, dir, reach)?;
        let (player, content) = (self.player.as_ref()?, self.content.as_ref()?);
        let foot = player.walk.foot.to_array();
        let foot = foot.map(|m| meters_to_mm(f64::from(m)));
        let here = content.layout.place_at_mm(foot);
        (here == Some(found.0.place) && self.free()).then_some(found)
    }
}

pub struct HandsPlugin;

impl Plugin for HandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            RunFixedMainLoop,
            keys.run_if(first_person)
                .after(toggle)
                .after(lapse::keys)
                .before(player::input)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        );
    }
}

/// `E` am Schalter, nach dem Fadenkreuz des letzten Bilds. In der Pause geschieht nichts:
/// Gesendet würde nichts.
#[allow(clippy::too_many_arguments)]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    (aim, lit): (Res<Aim>, Res<Lit>),
    (sim, content): (Res<Sim>, Res<Content>),
    doing: Option<Res<Doing>>,
    resting: Option<Res<Resting>>,
    mut clock: ResMut<Clockwork>,
) {
    let busy = doing.is_some_and(|d| d.busy()) || resting.is_some_and(|r| r.owns_e);
    if !keys.just_pressed(KeyCode::KeyE)
        || busy
        || window.is_some_and(|w| !w.focused)
        || clock.paused
        || clock.held
        || autopilot::steers(&sim.0, &clock)
    {
        return;
    }
    let Some((_, plan)) = content.plan() else {
        return;
    };
    if let Aim::Switch(place) = *aim
        && let Some(key) = plan.place_key(place)
    {
        clock.acts.push(Intent::SwitchLamp {
            place: key.to_owned(),
            on: !lit.0.contains(&place),
        });
    }
}

#[cfg(test)]
mod tests;
