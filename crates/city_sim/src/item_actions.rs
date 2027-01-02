//! Gegenstands-Interaktionen (`item.*`, Issue #79): Aufheben, Ablegen,
//! Wegwerfen, Einlegen, Umlagern und Verzehren.
//!
//! Ihr Ziel ist ein Gegenstand statt eines Slots. [`plan_item`] ist rein und
//! liefert denselben [`GoodsPlan`] wie die Waren-Effekte an Objekten;
//! Vertrag, Schätzung und Abschluss rechnen mit ihm. Jede Interaktion wirkt
//! auf ein Stück. Unbezahlte Ware ist für alles außer dem Umlagern gesperrt;
//! zurück geht sie nur über `goods::return_goods`.
//!
//! Die Ausführung nutzt [`target_at_item`] für das Ziel eines Schritts,
//! [`start`] statt `objects::start_or_join` und [`settle`] für den Abschluss.
//! Nur das Aufheben reserviert den Gegenstand, bis es fertig ist
//! (`reservations`).

use crate::ai::{Location, PlaceIndex, Routes};
use crate::components::Agent;
use crate::determinism::drop_rng;
use crate::economy::AccountId;
use crate::execution::{AbortReason, start_failure};
use crate::goods::carry::{self, ItemRules};
use crate::goods::ground;
use crate::goods::loose::{self, LoosePose};
use crate::goods::{
    ActorGoods, ActorInWorld, CarrySlot, GoodsCatalog, GoodsError, GoodsPlan, HeldGoods, Item,
    ItemChange, ItemLocation, ItemStatus, Items, Locks, task_items_in_world,
};
use crate::objects::{
    ActiveInteraction, InteractionError, ObjectCatalog, ObjectIndex, ObjectsByPlace, activate,
    check_agent_free, clamp_end, draw_duration_ticks,
};
use crate::reservations::Reservations;
use crate::scheduler::AgentRng;
use crate::tasks::{InteractionMatch, StepTarget};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::{Entity, World};
use city_content::{
    ContainerDef, ExecutionMode, GIG_CRATE_TAG, Interaction, ItemsBalance, item_effect,
};
use city_core::rules::{Condition, Effect, ItemOwnership};
use city_core::{AgentId, ItemId, ObjectId, PlaceId, SimTime};

/// Wo der Gegenstand aus der Sicht des Akteurs ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemPlace {
    /// Der Akteur trägt ihn.
    Held(CarrySlot),
    Loose(PlaceId),
    InContainer(ObjectId),
}

/// Der Gegenstand, auf den die Interaktion wirkt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemTarget {
    /// `None`: erwartete Ware in der Schätzung.
    pub id: Option<ItemId>,
    pub good: String,
    pub qty: u32,
    pub owner: Option<AccountId>,
    pub status: ItemStatus,
    pub at: ItemPlace,
}

impl ItemTarget {
    /// Gegenstand `id` aus der Welt. `ItemGone`, wenn es ihn nicht mehr gibt
    /// oder jemand anderes ihn trägt.
    pub(crate) fn in_world(world: &World, agent: AgentId, id: ItemId) -> Result<Self, GoodsError> {
        let item: &Item = world
            .resource::<Items>()
            .get(id)
            .ok_or(GoodsError::ItemGone)?;
        let at = match item.location {
            ItemLocation::Carried { agent: by, slot } if by == agent => ItemPlace::Held(slot),
            ItemLocation::Carried { .. } => return Err(GoodsError::ItemGone),
            ItemLocation::Loose { room, .. } => ItemPlace::Loose(room),
            ItemLocation::InObject { object } => ItemPlace::InContainer(object),
        };
        Ok(Self {
            id: Some(id),
            good: item.good.clone(),
            qty: item.qty,
            owner: item.owner.clone(),
            status: item.status,
            at,
        })
    }

    /// Der zuletzt erwartete Posten einer Schätzung (`ItemId::ESTIMATED`).
    pub fn estimated(held: &[HeldGoods]) -> Option<Self> {
        let expected = held.iter().rfind(|h| h.item.is_none() && h.from_task)?;
        Self::held(expected)
    }

    /// Ein Posten beim Akteur; `None` für Ware, die in einem Objekt liegt.
    pub(crate) fn held(goods: &HeldGoods) -> Option<Self> {
        Some(Self {
            id: goods.item,
            good: goods.good.clone(),
            qty: goods.qty,
            owner: goods.owner.clone(),
            status: goods.status,
            at: ItemPlace::Held(goods.slot?),
        })
    }

    /// Eigentum aus der Sicht des Haushalts `household`. Ohne Haushalt ist
    /// nichts eigen; fremd ist jeder andere Haushalt und jeder Betrieb.
    pub fn ownership(&self, household: Option<&AccountId>) -> ItemOwnership {
        match &self.owner {
            None => ItemOwnership::Ownerless,
            owner if owner.as_ref() == household => ItemOwnership::OwnHousehold,
            Some(_) => ItemOwnership::Foreign,
        }
    }
}

/// Behälter am Ort des Akteurs.
#[derive(Clone, Copy, Debug)]
pub struct ContainerView<'a> {
    pub object: ObjectId,
    pub def: &'a ContainerDef,
    /// Belegtes Volumen.
    pub used: u32,
}

/// Was der Plan über den Ort des Akteurs wissen muss.
#[derive(Clone, Copy, Debug)]
pub struct ItemSpot<'a> {
    pub place: PlaceId,
    /// Öffentlich im Sinne von [`loose::is_public`].
    pub public: bool,
    /// Hat der Ort einen Grundriss? Die Außenwelt hat keinen.
    pub has_floor: bool,
    /// Lose Gegenstände an diesem Ort.
    pub loose_here: u32,
    /// Lose Gegenstände in allen öffentlichen Räumen.
    pub loose_public: u32,
    pub limits: &'a ItemsBalance,
    /// Ablagepose; `None` in der Schätzung.
    pub pose: Option<LoosePose>,
    pub container: Option<ContainerView<'a>>,
}

impl<'a> ItemSpot<'a> {
    /// Der Ort `place` in der Welt. Ein `container` an einem anderen Ort
    /// zählt nicht.
    fn at(world: &'a World, place: PlaceId, container: Option<ObjectId>) -> Option<Self> {
        let meta = world.resource::<PlaceIndex>().meta(place)?;
        Some(Self {
            place,
            public: loose::is_public(meta),
            has_floor: meta.rect.is_some(),
            loose_here: world.resource::<Items>().loose_in(place).count() as u32,
            loose_public: loose::public_count(world),
            limits: &world.resource::<ItemRules>().0,
            pose: None,
            container: container.and_then(|object| container_at(world, object, place)),
        })
    }

    /// Ist an diesem Ort Platz für einen weiteren losen Gegenstand?
    fn has_loose_room(&self) -> bool {
        self.loose_here < loose::room_limit(self.limits, self.public)
            && (!self.public || self.loose_public < self.limits.max_loose_public_total)
    }
}

/// Der Behälter `object`, wenn er an `place` steht und einer ist. Ein
/// Pfandautomat zählt nicht: Eingelegtes bliebe Eigentum des Haushalts, bekäme
/// kein Pfand und ginge mit keiner Lieferung ab. Er nimmt nur über
/// `ReturnDeposit` an.
fn container_at(world: &World, object: ObjectId, place: PlaceId) -> Option<ContainerView<'_>> {
    if crate::business::is_deposit_machine(world, object) {
        return None;
    }
    let (_, def) = loose::container_of(world, object).filter(|(at, _)| *at == place)?;
    let catalog = world.resource::<GoodsCatalog>();
    let inside = world.resource::<Items>().in_object(object);
    let used = carry::container_load(inside.map(|(_, i)| (&*i.good, i.qty)), catalog);
    Some(ContainerView { object, def, used })
}

/// Plan der Interaktion für `item`, ohne etwas zu ändern. Ohne Effekt auf
/// einen Gegenstand bleibt alles, wie es ist.
///
/// Änderungen entstehen nur für einen Gegenstand mit bekannter ID, beim
/// Ablegen auch nur mit Pose; die Sicht `held_after` stimmt immer.
pub fn plan_item(
    interaction: &Interaction,
    actor: &ActorGoods<'_>,
    item: &ItemTarget,
    spot: &ItemSpot<'_>,
    now: SimTime,
    catalog: &GoodsCatalog,
) -> Result<GoodsPlan, GoodsError> {
    let mut plan = GoodsPlan {
        held_after: actor.held.to_vec(),
        ..GoodsPlan::default()
    };
    let Some(effect) = item_effect(interaction) else {
        return Ok(plan);
    };
    let good = || item.good.clone();
    if *effect != Effect::StowItem {
        if matches!(item.status, ItemStatus::Unpaid { .. }) {
            return Err(GoodsError::Locked { good: good() });
        }
        // Ablegen ändert am Eigentum nichts und geht deshalb auch mit Fremdem.
        let allowed = *effect == Effect::PutDownItem { give_up: false }
            || match item.ownership(actor.household) {
                ItemOwnership::OwnHousehold => true,
                ItemOwnership::Ownerless => *effect == Effect::PickUpItem,
                ItemOwnership::Foreign => false,
            };
        // Eine Kiste des Kistenjobs legt er nicht irgendwo ab: Aufheben könnte er sie nicht.
        if !allowed || catalog.has_tag(&item.good, GIG_CRATE_TAG) {
            return Err(GoodsError::NotOwned { good: good() });
        }
    }
    let size = catalog.size(&item.good);
    let single = || size.ok_or_else(|| GoodsError::NoSize { good: good() });
    let held_slot = match item.at {
        ItemPlace::Held(slot) => Ok(slot),
        ItemPlace::Loose(_) | ItemPlace::InContainer(_) => {
            Err(GoodsError::NotCarried { good: good() })
        }
    };
    let carried = |slot| ItemLocation::Carried {
        agent: actor.agent,
        slot,
    };
    // Ein Stück auf dem Platz `slot`, wie es nach dem Plan beim Akteur liegt.
    let piece = |id: Option<ItemId>, owner: Option<AccountId>, slot| HeldGoods {
        item: id.filter(|_| item.qty == 1),
        good: item.good.clone(),
        qty: 1,
        owner,
        status: item.status,
        slot: Some(slot),
        from_task: true,
    };
    let to = match effect {
        Effect::PickUpItem => {
            let reachable = match item.at {
                ItemPlace::Loose(room) => room == spot.place && spot.has_floor,
                ItemPlace::InContainer(object) => spot
                    .container
                    .is_some_and(|c| c.object == object && c.def.public),
                ItemPlace::Held(_) => false,
            };
            if !reachable {
                return Err(GoodsError::NotLoose { good: good() });
            }
            let household = actor.household.ok_or(GoodsError::NoHousehold)?.clone();
            let size = single()?;
            let slot = carry::choose_slot(actor.held, Some(size), actor.capacity, catalog)
                .ok_or_else(|| GoodsError::NoCarrySpace { good: good() })?;
            plan.held_after
                .push(piece(item.id, Some(household.clone()), slot));
            Some((carried(slot), Some(household)))
        }
        Effect::PutDownItem { give_up } => {
            held_slot?;
            single()?;
            if !spot.has_floor {
                return Err(GoodsError::NoFloor);
            }
            if !spot.has_loose_room() {
                return Err(GoodsError::PlaceFull);
            }
            take_piece(&mut plan.held_after, item)?;
            let owner = item.owner.clone().filter(|_| !give_up);
            spot.pose.map(|pose| {
                let at = ItemLocation::Loose {
                    room: spot.place,
                    pose,
                    since: now,
                };
                (at, owner)
            })
        }
        Effect::PutItemInto => {
            held_slot?;
            let size = single()?;
            let container = spot
                .container
                .filter(|c| loose::accepts(c.def, &item.good, catalog))
                .ok_or_else(|| GoodsError::ContainerRejects { good: good() })?;
            let volume = carry::container_volume(size);
            if container.used.saturating_add(volume) > container.def.volume {
                return Err(GoodsError::ContainerFull);
            }
            take_piece(&mut plan.held_after, item)?;
            let at = ItemLocation::InObject {
                object: container.object,
            };
            Some((at, item.owner.clone().filter(|_| !container.def.public)))
        }
        Effect::StowItem => {
            let from = held_slot?;
            let size = single()?;
            let slot = carry::stow_slot(actor.held, from, Some(size), actor.capacity, catalog)
                .ok_or_else(|| GoodsError::NoCarrySpace { good: good() })?;
            take_piece(&mut plan.held_after, item)?;
            plan.held_after
                .push(piece(item.id, item.owner.clone(), slot));
            Some((carried(slot), item.owner.clone()))
        }
        Effect::ConsumeItem => {
            let slot = held_slot?;
            let def = catalog
                .goods
                .get(&item.good)
                .ok_or_else(|| GoodsError::UnknownGood(good()))?;
            if def.gains.is_empty() {
                return Err(GoodsError::NotConsumable { good: good() });
            }
            take_piece(&mut plan.held_after, item)?;
            plan.gains.clone_from(&def.gains);
            plan.alcohol = u32::from(def.alcohol);
            let rest =
                carry::remains_change(&item.good, item.owner.as_ref(), carried(slot), catalog);
            if let Some(ItemChange::Create { good, .. }) = &rest {
                plan.held_after.push(HeldGoods {
                    good: good.clone(),
                    ..piece(None, item.owner.clone(), slot)
                });
            }
            if let Some(id) = item.id {
                plan.bind_change = rest.is_some().then_some(1);
                plan.changes.push(ItemChange::Consume { item: id, qty: 1 });
                plan.changes.extend(rest);
            }
            return Ok(plan);
        }
        // `item_effect` liefert nur die fünf Wirkungen oben.
        _ => return Ok(plan),
    };
    if let (Some(id), Some((to, owner))) = (item.id, to) {
        plan.bind_change = Some(0);
        plan.changes.push(ItemChange::Move {
            item: id,
            qty: 1,
            to,
            owner,
            status: item.status,
        });
    }
    Ok(plan)
}

/// Nimmt ein Stück von `item` aus der Sicht `held`.
fn take_piece(held: &mut Vec<HeldGoods>, item: &ItemTarget) -> Result<(), GoodsError> {
    let i = held
        .iter()
        .rposition(|h| h.item == item.id && (h.item.is_some() || h.from_task))
        .ok_or(GoodsError::ItemGone)?;
    held[i].qty -= 1;
    if held[i].qty == 0 {
        held.remove(i);
    }
    Ok(())
}

/// Vertrag einer Gegenstands-Interaktion: Modus und Bedingungen, dann der
/// Plan. Die Bedingung nennt den lesbaren Grund, der Plan sichert den
/// Abschluss.
pub fn check_item_contract(
    interaction: &Interaction,
    mode: ExecutionMode,
    actor: &ActorGoods<'_>,
    item: &ItemTarget,
    spot: &ItemSpot<'_>,
    now: SimTime,
    catalog: &GoodsCatalog,
) -> Result<GoodsPlan, InteractionError> {
    if !interaction.modes.contains(&mode) {
        return Err(InteractionError::ModeNotAllowed {
            interaction: interaction.id.clone(),
            mode,
        });
    }
    for condition in &interaction.conditions {
        let fulfilled = match condition {
            Condition::ItemOwner(allowed) => allowed.contains(&item.ownership(actor.household)),
            Condition::CarryFree { volume: 0 } => {
                let size = catalog.size(&item.good);
                carry::choose_slot(actor.held, size, actor.capacity, catalog).is_some()
            }
            Condition::CarryFree { volume } => {
                carry::volume_free(actor.held, *volume, actor.capacity, catalog)
            }
            // Andere Bedingungen lehnt die Ladeprüfung ab.
            _ => false,
        };
        if !fulfilled {
            return Err(InteractionError::ConditionFailed(condition.clone()));
        }
    }
    plan_item(interaction, actor, item, spot, now, catalog).map_err(InteractionError::Goods)
}

/// Vertrag und Plan aus der Welt: `entity` führt `interaction` am Gegenstand
/// `item` aus, beim Einlegen mit dem Behälter `container`. Die Ablagepose
/// zieht sie aus [`drop_rng`] und rückt sie auf freien Boden; mit einem Körper (LOD 0) liegt
/// sie vor dessen Füßen.
///
/// Ob jemand anderes den Gegenstand reserviert hat, prüft der Aufrufer
/// ([`locked_by`]).
pub fn plan_in_world(
    world: &World,
    entity: Entity,
    interaction: &Interaction,
    mode: ExecutionMode,
    item: ItemId,
    container: Option<ObjectId>,
) -> Result<GoodsPlan, InteractionError> {
    plan_at_pose(world, entity, interaction, mode, item, container, None)
}

/// [`plan_in_world`] mit der Ablagepose `pose`, die der Spieler gewählt hat.
pub(crate) fn plan_at_pose(
    world: &World,
    entity: Entity,
    interaction: &Interaction,
    mode: ExecutionMode,
    item: ItemId,
    container: Option<ObjectId>,
    pose: Option<LoosePose>,
) -> Result<GoodsPlan, InteractionError> {
    let task_items = task_items_in_world(world, entity);
    let actor =
        ActorInWorld::of(world, entity, &task_items).ok_or(InteractionError::AgentNotFound)?;
    let target = ItemTarget::in_world(world, actor.agent, item).map_err(InteractionError::Goods)?;
    let container = match target.at {
        ItemPlace::InContainer(object) => Some(object),
        ItemPlace::Held(_) | ItemPlace::Loose(_) => container,
    };
    let here = world.get::<Location>(entity).map(|l| l.place);
    let mut spot = here
        .and_then(|here| ItemSpot::at(world, here, container))
        .ok_or(InteractionError::AgentNotFound)?;
    let now = world.resource::<Clock>().now;
    if matches!(item_effect(interaction), Some(Effect::PutDownItem { .. })) {
        spot.pose = pose.or_else(|| {
            let drawn = drawn_pose(world, actor.agent, spot.place, now)?;
            // Wer einen Körper hat, legt vor dessen Füßen ab (Notiz 0092).
            Some(match crate::nav::feet_ahead(world, entity) {
                Some(feet) => ground::before_feet(world, spot.place, feet, drawn),
                None => ground::settled(world, spot.place, drawn),
            })
        });
    }
    check_item_contract(
        interaction,
        mode,
        &actor.view(),
        &target,
        &spot,
        now,
        world.resource::<GoodsCatalog>(),
    )
}

/// Zufällige Ablagepose des Agenten in `place`, noch ohne Rücksicht auf Möbel.
fn drawn_pose(world: &World, agent: AgentId, place: PlaceId, now: SimTime) -> Option<LoosePose> {
    let rect = world.resource::<PlaceIndex>().meta(place)?.rect?;
    let mut rng = drop_rng(world.resource::<WorldSeed>().0, now, agent);
    let margin = world.resource::<ItemRules>().0.drop_margin_cm;
    Some(loose::drop_pose(&mut rng, &rect, margin))
}

/// Merkt sich zu dem, was `entity` mit einem Körper abgelegt hat, die Pose ohne ihn
/// ([`ground::BodyDrops`]). `ids` nennt, wo die Änderungen von `plan` endeten.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn note_body_drop(world: &mut World, entity: Entity, plan: &GoodsPlan, ids: &[ItemId]) {
    if crate::nav::feet_ahead(world, entity).is_none() {
        return;
    }
    let Ok(agent) = agent_id(world, entity) else {
        return;
    };
    for (change, &item) in plan.changes.iter().zip(ids) {
        let ItemChange::Move { to, .. } = change else {
            continue;
        };
        let ItemLocation::Loose { room, since, .. } = *to else {
            continue;
        };
        if let Some(drawn) = drawn_pose(world, agent, room, since) {
            let pose = ground::settled(world, room, drawn);
            let mut drops = world.get_resource_or_init::<ground::BodyDrops>();
            drops.0.insert(item, (since, pose));
        }
    }
}

/// Wer den Gegenstand sperrt: durch einen Anspruch (`goods::claims`) oder eine
/// Reservierung. Für alle anderen ist er damit tabu.
pub fn locked_by(world: &World, item: ItemId) -> Option<AgentId> {
    Locks::of(world).holder(item)
}

// ---------------------------------------------------------------------------
// Ziel, Start und Abschluss
// ---------------------------------------------------------------------------

/// Die passende Gegenstands-Interaktion mit der kleinsten ID. Mit
/// `into_container` nur das Einlegen, sonst nur die übrigen, wie in der
/// Ladeprüfung der Tasks.
pub(crate) fn interaction_at_item<'w>(
    world: &'w World,
    matcher: InteractionMatch,
    into_container: bool,
) -> Option<&'w Interaction> {
    let interactions = world.resource::<ObjectCatalog>().interactions.values();
    interactions
        .filter(|i| {
            item_effect(i).is_some_and(|e| (*e == Effect::PutItemInto) == into_container)
                && matcher.matches(i)
        })
        .min_by(|a, b| a.id.cmp(&b.id))
}

/// Die Interaktion mit genau dieser Wirkung auf einen Gegenstand.
pub(crate) fn interaction_with_effect<'w>(
    world: &'w World,
    effect: &Effect,
) -> Option<&'w Interaction> {
    let interactions = world.resource::<ObjectCatalog>().interactions.values();
    interactions
        .filter(|i| item_effect(i) == Some(effect))
        .min_by(|a, b| a.id.cmp(&b.id))
}

/// Ziel eines Schritts am Gegenstand `item`, mit `container` beim Einlegen,
/// und der Ort, an den der Agent dafür geht. Ohne Vertragsprüfung; die folgt
/// beim Start.
pub(crate) fn target_at_item(
    world: &World,
    entity: Entity,
    item: ItemId,
    matcher: InteractionMatch,
    container: Option<ObjectId>,
) -> Result<(StepTarget, PlaceId), InteractionError> {
    let agent = agent_id(world, entity)?;
    let found = ItemTarget::in_world(world, agent, item).map_err(InteractionError::Goods)?;
    let interaction = interaction_at_item(world, matcher, container.is_some())
        .ok_or_else(|| InteractionError::UnknownInteraction(format!("{matcher:?}")))?;
    let object = match found.at {
        ItemPlace::InContainer(object) if container.is_none() => Some(object),
        _ => container,
    };
    let object = match object {
        Some(id) => {
            let index = &world.resource::<ObjectIndex>().0;
            let entity = index.get(&id).ok_or(InteractionError::ObjectNotFound)?;
            Some((id, *entity))
        }
        None => None,
    };
    let target = StepTarget::item(item, interaction.id.clone(), object);
    let place = target_place(world, agent, &target)?;
    Ok((target, place))
}

/// Ort des Ziels. Ein Gegenstand, den es nicht mehr gibt oder den jemand
/// anderes trägt, hat keinen: Der Agent liefe ihm sonst hinterher.
pub(crate) fn target_place(
    world: &World,
    agent: AgentId,
    target: &StepTarget,
) -> Result<PlaceId, InteractionError> {
    if let Some(item) = target.item {
        ItemTarget::in_world(world, agent, item).map_err(InteractionError::Goods)?;
    }
    target.place(world).ok_or(InteractionError::ObjectNotFound)
}

/// Plan von `actor` am Ort `place`, ohne dort zu sein (Wahl und Schätzung).
/// `None`, wenn der Vertrag nicht gilt oder jemand anderes den Gegenstand
/// reserviert hat.
pub(crate) fn plan_at(
    world: &World,
    interaction: &Interaction,
    actor: &ActorGoods<'_>,
    item: &ItemTarget,
    place: PlaceId,
    container: Option<ObjectId>,
) -> Option<GoodsPlan> {
    let by_other = |id| locked_by(world, id).is_some_and(|by| by != actor.agent);
    if item.id.is_some_and(by_other) {
        return None;
    }
    let container = match item.at {
        ItemPlace::InContainer(object) => Some(object),
        ItemPlace::Held(_) | ItemPlace::Loose(_) => container,
    };
    check_item_contract(
        interaction,
        ExecutionMode::Npc,
        actor,
        item,
        &ItemSpot::at(world, place, container)?,
        world.resource::<Clock>().now,
        world.resource::<GoodsCatalog>(),
    )
    .ok()
}

/// Behälter für `item` in der Einheit von `at`, wie `tasks::select_object`
/// einen Slot wählt: unter denen, die ihn jetzt nehmen, der nächste, bei
/// gleichem Weg die kleinste `ObjectId`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_container(
    world: &World,
    interaction: &Interaction,
    actor: &ActorGoods<'_>,
    item: &ItemTarget,
    from: PlaceId,
    depart: SimTime,
    at: PlaceId,
    routes: &Routes,
) -> Option<ObjectId> {
    let by_place = &world.resource::<ObjectsByPlace>().0;
    let mut best = None;
    for place in world.resource::<PlaceIndex>().places_in_unit(at) {
        let objects = by_place.get(&place).into_iter().flatten();
        let fits =
            |id: &ObjectId| plan_at(world, interaction, actor, item, place, Some(*id)).is_some();
        // Je Ort nach `ObjectId` sortiert.
        let Some(object) = objects.map(|(id, _)| *id).find(fits) else {
            continue;
        };
        let route = routes.ticks_on_arrival(from, place, depart);
        best = route.map(|r| (r, object)).into_iter().chain(best).min();
    }
    best.map(|(_, object)| object)
}

/// Ließe sich die Interaktion am Ziel `target` bei `place` jetzt beginnen?
pub(crate) fn startable(
    world: &World,
    target: &StepTarget,
    place: PlaceId,
    actor: &ActorGoods<'_>,
) -> bool {
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let (Some(item), Some(interaction)) = (target.item, interactions.get(&target.interaction_id))
    else {
        return false;
    };
    ItemTarget::in_world(world, actor.agent, item).is_ok_and(|item| {
        plan_at(world, interaction, actor, &item, place, target.object()).is_some()
    })
}

/// Startet die Interaktion des Ziels `target` am Gegenstand `item`, wie
/// `objects::start_or_join` an einem Slot: Modus, freier Agent, Sperre,
/// Ort und Vertrag prüfen, Dauer ziehen, laufen lassen. Beim Aufheben bleibt
/// der Gegenstand bis zum Ende reserviert, auch ohne Anreise.
pub(crate) fn start(
    world: &mut World,
    entity: Entity,
    target: &StepTarget,
    item: ItemId,
    mode: ExecutionMode,
) -> Result<SimTime, InteractionError> {
    let agent = check_agent_free(world, entity, &target.interaction_id, mode)?;
    let interaction = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(&target.interaction_id)
        .cloned()
        .ok_or_else(|| InteractionError::UnknownInteraction(target.interaction_id.clone()))?;
    let picks_up = item_effect(&interaction) == Some(&Effect::PickUpItem);
    if let Some(by) = locked_by(world, item).filter(|&by| by != agent) {
        return Err(InteractionError::ItemReserved { item, by });
    }
    let here = world
        .get::<Location>(entity)
        .map(|l| l.place)
        .ok_or(InteractionError::AgentNotFound)?;
    let at = ItemTarget::in_world(world, agent, item)
        .map_err(InteractionError::Goods)?
        .at;
    // Jemand hat ihn während der Anreise woandershin gelegt.
    let left = match at {
        ItemPlace::Loose(room) => room != here || target.object().is_some(),
        ItemPlace::InContainer(object) => target.object() != Some(object),
        ItemPlace::Held(_) => false,
    };
    if picks_up && left {
        return Err(InteractionError::Goods(GoodsError::ItemGone));
    }
    plan_in_world(world, entity, &interaction, mode, item, target.object())?;

    let now = world.resource::<Clock>().now;
    let duration = {
        let mut rng = world
            .get_mut::<AgentRng>(entity)
            .ok_or(InteractionError::AgentNotFound)?;
        draw_duration_ticks(&mut rng.0, &interaction)
    };
    let ends_at = clamp_end(world, entity, &interaction, here, now, now + duration);
    if picks_up {
        world
            .resource_mut::<Reservations>()
            .reserve(agent, item, ends_at)
            .map_err(|by| InteractionError::ItemReserved { item, by })?;
    }
    activate(
        world,
        entity,
        agent,
        target.object_id,
        target.object_entity,
        interaction.id,
        target.slot.clone(),
        Some(item),
        ends_at,
    );
    Ok(ends_at)
}

/// Waren-Plan zum Abschluss von `active` am Gegenstand `item`. Seit dem Start
/// kann sich die Welt geändert haben (Behälter oder Raum voll); Platz, Grenzen
/// und Ablagepose werden deshalb hier neu gerechnet.
pub(crate) fn settle(
    world: &World,
    entity: Entity,
    active: &ActiveInteraction,
    interaction: &Interaction,
    item: ItemId,
) -> Result<GoodsPlan, AbortReason> {
    let mode = crate::player::auto_mode(world, entity);
    let container = (active.object_id != ObjectId::NONE).then_some(active.object_id);
    plan_in_world(world, entity, interaction, mode, item, container)
        .map_err(|err| start_failure(&err))
}

fn agent_id(world: &World, entity: Entity) -> Result<AgentId, InteractionError> {
    let agent = world.get::<Agent>(entity);
    agent.map(|a| a.id).ok_or(InteractionError::AgentNotFound)
}

#[cfg(test)]
mod tests;
