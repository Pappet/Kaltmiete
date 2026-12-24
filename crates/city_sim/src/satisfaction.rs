//! Zufriedenheit der Mieter und Mietminderung (Issue #56, Notiz 0047).
//!
//! Jedes laufende Mietverhältnis hat einen Wert von 0 bis 100 Punkten
//! ([`TenantSatisfaction`], gerechnet in Tausendsteln).
//!
//! Im Hash steht nur [`Satisfaction`]. Regeln und Pflichtobjekte
//! ([`SatisfactionRules`], [`RequiredObjects`]) kommen aus dem Content, die
//! Teilfaktoren ([`SatisfactionDetails`]) sind Debug-Daten.

use crate::determinism::StateHasher;
use bevy_ecs::prelude::*;
use city_content::{Registry, SatisfactionBalance};
use city_core::{ContractId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Zufriedenheit eines Mietverhältnisses, im Hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantSatisfaction {
    /// Wert in Tausendsteln eines Punkts, 0..=100_000.
    pub value_milli: u32,
    /// Bewertungen in Folge unter `notice_below`.
    pub low_days: u32,
    /// Summe von `ClimateExposure::cool_awake_ticks` der Mitglieder bei der
    /// letzten Bewertung; die nächste zählt nur, was dazukam.
    pub cool_seen: u64,
}

/// Zufriedenheit je laufendem Vertrag. Ein Eintrag entsteht am ersten Morgen
/// des Vertrags und verschwindet mit ihm ([`forget`]).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Satisfaction(pub BTreeMap<ContractId, TenantSatisfaction>);

impl Satisfaction {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (id, tenant) in &self.0 {
            h.write_u64(u64::from(id.raw()));
            h.write_u64(u64::from(tenant.value_milli));
            h.write_u64(u64::from(tenant.low_days));
            h.write_u64(tenant.cool_seen);
        }
    }
}

/// Teilfaktoren einer Bewertung in Tausendsteln eines Punkts, 0..=100_000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SatisfactionParts {
    pub at: SimTime,
    /// Funktionierende Pflichtobjekte.
    pub objects: u32,
    /// Raumtemperatur in der Wachzeit.
    pub temperature: u32,
    /// Reaktionszeit auf gemeldete Mängel.
    pub reaction: u32,
    /// Gewichtetes Mittel der drei, auf das der Wert zuläuft.
    pub target: u32,
    /// Minuten wach unter der Komfortgrenze seit der letzten Bewertung, je Kopf.
    pub cool_minutes_per_head: u32,
}

/// Letzte Bewertung je Vertrag, für Monitor und Report. Debug-Daten: weder im
/// Hash noch im Speicherstand, nach dem Laden also leer bis zum nächsten Morgen.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct SatisfactionDetails(pub BTreeMap<ContractId, SatisfactionParts>);

/// Regeln aus `balance.satisfaction`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SatisfactionRules {
    pub balance: SatisfactionBalance,
}

impl SatisfactionRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            balance: registry.balance.satisfaction,
        }
    }
}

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

/// Legt alle Ressourcen dieses Moduls an.
pub(crate) fn init(world: &mut World, registry: &Registry) {
    world.insert_resource(Satisfaction::default());
    world.insert_resource(SatisfactionDetails::default());
    world.insert_resource(SatisfactionRules::from_registry(registry));
    world.insert_resource(RequiredObjects::from_registry(registry));
}

/// Der Vertrag `id` ist beendet: Seine Zufriedenheit entfällt.
pub(crate) fn forget(world: &mut World, id: ContractId) {
    world.resource_mut::<Satisfaction>().0.remove(&id);
    world.resource_mut::<SatisfactionDetails>().0.remove(&id);
}

#[cfg(test)]
mod tests;
