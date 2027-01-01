//! Der Spieler legt Hand an (Issue #247, Notiz 0068): Mit `E` schaltet er Licht und öffnet
//! und schließt Türen, wenn Schalter oder Tür im Fadenkreuz liegen.
//!
//! Was er erreicht, sagt [`Hands`]; `aim` fragt es bei jedem Bild. Gesendet wird die Stellung,
//! die gelten soll, nicht „umschalten“: Die Simulation weiß nicht, wo ein Bewohner Licht
//! gemacht hat.
//!
//! Eine geschlossene Tür trifft der Blick an der Fläche in ihrer Öffnung (`locks`), eine
//! offene an ihrem Blatt oder in der leeren Öffnung.
//!
//! Tut er gerade etwas, ruht das wie das Angebot am Möbel. Steuert der Autopilot oder gibt es
//! keinen Spieler im Lauf, auch.

use bevy::app::RunFixedMainLoop;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use city_core::{Intent, PlaceId};
use city_graybox::coords::meters_to_mm;

use crate::act::Doing;
use crate::aim::Aim;
use crate::autopilot;
use crate::bridge::{Clockwork, Content, Sim};
use crate::carry::Bag;
use crate::daylight::Lit;
use crate::doors::{Door, Doors};
use crate::lapse::{self, Resting};
use crate::locks::Locks;
use crate::player::{self, Player, first_person, toggle};
use crate::switches::{SwitchHit, Switches};

/// Unter dem Fadenkreuz am Schalter.
pub const SWITCH: &str = "Lichtschalter";
/// Unter dem Fadenkreuz an einer Tür.
pub const DOOR: &str = "Tür";

/// Was der Spieler bedienen kann. Die Ressourcen fehlen nur in Tests.
#[derive(SystemParam)]
pub struct Hands<'w> {
    switches: Option<Res<'w, Switches>>,
    locks: Option<Res<'w, Locks>>,
    player: Option<Res<'w, Player>>,
    sim: Option<Res<'w, Sim>>,
    clock: Option<Res<'w, Clockwork>>,
    content: Option<Res<'w, Content>>,
    doors: Option<Res<'w, Doors>>,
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
        (self.here() == Some(found.0.place) && self.free()).then_some(found)
    }

    /// Ort, an dem er steht.
    fn here(&self) -> Option<PlaceId> {
        let foot = self.player.as_ref()?.walk.foot.to_array();
        let foot = foot.map(|m| meters_to_mm(f64::from(m)));
        self.content.as_ref()?.layout.place_at_mm(foot)
    }

    /// Nächste Tür zum Anfassen, die `hit` trifft, höchstens `reach` weit weg. Er steht auf
    /// einer ihrer Seiten.
    fn door(&self, reach: f32, hit: impl Fn(&Door) -> Option<f32>) -> Option<usize> {
        let here = self.here().filter(|_| self.free())?;
        let doors = self.doors.as_ref()?.all.iter();
        let beside = doors.filter(|d| d.by_handle() && [d.opening.a, d.opening.b].contains(&here));
        let hits = beside.filter_map(|d| Some((d.opening.portal, hit(d).filter(|&t| t <= reach)?)));
        let first = hits.min_by(|a, b| a.1.total_cmp(&b.1));
        first.map(|(portal, _)| portal)
    }

    /// Tür, deren offenes Blatt der Strahl trifft.
    pub fn leaf(&self, eye: Vec3, dir: Dir3, reach: f32) -> Option<usize> {
        self.door(reach, |d| {
            d.ray_hits_leaf(eye, dir).filter(|_| d.passable())
        })
    }

    /// Tür, durch deren Öffnung der Strahl geht.
    pub fn opening(&self, eye: Vec3, dir: Dir3, reach: f32) -> Option<usize> {
        self.door(reach, |d| d.ray_hits_opening(eye, dir))
    }

    /// Darf er durch diese Tür nicht?
    pub fn locked(&self, portal: usize) -> bool {
        self.locks.as_ref().is_some_and(|l| l.locked(portal))
    }

    /// Hat er diese Tür geöffnet? Eine, die nur für einen Bewohner offen steht, kann er
    /// aufhalten.
    pub fn is_open(&self, portal: usize) -> bool {
        let doors = self.doors.iter().flat_map(|d| &d.all);
        let mut found = doors.filter(|d| d.opening.portal == portal);
        found.any(|d| d.held_from.is_some())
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

/// `E` am Schalter und an der Tür, nach dem Fadenkreuz des letzten Bilds. In der Pause geschieht nichts:
/// Gesendet würde nichts.
#[allow(clippy::too_many_arguments)]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    (aim, lit): (Res<Aim>, Res<Lit>),
    (sim, content): (Res<Sim>, Res<Content>),
    (doors, player): (Res<Doors>, Res<Player>),
    (doing, bag): (Option<Res<Doing>>, Option<Res<Bag>>),
    resting: Option<Res<Resting>>,
    mut clock: ResMut<Clockwork>,
) {
    // In der offenen Tasche gilt `E` dem Gegenstand. Ist sie leer, der Tür wie sonst.
    let busy = doing.is_some_and(|d| d.busy())
        || resting.is_some_and(|r| r.owns_e)
        || bag.is_some_and(|b| b.open && b.chosen(&sim.0).is_some());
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
    let key = |place| plan.place_key(place).map(str::to_owned);
    match *aim {
        Aim::Switch(place) => clock.acts.extend(key(place).map(|key| Intent::SwitchLamp {
            place: key,
            on: !lit.0.contains(&place),
        })),
        Aim::Door { portal, open } => {
            let Some(door) = doors.all.iter().find(|d| d.opening.portal == portal) else {
                return;
            };
            let foot = player.walk.foot;
            let foot = city_core::Vec3::new(foot.x, foot.y, foot.z);
            let (from, to) = door.opening.from_to(foot);
            if let (Some(from), Some(to)) = (key(from), key(to)) {
                clock.acts.push(Intent::SetDoor {
                    from,
                    to,
                    open: !open,
                });
            }
        }
        Aim::Nothing | Aim::Object(_) | Aim::Locked(_) | Aim::Item { .. } => {}
    }
}

#[cfg(test)]
mod tests;
