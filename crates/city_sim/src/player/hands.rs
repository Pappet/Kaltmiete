//! Gegenstände in den Händen des Spielers (Issue #177, Notiz 0081): `Intent::UseItem`.
//!
//! Es gilt derselbe Vertrag wie für Bewohner (`item_actions`): Tragregeln, Eigentum,
//! Reservierungen, Obergrenzen. Dazu kommt nur, was ein Mensch vor dem Bildschirm braucht:
//!
//! - **Reichweite:** höchstens [`REACH_MM`] vom Fuß zum Gegenstand, zum Behälter und zu der
//!   Stelle, an die er etwas legt. Bewohner gehen hin, den Spieler schickt niemand.
//! - **Ablagepose:** Er wählt sie. Wo nichts liegen kann, kommt der Gegenstand an den
//!   nächsten freien Punkt in Reichweite (`ground`).
//! - **Vorher fragen:** `SimWorld::player_item_option` rechnet dieselbe Prüfung, ohne zu greifen.
//! - **Sofort:** Alle Griffe wirken im selben Tick, wie die Kisten aus Notiz 0066. Nur
//!   Verzehren dauert und läuft als Task mit einem Schritt.

use super::interact::{PlayerEvent, PlayerEventKind, PlayerEvents};
use super::{NO_OBJECT, Player, by_hand, place_of};
use crate::ai::{PlaceIndex, agent_access, agent_access_without_job};
use crate::execution::{BeginOutcome, CurrentTask, TaskChoice, begin_task};
use crate::goods::ground::{self, Ground};
use crate::goods::loose::LoosePose;
use crate::goods::{GoodsError, GoodsPlan, ItemChange, ItemLocation, Items};
use crate::intents::{HandAction, SimInputs};
use crate::item_actions::{interaction_with_effect, locked_by, plan_at_pose};
use crate::objects::{InteractionError, ObjectIndex, SmartObject};
use crate::scheduler::AgentIndex;
use crate::tasks::{Binding, OBJECT_BINDING, StepTarget};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, ExecutionMode, Interaction, ItemsBalance};
use city_core::geom::world_to_mm;
use city_core::rules::Effect;
use city_core::{AgentId, ItemAction, ItemId, Money, ObjectId, PlaceId};
use std::collections::BTreeMap;

/// So weit reicht der Spieler, vom Fuß aus gemessen, in mm. Das Fadenkreuz trifft ebenso weit
/// vom Auge aus, am Boden also nur gut einen Meter vor ihm.
pub const REACH_MM: i32 = 2_000;

impl HandAction {
    /// Die Wirkung, an der die Interaktion im Content zu erkennen ist.
    fn effect(self) -> Effect {
        match self {
            Self::PickUp => Effect::PickUpItem,
            Self::PutDown { .. } => Effect::PutDownItem { give_up: false },
            Self::Discard { .. } => Effect::PutDownItem { give_up: true },
            Self::Stow => Effect::StowItem,
            Self::PutInto { .. } => Effect::PutItemInto,
            Self::Consume => Effect::ConsumeItem,
        }
    }

    fn container(self) -> Option<ObjectId> {
        match self {
            Self::PutInto { container } => Some(container),
            _ => None,
        }
    }

    /// Wohin er ihn legen will.
    fn pose(self) -> Option<LoosePose> {
        match self {
            Self::PutDown { pose } | Self::Discard { pose } => Some(pose),
            _ => None,
        }
    }
}

/// Führt den Griff aus und antwortet dem Spieler. Was nicht geht, ändert nichts.
pub(super) fn use_item(
    world: &mut World,
    id: AgentId,
    player: Entity,
    item: ItemId,
    action: HandAction,
) {
    let interaction = interaction_with_effect(world, &action.effect()).cloned();
    let result = match &interaction {
        Some(interaction) => perform(world, id, player, item, action, interaction),
        None => Err(InteractionError::UnknownInteraction(format!("{action:?}"))),
    };
    let kind = match result {
        Ok(Done::Now) => PlayerEventKind::ItemUsed { item },
        // Der Task antwortet selbst (`interact::note_task_event`).
        Ok(Done::Begun) => return,
        Err(error) => PlayerEventKind::ItemRejected { item, error },
    };
    let at = world.resource::<Clock>().now;
    world.resource_mut::<PlayerEvents>().push(PlayerEvent {
        at,
        object: action.container().unwrap_or(NO_OBJECT),
        interaction: interaction.map(|i| i.id).unwrap_or_default(),
        kind,
    });
}

enum Done {
    Now,
    Begun,
}

fn perform(
    world: &mut World,
    id: AgentId,
    player: Entity,
    item: ItemId,
    action: HandAction,
    interaction: &Interaction,
) -> Result<Done, InteractionError> {
    let plan = check(world, id, player, item, action, interaction)?;
    if action != HandAction::Consume {
        let applied = world.resource_mut::<Items>().apply(&plan.changes);
        return match applied {
            Ok(_) => Ok(Done::Now),
            Err(error) => {
                debug_assert!(false, "Plan des Spielers abgelehnt: {error}");
                Err(InteractionError::Goods(GoodsError::ItemGone))
            }
        };
    }
    let choice = TaskChoice {
        task_id: interaction.id.clone(),
        bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Item(item))]),
        first_target: Some(StepTarget::item(item, interaction.id.clone(), None)),
    };
    let access = agent_access(world, player);
    match begin_task(world, id, player, choice, &access) {
        BeginOutcome::Interacting { .. } => Ok(Done::Begun),
        _ => {
            debug_assert!(
                false,
                "`{}` nach bestandener Prüfung abgelehnt",
                interaction.id
            );
            Err(InteractionError::Goods(GoodsError::ItemGone))
        }
    }
}

/// Darf er das jetzt? Liefert den Plan mit der endgültigen Ablagepose.
fn check(
    world: &World,
    id: AgentId,
    player: Entity,
    item: ItemId,
    action: HandAction,
    interaction: &Interaction,
) -> Result<GoodsPlan, InteractionError> {
    if !by_hand(world, player) || world.get::<CurrentTask>(player).is_some() {
        return Err(InteractionError::AgentBusy(id));
    }
    let here = place_of(world, player).ok_or(InteractionError::AgentNotFound)?;
    let location = world.resource::<Items>().get(item).map(|i| i.location);
    let location = location.ok_or(InteractionError::Goods(GoodsError::ItemGone))?;
    let carried = matches!(location, ItemLocation::Carried { agent, .. } if agent == id);
    if !carried || action.container().is_some() || action.pose().is_some() {
        may_act_here(world, player, here)?;
    }
    let reach = Reach::of(world);
    match location {
        // Was ein anderer trägt, lehnt der Vertrag ab.
        ItemLocation::Carried { .. } => {}
        ItemLocation::Loose { room, pose, .. } => {
            if room != here || !reach.point(ground::point(pose)) {
                return Err(InteractionError::OutOfReach);
            }
        }
        ItemLocation::InObject { object } => reach.object(world, here, object)?,
    }
    if let Some(container) = action.container() {
        reach.object(world, here, container)?;
    }
    if let Some(by) = locked_by(world, item).filter(|&by| by != id) {
        return Err(InteractionError::ItemReserved { item, by });
    }
    let pose = match action.pose() {
        None => None,
        Some(wanted) if !reach.point(ground::point(wanted)) => {
            return Err(InteractionError::OutOfReach);
        }
        Some(wanted) => Some(
            reach
                .free_spot(world, here, wanted)
                .ok_or(InteractionError::Goods(GoodsError::PlaceFull))?,
        ),
    };
    plan_at_pose(
        world,
        player,
        interaction,
        ExecutionMode::PlayerAuto,
        item,
        action.container(),
        pose,
    )
}

impl SimWorld {
    /// Was [`Intent::UseItem`](city_core::Intent::UseItem) jetzt ergäbe, ohne etwas zu ändern:
    /// beim Ablegen und Wegwerfen die Pose, an die der Gegenstand käme, sonst `None`, und als
    /// Fehler den Grund der Absage. Für Hinweis und Vorschau der Ansicht.
    ///
    /// Gerechnet wird mit der zuletzt gesendeten Pose des Spielers.
    pub fn player_item_option(
        &self,
        item: ItemId,
        action: ItemAction,
    ) -> Result<Option<LoosePose>, InteractionError> {
        let (world, action) = (self.world(), HandAction::from(action));
        let id = self.player().ok_or(InteractionError::AgentNotFound)?;
        let player = world.resource::<AgentIndex>().0.get(&id).copied();
        let player = player.ok_or(InteractionError::AgentNotFound)?;
        let interaction = interaction_with_effect(world, &action.effect())
            .ok_or_else(|| InteractionError::UnknownInteraction(format!("{action:?}")))?;
        let plan = check(world, id, player, item, action, interaction)?;
        Ok(plan.changes.iter().find_map(|change| match change {
            ItemChange::Move {
                to: ItemLocation::Loose { pose, .. },
                ..
            } => Some(*pose),
            _ => None,
        }))
    }
}

/// Dieselbe Regel wie für eine Wahl an einem Objekt: In einer fremden Wohnung oder im
/// geschlossenen Laden beginnt er nichts Neues.
fn may_act_here(world: &World, player: Entity, here: PlaceId) -> Result<(), InteractionError> {
    let access = AccessContext {
        time: Some(world.resource::<Clock>().now),
        purpose: AccessPurpose::Activity,
        ..agent_access_without_job(world, player)
    };
    let allowed = world.resource::<PlaceIndex>().can_enter(here, &access);
    allowed
        .then_some(())
        .ok_or(InteractionError::RoomInaccessible)
}

/// Was der Spieler von seinem Standpunkt aus erreicht. Ohne Pose nichts: Die Simulation weiß
/// dann nur, in welchem Raum er ist.
struct Reach<'w> {
    foot: Option<[i32; 2]>,
    ground: &'w Ground,
}

impl<'w> Reach<'w> {
    fn of(world: &'w World) -> Self {
        let pose = world.resource::<SimInputs>().player_pose;
        Self {
            foot: pose.map(|p| {
                let [x, _, z] = world_to_mm(p.position);
                [x, z]
            }),
            ground: world.resource::<Ground>(),
        }
    }

    fn point(&self, at: [i32; 2]) -> bool {
        self.foot
            .is_some_and(|foot| ground::within(foot, at, REACH_MM))
    }

    fn object(
        &self,
        world: &World,
        here: PlaceId,
        object: ObjectId,
    ) -> Result<(), InteractionError> {
        let entity = world.resource::<ObjectIndex>().0.get(&object);
        let place = entity
            .and_then(|&e| world.get::<SmartObject>(e))
            .map(|o| o.place);
        let place = place.ok_or(InteractionError::ObjectNotFound)?;
        let near = self
            .foot
            .is_some_and(|foot| self.ground.reaches_object(foot, object, REACH_MM));
        (place == here && near)
            .then_some(())
            .ok_or(InteractionError::OutOfReach)
    }

    fn free_spot(&self, world: &World, here: PlaceId, wanted: LoosePose) -> Option<LoosePose> {
        let near = self.foot.map(|foot| (foot, REACH_MM));
        self.ground.nearest_free(here, wanted, margin(world), near)
    }
}

fn margin(world: &World) -> u32 {
    let rules: &ItemsBalance = &world.resource::<crate::goods::ItemRules>().0;
    rules.drop_margin_cm
}

/// Sagt dem Spieler, was der Automat gezahlt hat. Bei Bewohnern und im Autopilot nichts.
pub(crate) fn note_deposit(world: &mut World, agent: Entity, amount: Money) {
    super::job::answer(world, agent, PlayerEventKind::DepositPaid { amount });
}

/// Freier Punkt für etwas, das der Autopilot an `wanted` ablegen will. Für Bewohner gibt es
/// keinen: Ihr Punkt bleibt, wie er gezogen ist.
pub(crate) fn settled_pose(
    world: &World,
    agent: AgentId,
    place: PlaceId,
    wanted: LoosePose,
) -> LoosePose {
    let player = world.get_resource::<Player>().filter(|p| p.id == agent);
    let ground = player.and_then(|_| world.get_resource::<Ground>());
    let free = ground.and_then(|g| g.nearest_free(place, wanted, margin(world), None));
    free.unwrap_or(wanted)
}

#[cfg(test)]
mod tests;
