//! Tragen (Issue #79): Taschenvolumen, Platzwahl der Bewohner und der Rest
//! eines verbrauchten Stücks.
//!
//! [`choose_slot`] ist die einzige Stelle der Regel „Tasche, wenn sie passt,
//! sonst eine freie Hand, die rechte zuerst“. Sie rechnet auf der Sicht
//! [`HeldGoods`], nie auf `Items`: So wählen Vertrag, Abschluss und die
//! Schätzung mit erwarteter Ware denselben Platz.

use super::{
    CarrySlot, CreateReason, GoodsCatalog, HeldGoods, ItemChange, ItemLocation, ItemStatus,
};
use crate::economy::AccountId;
use bevy_ecs::prelude::*;
use city_content::{ItemSize, ItemsBalance, Registry, RoleDef};

/// Abschnitt `items` aus `balance.ron` (wie `GoodsRules`); aus dem Content
/// abgeleitet, nicht im Hash.
#[derive(Resource, Clone, Debug)]
pub struct ItemRules(pub ItemsBalance);

impl ItemRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.items.clone())
    }
}

/// Was ein Agent tragen kann. **Abgeleitet** aus Rolle und `balance.ron`,
/// gesetzt beim Spawn und beim Laden; deshalb weder im Hash noch im
/// Speicherstand (Notiz 0051).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarryCapacity {
    /// Volumen der Tasche.
    pub bag_volume: u32,
}

impl CarryCapacity {
    /// Tasche eines Agenten mit Rolle `role`: mit Rollen-Ausrüstung größer.
    pub fn for_role(rules: &ItemsBalance, role: Option<&RoleDef>) -> Self {
        let bag_volume = if role.is_some_and(|r| r.gear_bag) {
            rules.bag_volume_gear
        } else {
            rules.bag_volume
        };
        Self { bag_volume }
    }

    /// Kapazität des Agenten `entity`; ohne Komponente der Standardwert.
    pub fn of(world: &World, entity: Entity) -> Self {
        world
            .get::<Self>(entity)
            .copied()
            .unwrap_or_else(|| Self::for_role(&world.resource::<ItemRules>().0, None))
    }
}

/// Volumen eines Stücks in der Tasche; `None`: passt nicht hinein.
pub(crate) const fn bag_volume(size: ItemSize) -> Option<u32> {
    match size {
        ItemSize::Small => Some(1),
        ItemSize::Medium => Some(2),
        ItemSize::Large | ItemSize::Bulky => None,
    }
}

/// Volumen eines Stücks in einem Behälter (`ContainerDef::volume`).
pub const fn container_volume(size: ItemSize) -> u32 {
    match size {
        ItemSize::Small => 1,
        ItemSize::Medium => 2,
        ItemSize::Large => 4,
        ItemSize::Bulky => 6,
    }
}

/// Volumen, das `goods` (Warentyp, Stück) in einem Behälter belegen. Ware ohne
/// Größe zählt nicht.
pub(crate) fn container_load<'a>(
    goods: impl Iterator<Item = (&'a str, u32)>,
    catalog: &GoodsCatalog,
) -> u32 {
    goods
        .map(|(good, qty)| {
            let volume = catalog.size(good).map_or(0, container_volume);
            volume.saturating_mul(qty)
        })
        .fold(0, u32::saturating_add)
}

/// Gehört ein Stück der Größe `size` auf den Platz `slot`? Ware ohne Größe
/// (Portionsware) liegt nur in der Tasche.
pub const fn size_fits(slot: CarrySlot, size: Option<ItemSize>) -> bool {
    match size {
        None => matches!(slot, CarrySlot::Bag),
        Some(ItemSize::Small | ItemSize::Medium) => !matches!(slot, CarrySlot::BothHands),
        Some(ItemSize::Large) => matches!(slot, CarrySlot::LeftHand | CarrySlot::RightHand),
        Some(ItemSize::Bulky) => matches!(slot, CarrySlot::BothHands),
    }
}

/// Volumen, das `qty` Stück in der Tasche belegen. Portionsware zählt nicht.
pub(super) fn volume_in_bag(size: Option<ItemSize>, qty: u32) -> u32 {
    size.and_then(bag_volume).unwrap_or(0).saturating_mul(qty)
}

/// Volumen, das `held` in der Tasche belegt.
fn bag_load(held: &[HeldGoods], catalog: &GoodsCatalog) -> u32 {
    held.iter()
        .filter(|h| h.slot == Some(CarrySlot::Bag))
        .map(|h| volume_in_bag(catalog.size(&h.good), h.qty))
        .sum()
}

/// `CarryFree` mit einem Volumen: Passt es noch in die Tasche, oder ist eine
/// Hand frei?
pub fn volume_free(
    held: &[HeldGoods],
    volume: u32,
    capacity: CarryCapacity,
    catalog: &GoodsCatalog,
) -> bool {
    bag_load(held, catalog).saturating_add(volume) <= capacity.bag_volume
        || [CarrySlot::RightHand, CarrySlot::LeftHand]
            .into_iter()
            .any(|hand| hand_free(hand, held))
}

/// Ist der einzelne Handplatz `hand` frei?
fn hand_free(hand: CarrySlot, held: &[HeldGoods]) -> bool {
    let used = |slot: CarrySlot| held.iter().any(|h| h.slot == Some(slot));
    !used(hand) && !used(CarrySlot::BothHands)
}

/// Ist auf `slot` neben `held` noch Platz für ein Stück der Größe `size`?
/// Ob die Größe dorthin gehört, prüft [`size_fits`].
fn has_room(
    slot: CarrySlot,
    held: &[HeldGoods],
    size: Option<ItemSize>,
    capacity: CarryCapacity,
    catalog: &GoodsCatalog,
) -> bool {
    match slot {
        CarrySlot::Bag => {
            let need = volume_in_bag(size, 1);
            // Portionsware geht auch in eine volle Tasche.
            need == 0 || bag_load(held, catalog).saturating_add(need) <= capacity.bag_volume
        }
        CarrySlot::LeftHand | CarrySlot::RightHand => hand_free(slot, held),
        CarrySlot::BothHands => !held.iter().any(|h| h.slot.is_some_and(CarrySlot::is_hand)),
    }
}

/// Erster Platz aus `order`, der ein Stück der Größe `size` fasst.
fn first_free(
    order: &[CarrySlot],
    held: &[HeldGoods],
    size: Option<ItemSize>,
    capacity: CarryCapacity,
    catalog: &GoodsCatalog,
) -> Option<CarrySlot> {
    order
        .iter()
        .copied()
        .find(|&slot| size_fits(slot, size) && has_room(slot, held, size, capacity, catalog))
}

/// Platz für ein neues Stück der Größe `size` neben `held`: die Tasche, wenn
/// sie es fasst, sonst eine freie Hand, die rechte zuerst; `Bulky` nur in
/// beide leeren Hände. `None`: kein Platz.
pub fn choose_slot(
    held: &[HeldGoods],
    size: Option<ItemSize>,
    capacity: CarryCapacity,
    catalog: &GoodsCatalog,
) -> Option<CarrySlot> {
    use CarrySlot::{Bag, BothHands, LeftHand, RightHand};
    let order = [Bag, RightHand, LeftHand, BothHands];
    first_free(&order, held, size, capacity, catalog)
}

/// Platz beim Umlagern eines Stücks der Größe `size` von `from`: aus der
/// Hand in die Tasche, aus der Tasche in eine freie Hand, die rechte zuerst.
/// `None`: kein Platz, oder die Größe gehört nicht dorthin.
pub fn stow_slot(
    held: &[HeldGoods],
    from: CarrySlot,
    size: Option<ItemSize>,
    capacity: CarryCapacity,
    catalog: &GoodsCatalog,
) -> Option<CarrySlot> {
    let order: &[CarrySlot] = if from.is_hand() {
        &[CarrySlot::Bag]
    } else {
        &[CarrySlot::RightHand, CarrySlot::LeftHand]
    };
    first_free(order, held, size, capacity, catalog)
}

/// Rest eines verbrauchten Stücks `good` (`GoodsDef::remains`): ein Stück am
/// selben Ort `at` mit demselben Eigentümer. Einzige Stelle, an der Reste
/// entstehen; gehört im selben Batch hinter das `Consume`. Dass der Rest
/// dort passt, sichert die Ladeprüfung (nie größer als das Original, nach
/// `Bulky` wieder `Bulky`).
pub(crate) fn remains_change(
    good: &str,
    owner: Option<&AccountId>,
    at: ItemLocation,
    catalog: &GoodsCatalog,
) -> Option<ItemChange> {
    let rest = catalog.goods.get(good)?.remains.clone()?;
    Some(ItemChange::Create {
        good: rest,
        qty: 1,
        owner: owner.cloned(),
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Remains,
    })
}
