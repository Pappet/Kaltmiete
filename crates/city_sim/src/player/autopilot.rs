//! Der Autopilot des Spielers (Notiz 0058): Er entscheidet dann wie ein Bewohner.
//!
//! Der **Wunsch** steht in [`SimInputs::autopilot`] und kommt aus den Intents, der
//! **Stand** ist die Komponente [`Autopilot`]. Weichen beide ab, schaltet der nächste
//! Tick gleich nach den Intents um: [`release`] vor `follow_pose`, damit eine Pose
//! desselben Ticks schon gilt, [`engage`] danach, damit der Ort stimmt, bevor die Pose
//! gelöscht wird.

use super::job::answer;
use super::{EYE_HEIGHT_MM, Player, PlayerActivity, gig, interact, shop, till};
use crate::business::substitute::{self, stint_of};
use crate::components::PlayerControlled;
use crate::day_plan::{DayPlans, Role, RoleCatalog};
use crate::determinism::StateHasher;
use crate::execution::{AbortReason, CurrentTask, TaskPhase, renew_patience, schedule_wake};
use crate::household;
use crate::intents::SimInputs;
use crate::nav::lod::{self, lod0_active};
use crate::objects::{ObjectCatalog, rewake_after_rate_change};
use crate::population::HouseholdMember;
use crate::queues::Queues;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{ExecutionMode, Interaction, RoleDef};
use city_core::geom::world_to_mm;
use city_core::rules::Effect;
use city_core::{AgentId, SimTime};
use serde::{Deserialize, Serialize};

/// Mit der Definition dieser Rolle plant der Autopilot, solange der Spieler keine
/// eigene Rolle hat. Er bekommt sie nicht: Personal und Zähler fragen nach [`Role`].
/// Sozialleistung bekommt sein Haushalt auch so, wie jeder ohne Einkommen.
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

/// Ist das der Spieler, und steuert ihn der Autopilot?
pub(crate) fn is_on_autopilot(world: &World, id: AgentId) -> bool {
    let player = world.get_resource::<Player>().filter(|p| p.id == id);
    player.is_some_and(|p| world.get::<Autopilot>(p.entity).is_some())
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

/// Schaltet aus, wenn der Wunsch weg ist. Was er an Ort und Stelle tut, läuft noch
/// weiter ([`keeps_running`]), danach folgt kein Schritt mehr
/// (`execution::finish_interaction`). Alles andere bricht ab, noch als Autopilot: Der
/// Spieler hat es nicht gewählt und bekommt keine Antwort darauf.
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
    let now = world.resource::<Clock>().now;
    let task = world.get::<CurrentTask>(entity);
    let keeps = task.is_some_and(|task| keeps_running(world, task));
    if let Some(&HouseholdMember(household)) = world.get::<HouseholdMember>(entity) {
        household::suspend(world, household, keeps, now);
    }
    let had_crate = gig::carries(world, id);
    if !keeps {
        interact::abort(world, id, entity, AbortReason::PlayerAborted);
    }
    let mut player = world.entity_mut(entity);
    player.remove::<Autopilot>();
    let has_role = player.contains::<Role>();
    if !has_role && stint_of(world, entity).is_none() {
        world.entity_mut(entity).remove::<DayPlans>();
    }
    // Mit dem Abbruch steht eine Kiste wieder auf der Palette. Das erfährt er wie bei `F`.
    if had_crate && !gig::carries(world, id) {
        answer(world, entity, interact::PlayerEventKind::GigCrateBack);
    }
    if shop::is_queued(world, entity) {
        // Ab jetzt zählt seine Untätigkeit statt der Geduld.
        if let Some(mut activity) = world.get_mut::<PlayerActivity>(entity) {
            activity.last = now;
        }
        renew_patience(world, id, entity);
    }
}

/// Läuft der Task nach dem Ausschalten bis zum Ende seines Schritts weiter? An einem
/// Möbel ja, unterwegs nicht. In der Schlange behält er den Platz, wenn er das, wofür
/// sie steht, auch von Hand tun kann.
fn keeps_running(world: &World, task: &CurrentTask) -> bool {
    match task.phase {
        TaskPhase::Interacting { .. } | TaskPhase::AwaitingPartners { .. } => true,
        TaskPhase::Queued { queue, .. } => {
            let serves = world.resource::<Queues>().serves(queue);
            serves
                .and_then(|id| interaction(world, id))
                .is_some_and(|i| i.modes.contains(&ExecutionMode::PlayerAuto))
        }
        TaskPhase::Travelling { .. } | TaskPhase::Waiting { .. } => false,
    }
}

/// Schaltet ein, wenn der Wunsch da ist. Was der Spieler gerade tut, läuft weiter, außer
/// [`cannot_go_on`]; unbezahlte Ware geht zurück, wenn er nicht gerade an der Kasse ist.
/// Beides erfährt er noch als Antwort. Danach gilt die Pose nicht mehr, und ohne Task
/// entscheidet er in diesem Tick, nach einem Abbruch im nächsten. In LOD 0 steht sein
/// Körper dort, wo die Pose ihn zuletzt hatte.
pub(crate) fn engage(world: &mut World) {
    let Some((id, entity)) = living(world) else {
        return;
    };
    if !world.resource::<SimInputs>().autopilot || world.get::<Autopilot>(entity).is_some() {
        return;
    }
    let now = world.resource::<Clock>().now;
    till::hand_over(world, id, entity);
    let task = world.get::<CurrentTask>(entity);
    let idle = task.is_none();
    if task.is_some_and(|task| cannot_go_on(world, entity, task)) {
        interact::abort(world, id, entity, AbortReason::PlayerAborted);
    }
    if !is_checking_out(world, entity) {
        shop::return_goods(world, id, AbortReason::PlayerAborted);
    }
    gig::hand_over(world, id, entity);

    world.entity_mut(entity).insert(Autopilot { since: now });
    // Von Hand hat er höchstens den Plan für eine Vertretung.
    if world.get::<Role>(entity).is_none() {
        let seed = world.resource::<WorldSeed>().0;
        let plans = plan_role(world, entity).map(|role| DayPlans::from_now(seed, id, now, role));
        if let Some(plans) = plans {
            world.entity_mut(entity).insert(plans);
        }
        substitute::apply_plan(world, id, entity);
    }
    if let Some(&HouseholdMember(household)) = world.get::<HouseholdMember>(entity) {
        household::resume(world, household, now);
    }
    let pose = world.resource_mut::<SimInputs>().player_pose.take();
    if let Some(mut activity) = world.get_mut::<PlayerActivity>(entity) {
        activity.pose = None;
    }
    if idle {
        schedule_wake(world, id, entity, now);
    }
    // In der Schlange beginnt die Geduld eines Bewohners, im Schlaf gilt sein Weckreiz.
    renew_patience(world, id, entity);
    rewake_after_rate_change(world, entity);
    // Zuletzt, ohne die Pose: Als Fokus zählt sie nicht mehr. Ohne Pose hebt ihn
    // `assign_lod` wie jeden Bewohner.
    if let Some(pose) = pose
        && lod0_active(world)
    {
        let [x, eye, z] = world_to_mm(pose.position);
        lod::promote_at(world, id, entity, [x, eye - EYE_HEIGHT_MM, z]);
    }
}

/// Muss abbrechen, was der Spieler gerade tut?
///
/// - Seine Pose liegt nicht mehr im Raum. Das gilt auch von Hand, aber
///   `player::act` prüft es erst später im Tick, und dann steuert er sich nicht mehr.
/// - Er nimmt gerade Ware. Eine einzelne Wahl trägt keine Rückgabe, die Ware bliebe also
///   unbezahlt in der Hand. Ein Task des Autopilot, der nach kurzem Aus weiterläuft, hat
///   sie und geht danach zur Kasse.
fn cannot_go_on(world: &World, entity: Entity, task: &CurrentTask) -> bool {
    let left = super::place_of(world, entity) != Some(task.place);
    let chosen_by_hand = task.interaction_id() == Some(task.task_id.as_str());
    let takes = |e: &Effect| matches!(e, Effect::TakeGoods(_) | Effect::TakeGoodsForPantry { .. });
    left || chosen_by_hand
        && interaction(world, &task.task_id).is_some_and(|i| i.effects.iter().any(takes))
}

/// Steht er an der Kasse an, wartet er dort auf Personal oder zahlt er? Dann behält er
/// unbezahlte Ware; sie ist gleich bezahlt, oder der Abbruch gibt sie zurück.
fn is_checking_out(world: &World, entity: Entity) -> bool {
    let task = world.get::<CurrentTask>(entity);
    let running = task.and_then(CurrentTask::interaction_id);
    let pays = running
        .and_then(|id| interaction(world, id))
        .is_some_and(|i| i.effects.contains(&Effect::PayForGoods));
    pays || shop::is_queued(world, entity)
}

fn interaction<'w>(world: &'w World, id: &str) -> Option<&'w Interaction> {
    world.resource::<ObjectCatalog>().interactions.get(id)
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
