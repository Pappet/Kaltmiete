//! Einkaufen des Spielers (Notiz 0050): Ware nehmen, anstehen, bezahlen.
//!
//! Bewohner kaufen in einem Task ein, der die Rückgabe unbezahlter Ware als
//! Kompensation mitführt. Der Spieler geht selbst vom Regal zur Kasse und trägt die
//! Ware dazwischen ohne Task. Dafür gelten feste Regeln; jede gibt sie genau einmal
//! zurück:
//!
//! - Ein Task bricht ab, gleich warum (`execution::abort_task`), oder er bricht
//!   ohne laufenden Task ab.
//! - Er verlässt die Einheit des Betriebs.
//! - Der Laden schließt. Wer schon ansteht, wird noch bedient, solange Personal im
//!   Dienst ist.
//! - Er steht an und tut zu lange nichts ([`IDLE_SECONDS`]).

use super::interact::{PlayerEvent, PlayerEventKind, PlayerEvents, abort};
use super::{Player, PlayerActivity, by_hand, place_of};
use crate::ai::{PlaceIndex, Routes, agent_access};
use crate::economy::{AccountDirectory, AccountId, interaction_price};
use crate::execution::{AbortReason, CurrentTask, TaskChoice, TaskPhase};
use crate::goods::{
    ActorInWorld, GoodsCatalog, Item, ItemStatus, Items, ObjectInWorld, ReturnCause, gross_price,
    return_all_unpaid, unpaid_price,
};
use crate::objects::{InteractionError, ObjectIndex};
use crate::queues::{customer_failure, is_full, select_queue};
use crate::tasks::{Binding, TaskCatalog};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, Interaction, StepDef};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, PlaceId, TimeScale};
use std::collections::BTreeMap;

/// So lange darf der Spieler in der Schlange nichts tun, in Echtsekunden bei 1×
/// (Umsetzungsplan, Randfall-Regel 4). Gerechnet wird in Ticks ([`idle_ticks`]).
pub const IDLE_SECONDS: u32 = 30;

/// [`IDLE_SECONDS`] in Ticks der Stufe 1×.
pub fn idle_ticks() -> u64 {
    let per_second = TimeScale::X1.ticks_per_real_second();
    u64::from(IDLE_SECONDS * per_second.expect("1× hat ein festes Tempo"))
}

/// Betrieb, dem die Einheit am Ort des Spielers gehört.
fn business_here(world: &World, player: Entity) -> Option<&AccountId> {
    let place = place_of(world, player)?;
    let directory = world.resource::<AccountDirectory>();
    directory.business_by_place.get(&place)
}

/// Darf der Spieler den unbezahlten Posten tragen? Nur in der Einheit des Betriebs,
/// dem er gehört.
pub(crate) fn may_carry(world: &World, player: Entity, item: &Item) -> bool {
    item.owner.is_some() && item.owner.as_ref() == business_here(world, player)
}

pub(super) fn carries_unpaid(world: &World, id: AgentId) -> bool {
    let mut carried = world.resource::<Items>().carried_by(id);
    carried.any(|(_, item)| matches!(item.status, ItemStatus::Unpaid { .. }))
}

pub(super) fn is_queued(world: &World, player: Entity) -> bool {
    let task = world.get::<CurrentTask>(player);
    task.is_some_and(|t| matches!(t.phase, TaskPhase::Queued { .. }))
}

/// Steht der Spieler an oder trägt er unbezahlte Ware? Dann rechnet `run_until`
/// jeden Tick: Ladenschluss, Dienstende und Untätigkeit hängen an der Uhr und
/// haben keine eigene Weckung.
pub(crate) fn is_shopping(world: &World) -> bool {
    world
        .get_resource::<Player>()
        .filter(|p| by_hand(world, p.entity))
        .is_some_and(|p| carries_unpaid(world, p.id) || is_queued(world, p.entity))
}

/// Setzt die Regeln am Ende seines Zugs durch.
pub(super) fn enforce(world: &mut World, id: AgentId, player: Entity) {
    let queued = is_queued(world, player);
    if !queued && !carries_unpaid(world, id) {
        return;
    }
    let now = world.resource::<Clock>().now;
    if queued
        && world
            .get::<PlayerActivity>(player)
            .is_some_and(|a| now.ticks() >= a.last.ticks() + idle_ticks())
    {
        abort(world, id, player, AbortReason::PlayerIdle);
        return;
    }
    let left = world.resource::<Items>().carried_by(id).any(|(_, i)| {
        matches!(i.status, ItemStatus::Unpaid { .. }) && !may_carry(world, player, i)
    });
    if left {
        return_goods(world, id, AbortReason::PlayerAborted);
        return;
    }
    if shop_open(world, player) {
        return;
    }
    // Geschlossen. Mit laufendem Task steht er an, wird bedient oder nimmt gerade
    // ein letztes Stück; das endet von selbst. Ohne Personal bedient ihn niemand.
    let staffed = business_here(world, player)
        .is_some_and(|account| crate::business::staffed_now(world, account, now));
    if queued && !staffed {
        abort(world, id, player, AbortReason::ShopClosing);
    } else if world.get::<CurrentTask>(player).is_none() {
        return_goods(world, id, AbortReason::ShopClosing);
    }
}

/// Darf in der Einheit am Ort des Spielers jetzt noch Kundschaft etwas beginnen?
/// Gefragt sind alle Räume: Steht er im Lager, ist der Laden deshalb nicht zu.
fn shop_open(world: &World, player: Entity) -> bool {
    let Some(place) = place_of(world, player) else {
        return false;
    };
    let access = AccessContext {
        time: Some(world.resource::<Clock>().now),
        purpose: AccessPurpose::Activity,
        ..agent_access(world, player)
    };
    let places = world.resource::<PlaceIndex>();
    let rooms = places.places_in_unit(place);
    rooms.into_iter().any(|p| places.can_enter(p, &access))
}

/// Gibt alle unbezahlte Ware zurück und meldet es. Ohne Ware passiert nichts.
pub(super) fn return_goods(world: &mut World, id: AgentId, reason: AbortReason) {
    let at = world.resource::<Clock>().now;
    for r in return_all_unpaid(world, id, ReturnCause::Aborted(reason)) {
        world.resource_mut::<PlayerEvents>().push(PlayerEvent {
            at,
            object: r.display,
            interaction: String::new(),
            kind: PlayerEventKind::GoodsReturned {
                good: r.good,
                qty: r.qty,
                reason,
            },
        });
    }
}

/// Der Task zum Anstehen, wenn im Raum eine Schlange für `interaction` steht.
/// `started` ist das Ergebnis der Prüfung ohne Schlange: Belegte Slots stören
/// dann nicht, alles andere schon. `None` ohne Schlange.
pub(super) fn queued_task(
    world: &World,
    player: Entity,
    (object, place): (ObjectId, PlaceId),
    interaction: &str,
    started: &Result<String, InteractionError>,
) -> Result<Option<TaskChoice>, InteractionError> {
    let Some((task_id, input)) = checkout_task(world, interaction) else {
        return Ok(None);
    };
    let access = agent_access(world, player);
    let routes = Routes::direct(world.resource::<PlaceIndex>(), &access);
    let now = world.resource::<Clock>().now;
    let Some((queue, queue_place, _)) = select_queue(
        world,
        place,
        now,
        Binding::Place(place),
        interaction,
        &routes,
    ) else {
        return Ok(None);
    };
    // Die Suche geht durch die ganze Einheit; losschicken darf ihn niemand.
    if queue_place != place {
        return Ok(None);
    }
    match started {
        Ok(_) => {}
        Err(
            InteractionError::SlotOccupied { .. }
            | InteractionError::SlotReserved { .. }
            | InteractionError::QueueAhead { .. },
        ) => {
            // Die Belegung verdeckt, ob er überhaupt bezahlen kann.
            let id = world.get::<crate::components::Agent>(player).map(|a| a.id);
            let failure = |id| customer_failure(world, place, interaction, id, Some(object));
            if let Some(error) = id.and_then(failure) {
                return Err(error);
            }
        }
        Err(error) => return Err(error.clone()),
    }
    if is_full(world, queue) {
        return Err(InteractionError::QueueAhead { queue });
    }
    Ok(Some(TaskChoice {
        task_id,
        bindings: BTreeMap::from([(input, Binding::Place(place))]),
        first_target: None,
    }))
}

/// Baustein aus `tasks.ron`, der für `interaction` ansteht: erster Schritt
/// `Queue`, genau eine Eingabe. Liefert Task-ID und Name der Eingabe.
fn checkout_task(world: &World, interaction: &str) -> Option<(String, String)> {
    let tasks = &world.resource::<TaskCatalog>().tasks;
    tasks
        .values()
        .find_map(|spec| match spec.def.steps.first() {
            Some(StepDef::Queue { serves, .. }) if serves == interaction => {
                let [input] = spec.def.inputs.as_slice() else {
                    return None;
                };
                Some((spec.def.id.clone(), input.clone()))
            }
            _ => None,
        })
}

/// Was `interaction` an `object` den Spieler jetzt kostet, mit Pfand.
pub(super) fn price(
    world: &World,
    player: Entity,
    object: ObjectId,
    interaction: &Interaction,
) -> Money {
    let catalog = world.resource::<GoodsCatalog>();
    let taken = interaction.effects.iter().filter_map(|e| match e {
        Effect::TakeGoods(good) | Effect::TakeGoodsForPantry { good, .. } => {
            gross_price(catalog, good).ok()
        }
        _ => None,
    });
    let mut sum: Money = taken.sum();
    sum += interaction_price(&interaction.effects);
    let pays = interaction.effects.contains(&Effect::PayForGoods);
    if pays
        && let Some(&entity) = world.resource::<ObjectIndex>().0.get(&object)
        && let Some(actor) = ActorInWorld::of(world, player, &[])
        && let Some(object) = ObjectInWorld::of(world, entity, interaction)
    {
        sum += unpaid_price(&actor.view(), &object.view(), catalog);
    }
    sum
}

/// Zuschlag auf die Dauer für das Leergut, das er gerade abgeben könnte.
pub(super) fn extra_ticks(
    world: &World,
    player: Entity,
    object: ObjectId,
    interaction: &Interaction,
) -> u64 {
    if interaction.per_item.is_none() {
        return 0;
    }
    let object = world.resource::<ObjectIndex>().0.get(&object);
    object
        .and_then(|&o| crate::goods::plan_in_world(world, player, o, interaction).ok())
        .map_or(0, |plan| crate::goods::extra_ticks(interaction, &plan))
}

#[cfg(test)]
mod tests;
