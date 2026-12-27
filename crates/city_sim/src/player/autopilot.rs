//! Der Autopilot des Spielers (Notiz 0058): Er entscheidet dann wie ein Bewohner.
//!
//! Der **Wunsch** steht in [`SimInputs::autopilot`] und kommt aus den Intents, der
//! **Stand** ist die Komponente [`Autopilot`]. Weichen beide ab, schaltet der nächste
//! Tick gleich nach den Intents um: [`release`] vor `follow_pose`, damit eine Pose
//! desselben Ticks schon gilt, [`engage`] danach, damit der Ort stimmt, bevor die Pose
//! gelöscht wird.

use super::{Player, PlayerActivity, interact, shop};
use crate::components::PlayerControlled;
use crate::day_plan::{DayPlans, Role, RoleCatalog};
use crate::determinism::StateHasher;
use crate::execution::{AbortReason, CurrentTask, schedule_wake};
use crate::household;
use crate::intents::SimInputs;
use crate::population::HouseholdMember;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::RoleDef;
use city_core::{AgentId, SimTime};
use serde::{Deserialize, Serialize};

/// Mit der Definition dieser Rolle plant der Autopilot, solange der Spieler keine
/// eigene Rolle hat. Er bekommt sie nicht: Personal, Sozialleistung und Zähler
/// fragen nach [`Role`].
pub(crate) const AUTOPILOT_ROLE: &str = "unemployed";

/// Der Spieler wird gerade von der Aktionswahl gesteuert. Gehört zum Zustand.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Autopilot {
    pub since: SimTime,
}

impl Autopilot {
    pub(crate) fn hash_into(self, h: &mut StateHasher) {
        h.write_str("autopilot");
        h.write_u64(self.since.ticks());
    }
}

/// Steuert ein Mensch diesen Agenten? Danach fragen alle Regeln, die für den Spieler
/// anders sind, weil er selbst wählt und seinen Körper selbst bewegt. Was am Mieter
/// hängt (Kündigung, Postfach, Kennzahlen), fragt weiter nach [`PlayerControlled`].
pub(crate) fn by_hand(world: &World, entity: Entity) -> bool {
    world.get::<PlayerControlled>(entity).is_some() && world.get::<Autopilot>(entity).is_none()
}

/// Rollen-Definition, nach der die Tagespläne des Agenten entstehen: die seiner
/// [`Role`], im Autopilot ohne Rolle die von [`AUTOPILOT_ROLE`].
pub(crate) fn plan_role(world: &World, entity: Entity) -> Option<&RoleDef> {
    let id = match world.get::<Role>(entity) {
        Some(role) => role.role_id.as_str(),
        None => {
            world.get::<Autopilot>(entity)?;
            AUTOPILOT_ROLE
        }
    };
    world.resource::<RoleCatalog>().roles.get(id)
}

/// Der lebende Spieler. Die Ressource [`Player`] bleibt nach einer Räumung stehen.
fn living(world: &World) -> Option<(AgentId, Entity)> {
    let id = world.get_resource::<Player>()?.id;
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    Some((id, entity))
}

/// Seit wann der Autopilot steuert; `None` ohne ihn und ohne Spieler.
pub(crate) fn since(world: &World) -> Option<SimTime> {
    let (_, entity) = living(world)?;
    world.get::<Autopilot>(entity).map(|a| a.since)
}

/// Schaltet der nächste Tick um? Dann muss der Ereignissprung ihn rechnen.
pub(crate) fn switch_pending(world: &World) -> bool {
    living(world).is_some() && world.resource::<SimInputs>().autopilot != since(world).is_some()
}

/// Schaltet aus, wenn der Wunsch weg ist. Was er gerade tut, bricht ab, noch als
/// Autopilot: Der Spieler hat es nicht gewählt und bekommt keine Antwort darauf.
///
/// Bleibt der Autopilot an, verwirft es jede Pose. Sonst holte [`super::follow_pose`]
/// ihn in jedem Tick dorthin zurück.
pub(crate) fn release(world: &mut World) {
    let Some((id, entity)) = living(world) else {
        return;
    };
    if world.get::<Autopilot>(entity).is_none() {
        return;
    }
    let mut inputs = world.resource_mut::<SimInputs>();
    if inputs.autopilot {
        inputs.player_pose = None;
        return;
    }
    if let Some(&HouseholdMember(household)) = world.get::<HouseholdMember>(entity) {
        let now = world.resource::<Clock>().now;
        household::suspend(world, household, false, now);
    }
    interact::abort(world, id, entity, AbortReason::PlayerAborted);
    let mut player = world.entity_mut(entity);
    player.remove::<Autopilot>();
    if !player.contains::<Role>() {
        player.remove::<DayPlans>();
    }
}

/// Schaltet ein, wenn der Wunsch da ist. Was der Spieler gerade tut, bricht ab, und
/// unbezahlte Ware geht zurück; beides erfährt er noch als Antwort. Danach gilt die
/// Pose nicht mehr, und er entscheidet in diesem Tick, nach einem Abbruch im nächsten.
pub(crate) fn engage(world: &mut World) {
    let Some((id, entity)) = living(world) else {
        return;
    };
    if !world.resource::<SimInputs>().autopilot || world.get::<Autopilot>(entity).is_some() {
        return;
    }
    let now = world.resource::<Clock>().now;
    let busy = world.get::<CurrentTask>(entity).is_some();
    interact::abort(world, id, entity, AbortReason::PlayerAborted);
    shop::return_goods(world, id, AbortReason::PlayerAborted);

    world.entity_mut(entity).insert(Autopilot { since: now });
    if world.get::<DayPlans>(entity).is_none() {
        let seed = world.resource::<WorldSeed>().0;
        let plans = plan_role(world, entity).map(|role| DayPlans::from_now(seed, id, now, role));
        if let Some(plans) = plans {
            world.entity_mut(entity).insert(plans);
        }
    }
    if let Some(&HouseholdMember(household)) = world.get::<HouseholdMember>(entity) {
        household::resume(world, household, now);
    }
    world.resource_mut::<SimInputs>().player_pose = None;
    if let Some(mut activity) = world.get_mut::<PlayerActivity>(entity) {
        activity.pose = None;
    }
    if !busy {
        schedule_wake(world, id, entity, now);
    }
}

impl SimWorld {
    /// Soll der Autopilot den Spieler steuern? Der Wunsch aus den Intents; ohne
    /// Spieler nie.
    pub fn autopilot(&self) -> bool {
        self.inputs().autopilot && self.player().is_some()
    }

    /// Seit wann der Autopilot steuert, `None`, solange er es nicht tut. Folgt
    /// [`Self::autopilot`] mit dem nächsten gerechneten Tick.
    pub fn autopilot_since(&self) -> Option<SimTime> {
        since(self.world())
    }
}

#[cfg(test)]
mod tests;
