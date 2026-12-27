//! Stabile IDs. Sie sind die Grundlage für deterministische Sortierung
//! (siehe Projektplan, „Regeln für Determinismus“, Punkt 4 und 5).

use crate::hash::StateHasher;
use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! stable_id {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u32);

        impl $name {
            pub const fn new(raw: u32) -> Self {
                Self(raw)
            }

            pub const fn raw(self) -> u32 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "#{}"), self.0)
            }
        }
    };
}

stable_id!(
    /// Person (Bewohner oder Spieler).
    AgentId,
    "agent"
);
stable_id!(
    /// Ort in der Orts-Hierarchie (Viertel, Gebäude, Einheit, Raum, Außenwelt).
    PlaceId,
    "place"
);
stable_id!(
    /// Smart Object oder Bauelement.
    ObjectId,
    "object"
);
stable_id!(
    /// Mietvertrag, Arbeitsvertrag oder Auftrag.
    ContractId,
    "contract"
);
stable_id!(
    /// Haushalt mit gemeinsamem Konto und gemeinsamen Aufgaben.
    HouseholdId,
    "household"
);
stable_id!(
    /// Posten im Warenzustand (Issue #49, `city_sim::goods::Items`). Wird aus
    /// einem Zähler im Zustand vergeben und nie wiederverwendet.
    ItemId,
    "item"
);

impl ObjectId {
    /// Kein Objekt: Ziel ist ein loser oder getragener Gegenstand (Issue
    /// #79). Wird nie als echte ID vergeben.
    pub const NONE: ObjectId = ObjectId(u32::MAX);
}

impl ItemId {
    /// Platzhalter für einen erst erwarteten Posten in der Schätzung (noch
    /// nicht genommen). Wird nie als echte ID vergeben.
    pub const ESTIMATED: ItemId = ItemId(u32::MAX);
}

/// Bit, das generierte IDs von Hand vergebenen trennt.
pub const GENERATED_ID_BIT: u32 = 0x8000_0000;

/// Rohwert einer stabilen ID aus dem Schlüssel `key`. `domain` trennt die Arten von
/// IDs. Verfahren und Schlüssel sind Format: Speicherstände und Protokolle nennen die
/// Werte.
pub fn generated_id(domain: &str, key: &str) -> u32 {
    let mut h = StateHasher::default();
    h.write_str(domain);
    h.write_str(key);
    let x = h.finish();
    GENERATED_ID_BIT | ((x ^ (x >> 32)) as u32 & !GENERATED_ID_BIT)
}

/// Stabile `ObjectId` eines platzierten Objekts.
pub fn object_id(district: &str, object_key: &str) -> ObjectId {
    ObjectId(generated_id("object", &format!("{district}/{object_key}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_sort_by_raw_value() {
        let mut ids = vec![AgentId(3), AgentId(1), AgentId(2)];
        ids.sort();
        assert_eq!(ids, vec![AgentId(1), AgentId(2), AgentId(3)]);
    }

    #[test]
    fn display_has_prefix() {
        assert_eq!(PlaceId(7).to_string(), "place#7");
    }

    /// `ItemId::ESTIMATED` liegt über jeder vergebenen ID (Issue #49).
    #[test]
    fn estimated_item_id_is_reserved_maximum() {
        assert_eq!(ItemId(3).to_string(), "item#3");
        assert_eq!(ItemId::ESTIMATED.raw(), u32::MAX);
        assert!(ItemId(u32::MAX - 1) < ItemId::ESTIMATED);
        assert_eq!(ObjectId::NONE.raw(), u32::MAX);
    }

    /// Die Werte stehen in Speicherständen und Protokollen.
    #[test]
    fn generated_ids_are_fixed() {
        for (id, want) in [
            (object_id("mini", "a_flat_2_radiator").raw(), 0x997D_12DA),
            (object_id("mini_2", "a_flat_2_radiator").raw(), 0xB934_FF44),
            (generated_id("household", "mini/a_flat_2"), 0xD423_B83B),
        ] {
            assert_eq!(id, want, "{id:#x}");
        }
    }
}
