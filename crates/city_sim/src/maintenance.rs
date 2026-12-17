//! Instandhaltung (Issue #54, 2.8): Verschleißprofile und Eigentümer der
//! Objekte.
//!
//! Dieser Teil ist aus dem Content abgeleitet und nicht im Hash, wie
//! `GoodsCatalog` und `AccountDirectory`: [`WearCatalog`] rechnet die
//! Verschleißprofile aus `objects.ron` einmal in Tausendstel um,
//! [`OwnerDirectory`] ordnet jedem Ort eines Gebäudes das Konto seines
//! Eigentümers zu. Ein Objekt bekommt nur dann einen eigenen Zufall
//! (`ObjectState::wear_rng`), wenn sein Typ ausfallen kann und sein Ort ein
//! Eigentümerkonto hat (Entwurf 1.1, 3.5; O19: Objekte der Stadt fallen in
//! #54 nicht aus).

use crate::economy::{AccountId, CITY_OWNER};
use bevy_ecs::prelude::*;
use city_content::{Registry, WearProfile};
use city_core::PlaceId;
use std::collections::BTreeMap;

/// Verschleißprofil in Tausendsteln Zustandspunkten (100 Punkte = 100 000),
/// beim Laden einmal umgerechnet. `failure_scale` ist im Content ein `f32`;
/// die Ladeprüfung verlangt bei einer Ausfallschwelle einen ganzzahligen
/// Wert ≥ 1, hier wird nur noch gerundet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearSpec {
    pub per_use_milli: u32,
    pub per_day_milli: u32,
    pub failure_below_milli: u32,
    pub failure_scale: u32,
}

impl WearSpec {
    /// Rechnet ein Content-Profil um (`(x · 1000).round()`).
    pub fn from_profile(p: &WearProfile) -> Self {
        Self {
            per_use_milli: milli(p.per_use),
            per_day_milli: milli(p.per_day),
            failure_below_milli: u32::from(p.failure_below) * crate::objects::CONDITION_SCALE,
            failure_scale: if p.failure_scale.is_finite() && p.failure_scale > 0.0 {
                p.failure_scale.round() as u32
            } else {
                0
            },
        }
    }

    /// Verschleißt der Typ überhaupt (`per_use > 0 || per_day > 0`)?
    pub fn wears(&self) -> bool {
        self.per_use_milli > 0 || self.per_day_milli > 0
    }

    /// Kann der Typ ausfallen (`wears()` und eine Ausfallschwelle)?
    pub fn can_fail(&self) -> bool {
        self.wears() && self.failure_below_milli > 0
    }

    /// Passiv: nur Tagesverschleiß, Ausfallwurf je Tag (im MVP: Heizung).
    pub fn passive(&self) -> bool {
        self.per_use_milli == 0 && self.per_day_milli > 0
    }
}

/// Bruchteil in Tausendstel, gerundet; negative und nicht endliche Werte
/// (von der Ladeprüfung abgewiesen) werden 0.
fn milli(x: f32) -> u32 {
    if x.is_finite() && x > 0.0 {
        (x * 1000.0).round() as u32
    } else {
        0
    }
}

/// Objekttyp → Verschleißprofil; nur Typen mit [`WearSpec::wears`]. Beim
/// Erzeugen der Welt aus der `Registry` gebaut, nicht im Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct WearCatalog(pub BTreeMap<String, WearSpec>);

impl WearCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(
            registry
                .objects
                .values()
                .map(|ty| (ty.id.clone(), WearSpec::from_profile(&ty.wear)))
                .filter(|(_, spec)| spec.wears())
                .collect(),
        )
    }
}

/// Ort → Eigentümerkonto (`AccountId::owner(viertel, building.owner)`), beim
/// Bevölkern vor den Objekten gebaut. Es sind genau die Konten, die
/// `plan_accounts` anlegt: Gebäude der Stadt (ohne Konto) fehlen, ebenso
/// Außenzonen und Außenwelt. Abgeleitet, nicht im Hash; Vorbild
/// `AccountDirectory`.
#[derive(Resource, Clone, Debug, Default)]
pub struct OwnerDirectory {
    pub by_place: BTreeMap<PlaceId, AccountId>,
}

impl OwnerDirectory {
    /// Orte des Viertels `district_id` mit ihrem Eigentümerkonto, nach Ort
    /// sortiert (leer bei unbekanntem Viertel).
    pub(crate) fn plan(registry: &Registry, district_id: &str) -> Vec<(PlaceId, AccountId)> {
        let (Some(def), Some(layout)) = (
            registry.district(district_id),
            registry.district_layout(district_id),
        ) else {
            return Vec::new();
        };
        let owners: BTreeMap<&str, AccountId> = def
            .buildings
            .iter()
            .filter(|b| b.owner != CITY_OWNER)
            .map(|b| (b.id.as_str(), AccountId::owner(district_id, &b.owner)))
            .collect();
        layout
            .place_ids()
            .values()
            .filter_map(|&place| {
                let building = layout.place_meta(place)?.building_id.as_deref()?;
                Some((place, owners.get(building)?.clone()))
            })
            .collect()
    }

    /// Konto des Eigentümers am Ort `place`.
    pub fn owner_of(&self, place: PlaceId) -> Option<&AccountId> {
        self.by_place.get(&place)
    }
}

#[cfg(test)]
mod tests;
