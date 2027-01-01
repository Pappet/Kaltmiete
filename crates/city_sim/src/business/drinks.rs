//! Laufkundschaft mit Getränken (Issue #79): zu jeder vollen Stunde mit offenem
//! Kundenfenster kauft sie Flaschen mit Pfand. Ein Teil wird im Viertel
//! getrunken und hinterlässt dort herrenloses Leergut.
//!
//! Der Zufall kommt je Betrieb und Stunde aus einem eigenen, zustandslosen Strom
//! ([`business_rng`]); kein `AgentRng` rückt vor. Je Stück gelten dieselben Würfe
//! in fester Reihenfolge, auch wenn eine Grenze sie nicht braucht.

use super::{BusinessCatalog, BusinessSpec, Businesses, Shelves, post};
use crate::ai::PlaceIndex;
use crate::determinism::{CRATE_STREAM, DRINKS_STREAM, business_rng};
use crate::economy::{AccountId, BookingPurpose, Bookings, Ledger, Party};
use crate::goods::carry::{container_load, container_volume, remains_change};
use crate::goods::empties::{Buyer, EmptiesEventKind, EmptiesEvents, EmptiesFate};
use crate::goods::{
    DepartReason, GoodsCatalog, ItemChange, ItemLocation, ItemRules, ItemStatus, Items, ground,
    loose,
};
use crate::objects::{ObjectCatalog, ObjectsByPlace, SmartObject};
use crate::world::WorldSeed;
use bevy_ecs::prelude::*;
use city_content::{GridRect, OutdoorZoneKind, PlaceCategory, PlaceMeta, PlaceWeights};
use city_core::{FlowCategory, ItemId, Money, ObjectId, PlaceId, SimTime};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use std::collections::{BTreeMap, BTreeSet};

/// Interaktion, an der eine Haltestelle zu erkennen ist.
const BOARD: &str = "tram.board";

/// Loses und gefüllte Mülleimer mit allem, was in dieser Runde schon geplant
/// ist. Die Zahl im ganzen Viertel zählt je Runde einmal, nicht je Stück.
struct Litter {
    public: u32,
    rooms: BTreeMap<PlaceId, u32>,
    bins: BTreeMap<ObjectId, u32>,
}

impl Litter {
    fn new(world: &World) -> Self {
        Self {
            public: loose::public_count(world),
            rooms: BTreeMap::new(),
            bins: BTreeMap::new(),
        }
    }

    /// Belegt in `room` einen Platz für ein loses Stück, wenn beide Grenzen es
    /// zulassen.
    fn room(&mut self, world: &World, room: PlaceId) -> bool {
        let limits = &world.resource::<ItemRules>().0;
        let count = || world.resource::<Items>().loose_in(room).count() as u32;
        let here = self.rooms.entry(room).or_insert_with(count);
        let free =
            *here < loose::room_limit(limits, true) && self.public < limits.max_loose_public_total;
        if free {
            *here += 1;
            self.public += 1;
        }
        free
    }

    /// Belegt Platz für ein Stück `good` im ersten Mülleimer von `room`, der es
    /// fasst (kleinste `ObjectId`).
    fn bin(&mut self, world: &World, room: PlaceId, good: &str) -> Option<ObjectId> {
        let catalog = world.resource::<GoodsCatalog>();
        let items = world.resource::<Items>();
        let volume = container_volume(catalog.size(good)?);
        let mut objects: Vec<ObjectId> = world
            .resource::<ObjectsByPlace>()
            .0
            .get(&room)?
            .iter()
            .map(|&(id, _)| id)
            .collect();
        objects.sort_unstable();
        objects.into_iter().find(|&object| {
            let Some((_, def)) = loose::container_of(world, object) else {
                return false;
            };
            if !def.public || !loose::accepts(def, good, catalog) {
                return false;
            }
            let load = || {
                let inside = items.in_object(object).map(|(_, i)| (&*i.good, i.qty));
                container_load(inside, catalog)
            };
            let used = self.bins.entry(object).or_insert_with(load);
            let fits = used.saturating_add(volume) <= def.volume;
            if fits {
                *used += volume;
            }
            fits
        })
    }

    /// Wo ein Stück Leergut `good` in `room` bleibt: lose an `pose`, sonst im
    /// Mülleimer, sonst nirgends.
    fn place(
        &mut self,
        world: &World,
        room: PlaceId,
        good: &str,
        pose: loose::LoosePose,
        since: SimTime,
    ) -> Option<ItemLocation> {
        if self.room(world, room) {
            let pose = ground::settled(world, room, pose);
            return Some(ItemLocation::Loose { room, pose, since });
        }
        let object = self.bin(world, room, good)?;
        Some(ItemLocation::InObject { object })
    }
}

/// Ein Außenort, an dem getrunken wird, mit seinem Gewicht.
struct Spot {
    room: PlaceId,
    rect: GridRect,
    weight: u64,
}

/// Öffentliche Außenorte im Viertel von `place` mit Gewicht über 0, nach
/// `PlaceId`.
fn spots(world: &World, place: PlaceId, weights: &PlaceWeights) -> Vec<Spot> {
    let places = world.resource::<PlaceIndex>();
    let spot = |meta: &PlaceMeta| {
        let PlaceCategory::Outdoor(kind) = meta.category else {
            return None;
        };
        if !loose::is_public(meta) {
            return None;
        }
        let weight = if is_tram_stop(world, meta.id) {
            weights.tram_stop
        } else {
            match kind {
                OutdoorZoneKind::Sidewalk => weights.sidewalk,
                OutdoorZoneKind::Street => weights.street,
                OutdoorZoneKind::Courtyard => weights.courtyard,
            }
        };
        (weight > 0).then_some(Spot {
            room: meta.id,
            rect: meta.rect?,
            weight: u64::from(weight),
        })
    };
    places.district_places(place).filter_map(spot).collect()
}

/// Außenorte im Viertel von `place`, an denen Laufkundschaft irgendeines Betriebs trinkt. Nur
/// dort bleibt ihr Leergut liegen.
pub(crate) fn drinking_spots(world: &World, place: PlaceId) -> BTreeSet<PlaceId> {
    let specs = world.resource::<BusinessCatalog>().0.values();
    specs
        .flat_map(|spec| spots(world, place, &spec.walk_in_drinks.place_weights))
        .map(|spot| spot.room)
        .collect()
}

/// Verkauft im Viertel von `place` nach `from` und bis `to` zu mindestens `hours` vollen
/// Stunden ein Betrieb nach seinen festen Öffnungszeiten Getränke an Laufkundschaft? Zwischen
/// ihnen entsteht kein Leergut ([`walk_in_drinks`]).
pub(crate) fn sold_for_hours(
    world: &World,
    place: PlaceId,
    from: SimTime,
    to: SimTime,
    hours: u32,
) -> bool {
    let district = world.resource::<PlaceIndex>().district_id(place);
    let places = world.resource::<PlaceIndex>();
    let specs: Vec<&BusinessSpec> = (world.resource::<BusinessCatalog>().0.values())
        .filter(|spec| !spec.walk_in_drinks.per_hour.is_empty())
        .filter(|spec| (spec.places.first()).is_some_and(|&p| places.district_id(p) == district))
        .collect();
    let first = from.ticks() / SimTime::TICKS_PER_HOUR + 1;
    (first..=to.ticks() / SimTime::TICKS_PER_HOUR)
        .map(|hour| SimTime::from_ticks(hour * SimTime::TICKS_PER_HOUR))
        .filter(|&at| {
            let mut sales = specs.iter().flat_map(|spec| spec.sales.values());
            sales.any(|open| open.is_open(at))
        })
        .take(hours as usize)
        .count()
        >= hours as usize
}

fn is_tram_stop(world: &World, place: PlaceId) -> bool {
    let types = &world.resource::<ObjectCatalog>().objects;
    let boards = |entity| {
        world
            .get::<SmartObject>(entity)
            .and_then(|o| types.get(&o.type_id))
            .is_some_and(|def| def.interactions.iter().any(|i| i == BOARD))
    };
    let objects = world.resource::<ObjectsByPlace>().0.get(&place);
    objects.is_some_and(|all| all.iter().any(|&(_, entity)| boards(entity)))
}

/// Zieht Ort und Pose, immer vier Würfe. `None`, wenn es keinen Ort gibt.
fn draw_spot(
    rng: &mut ChaCha8Rng,
    spots: &[Spot],
    margin_cm: u32,
) -> Option<(PlaceId, loose::LoosePose)> {
    let total: u64 = spots.iter().map(|s| s.weight).sum();
    let mut at = rng.next_u64().checked_rem(total)?;
    let spot = spots.iter().find(|s| {
        let here = at < s.weight;
        at = at.saturating_sub(s.weight);
        here
    })?;
    Some((spot.room, loose::drop_pose(rng, &spot.rect, margin_cm)))
}

/// Stunde, zu der heute ein leerer Kasten stehen bleibt. Sie folgt aus Seed,
/// Betrieb, Tag und den **festen** Öffnungszeiten, nicht aus den Fenstern des
/// Tages: Die werden bei Personalwechsel neu gebaut, und der Tag könnte zwei
/// Kästen bekommen. Der Strom geht mit Ort und Pose weiter.
fn crate_hour(rng: &mut ChaCha8Rng, spec: &BusinessSpec, permille: u32, day: u64) -> Option<u64> {
    let hours: Vec<u64> = (0..24)
        .filter(|&h| {
            let at = SimTime::at(day, h, 0);
            spec.sales.values().any(|open| open.is_open(at))
        })
        .collect();
    let (today, pick) = (rng.next_u64() % 1_000, rng.next_u64());
    let index = pick.checked_rem(hours.len() as u64)?;
    (today < u64::from(permille)).then(|| hours[index as usize])
}

/// Was die Laufkundschaft einer Stunde bei einem Betrieb kauft.
#[derive(Default)]
struct Sale {
    /// Je Stück der Reihe nach; `Items` wendet sie nacheinander an.
    changes: Vec<ItemChange>,
    units: BTreeMap<String, u64>,
    price: Money,
    deposit: Money,
    displays: BTreeSet<ObjectId>,
    /// Neues Leergut: Ware, Raum und Verbleib.
    empties: Vec<(String, PlaceId, EmptiesFate)>,
}

impl Sale {
    /// Nimmt ein Stück `good` in den Verkauf auf.
    fn sell(&mut self, catalog: &GoodsCatalog, good: &str, display: ObjectId) {
        *self.units.entry(good.to_owned()).or_default() += 1;
        self.price += catalog.goods[good].price;
        self.deposit += catalog.unit_deposit(good);
        self.displays.insert(display);
    }

    /// Merkt neues Leergut `good` in `room` an `at` für den Report.
    fn leave(&mut self, good: &str, room: PlaceId, at: &ItemLocation) {
        let fate = match at {
            ItemLocation::InObject { .. } => EmptiesFate::Bin,
            _ => EmptiesFate::Left,
        };
        self.empties.push((good.to_owned(), room, fate));
    }

    fn depart(&mut self, item: ItemId) {
        self.changes.push(ItemChange::DepartPart {
            item,
            qty: 1,
            reason: DepartReason::WalkIn,
        });
    }
}

/// Plant die Getränke und den Kasten dieser Stunde.
fn plan(
    world: &World,
    spec: &BusinessSpec,
    account: &AccountId,
    litter: &mut Litter,
    now: SimTime,
) -> Sale {
    let def = &spec.walk_in_drinks;
    let seed = world.resource::<WorldSeed>().0;
    let margin = world.resource::<ItemRules>().0.drop_margin_cm;
    let catalog = world.resource::<GoodsCatalog>();
    let mut sale = Sale::default();
    let Some(&home) = spec.places.first() else {
        return sale;
    };
    let spots = spots(world, home, &def.place_weights);
    let mut rng = business_rng(seed, DRINKS_STREAM, now, account);
    for (good, &want) in &def.per_hour {
        let mut shelves = Shelves::new(world, spec, account, good);
        for _ in 0..want {
            let Some((display, item)) = shelves.take() else {
                break;
            };
            sale.sell(catalog, good, display);
            let here = rng.next_u64() % 1_000 < u64::from(def.drunk_here_permille);
            let spot = draw_spot(&mut rng, &spots, margin);
            let rest = catalog.goods[good].remains.as_deref();
            let left = spot
                .filter(|_| here)
                .zip(rest)
                .and_then(|((room, pose), rest)| {
                    let at = litter.place(world, room, rest, pose, now)?;
                    Some((room, rest, at))
                });
            if let Some((room, rest, at)) = left
                && let Some(create) = remains_change(good, None, at, catalog)
            {
                sale.changes.push(ItemChange::Consume { item, qty: 1 });
                sale.changes.push(create);
                sale.leave(rest, room, &at);
            } else {
                sale.depart(item);
            }
        }
    }
    if let Some(container) = &def.crate_offer {
        let midnight = SimTime::at(now.day(), 0, 0);
        let mut rng = business_rng(seed, CRATE_STREAM, midnight, account);
        let hour = crate_hour(&mut rng, spec, container.day_permille, now.day());
        let good = &container.good;
        if hour == Some(now.hour())
            && let Some((display, item)) = Shelves::new(world, spec, account, good).take()
        {
            sale.sell(catalog, good, display);
            let at = draw_spot(&mut rng, &spots, margin)
                .and_then(|(room, pose)| Some((room, litter.place(world, room, good, pose, now)?)));
            if let Some((room, to)) = at {
                sale.leave(good, room, &to);
                sale.changes.push(ItemChange::Move {
                    item,
                    qty: 1,
                    to,
                    owner: None,
                    status: ItemStatus::Owned,
                });
            } else {
                sale.depart(item);
            }
        }
    }
    sale
}

/// Laufkundschaft zur vollen Stunde `now`, je offenem Betrieb nach Konto. Sie
/// zahlt Preise und Pfand in zwei Buchungen. Wie bei der Lieferung: prüfen,
/// buchen, übernehmen. Volle Stunden sind immer Haltepunkte, der Fahrplan
/// braucht dafür keinen eigenen Term.
pub(super) fn walk_in_drinks(world: &mut World, now: SimTime) {
    let businesses = world.resource::<Businesses>();
    let catalog = &world.resource::<BusinessCatalog>().0;
    let open: Vec<(AccountId, BusinessSpec)> = catalog
        .iter()
        .filter(|(_, spec)| {
            let def = &spec.walk_in_drinks;
            !def.per_hour.is_empty() || def.crate_offer.is_some()
        })
        .filter(|(account, _)| {
            let state = businesses.by_account.get(*account);
            let today = state.and_then(|s| s.days.get(&now.day()));
            today.is_some_and(|plan| plan.is_open(now))
        })
        .map(|(account, spec)| (account.clone(), spec.clone()))
        .collect();
    if open.is_empty() {
        return;
    }
    let mut litter = Litter::new(world);
    for (account, spec) in open {
        let sale = plan(world, &spec, &account, &mut litter, now);
        apply(world, &account, sale, now);
    }
}

/// Bucht und übernimmt den Verkauf einer Stunde.
fn apply(world: &mut World, account: &AccountId, sale: Sale, now: SimTime) {
    if let Err(err) = world.resource::<Items>().check(&sale.changes) {
        debug_assert!(false, "Getränke der Laufkundschaft abgelehnt: {err}");
        return;
    }
    let mut paid = [Money::ZERO; 2];
    let flows = [
        (
            sale.price,
            FlowCategory::WalkInCustomers,
            BookingPurpose::WalkInDrinks,
        ),
        (
            sale.deposit,
            FlowCategory::Deposit,
            BookingPurpose::WalkInDeposit,
        ),
    ];
    for ((amount, category, purpose), paid) in flows.into_iter().zip(&mut paid) {
        if !amount.is_positive() {
            continue;
        }
        let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::OutsideWorld(category),
                Party::Account(account.clone()),
                amount,
                purpose,
            )
        });
        match booked {
            Ok(()) => *paid = amount,
            Err(err) => {
                debug_assert!(false, "Buchung der Laufkundschaft abgelehnt: {err}");
                return;
            }
        }
    }
    world
        .resource_mut::<Items>()
        .apply(&sale.changes)
        .expect("Verkauf vorher geprüft");
    let mut businesses = world.resource_mut::<Businesses>();
    if let Some(state) = businesses.by_account.get_mut(account) {
        let c = &mut state.counters;
        for (good, n) in sale.units {
            *c.walk_in_units.entry(good).or_default() += n;
        }
        c.walk_in_revenue += paid[0];
        c.deposit.collected += paid[1];
    }
    let mut events = world.resource_mut::<EmptiesEvents>();
    for (good, place, fate) in sale.empties {
        let buyer = Buyer::WalkIn;
        events.push(now, EmptiesEventKind::New { good, place, buyer });
        events.push(now, EmptiesEventKind::Fate(fate));
    }
    for object in sale.displays {
        crate::queues::touch_object(world, object);
    }
}

#[cfg(test)]
mod tests;
