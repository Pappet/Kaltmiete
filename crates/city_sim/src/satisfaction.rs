//! Zufriedenheit der Mieter und Mietminderung (Issue #56, Notiz 0047).
//!
//! [`RequiredObjects`] ist aus dem Content abgeleitet und steht nicht im Hash.

use bevy_ecs::prelude::*;
use city_content::Registry;
use std::collections::BTreeMap;

/// Pflichtobjekte: Objekttyp → Mietminderung in Prozent der Kaltmiete. Beim
/// Erzeugen der Welt aus `balance.rent_reduction` und den Tags der Objekttypen
/// gebaut, nicht im Hash. Ein Typ steht genau dann darin, wenn er eines der
/// Tags trägt; bei mehreren gilt der höchste Satz.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RequiredObjects(pub BTreeMap<String, u32>);

impl RequiredObjects {
    pub fn from_registry(registry: &Registry) -> Self {
        let required = &registry.balance.rent_reduction.required;
        Self(
            registry
                .objects
                .values()
                .filter_map(|ty| {
                    let percent = ty.tags.iter().filter_map(|tag| required.get(tag)).max()?;
                    Some((ty.id.clone(), *percent))
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests;
