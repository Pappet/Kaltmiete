//! Lose Gegenstände in Räumen (Issue #79): Pose und Aufgeben des Eigentums.
//!
//! Ein loser Gegenstand ist passiv: keine Weckzeit, keine Bewegung. Er ist
//! immer ein einzelnes Stück und wird nie zusammengefasst.

use super::{Item, ItemChange, ItemStatus};
use city_content::{GRID_CELL_METERS, GridRect};
use city_core::ItemId;
#[cfg(any(test, feature = "test-hooks"))]
use {
    super::{CreateReason, ItemLocation, Items},
    crate::economy::AccountId,
    bevy_ecs::prelude::World,
    city_core::{PlaceId, SimTime},
};

/// Lage eines losen Gegenstands in Viertel-Koordinaten (wie
/// `PlaceMeta::rect`), eingerastet auf 1 cm und 1°. Die Höhe folgt aus dem
/// Stockwerk des Raums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
        const CELL_CM: i64 = (GRID_CELL_METERS * 100.0) as i64;
        let within = |cm: i32, from: i32, cells: u32| {
            let from = i64::from(from);
            let range = from * CELL_CM..=(from + i64::from(cells)) * CELL_CM;
            range.contains(&i64::from(cm))
        };
        within(self.x_cm, rect.x, rect.w) && within(self.y_cm, rect.y, rect.h)
    }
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
        .resource::<crate::ai::PlaceIndex>()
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
