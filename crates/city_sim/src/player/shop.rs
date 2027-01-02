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
//!
//! Was es nur am Platz gibt ([`SERVING_TAG`], Notiz 0108), nimmt er auch bezahlt nicht mit:
//! Verlässt er den Laden oder schließt der, bleibt es stehen und wird abgeräumt.

use super::interact::{PlayerEvent, PlayerEventKind, PlayerEvents, abort};
use super::{NO_OBJECT, Player, PlayerActivity, by_hand, place_of};
use crate::ai::{PlaceIndex, Routes, agent_access};
use crate::economy::{AccountDirectory, AccountId, interaction_price};
use crate::execution::{AbortReason, CurrentTask, TaskChoice, TaskPhase};
use crate::goods::{
    ActorInWorld, DepartReason, GoodsCatalog, Item, ItemChange, ItemStatus, Items, ObjectInWorld,
    ReturnCause, gross_price, return_all_unpaid, unpaid_price,
};
use crate::objects::{InteractionError, ObjectCatalog, ObjectIndex};
use crate::queues::{customer_failure, is_full, select_queue};
use crate::tasks::{Binding, TaskCatalog};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, Interaction, SERVING_TAG, StepDef};
use city_core::rules::Effect;
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, TimeScale};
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

/// Bezahltes, das es nur am Platz gibt, mit Warentyp und Stückzahl.
fn servings(world: &World, id: AgentId) -> Vec<(ItemId, String, u32)> {
    let catalog = world.resource::<GoodsCatalog>();
    let carried = world.resource::<Items>().carried_by(id);
    carried
        .filter(|(_, i)| !matches!(i.status, ItemStatus::Unpaid { .. }))
        .filter(|(_, i)| catalog.has_tag(&i.good, SERVING_TAG))
        .map(|(item, i)| (item, i.good.clone(), i.qty))
        .collect()
}

/// Räumt ab, was er stehen lässt. Was er gerade verzehrt, darf er auch nach Ladenschluss zu Ende
/// bringen, wie anderes Essen am Platz.
fn clear_servings(world: &mut World, id: AgentId, player: Entity) {
    if world.get::<CurrentTask>(player).is_some() {
        return;
    }
    let left = servings(world, id);
    if left.is_empty() {
        return;
    }
    let sold_here = |good: &String| {
        let business = business_here(world, player);
        let catalog = &world.resource::<crate::business::BusinessCatalog>().0;
        business
            .and_then(|b| catalog.get(b))
            .is_some_and(|spec| spec.def.assortment.iter().any(|o| o.good == *good))
    };
    let open = shop_open(world, player);
    let gone: Vec<_> = left
        .into_iter()
        .map(|(item, good, qty)| {
            let here = sold_here(&good);
            (item, good, qty, here)
        })
        .filter(|&(.., here)| !(here && open))
        .collect();
    let at = world.resource::<Clock>().now;
    for (item, good, qty, closing) in gone {
        let change = ItemChange::Depart {
            item,
            reason: DepartReason::Disposal,
        };
        if world.resource_mut::<Items>().apply(&[change]).is_err() {
            continue;
        }
        world.resource_mut::<PlayerEvents>().push(PlayerEvent {
            at,
            object: NO_OBJECT,
            interaction: String::new(),
            kind: PlayerEventKind::ServingLeft { good, qty, closing },
        });
    }
}

/// Könnte es mit dem Getränk, das `interaction` ihm gibt, zu viel werden? Gerechnet mit allem,
/// was er schon trägt, und damit, dass er so schnell trinkt, wie es geht.
pub(super) fn too_much(world: &World, player: Entity, interaction: &Interaction) -> bool {
    let goods = &world.resource::<GoodsCatalog>().goods;
    let mut taken = interaction.effects.iter().filter_map(|e| match e {
        Effect::TakeGoods(good) => goods.get(good).filter(|g| g.alcohol > 0),
        _ => None,
    });
    let Some(good) = taken.next() else {
        return false;
    };
    let id = world.get::<crate::components::Agent>(player).map(|a| a.id);
    let carried: u32 = (id.into_iter())
        .flat_map(|id| world.resource::<Items>().carried_by(id))
        .filter_map(|(_, i)| Some(u32::from(goods.get(&i.good)?.alcohol) * i.qty))
        .sum();
    let drinks = |i: &&Interaction| {
        let mut effects = i.effects.iter();
        effects.any(|e| matches!(e, Effect::ConsumeTag(tag) if good.tags.contains(tag)))
    };
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let quickest = interactions.values().filter(drinks);
    let quickest = quickest.map(|i| i.duration.min_ticks()).min();
    let glasses = u32::from(good.alcohol) + carried;
    crate::status::would_overdo(world, player, glasses, quickest.unwrap_or_default())
}

/// Steht der Spieler an oder trägt er unbezahlte Ware? Dann rechnet `run_until`
/// jeden Tick: Ladenschluss, Dienstende und Untätigkeit hängen an der Uhr und
/// haben keine eigene Weckung.
pub(crate) fn is_shopping(world: &World) -> bool {
    world
        .get_resource::<Player>()
        .filter(|p| by_hand(world, p.entity))
        .is_some_and(|p| {
            carries_unpaid(world, p.id)
                || is_queued(world, p.entity)
                || !servings(world, p.id).is_empty()
        })
}

/// Setzt die Regeln am Ende seines Zugs durch.
pub(super) fn enforce(world: &mut World, id: AgentId, player: Entity) {
    clear_servings(world, id, player);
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

#[cfg(test)]
mod pub_tests;
