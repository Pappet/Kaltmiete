//! Kennzahlen loser Gegenstände (Issue #79, Notiz 0046): Bestand am
//! Tagesende aus `Items`, Geräumtes als Tagesdifferenz der Zähler.

use city_sim::goods::loose::is_public;
use city_sim::{DepartReason, GoodsCounters, ItemLocation, Items, PlaceIndex, SimWorld};
use serde::Serialize;
use std::collections::BTreeMap;

/// Lose Gegenstände eines Spieltags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LooseMetrics {
    /// Lose Gegenstände am Tagesende (`lose_gegenstaende`).
    pub items: u64,
    /// Größte Zahl in einem öffentlichen Raum am Tagesende
    /// (`lose_max_je_raum`).
    pub max_per_public_room: u64,
    /// Davon herrenlos (`lose_herrenlos`).
    pub ownerless: u64,
    /// Von der Stadtreinigung an diesem Tag geräumt (Stück) je Warentyp
    /// (`entsorgt_stueck`).
    pub disposed: BTreeMap<String, u64>,
}

impl LooseMetrics {
    /// Misst am Tagesende; `before` sind die Zähler des Vortags.
    pub(crate) fn measure(before: &GoodsCounters, sim: &SimWorld) -> Self {
        let world = sim.world();
        let items = world.resource::<Items>();
        let places = world.resource::<PlaceIndex>();
        let mut m = Self::default();
        for (room, count) in items.loose_rooms() {
            m.items += count as u64;
            if places.meta(room).is_some_and(is_public) {
                m.max_per_public_room = m.max_per_public_room.max(count as u64);
            }
        }
        m.ownerless = items
            .iter()
            .filter(|(_, i)| i.owner.is_none() && matches!(i.location, ItemLocation::Loose { .. }))
            .count() as u64;
        for (key, n) in &items.counters().departed {
            let today = n - before.departed.get(key).copied().unwrap_or(0);
            if key.1 == DepartReason::Disposal && today > 0 {
                m.disposed.insert(key.0.clone(), today);
            }
        }
        m
    }

    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert): die drei Bestände an jedem
    /// Tag, Geräumtes nur mit Werten.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, u64)> {
        let mut rows = vec![
            ("lose_gegenstaende", "", self.items),
            ("lose_max_je_raum", "", self.max_per_public_room),
            ("lose_herrenlos", "", self.ownerless),
        ];
        for (good, n) in &self.disposed {
            rows.push(("entsorgt_stueck", good, *n));
        }
        rows
    }
}
