//! Stabile IDs. Sie sind die Grundlage für deterministische Sortierung
//! (siehe Projektplan, „Regeln für Determinismus“, Punkt 4 und 5).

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
}
