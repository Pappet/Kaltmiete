//! Gegenstands-Interaktionen (`item.*`, Issue #79): Aufheben, Ablegen,
//! Wegwerfen, Einlegen, Umlagern und Verzehren.
//!
//! Ihr Ziel ist ein Gegenstand statt eines Slots. [`plan_item`] ist rein und
//! liefert denselben [`GoodsPlan`] wie die Waren-Effekte an Objekten;
//! Vertrag, Schätzung und Abschluss rechnen mit ihm. Jede Interaktion wirkt
//! auf ein Stück. Unbezahlte Ware ist für alles außer dem Umlagern gesperrt;
//! zurück geht sie nur über `goods::return_goods`.

use crate::ai::{Location, PlaceIndex};
use crate::determinism::drop_rng;
use crate::economy::AccountId;
use crate::goods::carry::{self, ItemRules};
use crate::goods::loose::{self, LoosePose};
use crate::goods::{
    ActorGoods, ActorInWorld, CarrySlot, GoodsCatalog, GoodsError, GoodsPlan, HeldGoods, Item,
    ItemChange, ItemLocation, ItemStatus, Items, task_items_in_world,
};
use crate::objects::{InteractionError, ObjectCatalog, ObjectIndex, SmartObject};
use crate::reservations::{ReservationKey, Reservations};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::{Entity, World};
use city_content::{ContainerDef, ExecutionMode, Interaction, ItemsBalance, item_effect};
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
    fn in_world(world: &World, agent: AgentId, id: ItemId) -> Result<Self, GoodsError> {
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
        Some(Self {
            id: None,
            good: expected.good.clone(),
            qty: expected.qty,
            owner: expected.owner.clone(),
            status: expected.status,
            at: ItemPlace::Held(expected.slot?),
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
    /// Ort von `entity` in der Welt. Ein `container` an einem anderen Ort
    /// zählt nicht.
    fn in_world(world: &'a World, entity: Entity, container: Option<ObjectId>) -> Option<Self> {
        let place = world.get::<Location>(entity)?.place;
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

/// Der Behälter `object`, wenn er an `place` steht und einer ist.
fn container_at(world: &World, object: ObjectId, place: PlaceId) -> Option<ContainerView<'_>> {
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let smart = world
        .get::<SmartObject>(entity)
        .filter(|o| o.place == place)?;
    let types = &world.resource::<ObjectCatalog>().objects;
    let def = types.get(&smart.type_id)?.container.as_ref()?;
    let catalog = world.resource::<GoodsCatalog>();
    let used = world
        .resource::<Items>()
        .in_object(object)
        .map(|(_, i)| catalog.size(&i.good).map_or(0, carry::container_volume) * i.qty)
        .sum();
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
        if !allowed {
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
            let tags = catalog.goods.get(&item.good).map(|g| &g.tags);
            let container = spot
                .container
                .filter(|c| {
                    c.def.accepts.is_empty()
                        || tags.is_some_and(|t| c.def.accepts.iter().any(|a| t.contains(a)))
                })
                .ok_or_else(|| GoodsError::ContainerRejects { good: good() })?;
            if container.used + carry::container_volume(size) > container.def.volume {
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
/// zieht sie aus [`drop_rng`], in jeder LOD-Stufe gleich.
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
    let task_items = task_items_in_world(world, entity);
    let actor =
        ActorInWorld::of(world, entity, &task_items).ok_or(InteractionError::AgentNotFound)?;
    let target = ItemTarget::in_world(world, actor.agent, item).map_err(InteractionError::Goods)?;
    let container = match target.at {
        ItemPlace::InContainer(object) => Some(object),
        ItemPlace::Held(_) | ItemPlace::Loose(_) => container,
    };
    let mut spot =
        ItemSpot::in_world(world, entity, container).ok_or(InteractionError::AgentNotFound)?;
    let now = world.resource::<Clock>().now;
    if matches!(item_effect(interaction), Some(Effect::PutDownItem { .. })) {
        let rect = world
            .resource::<PlaceIndex>()
            .meta(spot.place)
            .and_then(|m| m.rect);
        spot.pose = rect.map(|rect| {
            let mut rng = drop_rng(world.resource::<WorldSeed>().0, now, actor.agent);
            loose::drop_pose(&mut rng, &rect, spot.limits.drop_margin_cm)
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

/// Wer den Gegenstand reserviert hat. Ein loser Gegenstand ist damit für alle
/// anderen gesperrt.
pub fn locked_by(world: &World, item: ItemId) -> Option<AgentId> {
    world
        .resource::<Reservations>()
        .holder(&ReservationKey::Item(item))
}

#[cfg(test)]
mod tests;
