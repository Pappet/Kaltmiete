//! Der Spieler vermietet eine freie Wohnung in seinem Haus (M5, Notiz 0098).
//!
//! - **Inserat** ([`advertise`]): für jede leere Wohnung seines Hauses, von überall.
//! - **Bewerber** ([`letting_tick`]): Einmal am Tag melden sich je Inserat einige Haushalte aus
//!   der Außenwelt ([`Applicant`]), weniger, wenn seine Mieter unzufrieden sind. Sie warten
//!   einige Tage und springen dann ab. Es gibt sie nur als Daten; Agenten werden sie erst mit
//!   dem Einzug.
//! - **Zusage** ([`answer`]): Sie gilt, und die übrigen Bewerber sind abgelehnt.
//! - **Einzug** ([`move_in`]): am Montag danach, nach dem Zahltag. Der Haushalt bringt sein
//!   Erspartes mit und zahlt davon Kaution und erste Woche (`rent::rent_first_week`). Ab da ist
//!   er ein Haushalt wie jeder andere.
//!
//! Geht das Haus an den Verkäufer zurück, fallen Inserate, Bewerber und Zusagen weg
//! ([`close_all`]). Geld ist bis zum Einzug keins geflossen.
//!
//! Andere Eigentümer vermieten nicht neu. Ohne Inserat des Spielers steht nichts davon im Hash,
//! und nichts zieht Zufall.

use super::Estate;
use super::interact::PlayerEventKind;
use super::job;
use super::mailbox::{self, MessageKind};
use crate::ai::{KnownPlaces, Personality, PlaceIndex};
use crate::departure::Departures;
use crate::determinism::{StateHasher, letting_rng};
use crate::economy::{AccountId, BookingPurpose, Ledger, MoneyRules, Party, basic_top_up};
use crate::maintenance::{DefectId, Defects, UnitKey, file_report, reporters_changed};
use crate::objects::{ObjectCatalog, ObjectsByPlace, SmartObject};
use crate::population::{
    Household, HouseholdMember, Households, Identity, draw_identity, draw_last_name, household_id,
    pick, resident_id, role_workplace, street_of, street_shops,
};
use crate::rent::{self, ContractTerms, Contracts, RentRules, contract_terms, next_contract_id};
use crate::satisfaction::{Satisfaction, SatisfactionRules};
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld, WorldSeed, place_agent_in, spawn_agent_with_role_in};
use bevy_ecs::prelude::*;
use city_content::{
    ApplicantProfile, LettingBalance, NameLists, PlaceCategory, Registry, RoleDef, UnitKind,
};
use city_core::{AgentId, ContractId, FlowCategory, Money, PlaceId, SimTime};
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Tag der Objekte, in denen jemand schläft (`objects.ron`).
const BED_TAG: &str = "sleep_place";

/// Was Bewerber und Einzug aus dem Content brauchen, nicht im Hash.
#[derive(Resource, Clone, Debug)]
pub struct LettingRules {
    balance: LettingBalance,
    names: Option<NameLists>,
    roles: BTreeMap<String, RoleDef>,
    flats: BTreeMap<UnitKey, Flat>,
    /// Arbeitsort je Viertel und Rolle; eine Rolle, für die es dort keinen gibt, fehlt.
    workplaces: BTreeMap<String, BTreeMap<String, Option<PlaceId>>>,
}

/// Eine Wohnung im Content.
#[derive(Clone, Debug)]
struct Flat {
    /// `<viertel>/<gebäude>`.
    building: String,
    /// Miete und Kaution; den Vermieter setzt [`terms`], die ID ist die des ersten Vertrags.
    terms: ContractTerms,
    home: PlaceId,
    /// Läden der Straße, die jeder Bewohner kennt.
    shops: Vec<PlaceId>,
}

impl LettingRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let mut flats = BTreeMap::new();
        let mut workplaces = BTreeMap::new();
        for (id, def) in registry.districts() {
            let Some(layout) = registry.district_layout(id) else {
                continue;
            };
            let places = registry.roles.values();
            let places = places
                .filter_map(|role| Some((role.id.clone(), role_workplace(layout, role).ok()?)));
            workplaces.insert(id.clone(), places.collect());
            for building in &def.buildings {
                let shops = street_shops(def, layout, street_of(&building.address));
                let units = building.units.iter();
                for unit in units.filter(|u| u.kind == UnitKind::Apartment) {
                    let home = unit.rooms.first().and_then(|r| layout.place_id(&r.id));
                    let (Some(terms), Some(home)) = (contract_terms(registry, id, &unit.id), home)
                    else {
                        continue;
                    };
                    let flat = Flat {
                        building: format!("{id}/{}", building.id),
                        home,
                        shops: shops.clone(),
                        terms,
                    };
                    flats.insert(flat.terms.unit.clone(), flat);
                }
            }
        }
        Self {
            balance: registry.balance.letting.clone(),
            names: registry.names.clone(),
            roles: registry.roles.clone(),
            flats,
            workplaces,
        }
    }

    fn workplace(&self, unit: &UnitKey, role: &str) -> Option<Option<PlaceId>> {
        self.workplaces.get(split(unit).0)?.get(role).copied()
    }
}

/// Inserate des Spielers und ihre Bewerber. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Letting {
    pub(crate) listings: BTreeMap<UnitKey, Listing>,
    /// Nummer des letzten Bewerbers, nie neu vergeben: Aus ihr folgen die IDs von Haushalt und
    /// Bewohnern.
    pub(crate) last_number: u32,
}

/// Inserat einer Wohnung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub since: SimTime,
    /// Wer auf Antwort wartet, nach Nummer. Nach einer Zusage leer.
    pub applicants: Vec<Applicant>,
    pub promise: Option<Promise>,
}

/// Zusage an einen Bewerber.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Promise {
    pub applicant: Applicant,
    pub moves_in_at: SimTime,
}

/// Ein Haushalt aus der Außenwelt, der sich bewirbt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applicant {
    pub number: u32,
    pub applied: SimTime,
    /// Dann springt er ab.
    pub until: SimTime,
    /// Geld, das er mitbringt.
    pub savings: Money,
    pub members: Vec<ApplicantMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicantMember {
    pub role: String,
    pub identity: Identity,
}

impl Applicant {
    /// Familienname.
    pub fn name(&self) -> &str {
        self.members
            .first()
            .map_or("", |m| m.identity.last_name.as_str())
    }

    fn hash_into(&self, h: &mut StateHasher) {
        let Self {
            number,
            applied,
            until,
            savings,
            members,
        } = self;
        h.write_u64(u64::from(*number));
        h.write_u64(applied.ticks());
        h.write_u64(until.ticks());
        h.write_u64(savings.cents() as u64);
        h.write_u64(members.len() as u64);
        for ApplicantMember { role, identity } in members {
            h.write_str(role);
            identity.hash_into(h);
        }
    }
}

impl Letting {
    /// Schreibt nichts, solange er nie inseriert hat.
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if *self == Self::default() {
            return;
        }
        let Self {
            listings,
            last_number,
        } = self;
        h.write_str("letting");
        h.write_u64(u64::from(*last_number));
        h.write_u64(listings.len() as u64);
        for (unit, listing) in listings {
            let Listing {
                since,
                applicants,
                promise,
            } = listing;
            h.write_str(&unit.0);
            h.write_u64(since.ticks());
            h.write_u64(applicants.len() as u64);
            for applicant in applicants {
                applicant.hash_into(h);
            }
            h.write_u64(u64::from(promise.is_some()));
            if let Some(Promise {
                applicant,
                moves_in_at,
            }) = promise
            {
                applicant.hash_into(h);
                h.write_u64(moves_in_at.ticks());
            }
        }
    }

    /// Alle Bewerber, auch die mit Zusage.
    pub(crate) fn people(&self) -> impl Iterator<Item = &Applicant> {
        self.listings.values().flat_map(|l| {
            let promised = l.promise.iter().map(|p| &p.applicant);
            l.applicants.iter().chain(promised)
        })
    }
}

/// Warum ein Inserat oder eine Antwort nicht geht. Dann ändert sich nichts.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LettingError {
    #[error("die Wohnung gehört dir nicht")]
    NotYours,
    #[error("die Wohnung ist vermietet")]
    Let,
    #[error("die Wohnung ist schon zugesagt")]
    Promised,
    #[error("diesen Bewerber gibt es nicht mehr")]
    NoApplicant,
    /// Kaution und erste Woche kosten `needed`.
    #[error("der Bewerber kann {needed} für Kaution und erste Woche nicht zahlen")]
    CannotPay { needed: Money },
}

// ---------------------------------------------------------------------------
// Wohnung
// ---------------------------------------------------------------------------

fn split(unit: &UnitKey) -> (&str, &str) {
    unit.0.split_once('/').unwrap_or_default()
}

/// Bedingungen für einen neuen Mieter in `unit`: Miete aus dem Content, Vermieter ist der
/// Spieler. Die ID ist die nächste freie Nummer, denn die aus der Wohnung gehört dem ersten
/// Vertrag.
fn terms(world: &World, unit: &UnitKey) -> Result<ContractTerms, LettingError> {
    let house = world.resource::<Estate>().house.as_ref();
    let flat = world.resource::<LettingRules>().flats.get(unit);
    let (house, flat) = house
        .zip(flat)
        .filter(|(house, flat)| house.building == flat.building)
        .ok_or(LettingError::NotYours)?;
    let contracts = world.resource::<Contracts>();
    if contracts.by_unit.contains_key(unit) {
        return Err(LettingError::Let);
    }
    Ok(ContractTerms {
        id: next_contract_id(contracts),
        landlord: house.account(),
        ..flat.terms.clone()
    })
}

/// Betten in der Wohnung mit dem Raum `home`.
fn beds(world: &World, home: PlaceId) -> usize {
    let types = &world.resource::<ObjectCatalog>().objects;
    let by_place = &world.resource::<ObjectsByPlace>().0;
    let rooms = world.resource::<PlaceIndex>().places_in_unit(home);
    let objects = rooms.iter().filter_map(|room| by_place.get(room)).flatten();
    objects
        .filter(|(_, entity)| {
            let object = world.get::<SmartObject>(*entity);
            let object_type = object.and_then(|o| types.get(&o.type_id));
            object_type.is_some_and(|t| t.tags.iter().any(|tag| tag == BED_TAG))
        })
        .count()
}

// ---------------------------------------------------------------------------
// Eingaben
// ---------------------------------------------------------------------------

/// Inseriert `unit` oder zieht das Inserat zurück, und antwortet ihm. Zweimal dasselbe ändert
/// nichts. Nach einer Zusage bleibt es dabei.
pub(super) fn advertise(world: &mut World, unit: String, on: bool, now: SimTime) {
    let unit = UnitKey(unit);
    let kind = match set_listing(world, &unit, on, now) {
        Ok(()) => PlayerEventKind::FlatAdvertised { unit: unit.0, on },
        Err(error) => PlayerEventKind::LettingRejected(error),
    };
    job::reply(world, kind);
}

fn set_listing(
    world: &mut World,
    unit: &UnitKey,
    on: bool,
    now: SimTime,
) -> Result<(), LettingError> {
    terms(world, unit)?;
    let listings = &mut world.resource_mut::<Letting>().into_inner().listings;
    if listings.get(unit).is_some_and(|l| l.promise.is_some()) {
        return Err(LettingError::Promised);
    }
    if on {
        listings.entry(unit.clone()).or_insert_with(|| Listing {
            since: now,
            applicants: Vec::new(),
            promise: None,
        });
    } else {
        listings.remove(unit);
    }
    Ok(())
}

/// Sagt dem Bewerber `number` zu oder ab und antwortet dem Spieler.
pub(super) fn answer(world: &mut World, number: u32, accept: bool, now: SimTime) {
    let kind = match decide(world, number, accept, now) {
        Ok(moves_in_at) => PlayerEventKind::ApplicantAnswered {
            applicant: number,
            moves_in_at,
        },
        Err(error) => PlayerEventKind::LettingRejected(error),
    };
    job::reply(world, kind);
}

/// Der Einzug nach einer Zusage, `None` nach einer Absage.
fn decide(
    world: &mut World,
    number: u32,
    accept: bool,
    now: SimTime,
) -> Result<Option<SimTime>, LettingError> {
    let listings = world.resource::<Letting>().listings.iter();
    let found = listings.into_iter().find_map(|(unit, listing)| {
        let waiting = listing.applicants.iter();
        let applicant = waiting.into_iter().find(|a| a.number == number)?;
        Some((unit.clone(), applicant.clone()))
    });
    let (unit, applicant) = found.ok_or(LettingError::NoApplicant)?;
    let moves_in_at = if accept {
        let needed = terms(world, &unit)?.move_in_cost();
        if applicant.savings < needed {
            return Err(LettingError::CannotPay { needed });
        }
        let hour = world.resource::<LettingRules>().balance.move_in_hour;
        Some(next_move_in(now, u64::from(hour)))
    } else {
        None
    };
    let listings = &mut world.resource_mut::<Letting>().into_inner().listings;
    let listing = listings.get_mut(&unit).expect("eben gefunden");
    if let Some(moves_in_at) = moves_in_at {
        listing.applicants.clear();
        listing.promise = Some(Promise {
            applicant,
            moves_in_at,
        });
    } else {
        listing.applicants.retain(|a| a.number != number);
    }
    Ok(moves_in_at)
}

/// Der nächste Montag nach `now` um `hour` Uhr.
fn next_move_in(now: SimTime, hour: u64) -> SimTime {
    let offset = hour * SimTime::TICKS_PER_HOUR;
    let week = match now.ticks().checked_sub(offset) {
        None => 0,
        Some(since) => since / SimTime::TICKS_PER_WEEK + 1,
    };
    SimTime(week * SimTime::TICKS_PER_WEEK + offset)
}

// ---------------------------------------------------------------------------
// Takt
// ---------------------------------------------------------------------------

/// Auf dem 5-Minuten-Raster, das auch der Ereignissprung rechnet (`SimSet::Periodic`, nach
/// `estate_tick`): Wer zu lange wartet, springt ab, wer eine Zusage hat, zieht ein, und einmal
/// am Tag kommen neue Bewerber.
pub(crate) fn letting_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) || world.resource::<Letting>().listings.is_empty() {
        return;
    }
    for listing in world.resource_mut::<Letting>().listings.values_mut() {
        listing.applicants.retain(|a| now < a.until);
    }
    let units: Vec<UnitKey> = world
        .resource::<Letting>()
        .listings
        .keys()
        .cloned()
        .collect();
    let hour = world.resource::<LettingRules>().balance.applications_hour;
    let apply = now.tick_of_day() == u64::from(hour) * SimTime::TICKS_PER_HOUR;
    for unit in units {
        let promise = world.resource::<Letting>().listings[&unit].promise.as_ref();
        match promise.map(|p| p.moves_in_at) {
            Some(at) if at <= now => complete(world, &unit, now),
            None if apply => applications(world, &unit, now),
            _ => {}
        }
    }
}

/// Neue Bewerber für `unit`. Alles hängt nur an Seed, Wohnung und Tag, dazu an der Zahl der
/// Betten, dem Ruf und der Nummer des letzten Bewerbers.
fn applications(world: &mut World, unit: &UnitKey, now: SimTime) {
    let rules = world.resource::<LettingRules>().clone();
    let (Some(names), Some(flat)) = (&rules.names, rules.flats.get(unit)) else {
        return;
    };
    let seed = world.resource::<WorldSeed>().0;
    let mut rng = letting_rng(seed, &unit.0, now);
    let count = pick(&mut rng, most_today(world, rules.balance.max_per_day) + 1);
    let beds = beds(world, flat.home);
    let fitting: Vec<&ApplicantProfile> = (rules.balance.profiles.iter())
        .filter(|p| p.roles.len() <= beds)
        .filter(|p| p.roles.iter().all(|r| rules.workplace(unit, r).is_some()))
        .collect();
    let weights: u64 = fitting.iter().map(|p| u64::from(p.weight)).sum();
    if count == 0 || weights == 0 {
        return;
    }
    let mut taken = last_names(world);
    let district = split(unit).0;
    let until = now + u64::from(rules.balance.patience_days) * SimTime::TICKS_PER_DAY;
    let mut arrived = Vec::new();
    let mut last = world.resource::<Letting>().last_number;
    for _ in 0..count {
        let mut draw = rng.next_u64() % weights;
        let profile = fitting.iter().find(|p| {
            let hit = draw < u64::from(p.weight);
            draw = draw.saturating_sub(u64::from(p.weight));
            hit
        });
        let profile = profile.expect("der Wurf liegt unter der Summe");
        let (least, most) = profile.savings;
        // Ganze Zehner: niemand spart auf den Cent genau.
        let steps = ((most - least).cents() / 1_000) as usize + 1;
        let savings = least + Money(pick(&mut rng, steps) as i64 * 1_000);
        last = next_free(world, district, last, profile.roles.len());
        let last_name = draw_last_name(&mut rng, names, &taken);
        taken.insert(last_name.clone());
        let mut members: Vec<ApplicantMember> = Vec::new();
        for (role, id) in profile.roles.iter().zip(member_ids(district, last)) {
            let first: Vec<&str> = (members.iter())
                .map(|m| m.identity.first_name.as_str())
                .collect();
            let def = &rules.roles[role];
            let identity = draw_identity(seed, id, def, names, &last_name, &first);
            members.push(ApplicantMember {
                role: role.clone(),
                identity,
            });
        }
        arrived.push(Applicant {
            number: last,
            applied: now,
            until,
            savings,
            members,
        });
    }
    let mut letting = world.resource_mut::<Letting>();
    letting.last_number = last;
    let listing = letting.listings.get_mut(unit).expect("inseriert");
    listing.applicants.extend(arrived);
    let message = MessageKind::Applications {
        unit: unit.0.clone(),
        count: count as u32,
    };
    mailbox::deliver(world, now, message);
}

/// So viele Bewerber melden sich höchstens an einem Tag: `max` bei zufriedenen Mietern, sonst
/// anteilig zur mittleren Zufriedenheit in seinem Haus, mindestens einer. Ohne bewertete
/// Mieter zählt der Startwert.
fn most_today(world: &World, max: u32) -> usize {
    let house = world.resource::<Estate>().house.as_ref();
    let flats = &world.resource::<LettingRules>().flats;
    let mine = |unit: &UnitKey| {
        let flat = flats.get(unit);
        flat.zip(house)
            .is_some_and(|(flat, house)| flat.building == house.building)
    };
    let satisfaction = &world.resource::<Satisfaction>().0;
    let contracts = world.resource::<Contracts>().active.values();
    let values: Vec<u64> = contracts
        .filter(|c| mine(&c.unit))
        .filter_map(|c| Some(u64::from(satisfaction.get(&c.id)?.value_milli)))
        .collect();
    let mean = match values.len() as u64 {
        0 => u64::from(world.resource::<SatisfactionRules>().balance.start) * 1_000,
        n => values.iter().sum::<u64>() / n,
    };
    (u64::from(max) * mean).div_ceil(100_000).max(1) as usize
}

/// Familiennamen im Viertel und unter allen Bewerbern.
fn last_names(world: &World) -> BTreeSet<String> {
    let agents = world.resource::<AgentIndex>().0.values();
    let residents = agents.filter_map(|&e| Some(world.get::<Identity>(e)?.last_name.clone()));
    let applicants = world.resource::<Letting>().people();
    residents
        .chain(applicants.map(|a| a.name().to_owned()))
        .collect()
}

/// Schlüssel eines Bewerbers, aus dem die IDs folgen. Keine Wohnung heißt so.
fn key(number: u32) -> String {
    format!("bewerber/{number}")
}

fn member_ids(district: &str, number: u32) -> impl Iterator<Item = AgentId> {
    let (district, key) = (district.to_owned(), key(number));
    (0..).map(move |index| resident_id(&district, &key, index))
}

/// Die nächste Nummer nach `last`, deren IDs noch niemand hat, auch kein Weggezogener.
fn next_free(world: &World, district: &str, last: u32, members: usize) -> u32 {
    let free = |&number: &u32| ids_free(world, district, number, members);
    (last + 1..).find(free).expect("es gibt freie Nummern")
}

fn ids_free(world: &World, district: &str, number: u32, members: usize) -> bool {
    let household = household_id(district, &key(number));
    let agents = &world.resource::<AgentIndex>().0;
    let departures = world.resource::<Departures>();
    let account = AccountId::Household(household);
    world.resource::<Ledger>().get(&account).is_none()
        && !world.resource::<Households>().0.contains_key(&household)
        && member_ids(district, number)
            .take(members)
            .all(|id| !agents.contains_key(&id) && departures.get(id).is_none())
}

// ---------------------------------------------------------------------------
// Einzug
// ---------------------------------------------------------------------------

/// Der Tag des Einzugs: Das Inserat ist erledigt. Kommt der Einzug nicht zustande, hängt es
/// wieder, und der Spieler bekommt Post.
fn complete(world: &mut World, unit: &UnitKey, now: SimTime) {
    let listings = &mut world.resource_mut::<Letting>().into_inner().listings;
    let Some(promise) = listings.get_mut(unit).and_then(|l| l.promise.take()) else {
        return;
    };
    let applicant = promise.applicant;
    let tenant = applicant.name().to_owned();
    let message = match move_in(world, unit, applicant, now) {
        Some((contract, terms)) => {
            world.resource_mut::<Letting>().listings.remove(unit);
            MessageKind::TenantMovedIn {
                contract,
                unit: unit.0.clone(),
                tenant,
                deposit: terms.deposit,
                rent: terms.weekly(),
            }
        }
        None => MessageKind::TenantCancelled {
            unit: unit.0.clone(),
            tenant,
        },
    };
    mailbox::deliver(world, now, message);
}

/// Aus dem Bewerber wird ein Haushalt mit Kasse, Bewohnern und Vertrag. `None`, und die Welt
/// bleibt unverändert, wenn etwas nicht mehr passt: Nach dem Laden mit geändertem Content kann
/// die Miete zu hoch sein.
fn move_in(
    world: &mut World,
    unit: &UnitKey,
    applicant: Applicant,
    now: SimTime,
) -> Option<(ContractId, ContractTerms)> {
    let (district, unit_id) = split(unit);
    let terms = terms(world, unit).ok()?;
    let rules = world.resource::<LettingRules>();
    let flat = rules.flats.get(unit)?.clone();
    let members: Vec<(AgentId, Option<PlaceId>, ApplicantMember)> = applicant
        .members
        .iter()
        .zip(member_ids(district, applicant.number))
        .map(|(member, id)| Some((id, rules.workplace(unit, &member.role)?, member.clone())))
        .collect::<Option<_>>()?;
    let household = household_id(district, &key(applicant.number));
    if applicant.savings < terms.move_in_cost()
        || rent::check_terms_free(world, &terms).is_err()
        || rent::check_landlord(world, &terms).is_err()
        || !ids_free(world, district, applicant.number, members.len())
    {
        return None;
    }
    let account = AccountId::Household(household);
    world
        .resource_mut::<Ledger>()
        .open_account(account.clone(), Money::ZERO, false)
        .expect("Konto wurde vorab geprüft");
    fund(world, &account, applicant.savings, now);
    world.resource_mut::<Households>().0.insert(
        household,
        Household {
            id: household,
            district: district.to_owned(),
            unit: unit_id.to_owned(),
            home: Some(flat.home),
            members: members.iter().map(|(id, ..)| *id).collect(),
        },
    );
    let start = arrival(world, flat.home);
    for (id, workplace, ApplicantMember { role, identity }) in members {
        let entity = spawn_agent_with_role_in(world, id, role, workplace)
            .expect("Arbeitsort und Rolle stehen in `LettingRules`");
        let known = KnownPlaces {
            home: Some(flat.home),
            recent: Vec::new(),
            permanent: flat.shops.clone(),
        };
        place_agent_in(world, entity, start, known);
        world
            .entity_mut(entity)
            .insert((identity, HouseholdMember(household)));
    }
    let contract = rent::rent_first_week(world, terms.clone(), household, now)
        .expect("Vertrag wurde vorab geprüft");
    crate::household::stock_start_pantry(world, &[(household, None)]);
    // Die Wohnung hat jetzt jemanden, der Mängel meldet. Was schon kaputt ist, sieht er beim
    // Einzug: Sonst vergäße der Spieler bis zur Meldung, was er längst weiß (Notiz 0097).
    reporters_changed(world);
    let broken: Vec<DefectId> = {
        let open = world.resource::<Defects>().open.values();
        let here = open.filter(|d| d.unit.as_ref() == Some(unit) && d.report.is_none());
        here.map(|d| d.id).collect()
    };
    let reporter = world.resource::<Households>().0[&household]
        .members
        .first()
        .copied();
    for (defect, reporter) in broken.into_iter().zip(reporter.into_iter().cycle()) {
        file_report(world, defect, reporter, Some(household), now);
    }
    // Auch der Vermieter hat gezahlt: die Nebenkosten der ersten Woche.
    crate::goods::funds_changed(world, &terms.landlord);
    crate::queues::settle_queues(world);
    Some((contract, terms))
}

/// Das Ersparte kommt mit ihm aus der Außenwelt.
fn fund(world: &mut World, account: &AccountId, savings: Money, now: SimTime) {
    let booked = rent::book_from(
        world,
        now,
        Party::OutsideWorld(FlowCategory::MovingIn),
        Party::Account(account.clone()),
        savings,
        BookingPurpose::MovingIn,
    );
    debug_assert_eq!(booked, savings.is_positive(), "Zuzug {account}");
}

/// Wo die neuen Bewohner auftauchen: in der Außenwelt, von wo sie wie Pendler mit der Tram nach
/// Hause kommen. Ohne sie gleich in der Wohnung.
fn arrival(world: &World, home: PlaceId) -> PlaceId {
    let places = world.resource::<PlaceIndex>();
    let outside = places
        .district_places(home)
        .filter(|m| m.category == PlaceCategory::OutsideWorld);
    outside.map(|m| m.id).min().unwrap_or(home)
}

/// Das Haus gehört nicht mehr dem Spieler: Alle Inserate und Zusagen fallen weg.
pub(super) fn close_all(world: &mut World) {
    world.resource_mut::<Letting>().listings.clear();
}

// ---------------------------------------------------------------------------
// Abfragen
// ---------------------------------------------------------------------------

/// Eine Wohnung im Haus des Spielers, für Anzeige und Report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatView {
    /// `<viertel>/<wohnung>`.
    pub unit: String,
    /// Der laufende Vertrag; `None`, wenn sie leer steht und er sie inserieren kann.
    pub contract: Option<ContractId>,
    /// Wann der Mieter auszieht, wenn es feststeht.
    pub moves_out_at: Option<SimTime>,
    /// Was ein neuer Mieter je Woche zahlt, mit Nebenkosten, und die Kaution.
    pub weekly_rent: Money,
    pub deposit: Money,
    /// Größer darf ein Haushalt nicht sein.
    pub beds: usize,
    pub listing: Option<ListingView>,
}

/// Ein Inserat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingView {
    pub since: SimTime,
    /// Bewerber ohne Antwort.
    pub waiting: usize,
    /// Nummer und Familienname des Bewerbers mit Zusage und sein Einzug.
    pub promised: Option<(u32, String, SimTime)>,
}

/// Ein Bewerber, wie der Spieler ihn beurteilt.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplicantView {
    /// Für `Intent::AnswerApplicant`.
    pub number: u32,
    /// `<viertel>/<wohnung>`, um die er sich bewirbt.
    pub unit: String,
    pub applied: SimTime,
    /// Dann springt er ab.
    pub until: SimTime,
    pub members: Vec<ApplicantMemberView>,
    /// Lohn und Rente je Woche.
    pub weekly_income: Money,
    /// Was die Stadt ihm je Woche dazugibt, mit Wohnkostenanteil in dieser Wohnung.
    pub weekly_benefit: Money,
    pub savings: Money,
    /// Kaution und erste Woche, beim Einzug fällig.
    pub due_at_move_in: Money,
    /// Reicht sein Erspartes dafür? Sonst lehnt die Simulation eine Zusage ab.
    pub can_pay: bool,
    /// Wann er einzieht, wenn er eine Zusage hat.
    pub moves_in_at: Option<SimTime>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApplicantMemberView {
    pub identity: Identity,
    /// Rolle aus `roles.ron`.
    pub role: String,
    pub weekly_income: Money,
    pub personality: Personality,
}

fn view(
    world: &World,
    unit: &UnitKey,
    applicant: &Applicant,
    moves_in_at: Option<SimTime>,
) -> Option<ApplicantView> {
    let terms = terms(world, unit).ok()?;
    let seed = world.resource::<WorldSeed>().0;
    let roles = &world.resource::<LettingRules>().roles;
    let ids = member_ids(split(unit).0, applicant.number);
    let members: Vec<ApplicantMemberView> = (applicant.members.iter())
        .zip(ids)
        .map(|(member, id)| ApplicantMemberView {
            identity: member.identity.clone(),
            role: member.role.clone(),
            weekly_income: roles
                .get(&member.role)
                .map_or(Money::ZERO, RoleDef::weekly_income),
            personality: Personality::generate(seed, id),
        })
        .collect();
    let weekly_income: Money = members.iter().map(|m| m.weekly_income).sum();
    let social = &world.resource::<MoneyRules>().0.social_benefit;
    let (basic_need, top_up) = basic_top_up(social, weekly_income, members.len());
    let cap = world.resource::<RentRules>().housing_cap;
    let housing = rent::housing_share(terms.weekly(), weekly_income, basic_need, cap);
    Some(ApplicantView {
        number: applicant.number,
        unit: unit.0.clone(),
        applied: applicant.applied,
        until: applicant.until,
        members,
        weekly_income,
        weekly_benefit: top_up + housing,
        savings: applicant.savings,
        due_at_move_in: terms.move_in_cost(),
        can_pay: applicant.savings >= terms.move_in_cost(),
        moves_in_at,
    })
}

impl SimWorld {
    /// Alle Wohnungen im Haus des Spielers nach Schlüssel, vermietet oder leer.
    pub fn player_flats(&self) -> Vec<FlatView> {
        let world = self.world();
        let Some(house) = self.player_house() else {
            return Vec::new();
        };
        let contracts = world.resource::<Contracts>();
        let listings = &world.resource::<Letting>().listings;
        let flats = world.resource::<LettingRules>().flats.iter();
        flats
            .filter(|(_, flat)| flat.building == house.building)
            .map(|(unit, flat)| {
                let contract = contracts.by_unit.get(unit);
                let contract = contract.and_then(|id| contracts.active.get(id));
                FlatView {
                    unit: unit.0.clone(),
                    contract: contract.map(|c| c.id),
                    moves_out_at: contract.and_then(|c| c.status.moves_out_at()),
                    weekly_rent: flat.terms.weekly(),
                    deposit: flat.terms.deposit,
                    beds: beds(world, flat.home),
                    listing: listings.get(unit).map(|l| ListingView {
                        since: l.since,
                        waiting: l.applicants.len(),
                        promised: l.promise.as_ref().map(|p| {
                            let name = p.applicant.name().to_owned();
                            (p.applicant.number, name, p.moves_in_at)
                        }),
                    }),
                }
            })
            .collect()
    }

    /// Alle Bewerber um seine Wohnungen, nach Wohnung und Nummer. Wer eine Zusage hat, steht mit
    /// seinem Einzug dabei.
    pub fn player_applicants(&self) -> Vec<ApplicantView> {
        let world = self.world();
        let listings = world.resource::<Letting>().listings.iter();
        listings
            .flat_map(|(unit, listing)| {
                let waiting = listing.applicants.iter().map(|a| (a, None));
                let promised = listing.promise.iter();
                let promised = promised.map(|p| (&p.applicant, Some(p.moves_in_at)));
                waiting
                    .chain(promised)
                    .filter_map(move |(applicant, at)| view(world, unit, applicant, at))
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
