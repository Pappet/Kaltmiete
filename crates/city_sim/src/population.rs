//! Haushalte und Bewohner aus der Belegung eines Viertels (Umsetzungsplan 1.10,
//! Notiz 0011).
//!
//! [`SimWorld::populate_district`](crate::SimWorld::populate_district) stellt
//! die Möbel eines Viertels auf und erzeugt für jede Wohnung mit
//! `Occupancy::Household` einen Haushalt mit Bewohnern. Alles hängt nur vom
//! Welt-Seed und von stabilen String-Schlüsseln ab:
//!
//! - **IDs** werden aus den Schlüsseln gehasht ([`object_id`], [`household_id`],
//!   [`contract_id`], [`resident_id`]). Ein neues Objekt oder ein neuer Bewohner verschiebt keine
//!   anderen IDs. Das oberste Bit ist gesetzt, damit generierte IDs nie mit
//!   von Hand vergebenen (Tests, Last-Agenten) kollidieren.
//! - **Namen, Geschlecht und Alter** kommen aus eigenen RNG-Strömen je Haushalt
//!   und Bewohner. Der `AgentRng` der Bewohner bleibt unberührt.

use crate::ai::KnownPlaces;
use crate::day_plan::RoleError;
use crate::determinism::{StateHasher, agent_rng};
use crate::objects::{InteractionError, ObjectStart};
use bevy_ecs::prelude::*;
use city_content::{
    AccessRule, DistrictDef, DistrictLayout, Gender, HouseholdStartDef, NameLists, Occupancy,
    Registry, RoleDef, UnitDef, UnitKind,
};
use city_core::ids::generated_id;
pub use city_core::ids::{GENERATED_ID_BIT, object_id};
use city_core::{AgentId, ContractId, HouseholdId, ObjectId, PlaceId};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const HOUSEHOLD_STREAM: u64 = 0x686f_7573_6568_6f6c;
const IDENTITY_STREAM: u64 = 0x6964_656e_7469_7479;
/// Versuche, einen im Haushalt noch freien Vornamen zu ziehen.
const NAME_ATTEMPTS: usize = 8;

/// Name, Geschlecht und Alter einer Person (Projektplan, „Identität und
/// Persönlichkeit“). Gehört zum Zustand.
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub first_name: String,
    pub last_name: String,
    pub gender: Gender,
    /// Alter in Jahren zum Spielbeginn.
    pub age: u8,
}

impl Identity {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_str(&self.first_name);
        h.write_str(&self.last_name);
        h.write_u64(match self.gender {
            Gender::Female => 0,
            Gender::Male => 1,
        });
        h.write_u64(u64::from(self.age));
    }
}

/// Zugehörigkeit eines Agenten zu einem Haushalt.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdMember(pub HouseholdId);

/// Ein Haushalt: Wohnung und Mitglieder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Household {
    pub id: HouseholdId,
    pub district: String,
    /// Stabile ID der Wohnung (`UnitDef::id`).
    pub unit: String,
    /// Wohnort der Mitglieder (erster Raum der Wohnung). `None` nach der Räumung des
    /// Spielers, bis er wieder mietet; `unit` nennt dann seine letzte Wohnung (Notiz 0070).
    pub home: Option<PlaceId>,
    /// Mitglieder in der Reihenfolge der Belegung.
    pub members: Vec<AgentId>,
}

/// Alle Haushalte, nach ID sortiert. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, Serialize, Deserialize)]
pub struct Households(pub BTreeMap<HouseholdId, Household>);

impl Households {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for hh in self.0.values() {
            h.write_u64(u64::from(hh.id.raw()));
            h.write_str(&hh.district);
            h.write_str(&hh.unit);
            // Mit Wohnung derselbe Wert wie immer; die Nummer keines Orts ist so groß.
            h.write_u64(hh.home.map_or(u64::MAX, |home| u64::from(home.raw())));
            h.write_u64(hh.members.len() as u64);
            for m in &hh.members {
                h.write_u64(u64::from(m.raw()));
            }
        }
    }
}

/// Was `populate_district` angelegt hat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopulationSummary {
    pub objects: usize,
    pub households: usize,
    pub residents: usize,
}

/// Fehler beim Bevölkern eines Viertels. Bei einem Fehler ist die Welt
/// unverändert (alle Prüfungen laufen vor dem ersten Spawn).
#[derive(Debug, Error, PartialEq)]
pub enum PopulationError {
    #[error("unbekanntes Viertel `{0}`")]
    UnknownDistrict(String),
    #[error("Viertel `{0}` ist bereits bevölkert")]
    AlreadyPopulated(String),
    #[error("keine Namenslisten geladen (`names.ron`)")]
    MissingNames,
    #[error("unbekannte Rolle `{0}`")]
    UnknownRole(String),
    #[error("Wohnung `{0}` hat keine Räume")]
    EmptyUnit(String),
    /// `workplace`: Art oder Schlüssel des Orts.
    #[error("kein Arbeitsort `{workplace}` für Rolle `{role}` im Viertel")]
    NoWorkplace { role: String, workplace: String },
    #[error("ID-Kollision bei {kind} `{key}`")]
    IdCollision { kind: &'static str, key: String },
    #[error(transparent)]
    Role(#[from] RoleError),
    #[error(transparent)]
    Object(#[from] InteractionError),
}

/// Stabile `HouseholdId` der Wohnung `unit`.
pub fn household_id(district: &str, unit: &str) -> HouseholdId {
    HouseholdId(generated_id("household", &format!("{district}/{unit}")))
}

/// Stabile `ContractId` des ersten Mietvertrags der Wohnung `unit`.
pub fn contract_id(district: &str, unit: &str) -> ContractId {
    ContractId(generated_id("contract", &format!("{district}/{unit}")))
}

/// Stabile `AgentId` des `index`-ten Mitglieds der Belegung von `unit`.
pub fn resident_id(district: &str, unit: &str, index: usize) -> AgentId {
    AgentId(generated_id(
        "resident",
        &format!("{district}/{unit}/{index}"),
    ))
}

/// Zufallszahl in `0..n` (n > 0). Die winzige Schiefe von `%` ist hier egal.
pub(crate) fn pick(rng: &mut ChaCha8Rng, n: usize) -> usize {
    (rng.next_u64() % n as u64) as usize
}

/// Straße einer Adresse: alles vor der Hausnummer (`"Ackerstraße 3"` →
/// `"Ackerstraße"`).
pub(crate) fn street_of(address: &str) -> &str {
    match address.rsplit_once(' ') {
        Some((street, number)) if number.starts_with(|c: char| c.is_ascii_digit()) => street,
        _ => address,
    }
}

/// Ein Bewohner, fertig geplant, aber noch nicht gespawnt.
pub(crate) struct ResidentPlan {
    pub id: AgentId,
    pub role: String,
    pub workplace: Option<PlaceId>,
    pub identity: Identity,
}

/// Ein Haushalt, fertig geplant.
pub(crate) struct HouseholdPlan {
    pub household: Household,
    pub residents: Vec<ResidentPlan>,
    pub known: KnownPlaces,
    /// Startwerte der Wohnung (Issue #52, `UnitDef::start`).
    pub start: HouseholdStartDef,
}

/// Ein Objekt der Möblierung, fertig geplant (Issue #54: statt eines Tupels,
/// damit der Startzustand mitwandern kann).
pub(crate) struct PlannedObject {
    pub id: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    /// Startzustand aus Viertel oder Szenario (Issue #54).
    pub start: ObjectStart,
}

/// Alles, was `populate_district` anlegt, vor dem ersten Spawn berechnet.
pub(crate) struct PopulationPlan {
    pub objects: Vec<PlannedObject>,
    pub households: Vec<HouseholdPlan>,
}

/// Plant Möbel und Bewohner eines Viertels. Liest nur; prüft IDs gegen die
/// bereits vergebenen (`taken_*`).
pub(crate) fn plan_population(
    registry: &Registry,
    district_id: &str,
    seed: u64,
    taken_objects: &BTreeSet<ObjectId>,
    taken_agents: &BTreeSet<AgentId>,
    taken_households: &BTreeSet<HouseholdId>,
) -> Result<PopulationPlan, PopulationError> {
    let unknown = || PopulationError::UnknownDistrict(district_id.to_owned());
    let def = registry.district(district_id).ok_or_else(unknown)?;
    let layout = registry.district_layout(district_id).ok_or_else(unknown)?;
    let names = registry
        .names
        .as_ref()
        .ok_or(PopulationError::MissingNames)?;

    let mut object_ids = BTreeSet::new();
    let mut objects = Vec::new();
    for obj in layout.placed_objects() {
        let id = object_id(district_id, &obj.key);
        if taken_objects.contains(&id) || !object_ids.insert(id) {
            return Err(PopulationError::IdCollision {
                kind: "Objekt",
                key: obj.key.clone(),
            });
        }
        objects.push(PlannedObject {
            id,
            type_id: obj.object_type.clone(),
            place: obj.place,
            start: ObjectStart {
                condition: obj.condition,
                broken: obj.broken,
            },
        });
    }

    let mut agent_ids = BTreeSet::new();
    let mut households = Vec::new();
    let mut family_names = BTreeSet::new();
    for building in &def.buildings {
        let shops = street_shops(def, layout, street_of(&building.address));
        for unit in &building.units {
            let Some(Occupancy::Household { members }) = &unit.occupancy else {
                continue;
            };
            let plan = plan_household(
                registry,
                district_id,
                layout,
                unit,
                members,
                &shops,
                seed,
                names,
                &mut family_names,
            )?;
            if taken_households.contains(&plan.household.id)
                || households
                    .iter()
                    .any(|p: &HouseholdPlan| p.household.id == plan.household.id)
            {
                return Err(PopulationError::IdCollision {
                    kind: "Haushalt",
                    key: unit.id.clone(),
                });
            }
            for r in &plan.residents {
                if taken_agents.contains(&r.id) || !agent_ids.insert(r.id) {
                    return Err(PopulationError::IdCollision {
                        kind: "Bewohner",
                        key: format!("{}/{}", unit.id, r.identity.full_name()),
                    });
                }
            }
            households.push(plan);
        }
    }
    Ok(PopulationPlan {
        objects,
        households,
    })
}

#[allow(clippy::too_many_arguments)]
fn plan_household(
    registry: &Registry,
    district_id: &str,
    layout: &DistrictLayout,
    unit: &UnitDef,
    members: &[String],
    shops: &[PlaceId],
    seed: u64,
    names: &NameLists,
    family_names: &mut BTreeSet<String>,
) -> Result<HouseholdPlan, PopulationError> {
    let first_room = unit
        .rooms
        .first()
        .ok_or_else(|| PopulationError::EmptyUnit(unit.id.clone()))?;
    let home = layout
        .place_id(&first_room.id)
        .expect("Räume eines kompilierten Viertels haben eine PlaceId");
    let hh_id = household_id(district_id, &unit.id);
    // Eigener Strom je Haushalt (die HouseholdId dient nur als Schlüssel).
    let mut hh_rng = agent_rng(seed ^ HOUSEHOLD_STREAM, AgentId(hh_id.raw()));
    let last_name = draw_last_name(&mut hh_rng, names, family_names);
    family_names.insert(last_name.clone());

    let mut residents = Vec::with_capacity(members.len());
    for (index, role_id) in members.iter().enumerate() {
        let role = registry
            .roles
            .get(role_id)
            .ok_or_else(|| PopulationError::UnknownRole(role_id.clone()))?;
        let workplace =
            role_workplace(layout, role).map_err(|workplace| PopulationError::NoWorkplace {
                role: role_id.clone(),
                workplace,
            })?;
        let id = resident_id(district_id, &unit.id, index);
        let taken: Vec<&str> = residents
            .iter()
            .map(|r: &ResidentPlan| r.identity.first_name.as_str())
            .collect();
        let identity = draw_identity(seed, id, role, names, &last_name, &taken);
        residents.push(ResidentPlan {
            id,
            role: role_id.clone(),
            workplace,
            identity,
        });
    }

    Ok(HouseholdPlan {
        household: Household {
            id: hh_id,
            district: district_id.to_owned(),
            unit: unit.id.clone(),
            home: Some(home),
            members: residents.iter().map(|r| r.id).collect(),
        },
        residents,
        known: KnownPlaces {
            home: Some(home),
            recent: Vec::new(),
            permanent: shops.to_vec(),
        },
        start: unit.start.clone(),
    })
}

/// Familienname für einen neuen Haushalt. Familiennamen sind im Viertel eindeutig, solange
/// die Liste reicht: ab dem Wurf linear zum nächsten, der nicht in `taken` steht (beim
/// Bevölkern die Haushalte in Dateireihenfolge, also stabil). Ist die Liste erschöpft, bleibt
/// der Wurf.
pub(crate) fn draw_last_name(
    rng: &mut ChaCha8Rng,
    names: &NameLists,
    taken: &BTreeSet<String>,
) -> String {
    let len = names.family.len();
    let start = pick(rng, len);
    let free = (0..len)
        .map(|step| (start + step) % len)
        .find(|&i| !taken.contains(&names.family[i]))
        .unwrap_or(start);
    names.family[free].clone()
}

/// Name, Geschlecht und Alter der Person `id`, aus ihrem eigenen Strom. `taken` sind die
/// Vornamen, die es im Haushalt schon gibt.
pub(crate) fn draw_identity(
    seed: u64,
    id: AgentId,
    role: &RoleDef,
    names: &NameLists,
    last_name: &str,
    taken: &[&str],
) -> Identity {
    let mut rng = agent_rng(seed ^ IDENTITY_STREAM, id);
    let gender = if rng.next_u64() & 1 == 0 {
        Gender::Female
    } else {
        Gender::Male
    };
    let given = names.given(gender);
    let mut first_name = given[pick(&mut rng, given.len())].clone();
    for _ in 1..NAME_ATTEMPTS {
        if !taken.contains(&first_name.as_str()) {
            break;
        }
        first_name = given[pick(&mut rng, given.len())].clone();
    }
    let (min_age, max_age) = role.age_range;
    // `saturating_sub`: auch bei einer nicht validierten Registry kein Überlauf.
    let age = min_age + pick(&mut rng, usize::from(max_age.saturating_sub(min_age)) + 1) as u8;
    Identity {
        first_name,
        last_name: last_name.to_owned(),
        gender,
        age,
    }
}

/// Arbeitsort der Rolle im Viertel; `Ok(None)`, wenn sie keinen hat.
///
/// # Errors
/// Art oder Schlüssel des Orts, den es im Viertel nicht gibt.
pub(crate) fn role_workplace(
    layout: &DistrictLayout,
    role: &RoleDef,
) -> Result<Option<PlaceId>, String> {
    let (name, place) = match (&role.workplace_kind, &role.workplace_place) {
        (Some(kind), _) => (kind, workplace_of(layout, kind)),
        (None, Some(key)) => (key, layout.place_id(key)),
        (None, None) => return Ok(None),
    };
    place.map(Some).ok_or_else(|| name.clone())
}

/// Arbeitsort einer Rolle: der Ort mit Raumart `kind` mit der kleinsten
/// `PlaceId` (im Mini-Viertel gibt es je Art genau einen).
fn workplace_of(layout: &DistrictLayout, kind: &str) -> Option<PlaceId> {
    layout
        .place_ids()
        .values()
        .copied()
        .filter(|&p| layout.place_meta(p).is_some_and(|m| m.kind == kind))
        .min()
}

/// Läden der Straße `street`: je Einheit, die ein Laden ist oder einen
/// öffentlichen Raum mit Öffnungszeiten hat, deren erster öffentlicher Raum.
/// Die Aktionswahl kennt über ihn die ganze Einheit.
pub(crate) fn street_shops(
    def: &DistrictDef,
    layout: &DistrictLayout,
    street: &str,
) -> Vec<PlaceId> {
    let mut out = BTreeSet::new();
    for building in def
        .buildings
        .iter()
        .filter(|b| street_of(&b.address) == street)
    {
        for unit in &building.units {
            let public = || unit.rooms.iter().filter(|r| r.access == AccessRule::Public);
            let is_shop =
                unit.kind == UnitKind::Shop || public().any(|r| r.opening_hours.is_some());
            if let Some(room) = public().next().filter(|_| is_shop) {
                out.extend(layout.place_id(&room.id));
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
