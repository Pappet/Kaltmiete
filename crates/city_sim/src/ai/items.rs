//! Gegenstände in der Aktionswahl (Issue #79): Vergessenes heimholen und die
//! Schätzung von Schritten an einem Gegenstand.
//!
//! Implizite Kandidaten gibt es nur fürs Aufheben und nur für lose
//! Gegenstände des eigenen Haushalts außerhalb der eigenen Wohnung. Zu Hause
//! bleibt Abgelegtes liegen, sonst höbe es der Haushalt gleich wieder auf.
//! Fremdes ist nie ein Kandidat, Herrenloses nur über einen Task.

use super::*;
use crate::goods::{GoodsCatalog, Items};
use crate::item_actions::{ItemPlace, ItemTarget, interaction_at_item, plan_at, select_container};
use crate::objects::ObjectIndex;
use city_content::{Interaction, item_effect};
use city_core::rules::Effect;

/// Hängt je losem Gegenstand des eigenen Haushalts an den Orten `candidates`
/// das Aufheben an. Dieselben Prüfungen wie für Objekte: Weg, Zugang bei
/// Ankunft, Aufbruch zur Schicht, Vertrag, Reservierung anderer.
pub(super) fn score_loose_items(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    curves: &NeedCurves,
    candidates: &[(PlaceId, CandidateTier)],
    out: &mut Vec<CandidateScore>,
) {
    let items = world.resource::<Items>();
    let (Some(here), Some(household)) = (view.location, &view.household) else {
        return;
    };
    if items.loose_rooms().next().is_none() {
        return;
    }
    let mut interactions = world.resource::<ObjectCatalog>().interactions.values();
    let Some(interaction) = interactions.find(|i| item_effect(i) == Some(&Effect::PickUpItem))
    else {
        return;
    };
    let home = view.known.and_then(|k| k.home);
    let home = home.map(|home| places.places_in_unit(home));
    for &(place, tier) in candidates {
        if home.as_ref().is_some_and(|unit| unit.contains(&place)) {
            continue;
        }
        let mut own = items
            .loose_in(place)
            .filter(|(_, item)| item.owner.as_ref() == Some(household))
            .peekable();
        if own.peek().is_none() {
            continue;
        }
        let Some(route_ticks) = view.routes(places).ticks(here, place) else {
            continue;
        };
        let arrival = view.now + route_ticks;
        let end = arrival + interaction.duration.max_ticks();
        if !admits_activity(view, places, place, arrival)
            || view.must_leave_before(end)
            || view.misses_moving_out(places, place, end)
        {
            continue;
        }
        for (id, _) in own {
            let actor = view.goods(view.money);
            let startable = ItemTarget::in_world(world, view.id, id)
                .ok()
                .and_then(|item| plan_at(world, interaction, &actor, &item, place, None))
                .is_some();
            if !startable {
                continue;
            }
            let target = StepTarget::item(id, interaction.id.clone(), None);
            let scored = score_task(
                view,
                curves,
                &interaction.advertises,
                &interaction.tags,
                false,
                false,
                None,
                household::base_urgency(world),
                CandidateScore {
                    object_id: target.object_id,
                    object_entity: target.object_entity,
                    interaction_id: target.interaction_id,
                    slot: target.slot,
                    item: target.item,
                    place,
                    tier,
                    route_ticks,
                    is_staff: view.is_staff(places, place),
                    need_terms: Vec::new(),
                    duty: 0.0,
                    route_cost: 0.0,
                    money_cost: 0.0,
                    plan_penalty: 0.0,
                    plan_bonus: 0.0,
                    preference: 0.0,
                    total: 0.0,
                    task_id: interaction.id.clone(),
                    bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Item(id))]),
                    claim_route_ticks: Some(route_ticks),
                    last_arrival: arrival,
                    duration_ticks: route_ticks + expected_ticks(interaction),
                    abort_penalty: view.abort_penalty(&interaction.id),
                    event_bonus: 0.0,
                    event: None,
                    status_bonus: 0.0,
                    free_at: None,
                },
            );
            if scored.total.is_finite()
                && has_occasion(view.decision, &scored, &interaction.advertises)
            {
                out.push(scored);
            }
        }
    }
}

/// Schätzt einen Schritt am Gegenstand `item`, beim Einlegen in den Behälter
/// `into` oder einen passenden in dessen Einheit, mit demselben Plan wie Start
/// und Abschluss gegen die erwartete Tasche.
/// Liefert, was danach vom Gegenstand da ist (Ziel von `bind`): seine ID oder
/// [`ItemId::ESTIMATED`], wenn erst der Abschluss sie vergibt.
#[allow(clippy::too_many_arguments)]
pub(super) fn estimate_item_step(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    matcher: InteractionMatch,
    item: ItemId,
    into: Option<Binding>,
    est: &mut TaskEstimate,
    claimable: bool,
) -> Option<Option<ItemId>> {
    let interaction = interaction_at_item(world, matcher, into.is_some())?;
    let found = expected_item(view, world, item, &est.held)?;
    let container = match into {
        None => None,
        Some(Binding::Object(object)) => Some(object),
        Some(Binding::Place(at)) => Some(select_container(
            world,
            interaction,
            &est.actor(view),
            &found,
            est.pos,
            est.clock,
            at,
            &view.routes(places),
        )?),
        Some(Binding::Item(_)) => return None,
    };
    let object = match found.at {
        ItemPlace::InContainer(object) => container.or(Some(object)),
        ItemPlace::Held(_) | ItemPlace::Loose(_) => container,
    };
    let place = match (object, found.at) {
        (Some(object), _) => binding_place(world, Binding::Object(object))?,
        (None, ItemPlace::Loose(room)) => room,
        (None, _) => est.pos,
    };
    let route = view
        .routes(places)
        .ticks_on_arrival(est.pos, place, est.clock)?;
    let plan = plan_at(world, interaction, &est.actor(view), &found, place, object)?;
    advance_estimate(view, places, est, interaction, place, route, 0, claimable)?;
    let left = left_after(world, interaction, &found, &plan.held_after);
    est.price += interaction_price(&interaction.effects);
    est.held = plan.held_after;
    if est.first.is_none() {
        let entity = |id| world.resource::<ObjectIndex>().0.get(&id).copied();
        let object = object.and_then(|id| Some((id, entity(id)?)));
        let target = StepTarget::item(item, interaction.id.clone(), object);
        est.first = Some((target, place));
    }
    Some(left)
}

/// Der Gegenstand `item` nach den bisher geschätzten Schritten: aus der
/// erwarteten Tasche, sonst aus der Welt.
fn expected_item(
    view: &AgentView,
    world: &World,
    item: ItemId,
    held: &[HeldGoods],
) -> Option<ItemTarget> {
    if item == ItemId::ESTIMATED {
        return ItemTarget::estimated(held);
    }
    if let Some(goods) = held.iter().find(|h| h.item == Some(item)) {
        return ItemTarget::held(goods);
    }
    // In der Welt noch getragen, in der Schätzung nicht mehr: schon weg.
    ItemTarget::in_world(world, view.id, item)
        .ok()
        .filter(|found| !matches!(found.at, ItemPlace::Held(_)))
}

/// Was nach `interaction` vom Gegenstand da ist, gebunden wie im Abschluss
/// ([`goods::GoodsPlan::bind_change`]).
fn left_after(
    world: &World,
    interaction: &Interaction,
    item: &ItemTarget,
    held_after: &[HeldGoods],
) -> Option<ItemId> {
    let whole = item.id.filter(|_| item.qty == 1);
    match item_effect(interaction)? {
        Effect::ConsumeItem => {
            let goods = &world.resource::<GoodsCatalog>().goods;
            let remains = goods.get(&item.good)?.remains.as_ref()?;
            held_after.last().filter(|h| h.good == *remains)?;
            Some(ItemId::ESTIMATED)
        }
        _ => Some(whole.unwrap_or(ItemId::ESTIMATED)),
    }
}
