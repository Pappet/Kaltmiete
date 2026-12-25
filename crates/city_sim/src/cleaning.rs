//! Stadtreinigung (Issue #79, Notiz 0046): ein System der Außenwelt ohne
//! Agenten und ohne Geldfluss, täglich um 04:00.
//!
//! Der Tick steht schon in `scheduler::PERIODIC_TICKS`; der Ereignissprung
//! hält dort immer an. Eigener Zustand entsteht nicht.

use crate::ai::PlaceIndex;
use crate::goods::carry::ItemRules;
use crate::goods::loose::{disown, is_public, room_limit};
use crate::goods::{DepartReason, ItemChange, ItemLocation, Items};
use crate::item_actions::locked_by;
use crate::objects::{ObjectCatalog, ObjectIndex, SmartObject};
use crate::world::Clock;
use bevy_ecs::prelude::World;
use city_content::PlaceCategory;
use city_core::{ItemId, SimTime};
use std::collections::BTreeSet;

/// 04:00 in Ticks ab Mitternacht.
pub const CLEANING_TICK_OF_DAY: u64 = 4 * SimTime::TICKS_PER_HOUR;

/// Räumt lose Gegenstände und leert Mülleimer, in dieser Reihenfolge:
///
/// 1. Herrenloses in Außenzonen, dessen Räumfrist um ist.
/// 2. Über den Obergrenzen (je öffentlichem Raum, dann alle zusammen) das
///    älteste Herrenlose, bis die Grenze hält.
/// 3. Eigenes in öffentlichen Räumen, dessen Räumfrist um ist, wird
///    herrenlos. Weil das zuletzt kommt, räumt es erst der nächste Morgen.
/// 4. An den Tagen `bin_days` alles Herrenlose in öffentlichen Behältern.
///
/// Geräumtes ist ein Abgang „Entsorgung“. Gesperrte Gegenstände
/// (`item_actions::locked_by`) kommen erst am nächsten Tag dran.
pub fn city_cleaning(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if now.tick_of_day() != CLEANING_TICK_OF_DAY {
        return;
    }
    let changes = plan_cleaning(world, now);
    if changes.is_empty() {
        return;
    }
    let applied = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(applied.is_ok(), "Stadtreinigung abgelehnt: {applied:?}");
}

fn plan_cleaning(world: &World, now: SimTime) -> Vec<ItemChange> {
    let items = world.resource::<Items>();
    let places = world.resource::<PlaceIndex>();
    let rules = &world.resource::<ItemRules>().0;
    let deadline = u64::from(rules.clear_after_days) * SimTime::TICKS_PER_DAY;
    let expired = |since: SimTime| since + deadline <= now;

    let mut cleared: BTreeSet<ItemId> = BTreeSet::new();
    let mut disowned = Vec::new();
    // Alle öffentlichen Räume zusammen: was nach den Grenzen je Raum liegen
    // bleibt, und was davon noch geräumt werden darf.
    let mut public_total = 0;
    let mut public_ownerless = Vec::new();
    for (room, count) in items.loose_rooms() {
        let Some(place) = places.meta(room) else {
            continue;
        };
        let outdoor = matches!(place.category, PlaceCategory::Outdoor(_));
        let public = is_public(place);
        if !outdoor && !public {
            continue;
        }
        let mut left = count;
        let mut ownerless = Vec::new();
        for (id, item) in items.loose_in(room) {
            let ItemLocation::Loose { since, .. } = item.location else {
                continue;
            };
            if locked_by(world, id).is_some() {
                continue;
            }
            if item.owner.is_some() {
                if public && expired(since) {
                    disowned.push(disown(id, item));
                }
            } else if outdoor && expired(since) {
                cleared.insert(id);
                left -= 1;
            } else {
                ownerless.push((since, id));
            }
        }
        if !public {
            continue;
        }
        let surplus = left.saturating_sub(room_limit(rules, true) as usize);
        let taken = take_oldest(&mut ownerless, surplus, &mut cleared);
        public_total += left - taken;
        public_ownerless.append(&mut ownerless);
    }
    let surplus = public_total.saturating_sub(rules.max_loose_public_total as usize);
    take_oldest(&mut public_ownerless, surplus, &mut cleared);
    if rules.bin_days.contains(&now.weekday()) {
        cleared.extend(bin_contents(world));
    }

    let depart = |item| ItemChange::Depart {
        item,
        reason: DepartReason::Disposal,
    };
    cleared.into_iter().map(depart).chain(disowned).collect()
}

/// Herrenlose, nicht gesperrte Posten in öffentlichen Behältern.
fn bin_contents(world: &World) -> Vec<ItemId> {
    let items = world.resource::<Items>();
    let types = &world.resource::<ObjectCatalog>().objects;
    let public = |entity| {
        let object = world.get::<SmartObject>(entity)?;
        let container = types.get(&object.type_id)?.container.as_ref()?;
        container.public.then_some(object.id)
    };
    let bins = world.resource::<ObjectIndex>().0.values();
    bins.filter_map(|&entity| public(entity))
        .flat_map(|bin| items.in_object(bin))
        .filter(|&(id, item)| item.owner.is_none() && locked_by(world, id).is_none())
        .map(|(id, _)| id)
        .collect()
}

/// Verschiebt höchstens `n` Gegenstände aus `from` nach `cleared`, die
/// ältesten zuerst, bei Gleichstand die kleinere ID. Liefert ihre Zahl.
fn take_oldest(
    from: &mut Vec<(SimTime, ItemId)>,
    n: usize,
    cleared: &mut BTreeSet<ItemId>,
) -> usize {
    let n = n.min(from.len());
    from.sort_unstable();
    cleared.extend(from.drain(..n).map(|(_, id)| id));
    n
}

#[cfg(test)]
mod tests;
