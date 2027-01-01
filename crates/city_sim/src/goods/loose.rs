//! Lose Gegenstände in Räumen (Issue #79): Pose, öffentliche Räume und
//! Grenzen, Aufgeben des Eigentums und der Wegzug eines Haushalts.
//!
//! Ein loser Gegenstand ist passiv: keine Weckzeit, keine Bewegung. Er ist
//! immer ein einzelnes Stück und wird nie zusammengefasst.

use super::{DepartReason, GoodsCatalog, Item, ItemChange, ItemLocation, ItemStatus, Items};
use crate::ai::PlaceIndex;
use crate::economy::AccountId;
use crate::objects::{ObjectCatalog, ObjectIndex, SmartObject};
use bevy_ecs::prelude::World;
use city_content::{AccessRule, ContainerDef, GRID_CELL_METERS, GridRect, ItemsBalance, PlaceMeta};
use city_core::{ItemId, ObjectId, PlaceId};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "test-hooks"))]
use {super::CreateReason, city_core::SimTime};

/// Kantenlänge einer Rasterzelle in cm.
const CELL_CM: i64 = (GRID_CELL_METERS * 100.0) as i64;

/// Lage eines losen Gegenstands in Viertel-Koordinaten (wie
/// `PlaceMeta::rect`), eingerastet auf 1 cm und 1°. Die Höhe folgt aus dem
/// Stockwerk des Raums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LoosePose {
    pub x_cm: i32,
    pub y_cm: i32,
    /// Drehung um die Hochachse, 0 bis 359.
    pub yaw_deg: u16,
}

impl LoosePose {
    /// Rastet eine Lage in Metern und Grad ein.
    pub fn snapped(x_m: f64, y_m: f64, yaw_deg: f64) -> Self {
        let cm = |v: f64| (v * 100.0).round() as i32;
        Self {
            x_cm: cm(x_m),
            y_cm: cm(y_m),
            // Erst runden, dann falten: 359,6° ist 0°.
            yaw_deg: yaw_deg.round().rem_euclid(360.0) as u16,
        }
    }

    /// Liegt die Pose im Grundriss `rect` (Kanten gehören dazu)?
    pub fn is_inside(&self, rect: &GridRect) -> bool {
        let within = |cm: i32, from: i32, cells: u32| {
            let from = i64::from(from);
            let range = from * CELL_CM..=(from + i64::from(cells)) * CELL_CM;
            range.contains(&i64::from(cm))
        };
        within(self.x_cm, rect.x, rect.w) && within(self.y_cm, rect.y, rect.h)
    }
}

/// Zufällige Ablagepose im Grundriss `rect`, mindestens `margin_cm` von der
/// Kante; ist der Raum dafür zu schmal, auf der Mittellinie. Den Strom gibt
/// der Aufrufer (`determinism::drop_rng` für einen Agenten). Immer drei
/// Züge. Möbel und Türöffnungen zählen hier nicht, danach rückt `ground::settled`.
pub fn drop_pose(rng: &mut ChaCha8Rng, rect: &GridRect, margin_cm: u32) -> LoosePose {
    let mut below = |n: u64| (rng.next_u64() % n) as i64;
    let mut axis = |from: i32, cells: u32| {
        let from = i64::from(from) * CELL_CM;
        let length = i64::from(cells) * CELL_CM;
        let free = (length - 2 * i64::from(margin_cm)).max(0);
        // Gezogen wird auch ohne Spielraum, damit die Folge gleich bleibt.
        let offset = below(free as u64 + 1);
        (from + (length - free) / 2 + offset) as i32
    };
    let x_cm = axis(rect.x, rect.w);
    let y_cm = axis(rect.y, rect.h);
    LoosePose {
        x_cm,
        y_cm,
        yaw_deg: below(360) as u16,
    }
}

/// Öffentlicher Raum im Sinne der losen Gegenstände: mit Grundriss und frei
/// zugänglich, also Außenzonen, Treppenhäuser und Verkaufsräume, auch
/// außerhalb der Öffnungszeiten. Alles andere ist privat.
pub fn is_public(place: &PlaceMeta) -> bool {
    place.rect.is_some() && place.access == AccessRule::Public
}

/// Höchstzahl loser Gegenstände in einem Raum.
pub const fn room_limit(limits: &ItemsBalance, public: bool) -> u32 {
    if public {
        limits.max_loose_public_room
    } else {
        limits.max_loose_private_room
    }
}

/// Lose Gegenstände in allen öffentlichen Räumen zusammen.
pub fn public_count(world: &World) -> u32 {
    let places = world.resource::<PlaceIndex>();
    world
        .resource::<Items>()
        .loose_rooms()
        .filter(|(room, _)| places.meta(*room).is_some_and(is_public))
        .map(|(_, count)| count as u32)
        .sum()
}

/// Ort und Beschreibung des Behälters `object`, wenn das Objekt einer ist.
pub fn container_of(world: &World, object: ObjectId) -> Option<(PlaceId, &ContainerDef)> {
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let smart = world.get::<SmartObject>(entity)?;
    let types = &world.resource::<ObjectCatalog>().objects;
    let def = types.get(&smart.type_id)?.container.as_ref()?;
    Some((smart.place, def))
}

/// Nimmt der Behälter `def` die Ware `good` an? Größe und Platz zählen hier
/// nicht.
pub(crate) fn accepts(def: &ContainerDef, good: &str, catalog: &GoodsCatalog) -> bool {
    let tags = catalog.goods.get(good).map(|g| &g.tags);
    def.accepts.is_empty() || tags.is_some_and(|tags| def.accepts.iter().any(|a| tags.contains(a)))
}

/// Herrenlose Posten, wo sie nicht hingehören: getragen oder in einem Objekt,
/// das kein öffentlicher Behälter ist. Immer 0, solange Ware nur über die
/// Interaktionen und die Räumung den Eigentümer verliert.
pub fn ownerless_misplaced(world: &World) -> usize {
    let misplaced = |location: &ItemLocation| match location {
        ItemLocation::Loose { .. } => false,
        ItemLocation::Carried { .. } => true,
        ItemLocation::InObject { object } => {
            container_of(world, *object).is_none_or(|(_, def)| !def.public)
        }
    };
    world
        .resource::<Items>()
        .iter()
        .filter(|(_, item)| item.owner.is_none() && misplaced(&item.location))
        .count()
}

/// Was nach einer Änderung am Content niemand mehr nehmen könnte: Loses ohne
/// Größe und Herrenloses in einem Objekt, das kein öffentlicher Behälter dafür
/// ist. Eigenes darf überall lagern (Kühlschrank). Nur fürs Laden; im Lauf
/// zählt [`ownerless_misplaced`] für die Waren-Erhaltung.
pub(crate) fn stranded_items(world: &World) -> Vec<String> {
    let catalog = world.resource::<GoodsCatalog>();
    let mut found = Vec::new();
    for (id, item) in world.resource::<Items>().iter() {
        let (good, size) = (&item.good, catalog.size(&item.good));
        match item.location {
            ItemLocation::Loose { room, .. } if size.is_none() => {
                found.push(format!("{id} ({good}) lose in {room}, ohne Größe"));
            }
            ItemLocation::InObject { object } if item.owner.is_none() => {
                let fits = container_of(world, object).is_some_and(|(_, def)| {
                    def.public && size.is_some() && accepts(def, good, catalog)
                });
                if !fits {
                    found.push(format!(
                        "{id} ({good}, Größe {size:?}) herrenlos in {object}, das kein \
                         öffentlicher Behälter dafür ist"
                    ));
                }
            }
            _ => {}
        }
    }
    found
}

/// Ein Haushalt verlässt das Viertel: Was ihm lose gehört, wird überall
/// herrenlos und bleibt liegen; was jemand für ihn trägt oder in Objekten
/// liegt (Kühlschrank), geht als Abgang „Wegzug“ mit. Danach gehört dem
/// Haushalt nichts mehr.
///
/// `goods::depart_with` ruft sie, wenn mit dem letzten Mitglied der Haushalt
/// geht; wer Bewohner über `SimWorld::despawn_agent` entfernt, muss nichts
/// aufrufen. Unbezahlte Ware gehört dem Betrieb und ist nicht betroffen.
pub fn release_household(world: &mut World, household: &AccountId) {
    let changes: Vec<ItemChange> = world
        .resource::<Items>()
        .iter()
        .filter(|(_, item)| item.owner.as_ref() == Some(household))
        .map(|(id, item)| match item.location {
            ItemLocation::Loose { .. } => disown(id, item),
            ItemLocation::Carried { .. } | ItemLocation::InObject { .. } => ItemChange::Depart {
                item: id,
                reason: DepartReason::MovingAway,
            },
        })
        .collect();
    let applied = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(applied.is_ok(), "Wegzug abgelehnt: {applied:?}");
}

/// Änderung, mit der der Eigentümer den Posten aufgibt: Ort, Menge und ID
/// bleiben, danach ist er herrenlos. Nicht für unbezahlte Ware; die geht nur
/// über die Rückgabe zurück.
pub fn disown(id: ItemId, item: &Item) -> ItemChange {
    debug_assert_eq!(item.status, ItemStatus::Owned, "{id} ist unbezahlt");
    ItemChange::Move {
        item: id,
        qty: item.qty,
        to: item.location,
        owner: None,
        status: ItemStatus::Owned,
    }
}

/// Rumpf von `SimWorld::place_loose_for_test`.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn place_for_test(
    world: &mut World,
    good: &str,
    owner: Option<AccountId>,
    room: PlaceId,
    since: SimTime,
) -> ItemId {
    let (x_m, y_m) = world
        .resource::<PlaceIndex>()
        .meta(room)
        .and_then(|m| m.rect)
        .expect("Raum mit Grundriss")
        .center_meters();
    let create = ItemChange::Create {
        good: good.to_owned(),
        qty: 1,
        owner,
        status: ItemStatus::Owned,
        at: ItemLocation::Loose {
            room,
            pose: LoosePose::snapped(x_m, y_m, 0.0),
            since,
        },
        reason: CreateReason::Initial,
    };
    let applied = world.resource_mut::<Items>().apply(&[create]);
    applied.expect("ein einzelnes Stück").ids[0]
}
