//! Der Spieler nach einer Räumung (Issue #171, Notiz 0070): Er behält Haushalt, Kasse und
//! was er trägt, aber keine Wohnung.
//!
//! - **Räumung** ([`evict`]): Was in der Wohnung lag, kommt in einen Karton im
//!   Gemeindezentrum. War er zu Hause, steht er danach im Schlafsaal der Notunterkunft,
//!   sonst bleibt er, wo er ist.
//! - **Karton:** Er holt seine Sachen von Hand, so viel er tragen kann. Beim ersten Mal
//!   kostet das die Gebühr, danach ist der Rest frei.
//! - **Wiedereinzug** ([`can_rent`]): Die leere Wohnung hängt am Schwarzen Brett. Kaution
//!   und erste Wochenmiete zahlt er sofort, dann läuft ein neuer Vertrag
//!   (`rent::rent_again`).
//!
//! Dass er keine Wohnung hat, steht an `Household::home`. Was Haushalte ohne Wohnung
//! essen, regelt `household` für alle gleich. Geräumt und nicht fortgeschickt wird nur der
//! Spieler, alle anderen verlassen das Viertel (Notiz 0031).
//!
//! Vor der ersten Räumung steht nichts davon im Hash.

use super::interact::PlayerEventKind;
use super::job::answer;
use super::mailbox::{self, MessageKind};
use super::{Player, PlayerActivity, autopilot::Autopilot, gig, household_of_player, recap};
use crate::ai::{KnownPlaces, Location, PlaceIndex};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, BookingPurpose, Bookings, Ledger, Party, post};
use crate::execution::schedule_wake;
use crate::goods::{
    ActorInWorld, DepartReason, GoodsCatalog, GoodsError, Item, ItemChange, ItemLocation,
    ItemStatus, Items, carry,
};
use crate::intents::SimInputs;
use crate::maintenance::{DefectId, Defects, reporters_changed};
use crate::objects::{
    ActiveInteraction, InteractionError, ObjectCatalog, ObjectIndex, ObjectsByPlace, SmartObject,
};
use crate::population::Households;
use crate::rent;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{AccessRule, BELONGINGS_TAG, Interaction, Registry, lodging_steps};
use city_core::rules::LodgingStep;
use city_core::{AgentId, FlowCategory, HouseholdId, ItemId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};

/// Task, mit dem der Autopilot wieder mietet (`tasks.ron`).
pub(crate) const MOVE_IN_TASK: &str = "home.move_in";

/// Aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LodgingRules {
    /// Einmalige Gebühr für die eingelagerten Sachen.
    pub storage_fee: Money,
    /// Bekommt sein Haushalt den Grundbedarf der Sozialleistung?
    pub social_benefit: bool,
}

impl LodgingRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let player = &registry.balance.player;
        Self {
            storage_fee: player.storage_fee,
            social_benefit: player.social_benefit,
        }
    }
}

/// Was von einer Räumung bleibt. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lodging {
    /// Erster Raum der Wohnung, aus der er zuletzt geräumt wurde. Steht auch noch nach dem
    /// Wiedereinzug da; ob er eine Wohnung hat, sagt `Household::home`.
    pub(crate) last_home: Option<PlaceId>,
    /// Die Gebühr für die Sachen im Karton steht noch aus.
    pub(crate) fee_due: bool,
}

impl Lodging {
    /// Schreibt nichts, solange er nie geräumt wurde.
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if let Some(home) = self.last_home {
            h.write_str("lodging");
            h.write_u64(u64::from(home.raw()));
            h.write_u64(u64::from(self.fee_due));
        }
    }
}

/// Die Schritte, die der Akteur gerade tun darf. Ob das Geld reicht, sagt [`refused`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LodgingRights(u8);

impl LodgingRights {
    pub fn allows(self, step: LodgingStep) -> bool {
        self.0 & (1 << step as u8) != 0
    }

    fn with(mut self, step: LodgingStep) -> Self {
        self.0 |= 1 << step as u8;
        self
    }
}

/// Der lebende Spieler `agent`, sonst `None`.
fn living(world: &World, agent: AgentId) -> Option<Entity> {
    world.get_resource::<Player>().filter(|p| p.id == agent)?;
    world.resource::<AgentIndex>().0.get(&agent).copied()
}

/// Was `agent` nach einer Räumung gerade darf; Bewohner nie etwas.
pub(crate) fn rights(world: &World, agent: AgentId) -> LodgingRights {
    let mut rights = LodgingRights::default();
    // Ohne Räumung billig, denn jede Bewertung und jeder Vertrag fragt.
    if world.resource::<Lodging>().last_home.is_none() || living(world, agent).is_none() {
        return rights;
    }
    if offer(world).is_some() {
        rights = rights.with(LodgingStep::Rent);
    }
    if !stored(world).is_empty() {
        rights = rights.with(LodgingStep::FetchBelongings);
    }
    rights
}

/// Geht es um einen Schritt nach einer Räumung?
pub(crate) fn concerns(interaction: &Interaction) -> bool {
    lodging_steps(interaction).next().is_some()
}

/// Gibt es `interaction` für ihn? Mieten nur ohne Wohnung, abholen nur mit etwas im Karton.
pub(super) fn offers(world: &World, agent: AgentId, interaction: &Interaction) -> bool {
    let rights = rights(world, agent);
    lodging_steps(interaction).all(|step| rights.allows(step))
}

/// Haushalt des Spielers, wenn er keine Wohnung hat.
fn homeless(world: &World) -> Option<HouseholdId> {
    let id = household_of_player(world)?;
    let household = world.resource::<Households>().0.get(&id)?;
    household.home.is_none().then_some(id)
}

/// Bedingungen der Wohnung, die er mieten kann: seine letzte, solange sie leer steht.
/// Andere vermietet erst M5.
fn offer(world: &World) -> Option<rent::ContractTerms> {
    rent::terms_again(world, homeless(world)?)
}

/// Was der Schritt jetzt kostet.
fn cost(world: &World, step: LodgingStep) -> Money {
    match step {
        LodgingStep::Rent => offer(world).map_or(Money::ZERO, |terms| terms.move_in_cost()),
        LodgingStep::FetchBelongings if world.resource::<Lodging>().fee_due => {
            world.resource::<LodgingRules>().storage_fee
        }
        LodgingStep::FetchBelongings => Money::ZERO,
    }
}

/// Preis für die Anzeige; 0 für alles andere.
pub(super) fn price(world: &World, interaction: &Interaction) -> Money {
    lodging_steps(interaction)
        .map(|step| cost(world, step))
        .sum()
}

fn funds(world: &World) -> Option<Money> {
    let account = AccountId::Household(household_of_player(world)?);
    world.resource::<Ledger>().balance(&account)
}

/// Fehlt ihm für `interaction` das Geld oder eine freie Hand?
pub(super) fn refused(
    world: &World,
    player: Entity,
    interaction: &Interaction,
) -> Result<(), InteractionError> {
    let Some(step) = lodging_steps(interaction).next() else {
        return Ok(());
    };
    let needed = cost(world, step);
    if funds(world).is_none_or(|funds| funds < needed) {
        return Err(InteractionError::TooExpensive { needed });
    }
    if step == LodgingStep::FetchBelongings
        && fetch_changes(world, player).is_empty()
        && let Some((_, item)) = stored(world).first()
    {
        let good = item.good.clone();
        return Err(InteractionError::Goods(GoodsError::NoCarrySpace { good }));
    }
    Ok(())
}

/// Mietet der Autopilot jetzt? Ja, sobald das Geld für Kaution und erste Woche reicht.
pub(crate) fn can_rent(world: &World, agent: AgentId) -> bool {
    rights(world, agent).allows(LodgingStep::Rent)
        && funds(world).is_some_and(|funds| funds >= cost(world, LodgingStep::Rent))
}

/// Haushalt, der keinen Grundbedarf bekommt: der des Spielers, wenn das Szenario ihn
/// abschaltet.
pub(crate) fn household_without_benefit(world: &World) -> Option<HouseholdId> {
    let benefit = world.resource::<LodgingRules>().social_benefit;
    household_of_player(world).filter(|_| !benefit)
}

/// Zählt `place` für den Spieler als verschlossen, weil er dort geräumt wurde? Dann ändert
/// eine Pose von dort seinen Ort nicht: Die Ansicht braucht nach der Räumung einen Moment,
/// und eine alte Pose holte ihn sonst zurück. Ein Gelegenheitsjob öffnet ihm auch diese Tür.
pub(super) fn is_locked_out(world: &World, place: PlaceId) -> bool {
    let last = world.resource::<Lodging>().last_home;
    last.is_some_and(|home| {
        let same_unit = |other| {
            let places = world.resource::<PlaceIndex>();
            places.places_in_unit(home).contains(&other)
        };
        let job = || {
            let id = world.get_resource::<Player>().map(|p| p.id);
            id.and_then(|id| gig::work_place(world, id))
        };
        same_unit(place) && homeless(world).is_some() && !job().is_some_and(same_unit)
    })
}

// ---------------------------------------------------------------------------
// Räumung
// ---------------------------------------------------------------------------

/// Der Haushalt des Spielers verliert seine Wohnung. Sein Task ist schon abgebrochen, der
/// Vertrag beendet und die Kaution verrechnet (`rent::move_out`). `ended` ist die
/// Interaktion, die dabei abbrach.
pub(crate) fn evict(
    world: &mut World,
    household: HouseholdId,
    ended: Option<ActiveInteraction>,
    now: SimTime,
) {
    let Some((id, entity)) = world.get_resource::<Player>().map(|p| (p.id, p.entity)) else {
        return;
    };
    let mut households = world.resource_mut::<Households>();
    let lost = households.0.get_mut(&household).and_then(|h| h.home.take());
    let Some(home) = lost else {
        return;
    };
    if let Some(mut known) = world.get_mut::<KnownPlaces>(entity) {
        known.home = None;
    }
    world.resource_mut::<Lodging>().last_home = Some(home);
    let rooms = world.resource::<PlaceIndex>().places_in_unit(home);
    store_belongings(world, household, &rooms, now);
    let here = world.get::<Location>(entity).map(|l| l.place);
    if here.is_some_and(|here| rooms.contains(&here))
        && let Some(to) = shelter(world, home)
    {
        relocate(world, entity, to);
        answer(world, entity, PlayerEventKind::Evicted { to });
    }
    // Schlief er, ist er jetzt wach; der Rückblick enthält die Kaution schon.
    if let Some(active) = ended {
        recap::interaction_ended(world, entity, &active, now);
    }
    reporters_changed(world);
    if world.get::<Autopilot>(entity).is_some() {
        schedule_wake(world, id, entity, now + 1);
    }
}

/// Was der Spieler gerade tut.
pub(crate) fn interaction(world: &World) -> Option<ActiveInteraction> {
    let entity = world.get_resource::<Player>()?.entity;
    world.get::<ActiveInteraction>(entity).cloned()
}

/// Der Ort mit Betten, der nur Wohnungslosen offen steht, im Viertel von `near`; der
/// kleinste nach ID. `None` ohne Notunterkunft.
fn shelter(world: &World, near: PlaceId) -> Option<PlaceId> {
    let catalog = world.resource::<ObjectCatalog>();
    let by_place = &world.resource::<ObjectsByPlace>().0;
    let sleeps = |type_id: &str| {
        let interactions = catalog.objects.get(type_id).map(|o| &o.interactions);
        let mut offered = interactions.into_iter().flatten();
        offered.any(|i| {
            catalog
                .interactions
                .get(i)
                .is_some_and(|i| i.ends_before_work)
        })
    };
    let has_bed = |place: PlaceId| {
        let mut objects = by_place.get(&place).into_iter().flatten();
        objects.any(|&(_, e)| {
            let object = world.get::<SmartObject>(e);
            object.is_some_and(|o| sleeps(&o.type_id))
        })
    };
    let places = world.resource::<PlaceIndex>();
    let mut shelters: Vec<PlaceId> = (places.district_places(near))
        .filter(|meta| {
            matches!(
                meta.access,
                AccessRule::HomelessOnly | AccessRule::HomelessOrLacking { .. }
            )
        })
        .map(|meta| meta.id)
        .filter(|&place| has_bed(place))
        .collect();
    shelters.sort_unstable();
    shelters.first().copied()
}

/// Bringt ihn nach `to`. Seine Pose gilt danach nicht mehr, sonst holte sie ihn im nächsten
/// Tick zurück; sein Körper in LOD 0 entsteht am neuen Ort neu.
fn relocate(world: &mut World, entity: Entity, to: PlaceId) {
    world.resource_mut::<SimInputs>().player_pose = None;
    if let Some(mut activity) = world.get_mut::<PlayerActivity>(entity) {
        activity.pose = None;
    }
    crate::nav::lod::forget_body(world, entity);
    world.entity_mut(entity).insert(Location { place: to });
    crate::climate::refresh_agent(world, entity);
}

/// Der Karton im Viertel des Spielers, der erste nach `ObjectId`.
fn box_of(world: &World) -> Option<ObjectId> {
    let district = household_of_player(world)
        .and_then(|id| world.resource::<Households>().0.get(&id))
        .map(|household| &household.district)?;
    let types = &world.resource::<ObjectCatalog>().objects;
    let places = world.resource::<PlaceIndex>();
    let mut objects = world.resource::<ObjectIndex>().0.iter();
    objects.find_map(|(&id, &entity)| {
        let object = world.get::<SmartObject>(entity)?;
        let tags = &types.get(&object.type_id)?.tags;
        let here = places.district_id(object.place) == Some(district);
        (here && tags.iter().any(|t| t == BELONGINGS_TAG)).then_some(id)
    })
}

/// Was ihm in den `rooms` gehört, kommt in den Karton: Vorrat aus den Möbeln und was lose
/// herumliegt. Ohne Karton im Viertel geht es verloren. Herrenloses bleibt liegen.
fn store_belongings(world: &mut World, household: HouseholdId, rooms: &[PlaceId], now: SimTime) {
    let owner = AccountId::Household(household);
    let items = world.resource::<Items>();
    let objects = &world.resource::<ObjectsByPlace>().0;
    let inside: Vec<ObjectId> = (rooms.iter())
        .filter_map(|room| objects.get(room))
        .flatten()
        .map(|&(object, _)| object)
        .collect();
    let at_home = |item: &Item| match item.location {
        ItemLocation::InObject { object } => inside.contains(&object),
        ItemLocation::Loose { room, .. } => rooms.contains(&room),
        ItemLocation::Carried { .. } => false,
    };
    let target = box_of(world);
    let mut count = 0;
    let changes: Vec<ItemChange> = items
        .iter()
        .filter(|(_, item)| item.owner.as_ref() == Some(&owner) && at_home(item))
        .map(|(id, item)| match target {
            Some(object) => {
                count += item.qty;
                ItemChange::Move {
                    item: id,
                    qty: item.qty,
                    to: ItemLocation::InObject { object },
                    owner: item.owner.clone(),
                    status: ItemStatus::Owned,
                }
            }
            None => ItemChange::Depart {
                item: id,
                reason: DepartReason::MovingAway,
            },
        })
        .collect();
    let moved = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(moved.is_ok(), "Einlagern abgelehnt: {moved:?}");
    if count > 0 && moved.is_ok() {
        world.resource_mut::<Lodging>().fee_due = true;
        let fee = world.resource::<LodgingRules>().storage_fee;
        mailbox::deliver(world, now, MessageKind::Stored { count, fee });
    }
}

/// Seine Sachen im Karton, nach `ItemId`.
fn stored(world: &World) -> Vec<(ItemId, &Item)> {
    let (Some(household), Some(object)) = (household_of_player(world), box_of(world)) else {
        return Vec::new();
    };
    let owner = AccountId::Household(household);
    let inside = world.resource::<Items>().in_object(object);
    inside
        .filter(|(_, item)| item.owner.as_ref() == Some(&owner))
        .collect()
}

// ---------------------------------------------------------------------------
// Abholen und Einziehen
// ---------------------------------------------------------------------------

/// Führt den Schritt aus, wenn `interaction` zu Ende gebracht ist.
pub(crate) fn apply_effects(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    interaction: &Interaction,
) {
    let Some(step) = lodging_steps(interaction).next() else {
        return;
    };
    if !rights(world, id).allows(step) || refused(world, entity, interaction).is_err() {
        return;
    }
    let now = world.resource::<Clock>().now;
    match step {
        LodgingStep::Rent => move_in(world, id, entity, now),
        LodgingStep::FetchBelongings => fetch(world, entity, now),
    }
}

/// Was er jetzt aus dem Karton mitnehmen kann, Stück für Stück, solange Platz ist.
fn fetch_changes(world: &World, player: Entity) -> Vec<ItemChange> {
    let Some(actor) = ActorInWorld::of(world, player, &[]) else {
        return Vec::new();
    };
    let catalog = world.resource::<GoodsCatalog>();
    let mut held = actor.held.clone();
    let mut changes = Vec::new();
    for (id, item) in stored(world) {
        let size = catalog.size(&item.good);
        // Portionsware hat kein Volumen: Der ganze Posten geht in die Tasche.
        let piece = if size.is_none() { item.qty } else { 1 };
        for _ in 0..item.qty / piece {
            let Some(slot) = carry::choose_slot(&held, size, actor.capacity, catalog) else {
                break;
            };
            held.push(crate::goods::HeldGoods {
                item: None,
                good: item.good.clone(),
                qty: piece,
                owner: item.owner.clone(),
                status: ItemStatus::Owned,
                slot: Some(slot),
                from_task: false,
            });
            let agent = actor.agent;
            changes.push(ItemChange::Move {
                item: id,
                qty: piece,
                to: ItemLocation::Carried { agent, slot },
                owner: item.owner.clone(),
                status: ItemStatus::Owned,
            });
        }
    }
    changes
}

fn fetch(world: &mut World, entity: Entity, now: SimTime) {
    let fee = cost(world, LodgingStep::FetchBelongings);
    let Some(household) = household_of_player(world) else {
        return;
    };
    if fee.is_positive() {
        let paid = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            let from = Party::Account(AccountId::Household(household));
            let to = Party::OutsideWorld(FlowCategory::StorageFee);
            let purpose = BookingPurpose::StorageFee;
            post(&mut ledger, &mut log, now, from, to, fee, purpose)
        });
        if paid.is_err() {
            return;
        }
    }
    world.resource_mut::<Lodging>().fee_due = false;
    let changes = fetch_changes(world, entity);
    let moved = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(moved.is_ok(), "Abholen abgelehnt: {moved:?}");
    let left = stored(world).iter().map(|(_, item)| item.qty).sum();
    answer(world, entity, PlayerEventKind::BelongingsFetched { left });
}

fn move_in(world: &mut World, id: AgentId, entity: Entity, now: SimTime) {
    let (Some(household), Some(terms), Some(home)) = (
        homeless(world),
        offer(world),
        world.resource::<Lodging>().last_home,
    ) else {
        return;
    };
    let (deposit, rent) = (terms.deposit, terms.weekly());
    let contract = match rent::rent_again(world, terms, household, now) {
        Ok(contract) => contract,
        Err(error) => {
            debug_assert!(false, "Wiedereinzug: {error}");
            return;
        }
    };
    if let Some(household) = world.resource_mut::<Households>().0.get_mut(&household) {
        household.home = Some(home);
    }
    if let Some(mut known) = world.get_mut::<KnownPlaces>(entity) {
        known.home = Some(home);
        known.recent.retain(|&place| place != home);
    }
    reporters_changed(world);
    let message = MessageKind::MovedIn {
        contract,
        deposit,
        rent,
    };
    mailbox::deliver(world, now, message);
    // Was kaputt ist, seit er weg war, erfährt er wie beim ersten Einzug.
    let open: Vec<DefectId> = world.resource::<Defects>().open.keys().copied().collect();
    for defect in open {
        mailbox::note_failure(world, defect, now);
    }
    if world.get::<Autopilot>(entity).is_some() {
        crate::household::resume(world, household, now);
    }
    debug_assert!(living(world, id).is_some());
    answer(world, entity, PlayerEventKind::MovedIn);
}

impl SimWorld {
    /// Hat der Spieler gerade keine Wohnung?
    pub fn player_homeless(&self) -> bool {
        homeless(self.world()).is_some()
    }

    /// Seine Sachen im Karton im Gemeindezentrum als Warentyp und Menge, und die Gebühr, die
    /// beim Abholen noch fällig ist.
    pub fn player_belongings(&self) -> (Vec<(String, u32)>, Money) {
        let items = stored(self.world());
        let items = items.iter().map(|(_, item)| (item.good.clone(), item.qty));
        (
            items.collect(),
            cost(self.world(), LodgingStep::FetchBelongings),
        )
    }
}

#[cfg(test)]
mod tests;
