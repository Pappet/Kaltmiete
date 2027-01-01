//! Speicherstand der Simulation (Notiz 0051): der ganze Zustand als Daten.
//!
//! [`SimWorld::snapshot`] schreibt ihn zwischen zwei Ticks, [`SimWorld::restore`]
//! baut daraus eine Welt, die bitgleich weiterläuft. Dateien, Versionen und
//! Autosaves liegen in `city_save`.
//!
//! - Gespeichert wird, wovon der Verlauf abhängt. Indizes, Kataloge und
//!   Sichten entstehen beim Laden neu, Debug-Daten und Statistik entfallen.
//!   [`classes`] führt jede Komponente und Ressource mit ihrer Klasse.
//! - Neue Felder halten den Compiler an, siehe [`relink`].
//! - Passt der Stand nicht ganz zum Content, korrigiert [`content`] ihn und
//!   berichtet, oder das Laden scheitert mit einer Liste.

#[cfg(test)]
mod classes;
mod content;
mod relink;

pub use content::{Correction, LoadReport};

use crate::ai::{DecisionLog, KnownPlaces, Location, Personality, PlaceIndex, VisitedPlaces};
use crate::body::Body;
use crate::business::{Businesses, build_tick};
use crate::climate::{ClimateExposure, RoomClimate};
use crate::components::{Agent, Needs, PlayerControlled};
use crate::craft::{CraftCatalog, CraftCounters, CraftJobs, Job, JobId};
use crate::day_plan::{DayPlanTracker, DayPlans, Role, RoleCatalog};
use crate::departure::Departures;
use crate::determinism::{agent_rng, object_rng};
use crate::economy::{AccountDirectory, BenefitStats, Ledger, StandingOrders, plan_accounts};
use crate::events::{Call, CallKey, Calls, Inbox, Interrupted};
use crate::execution::{CurrentTask, PlaceLocks};
use crate::goods::{
    BusinessStaff, CarryCapacity, GoodsCounters, Item, ItemClaims, ItemRules, Items,
};
use crate::household::HouseholdChores;
use crate::intents::{IntentQueue, SimInputs};
use crate::joint::{Joint, JointKey, Joints};
use crate::maintenance::{
    Defect, DefectCounters, DefectId, Defects, OwnerDirectory, OwnerPolicies, UnitIndex, UnitKey,
    UnitNr,
};
use crate::nav::{FullCount, Nav, NavSetupError};
use crate::needs::NeedModifiers;
use crate::objects::{
    ActiveInteraction, InteractionSchedule, ObjectIndex, ObjectState, SmartObject,
};
use crate::player::autopilot::Autopilot;
use crate::player::job::Employment;
use crate::player::till::Till;
use crate::player::{
    ActiveLapse, Estate, GigBoard, HandLamps, Lapse, Letting, Lodging, Mailbox, OpenDoors,
    PlayerActivity,
};
use crate::population::{HouseholdMember, Households, Identity};
use crate::queues::{QueueState, Queues};
use crate::rent::{Contract, Contracts, RentCounters};
use crate::reservations::{Reservation, Reservations};
use crate::satisfaction::Satisfaction;
use crate::scheduler::{AgentIndex, AgentRng, LodLevel, SimLod, WakeCounter, WakeQueue, WakeStats};
use crate::status::{SickLeave, StatusEffects};
use crate::tasks::TaskPenalties;
use crate::world::{Clock, Districts, SimWorld, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{Registry, StateValue};
use city_core::{AgentId, ContractId, ItemId, ObjectId, PlaceId, SimTime};
use city_nav::NavBackend;
use city_nav::geometry::NavGeometry;
use rand_chacha::ChaCha8Rng;
use relink::{Links, Relink};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use thiserror::Error;

/// Ganzer Zustand einer [`SimWorld`] zwischen zwei Ticks. Nur Daten; was darin
/// steht, ist Sache dieses Moduls.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimState {
    now: SimTime,
    seed: u64,
    districts: Vec<String>,
    /// Name `<viertel>/<ort>` je Nummer der bevölkerten Viertel.
    places: BTreeMap<PlaceId, String>,
    /// Prüfsumme der Nav-Geometrie, auf die sich die Körper beziehen.
    nav: Option<u64>,
    /// Prüfsumme jeder Definition, die gerade läuft ([`content`]).
    definitions: BTreeMap<String, u64>,

    intents: IntentQueue,
    inputs: SimInputs,
    wakes: Vec<(SimTime, AgentId)>,
    wake_counter: u64,
    place_locks: PlaceLocks,
    reservations: BTreeMap<AgentId, Reservation>,
    #[serde(default)]
    claims: ItemClaims,
    queues: BTreeMap<ObjectId, QueueState>,
    joints: BTreeMap<JointKey, Joint>,
    calls: BTreeMap<CallKey, Call>,
    households: Households,
    chores: HouseholdChores,
    ledger: Ledger,
    standing_orders: StandingOrders,
    benefits: BenefitStats,
    contracts: SavedContracts,
    /// Leer in Ständen vor Issue #206: Bis dahin verschwanden Ausgezogene sofort.
    #[serde(default)]
    departures: Departures,
    /// Leer in Ständen vor Issue #56; der nächste Morgen legt die Einträge an.
    #[serde(default)]
    satisfaction: Satisfaction,
    /// Leer in Ständen vor Issue #165.
    #[serde(default)]
    mailbox: Mailbox,
    /// Laufender Zeitraffer des Spielers; fehlt in Ständen vor Issue #166.
    #[serde(default)]
    lapse: Option<ActiveLapse>,
    /// Leer in Ständen vor Issue #170; der nächste Takt hängt die Jobs des Tages aus.
    #[serde(default)]
    gigs: GigBoard,
    /// Leer in Ständen vor Issue #171: Bis dahin verschwand der Spieler mit der Räumung.
    #[serde(default)]
    lodging: Lodging,
    /// Leer in Ständen vor Notiz 0093: Bis dahin gab es nichts zu kaufen.
    #[serde(default)]
    estate: Estate,
    /// Leer in Ständen vor Notiz 0098.
    #[serde(default)]
    letting: Letting,
    /// Leer in Ständen vor Issue #247.
    #[serde(default)]
    hand_lamps: HandLamps,
    /// Leer in Ständen vor Issue #247.
    #[serde(default)]
    open_doors: OpenDoors,
    items: SavedItems,
    businesses: Businesses,
    defects: SavedDefects,
    craft: SavedCraft,
    outside_temp: f32,
    temps: BTreeMap<PlaceId, f32>,
    /// Nach `AgentId`.
    agents: Vec<SavedAgent>,
    /// Nach `ObjectId`.
    objects: Vec<SavedObject>,
}

/// [`Items`] ohne Indizes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedItems {
    pub posts: BTreeMap<ItemId, Item>,
    pub last_id: u32,
    pub counters: GoodsCounters,
}

/// [`Defects`] ohne den Index nach Objekt, dazu die Einheiten mit möglichem
/// Melder. Sie und `unreported` stehen im Stand, obwohl beide dem Neubau aus dem
/// Zustand gleichen (`maintenance::reporters_changed`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedDefects {
    open: BTreeMap<DefectId, Defect>,
    closed: BTreeMap<DefectId, Defect>,
    next_id: u32,
    counters: DefectCounters,
    with_reporter: BTreeSet<UnitKey>,
    /// Defekte, die auf einen Melder warten.
    unreported: BTreeSet<DefectId>,
}

/// [`Contracts`] ohne Indizes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedContracts {
    active: BTreeMap<ContractId, Contract>,
    ended: BTreeMap<ContractId, Contract>,
    counters: RentCounters,
}

/// [`CraftJobs`] ohne Indizes, dazu Personal und Werkstatt aus dem
/// [`CraftCatalog`], die vom Bevölkern und von Wegzügen abhängen.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedCraft {
    active: BTreeMap<JobId, Job>,
    next_id: u32,
    counters: CraftCounters,
    staff: BTreeMap<String, Vec<AgentId>>,
    shop: BTreeMap<String, PlaceId>,
}

/// Ein Agent mit allen Komponenten. `None`: Er hat sie nicht.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedAgent {
    id: AgentId,
    needs: Needs,
    lod: SimLod,
    /// Wortposition im [`agent_rng`].
    rng_pos: u64,
    wake_stats: WakeStats,
    personality: Personality,
    player: bool,
    activity: Option<PlayerActivity>,
    /// Fehlt in Ständen von vor dem Autopilot.
    #[serde(default)]
    autopilot: Option<Autopilot>,
    /// Fehlt in Ständen von vor dem Kassieren.
    #[serde(default)]
    till: Option<Till>,
    #[serde(default)]
    employment: Option<Employment>,
    role: Option<Role>,
    plans: Option<DayPlans>,
    location: Option<Location>,
    known: Option<KnownPlaces>,
    /// Fehlt in Ständen von vor dem Flaschensammler.
    #[serde(default)]
    visited: Option<VisitedPlaces>,
    identity: Option<Identity>,
    household: Option<HouseholdMember>,
    task: Option<CurrentTask>,
    active: Option<ActiveInteraction>,
    penalties: Option<TaskPenalties>,
    inbox: Option<Inbox>,
    interrupted: Option<Interrupted>,
    modifiers: Option<NeedModifiers>,
    exposure: Option<ClimateExposure>,
    status: Option<StatusEffects>,
    sick_leave: Option<SickLeave>,
    body: Option<Body>,
}

/// Ein Objekt mit seinem Zustand.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedObject {
    id: ObjectId,
    type_id: String,
    place: PlaceId,
    values: BTreeMap<String, StateValue>,
    occupied_slots: BTreeMap<String, AgentId>,
    condition_milli: u32,
    /// Wortposition im [`object_rng`]; `None` ohne eigenen Zufall.
    wear_rng_pos: Option<u64>,
}

/// Warum sich ein Stand nicht laden lässt.
#[derive(Debug, Error)]
pub enum RestoreError {
    /// Was der Stand braucht und der Content nicht (mehr) hat oder umgekehrt.
    #[error("der Speicherstand passt nicht zum Content: {}", .0.join("; "))]
    Content(Vec<String>),
    #[error("der Speicherstand widerspricht sich: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Nav(#[from] NavSetupError),
}

/// Platzhalter für eine [`Entity`] im Stand, bis das Laden sie aus der
/// stabilen ID bestimmt.
pub(crate) const fn unlinked() -> Entity {
    Entity::PLACEHOLDER
}

/// Zeitpunkt des Autosaves am Spieltag `day`: gleich nach dem Bau des nächsten
/// Betriebstags, mit dem die Tagesplanung endet.
pub fn autosave_tick(day: u64) -> SimTime {
    build_tick(day) + 1
}

fn rng_pos(rng: &ChaCha8Rng) -> u64 {
    u64::try_from(rng.get_word_pos()).expect("weniger als 2^64 Zufallsworte")
}

fn rng_at(mut rng: ChaCha8Rng, pos: u64) -> ChaCha8Rng {
    rng.set_word_pos(u128::from(pos));
    rng
}

fn saved_agent(world: &World, id: AgentId, entity: Entity) -> SavedAgent {
    fn copy<C: Component + Clone>(world: &World, entity: Entity) -> Option<C> {
        world.get::<C>(entity).cloned()
    }
    let always = "jeder Agent hat die Komponenten aus `spawn_agent`";
    SavedAgent {
        id,
        needs: copy(world, entity).expect(always),
        lod: copy(world, entity).expect(always),
        rng_pos: rng_pos(&world.get::<AgentRng>(entity).expect(always).0),
        wake_stats: copy(world, entity).expect(always),
        personality: copy(world, entity).expect(always),
        player: world.get::<PlayerControlled>(entity).is_some(),
        activity: copy(world, entity),
        autopilot: copy(world, entity),
        till: copy(world, entity),
        employment: copy(world, entity),
        role: copy(world, entity),
        plans: copy(world, entity),
        location: copy(world, entity),
        known: copy(world, entity),
        visited: copy(world, entity),
        identity: copy(world, entity),
        household: copy(world, entity),
        task: copy(world, entity),
        active: copy(world, entity),
        penalties: copy(world, entity),
        inbox: copy(world, entity),
        interrupted: copy(world, entity),
        modifiers: copy(world, entity),
        exposure: copy(world, entity),
        status: copy(world, entity),
        sick_leave: copy(world, entity),
        body: copy(world, entity),
    }
}

fn saved_object(world: &World, entity: Entity) -> SavedObject {
    let SmartObject { id, type_id, place } = world
        .get::<SmartObject>(entity)
        .expect("`ObjectIndex` nennt nur Objekte")
        .clone();
    let ObjectState {
        values,
        occupied_slots,
        condition_milli,
        wear_rng,
    } = world
        .get::<ObjectState>(entity)
        .expect("jedes Objekt hat einen Zustand")
        .clone();
    SavedObject {
        id,
        type_id,
        place,
        values,
        occupied_slots,
        condition_milli,
        wear_rng_pos: wear_rng.as_ref().map(rng_pos),
    }
}

fn saved_defects(world: &World) -> SavedDefects {
    let Defects {
        open,
        closed,
        next_id,
        counters,
        by_object: _,
        unreported,
    } = world.resource::<Defects>().clone();
    let UnitIndex {
        by_place: _,
        keys,
        with_reporter,
    } = world.resource::<UnitIndex>();
    SavedDefects {
        open,
        closed,
        next_id,
        counters,
        with_reporter: with_reporter
            .iter()
            .map(|&nr| keys[nr as usize].clone())
            .collect(),
        unreported: unreported.into_values().flatten().collect(),
    }
}

fn saved_contracts(world: &World) -> SavedContracts {
    let Contracts {
        active,
        ended,
        counters,
        by_tenant: _,
        by_unit: _,
    } = world.resource::<Contracts>().clone();
    SavedContracts {
        active,
        ended,
        counters,
    }
}

fn saved_craft(world: &World) -> SavedCraft {
    let CraftJobs {
        active,
        next_id,
        counters,
        by_agent: _,
        by_object: _,
    } = world.resource::<CraftJobs>().clone();
    let CraftCatalog {
        staff,
        shop,
        role: _,
        prices: _,
        labor_ticks: _,
        overhead_ticks: _,
        lead_ticks: _,
        assign_timeout_ticks: _,
        meal_break_below: _,
        max_attempts: _,
        outside_price_percent: _,
        outside_lead_ticks: _,
        shift: _,
        equipment: _,
    } = world.resource::<CraftCatalog>();
    SavedCraft {
        active,
        next_id,
        counters,
        staff: staff.clone(),
        shop: shop.clone(),
    }
}

/// Name `<viertel>/<ort>`. Eindeutig, anders als die Orts-ID allein: Kopien des
/// Viertels teilen sie.
fn place_name(index: &PlaceIndex, place: PlaceId) -> Option<String> {
    let district = index.district_id(place)?;
    Some(format!("{district}/{}", index.meta(place)?.key))
}

/// Übersetzung Nummer im Stand → Nummer jetzt, über die Namen.
fn place_links(
    index: &PlaceIndex,
    saved: &BTreeMap<PlaceId, String>,
) -> BTreeMap<PlaceId, PlaceId> {
    let now: BTreeMap<String, PlaceId> = index
        .places()
        .filter_map(|place| Some((place_name(index, place)?, place)))
        .collect();
    saved
        .iter()
        .filter_map(|(&old, name)| Some((old, *now.get(name)?)))
        .collect()
}

impl SimWorld {
    /// Der ganze Zustand, zwischen zwei Ticks. Ändert die Welt nicht.
    pub fn snapshot(&self) -> SimState {
        let world = self.world();
        let index = world.resource::<PlaceIndex>();
        let districts = world.resource::<Districts>().0.clone();
        let (outside_temp, temps) = world.resource::<RoomClimate>().saved();
        SimState {
            now: self.now(),
            seed: world.resource::<WorldSeed>().0,
            places: index
                .places()
                .filter(|&p| {
                    let district = index.district_id(p);
                    district.is_some_and(|d| districts.iter().any(|x| x == d))
                })
                .filter_map(|p| Some((p, place_name(index, p)?)))
                .collect(),
            districts,
            nav: world.get_resource::<Nav>().map(Nav::fingerprint),
            definitions: content::definitions_in_use(world),
            intents: world.resource::<IntentQueue>().clone(),
            inputs: world.resource::<SimInputs>().clone(),
            wakes: world.resource::<WakeQueue>().saved(),
            wake_counter: world.resource::<WakeCounter>().0,
            place_locks: world.resource::<PlaceLocks>().clone(),
            reservations: world.resource::<Reservations>().saved(),
            claims: world.resource::<ItemClaims>().clone(),
            queues: world.resource::<Queues>().saved(),
            joints: world.resource::<Joints>().saved(),
            calls: world.resource::<Calls>().saved(),
            households: world.resource::<Households>().clone(),
            chores: world.resource::<HouseholdChores>().clone(),
            ledger: world.resource::<Ledger>().clone(),
            standing_orders: world.resource::<StandingOrders>().clone(),
            benefits: world.resource::<BenefitStats>().clone(),
            contracts: saved_contracts(world),
            departures: world.resource::<Departures>().clone(),
            satisfaction: world.resource::<Satisfaction>().clone(),
            mailbox: world.resource::<Mailbox>().clone(),
            lapse: world.resource::<Lapse>().0.clone(),
            gigs: world.resource::<GigBoard>().clone(),
            lodging: world.resource::<Lodging>().clone(),
            estate: world.resource::<Estate>().clone(),
            letting: world.resource::<Letting>().clone(),
            hand_lamps: world.resource::<HandLamps>().clone(),
            open_doors: world.resource::<OpenDoors>().clone(),
            items: world.resource::<Items>().saved(),
            businesses: world.resource::<Businesses>().clone(),
            defects: saved_defects(world),
            craft: saved_craft(world),
            outside_temp,
            temps,
            agents: world
                .resource::<AgentIndex>()
                .0
                .iter()
                .map(|(&id, &entity)| saved_agent(world, id, entity))
                .collect(),
            objects: world
                .resource::<ObjectIndex>()
                .0
                .values()
                .map(|&entity| saved_object(world, entity))
                .collect(),
        }
    }

    /// Baut die Welt aus `state`. `registry` muss so vorbereitet sein wie beim
    /// Speichern (Szenario angewendet). Mit derselben Navigation behalten Agenten
    /// in LOD 0 ihren Körper, sonst gehen sie in LOD 2.
    ///
    /// # Errors
    /// Der Content passt über fehlende Objekte und geänderte Tasks hinaus nicht
    /// zum Stand, der Stand widerspricht sich, oder die Navigation lässt sich
    /// nicht setzen.
    pub fn restore(
        state: SimState,
        registry: &Registry,
        nav: Option<(Arc<dyn NavBackend>, NavGeometry)>,
    ) -> Result<(Self, LoadReport), RestoreError> {
        let mut sim = Self::new(state.seed, registry);
        sim.world_mut().resource_mut::<Clock>().now = state.now;
        content::check_districts(registry, &state.districts)?;
        for district in &state.districts {
            derive_district(sim.world_mut(), registry, district);
        }
        if let Some((backend, geometry)) = nav {
            sim.set_nav(backend, geometry)?;
        }
        let definitions = state.definitions.clone();
        let bodies_dropped = fill(&mut sim, registry, state)?;
        let mut report = LoadReport::default();
        if bodies_dropped > 0 {
            let count = bodies_dropped;
            report.corrections.push(Correction::BodiesDropped { count });
        }
        content::correct(&mut sim, registry, &definitions, &mut report);
        // Hat das den Schlaf des Spielers beendet, wartet kein Tickende darauf.
        crate::player::recap::close_due(sim.world_mut());
        // Wessen Definition sich geändert hat, der hat eben abgebrochen; was noch
        // abweicht, stand schon so im Stand.
        let claims = crate::goods::claims::mismatched_claims(sim.world());
        if !claims.is_empty() {
            return Err(RestoreError::Corrupt(claims.join("; ")));
        }
        // Erst jetzt: Ware in verschwundenen Objekten ist abgegangen, und die
        // Tasche hängt an der Rolle des Agenten.
        let mut misfits = crate::goods::misfitting_items(sim.world());
        misfits.extend(crate::goods::loose::stranded_items(sim.world()));
        if !misfits.is_empty() {
            return Err(RestoreError::Content(misfits));
        }
        Ok((sim, report))
    }
}

/// Was beim Bevölkern allein aus dem Content folgt.
fn derive_district(world: &mut World, registry: &Registry, district: &str) {
    crate::climate::init_district(world, registry, district);
    world
        .resource_mut::<OwnerDirectory>()
        .by_place
        .extend(OwnerDirectory::plan(registry, district));
    world
        .resource_mut::<UnitIndex>()
        .add_district(registry, district);
    world
        .resource_mut::<OwnerPolicies>()
        .add_district(registry, district);
    for account in plan_accounts(registry, district, []) {
        let places = account.places.iter().map(|&p| (p, account.id.clone()));
        world
            .resource_mut::<AccountDirectory>()
            .business_by_place
            .extend(places);
    }
    crate::business::add_catalog(world, registry, district);
}

/// Setzt den Zustand in die vorbereitete Welt und baut die Indizes. Liefert, wie
/// viele Agenten ihren Körper verloren haben.
fn fill(
    sim: &mut SimWorld,
    registry: &Registry,
    mut state: SimState,
) -> Result<usize, RestoreError> {
    // Drei Teile gehen eigene Wege: die Namenstabelle selbst, die Objekte (auf
    // deren Entities laufende Aktionen zeigen) und die Temperaturen (Räume dürfen
    // verschwinden). Alles andere schreibt `SimState::relink` um.
    let places = std::mem::take(&mut state.places);
    let objects = std::mem::take(&mut state.objects);
    let temps = std::mem::take(&mut state.temps);
    let mut links = Links {
        places: place_links(sim.world().resource::<PlaceIndex>(), &places),
        ..Links::default()
    };
    for mut object in objects {
        object.relink(&mut links);
        let SavedObject {
            id,
            type_id,
            place,
            values,
            occupied_slots,
            condition_milli,
            wear_rng_pos,
        } = object;
        let state = ObjectState {
            values,
            occupied_slots,
            condition_milli,
            wear_rng: wear_rng_pos.map(|pos| rng_at(object_rng(state.seed, id), pos)),
        };
        let entity = sim.insert_object(SmartObject { id, type_id, place }, state);
        links.objects.insert(id, entity);
    }
    state.relink(&mut links);
    let SimState {
        now,
        seed,
        districts,
        places: _,
        nav,
        definitions: _,
        intents,
        inputs,
        wakes,
        wake_counter,
        place_locks,
        reservations,
        claims,
        queues,
        joints,
        calls,
        households,
        chores,
        ledger,
        standing_orders,
        benefits,
        contracts,
        mut departures,
        satisfaction,
        mailbox,
        lapse,
        gigs,
        lodging,
        estate,
        letting,
        hand_lamps,
        open_doors,
        items,
        businesses,
        defects,
        craft,
        outside_temp,
        temps: _,
        agents,
        objects: _,
    } = state;
    // Temperaturen verschwundener Räume entfallen.
    let temps = temps
        .into_iter()
        .filter_map(|(place, temp)| Some((*links.places.get(&place)?, temp)))
        .collect();
    if let Some(object) = links.lost_objects.first() {
        return Err(RestoreError::Corrupt(format!(
            "eine laufende Aktion nutzt {object}, das fehlt"
        )));
    }
    let lost_places = links.lost_places.iter().map(|p| match places.get(p) {
        Some(name) => format!("Ort `{name}` fehlt"),
        None => format!("{p} ohne Namen"),
    });
    content::check(
        sim.world(),
        registry,
        &districts,
        lost_places.collect(),
        &content::Parts {
            agents: &agents,
            items: &items,
            businesses: &businesses,
            ledger: &ledger,
            households: &households,
            units: &defects.with_reporter,
            contracts: &contracts.active,
            estate: &estate,
            letting: &letting,
        },
    )?;

    let world = sim.world_mut();
    debug_assert_eq!(world.resource::<Clock>().now, now);
    for district in &districts {
        crate::goods::ground::add_district(world, registry, district);
    }
    world.insert_resource(Districts(districts));
    world.insert_resource(intents);
    world.insert_resource(inputs);
    for (at, id) in wakes {
        world.resource_mut::<WakeQueue>().schedule(id, at);
    }
    world.insert_resource(WakeCounter(wake_counter));
    world.insert_resource(place_locks);
    world.insert_resource(Reservations::restored(reservations));
    world.insert_resource(claims);
    world.insert_resource(Queues::restored(queues));
    world.insert_resource(Joints::restored(joints));
    world.insert_resource(Calls::restored(calls));
    world.insert_resource(households);
    world.insert_resource(chores);
    world.insert_resource(ledger);
    world.insert_resource(standing_orders);
    world.insert_resource(benefits);
    restore_contracts(world, contracts);
    world.insert_resource(satisfaction);
    world.insert_resource(mailbox);
    world.insert_resource(Lapse(lapse));
    world.insert_resource(gigs);
    world.insert_resource(lodging);
    world.insert_resource(estate);
    world.insert_resource(letting);
    world.insert_resource(hand_lamps);
    world.insert_resource(open_doors);
    world.insert_resource(Items::restored(items));
    world.insert_resource(businesses);
    world
        .resource_mut::<RoomClimate>()
        .restore(outside_temp, &temps);
    restore_craft(world, craft);
    restore_defects(world, defects);

    let keep_bodies = nav.is_some() && nav == world.get_resource::<Nav>().map(Nav::fingerprint);
    let mut dropped = 0;
    for mut agent in agents {
        if !keep_bodies && agent.body.take().is_some() {
            agent.lod.level = LodLevel::Abstract;
            dropped += 1;
        }
        restore_agent(world, seed, agent);
    }
    for departure in departures.0.values_mut() {
        if !keep_bodies && departure.body.take().is_some() {
            dropped += 1;
        }
        world.resource_mut::<FullCount>().0 += u32::from(departure.body.is_some());
    }
    // Vertretungen zählen für ihre Schicht zum Personal.
    let stints = world.resource::<Businesses>().substitutes.active.clone();
    for (id, stint) in stints.iter().filter(|(_, s)| s.covers) {
        crate::business::substitute::enlist(world, *id, stint);
    }
    world.insert_resource(departures);
    crate::player::relink_player(world);
    crate::player::estate::relink(world);
    // Stände von vor dem Rückblick.
    crate::player::recap::begin(world, now);
    // Fenster der Kundschaft und Fahrplan; der Tick `now` steht noch aus.
    if !world.resource::<Businesses>().by_account.is_empty() {
        crate::business::refresh_derived(world, now);
    }
    let violations = crate::goods::dangling_items(world);
    if !violations.is_empty() {
        return Err(RestoreError::Corrupt(violations.join("; ")));
    }
    Ok(dropped)
}

fn restore_contracts(world: &mut World, saved: SavedContracts) {
    let SavedContracts {
        active,
        ended,
        counters,
    } = saved;
    let mut contracts = Contracts {
        active,
        ended,
        counters,
        by_tenant: BTreeMap::new(),
        by_unit: BTreeMap::new(),
    };
    (contracts.by_tenant, contracts.by_unit) = contracts.rebuilt_indexes();
    world.insert_resource(contracts);
}

fn restore_craft(world: &mut World, saved: SavedCraft) {
    let SavedCraft {
        active,
        next_id,
        counters,
        staff,
        shop,
    } = saved;
    let mut jobs = CraftJobs {
        active,
        next_id,
        counters,
        by_agent: BTreeMap::new(),
        by_object: BTreeMap::new(),
    };
    (jobs.by_agent, jobs.by_object) = jobs.rebuilt_indexes();
    world.insert_resource(jobs);
    let mut catalog = world.resource_mut::<CraftCatalog>();
    catalog.staff = staff;
    catalog.shop = shop;
}

fn restore_defects(world: &mut World, saved: SavedDefects) {
    let SavedDefects {
        open,
        closed,
        next_id,
        counters,
        with_reporter,
        unreported,
    } = saved;
    let mut units = world.resource_mut::<UnitIndex>();
    let numbers = (0..).zip(&units.keys);
    units.with_reporter = numbers
        .filter(|(_, key)| with_reporter.contains(key))
        .map(|(nr, _)| nr)
        .collect();
    let mut by_unit: BTreeMap<UnitNr, BTreeSet<DefectId>> = BTreeMap::new();
    for defect in open.values().filter(|d| unreported.contains(&d.id)) {
        if let Some(nr) = units.unit_of(defect.place) {
            by_unit.entry(nr).or_default().insert(defect.id);
        }
    }
    world.insert_resource(Defects {
        by_object: open.values().map(|d| (d.object, d.id)).collect(),
        unreported: by_unit,
        open,
        closed,
        next_id,
        counters,
    });
}

fn restore_agent(world: &mut World, seed: u64, saved: SavedAgent) {
    let SavedAgent {
        id,
        needs,
        lod,
        rng_pos,
        wake_stats,
        personality,
        player,
        activity,
        autopilot,
        till,
        employment,
        role,
        plans,
        location,
        known,
        visited,
        identity,
        household,
        task,
        active,
        penalties,
        inbox,
        interrupted,
        modifiers,
        exposure,
        status,
        sick_leave,
        body,
    } = saved;
    if let Some(active) = &active {
        world
            .resource_mut::<InteractionSchedule>()
            .record(id, active.ends_at);
    }
    world.resource_mut::<FullCount>().0 += u32::from(body.is_some());
    let role_def = role
        .as_ref()
        .and_then(|r| world.resource::<RoleCatalog>().roles.get(&r.role_id));
    let capacity = CarryCapacity::for_role(&world.resource::<ItemRules>().0, role_def);
    if let Some(role) = &role {
        world.resource_mut::<DayPlanTracker>().role_agents += 1;
        let employed = employment.as_ref().is_some_and(|e| e.post.is_some());
        world.resource_scope(|world, mut staff: Mut<BusinessStaff>| {
            // Mit dem Spieler rechnet sein Betrieb nicht.
            if !employed && let Some(def) = world.resource::<RoleCatalog>().roles.get(&role.role_id)
            {
                staff.insert(world.resource::<PlaceIndex>(), id, (role, def));
            }
        });
    }

    fn put<C: Component>(entity: &mut EntityWorldMut, component: Option<C>) {
        if let Some(component) = component {
            entity.insert(component);
        }
    }
    let mut entity = world.spawn((
        Agent { id },
        needs,
        lod,
        AgentRng(rng_at(agent_rng(seed, id), rng_pos)),
        wake_stats,
        personality,
        DecisionLog::default(),
        capacity,
    ));
    put(&mut entity, player.then_some(PlayerControlled));
    put(&mut entity, activity);
    put(&mut entity, autopilot);
    put(&mut entity, till);
    put(&mut entity, employment);
    put(&mut entity, role);
    put(&mut entity, plans);
    put(&mut entity, location);
    put(&mut entity, known);
    // Leer nur, wenn der Content alle besuchten Orte vergessen hat.
    put(&mut entity, visited.filter(|v| !v.0.is_empty()));
    put(&mut entity, identity);
    put(&mut entity, household);
    put(&mut entity, task);
    put(&mut entity, active);
    put(&mut entity, penalties);
    put(&mut entity, inbox);
    put(&mut entity, interrupted);
    put(&mut entity, modifiers);
    put(&mut entity, exposure);
    put(&mut entity, status);
    put(&mut entity, sick_leave);
    put(&mut entity, body);
    let entity = entity.id();
    world.resource_mut::<AgentIndex>().0.insert(id, entity);
}

#[cfg(test)]
mod tests;
