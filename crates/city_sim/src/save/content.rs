//! Speicherstand gegen den geladenen Content prüfen und berichtigen (Notiz 0051).
//!
//! - **Fehlende und versetzte Objekte** fallen weg, mit den normalen
//!   Abbruchregeln für alle, die sie nutzen. Neue Objekte kommen dazu.
//! - **Geänderte Definitionen** (Task, Interaktion, Objekttyp) brechen die
//!   Tasks ab, die sie gerade nutzen: Eine Schrittnummer bedeutete sonst etwas
//!   anderes.
//! - **Geänderte Werte eines Status-Effekts** gelten ab dem Laden, wie Preise.
//! - **Vorläufig (Frage an Peter):** Alles andere (Ort, Rolle, Ware, Bedürfnis,
//!   Status-Effekt, Betrieb, Eigentümer, Vermieter) lehnt das Laden ab, mit einer Liste.
//!
//! Ohne Änderung am Content findet nichts davon etwas zu tun.

use super::{RestoreError, SavedAgent, SavedItems, place_name};
use crate::ai::PlaceIndex;
use crate::business::{BusinessCatalog, Businesses};
use crate::climate::RoomClimate;
use crate::day_plan::RoleCatalog;
use crate::determinism::{fingerprint, object_rng};
use crate::economy::{AccountId, Ledger, plan_accounts};
use crate::events::{CallKey, Calls, Inbox, Interrupted, withdraw};
use crate::execution::{AbortReason, CurrentTask, TaskPhase, abort_task};
use crate::goods::{DepartReason, GoodsCatalog, ItemChange, ItemClaims, ItemStatus, Items};
use crate::intents::{PlayerCommand, SimInputs};
use crate::joint::{Joints, leave_joint};
use crate::maintenance::{
    FailureOrigin, UnitIndex, UnitKey, WearSlots, register_failure, wear_slot,
};
use crate::objects::{
    ActiveInteraction, ObjectCatalog, ObjectIndex, ObjectStart, ObjectState, ObjectsByPlace,
    SmartObject, cancel_interaction,
};
use crate::player::{Estate, Letting, Mailbox, estate};
use crate::population::{GENERATED_ID_BIT, Households, object_id};
use crate::queues::{Queues, settle_queues};
use crate::rent::{Contract, contract_terms};
use crate::reservations::Reservations;
use crate::scheduler::AgentIndex;
use crate::status::{StatusCatalog, StatusEffects, refresh_modifiers};
use crate::tasks::{Binding, TaskCatalog};
use crate::world::{Clock, Districts, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{Interaction, ObjectType, Registry, TaskDef};
use city_core::{AgentId, ContractId, ItemId, ObjectId, PlaceId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Was das Laden am Stand geändert hat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadReport {
    pub corrections: Vec<Correction>,
}

/// Eine Korrektur beim Laden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Correction {
    /// Objekt fehlt im Content oder steht dort anders; `goods` Stück Ware darin
    /// sind verloren.
    ObjectRemoved {
        object: ObjectId,
        type_id: String,
        place: String,
        goods: u32,
    },
    /// Objekt ist neu im Content.
    ObjectAdded {
        object: ObjectId,
        type_id: String,
        place: String,
    },
    /// Laufender Task abgebrochen: Sein Objekt fehlt, oder er, seine Interaktion
    /// oder sein Objekttyp hat sich geändert.
    TaskAborted { agent: AgentId, task: String },
    /// So viele Agenten verloren ihren Körper, weil die Navigation fehlt oder
    /// eine andere ist. Am Ablauf ändert das nichts.
    BodiesDropped { count: usize },
    /// Der Objekttyp führt neue Zustände oder kann jetzt ausfallen (oder nicht
    /// mehr); das Objekt ist angepasst.
    ObjectUpdated { object: ObjectId, type_id: String },
}

impl fmt::Display for Correction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ObjectRemoved {
                object,
                type_id,
                place,
                goods,
            } => {
                write!(f, "{object} (`{type_id}` in `{place}`) entfernt")?;
                if *goods > 0 {
                    write!(f, ", darin {goods} Stück Ware")?;
                }
                Ok(())
            }
            Self::ObjectAdded {
                object,
                type_id,
                place,
            } => write!(f, "{object} (`{type_id}` in `{place}`) aufgestellt"),
            Self::TaskAborted { agent, task } => write!(f, "{agent}: `{task}` abgebrochen"),
            Self::BodiesDropped { count } => {
                write!(f, "{count} Körper entfernt, andere oder keine Navigation")
            }
            Self::ObjectUpdated { object, type_id } => {
                write!(f, "{object}: Zustand an den Typ `{type_id}` angepasst")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Prüfen
// ---------------------------------------------------------------------------

pub(super) fn check_districts(
    registry: &Registry,
    districts: &[String],
) -> Result<(), RestoreError> {
    let missing = districts.iter().filter(|d| registry.district(d).is_none());
    refuse(missing.map(|d| format!("Viertel `{d}` fehlt")).collect())
}

fn refuse(problems: Vec<String>) -> Result<(), RestoreError> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(RestoreError::Content(problems))
    }
}

/// Teile des Stands, die über Objekte und Tasks hinaus am Content hängen.
pub(super) struct Parts<'a> {
    pub agents: &'a [SavedAgent],
    pub items: &'a SavedItems,
    pub businesses: &'a Businesses,
    pub ledger: &'a Ledger,
    pub households: &'a Households,
    /// Einheiten mit möglichem Melder.
    pub units: &'a BTreeSet<UnitKey>,
    /// Laufende Mietverträge.
    pub contracts: &'a BTreeMap<ContractId, Contract>,
    pub estate: &'a Estate,
    pub letting: &'a Letting,
}

/// Lehnt ab, was [`correct`] nicht richten kann. `problems` sind schon bekannte
/// Mängel.
pub(super) fn check(
    world: &World,
    registry: &Registry,
    districts: &[String],
    mut problems: Vec<String>,
    parts: &Parts,
) -> Result<(), RestoreError> {
    let roles = &world.resource::<RoleCatalog>().roles;
    let used_roles: BTreeSet<&String> = parts
        .agents
        .iter()
        .filter_map(|a| a.role.as_ref().map(|r| &r.role_id))
        .chain(
            parts
                .businesses
                .substitutes
                .active
                .values()
                .map(|s| &s.role.role_id),
        )
        .chain(
            parts
                .letting
                .people()
                .flat_map(|a| a.members.iter().map(|m| &m.role)),
        )
        .collect();
    let lost = used_roles.into_iter().filter(|r| !roles.contains_key(*r));
    problems.extend(lost.map(|r| format!("Rolle `{r}` fehlt")));

    let goods = &world.resource::<GoodsCatalog>().goods;
    let held = parts.items.posts.values().map(|item| &item.good);
    let ordered = parts.businesses.pending.iter().map(|p| &p.good);
    let used_goods: BTreeSet<&String> = held.chain(ordered).collect();
    let lost = used_goods.into_iter().filter(|g| !goods.contains_key(*g));
    problems.extend(lost.map(|g| format!("Ware `{g}` fehlt")));

    let statuses = &world.resource::<StatusCatalog>().0;
    let used = parts.agents.iter().filter_map(|a| a.status.as_ref());
    let used: BTreeSet<&String> = used
        .flat_map(|s| s.active.keys().chain(s.progress.keys()))
        .collect();
    let lost = used.into_iter().filter(|s| !statuses.contains_key(*s));
    problems.extend(lost.map(|s| format!("Status-Effekt `{s}` fehlt")));

    // Die Räume einer umbenannten Einheit gibt es noch, die Einheit nicht mehr:
    // Ihre Bewohner könnten nichts mehr melden.
    let homes = parts.households.0.values();
    let homes = homes.map(|h| UnitKey(format!("{}/{}", h.district, h.unit)));
    let used_units: BTreeSet<UnitKey> = homes
        .chain(parts.units.iter().cloned())
        .chain(parts.letting.listings.keys().cloned())
        .collect();
    let units = &world.resource::<UnitIndex>().keys;
    let lost = used_units.iter().filter(|u| !units.contains(u));
    problems.extend(lost.map(|u| format!("Einheit `{}` fehlt", u.0)));

    // Miete und Reparaturen träfen sonst verschiedene Eigentümer. Die Beträge
    // stehen im Vertrag und dürfen im Content andere sein.
    for contract in parts.contracts.values().filter(|c| units.contains(&c.unit)) {
        let (district, unit) = contract.unit.0.split_once('/').unwrap_or_default();
        let landlord = estate::owner_instead(parts.estate, registry, &contract.unit)
            .or_else(|| contract_terms(registry, district, unit).map(|t| t.landlord));
        if landlord.as_ref() != Some(&contract.landlord) {
            let now = landlord.map_or_else(|| "keiner".into(), |l| l.to_string());
            problems.push(format!(
                "Vermieter von `{}`: im Stand {}, im Content {now}",
                contract.unit.0, contract.landlord
            ));
        }
    }

    problems.extend(estate::check_saved(parts.estate, registry));

    let needs: BTreeSet<&String> = registry.needs.keys().collect();
    let saved: BTreeSet<&String> = parts
        .agents
        .iter()
        .flat_map(|a| a.needs.values.keys())
        .collect();
    if !parts.agents.is_empty() {
        problems.extend(differences("Bedürfnis", &saved, &needs));
    }

    let now: BTreeSet<&AccountId> = world.resource::<BusinessCatalog>().0.keys().collect();
    let saved: BTreeSet<&AccountId> = parts.businesses.by_account.keys().collect();
    problems.extend(differences("Betriebsstand", &saved, &now));

    let content_account = |id: &AccountId| match id {
        AccountId::Business(_) | AccountId::Owner(_) => true,
        AccountId::Household(_) | AccountId::Person(_) | AccountId::RentDeposit(_) => false,
    };
    let planned: Vec<AccountId> = districts
        .iter()
        .flat_map(|d| plan_accounts(registry, d, []))
        .map(|a| a.id)
        .collect();
    let now: BTreeSet<&AccountId> = planned.iter().collect();
    let saved: BTreeSet<&AccountId> = parts
        .ledger
        .accounts()
        .map(|(id, _)| id)
        .filter(|id| content_account(id))
        .collect();
    problems.extend(differences("Konto", &saved, &now));
    refuse(problems)
}

/// Was nur der Stand oder nur der Content kennt.
fn differences<T: Ord + fmt::Display>(
    what: &str,
    saved: &BTreeSet<&T>,
    now: &BTreeSet<&T>,
) -> Vec<String> {
    let lost = saved
        .difference(now)
        .map(|x| format!("{what} `{x}` fehlt im Content"));
    let new = now
        .difference(saved)
        .map(|x| format!("{what} `{x}` fehlt im Stand"));
    lost.chain(new).collect()
}

// ---------------------------------------------------------------------------
// Laufende Definitionen
// ---------------------------------------------------------------------------

/// Schlüssel einer Definition: ID eines Tasks oder einer Interaktion (beide
/// teilen sich einen Namensraum) oder ein Objekttyp.
fn task_key(id: &str) -> String {
    format!("task:{id}")
}

fn type_key(id: &str) -> String {
    format!("typ:{id}")
}

/// Objekte und Definitionen, auf die sich ein Agent gerade stützt.
fn uses(world: &World, id: AgentId, entity: Entity) -> (BTreeSet<ObjectId>, BTreeSet<String>) {
    let mut objects = BTreeSet::new();
    let mut names = BTreeSet::new();
    if let Some(task) = world.get::<CurrentTask>(entity) {
        names.insert(task_key(&task.task_id));
        for frame in &task.frames {
            names.insert(task_key(&frame.task_id));
            objects.extend(bound_objects(frame.bindings.values()));
        }
        objects.extend(bound_objects(task.compensations.iter().map(|c| &c.target)));
        if let Some(target) = &task.target {
            objects.extend(target.object());
            names.insert(task_key(&target.interaction_id));
        }
        if let TaskPhase::Queued { queue, .. } = task.phase {
            objects.insert(queue);
        }
    }
    if let Some(active) = world.get::<ActiveInteraction>(entity) {
        objects.extend(active.object());
        names.insert(task_key(&active.interaction_id));
    }
    if let Some((key, _)) = world.resource::<Joints>().of_agent(id) {
        objects.insert(key.object);
        names.insert(task_key(&key.interaction));
    }
    if let Some(reservation) = world.resource::<Reservations>().of(id) {
        objects.extend(reservation.key.object());
    }
    // Unbezahlte Ware geht bei einem Abbruch in ihre Auslage zurück.
    for (_, item) in world.resource::<Items>().carried_by(id) {
        if let ItemStatus::Unpaid { display } = item.status {
            objects.insert(display);
        }
    }
    names.extend(objects.iter().filter_map(|o| {
        let entity = world.resource::<ObjectIndex>().0.get(o)?;
        Some(type_key(&world.get::<SmartObject>(*entity)?.type_id))
    }));
    (objects, names)
}

fn bound_objects<'a>(
    bindings: impl Iterator<Item = &'a Binding>,
) -> impl Iterator<Item = ObjectId> {
    bindings.filter_map(|b| match b {
        Binding::Object(object) => Some(*object),
        Binding::Place(_) | Binding::Item(_) => None,
    })
}

/// Prüfsumme der Definition `key` im jetzigen Content; `None`, wenn es sie nicht
/// gibt.
fn definition(world: &World, key: &str) -> Option<u64> {
    let catalog = world.resource::<ObjectCatalog>();
    if let Some(id) = key.strip_prefix("typ:") {
        // Nur, woran ein laufender Task hängt. Name, Verschleiß oder Größe
        // dürfen sich ändern, ohne jemanden zu wecken.
        return catalog.objects.get(id).map(|def| {
            let slots: Vec<_> = def.slots.iter().map(|s| (&s.id, s.binding)).collect();
            fingerprint(&(slots, &def.interactions, &def.container))
        });
    }
    let id = key.strip_prefix("task:")?;
    let task = world.resource::<TaskCatalog>().tasks.get(id);
    let interaction = catalog.interactions.get(id);
    // Der Anzeigename ändert keinen Ablauf.
    let task = task.map(|spec| TaskDef {
        name: String::new(),
        ..spec.def.clone()
    });
    let interaction = interaction.map(|i| Interaction {
        name: String::new(),
        ..i.clone()
    });
    (task.is_some() || interaction.is_some()).then(|| fingerprint(&(task, interaction)))
}

/// Prüfsummen aller Definitionen, auf die sich laufende Tasks, Rufe und Marken
/// nach einer Unterbrechung stützen.
pub(super) fn definitions_in_use(world: &World) -> BTreeMap<String, u64> {
    let mut names = BTreeSet::new();
    for (&id, &entity) in &world.resource::<AgentIndex>().0 {
        names.extend(uses(world, id, entity).1);
        if let Some(marker) = world.get::<Interrupted>(entity) {
            names.insert(task_key(&marker.event.interaction));
            names.insert(task_key(&marker.resume_task));
        }
    }
    let calls = world.resource::<Calls>().iter();
    names.extend(calls.map(|(key, _)| task_key(&key.interaction)));
    names
        .into_iter()
        .filter_map(|key| {
            let sum = definition(world, &key)?;
            Some((key, sum))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Berichtigen
// ---------------------------------------------------------------------------

/// Ein Objekt, wie der Content es aufstellt.
struct Placed {
    type_id: String,
    place: PlaceId,
    start: ObjectStart,
}

fn placed_objects(registry: &Registry, districts: &[String]) -> BTreeMap<ObjectId, Placed> {
    let layouts = districts
        .iter()
        .filter_map(|d| Some((d, registry.district_layout(d)?)));
    layouts
        .flat_map(|(district, layout)| {
            layout.placed_objects().iter().map(move |o| {
                let placed = Placed {
                    type_id: o.object_type.clone(),
                    place: o.place,
                    start: ObjectStart {
                        condition: o.condition,
                        broken: o.broken,
                    },
                };
                (object_id(district, &o.key), placed)
            })
        })
        .collect()
}

/// Gleicht Objekte und laufende Tasks mit dem Content ab. `definitions` sind die
/// Prüfsummen beim Speichern.
pub(super) fn correct(
    sim: &mut SimWorld,
    registry: &Registry,
    definitions: &BTreeMap<String, u64>,
    report: &mut LoadReport,
) {
    refresh_status(sim.world_mut());
    let world = sim.world();
    let placed = placed_objects(registry, &world.resource::<Districts>().0);
    // Von Hand aufgestellte Objekte (Tests) kennt das Viertel nicht; für sie
    // genügt der Typ.
    let stands = |object: &SmartObject| {
        let known = world
            .resource::<ObjectCatalog>()
            .objects
            .get(&object.type_id);
        let by_content = object.id.raw() & GENERATED_ID_BIT != 0;
        known.is_some()
            && (!by_content
                || placed
                    .get(&object.id)
                    .is_some_and(|p| p.type_id == object.type_id && p.place == object.place))
    };
    let lost: Vec<SmartObject> = world
        .resource::<ObjectIndex>()
        .0
        .values()
        .filter_map(|&entity| world.get::<SmartObject>(entity))
        .filter(|object| !stands(object))
        .cloned()
        .collect();
    let lost_ids: BTreeSet<ObjectId> = lost.iter().map(|o| o.id).collect();
    let outdated: Vec<(ObjectId, Entity)> = world
        .resource::<ObjectIndex>()
        .0
        .iter()
        .filter(|(id, _)| !lost_ids.contains(id))
        .map(|(&id, &entity)| (id, entity))
        .filter(|&(_, entity)| is_outdated(sim, entity))
        .collect();
    let index = &world.resource::<ObjectIndex>().0;
    let new: Vec<(ObjectId, Placed)> = placed
        .into_iter()
        .filter(|(id, _)| lost_ids.contains(id) || !index.contains_key(id))
        .collect();
    let changed: BTreeSet<String> = definitions
        .iter()
        .filter(|&(key, &sum)| definition(world, key) != Some(sum))
        .map(|(key, _)| key.clone())
        .collect();
    for (object, entity) in outdated {
        report.corrections.push(update_object(sim, object, entity));
    }
    if lost.is_empty() && new.is_empty() && changed.is_empty() {
        return;
    }

    let world = sim.world_mut();
    let now = world.resource::<Clock>().now;
    // Nutzer vor dem ersten Eingriff bestimmen, sonst fehlten im Bericht die,
    // die ein Partner mitreißt.
    let agents = world.resource::<AgentIndex>().0.clone();
    let users: Vec<(AgentId, Entity, Option<String>)> = agents
        .into_iter()
        .filter(|&(id, entity)| {
            let (objects, names) = uses(world, id, entity);
            !objects.is_disjoint(&lost_ids) || !names.is_disjoint(&changed)
        })
        .map(|(id, entity)| {
            let task = world.get::<CurrentTask>(entity).map(|t| t.task_id.clone());
            (id, entity, task)
        })
        .collect();
    // Aufträge und Defekte zuerst: Bräche der Handwerker vorher ab, zählte das
    // als gescheiterter Versuch, und ein Auftraggeber zahlte die Anfahrt.
    for object in &lost {
        crate::craft::on_repaired(world, None, object.id, now);
    }
    for (id, entity, task) in users {
        crate::craft::release_before_abort(world, id, now);
        // Aus einem Behälter, den es nicht mehr gibt, nimmt der Abbruch nichts.
        let gone = world
            .get::<ActiveInteraction>(entity)
            .is_some_and(|active| lost_ids.contains(&active.object_id));
        if gone {
            world.resource_mut::<ItemClaims>().release(id);
        }
        match world.get::<CurrentTask>(entity).cloned() {
            Some(task) => abort_task(world, id, entity, &task, AbortReason::Interrupted),
            // Ohne Task (Spieler) nur die Interaktion.
            None => {
                cancel_interaction(world, id, entity);
                leave_joint(world, id);
            }
        }
        if let Some(task) = task {
            let correction = Correction::TaskAborted { agent: id, task };
            report.corrections.push(correction);
        }
    }
    forget_events(world, &lost_ids, &changed);
    for object in lost {
        report.corrections.push(remove_object(world, object));
    }
    for (object, placed) in new {
        let Placed {
            type_id,
            place,
            start,
        } = placed;
        let name = place_name(sim.world().resource::<PlaceIndex>(), place).unwrap_or_default();
        sim.spawn_object_with(object, &type_id, place, start)
            .expect("ID ist frei, der Typ von der Registry geprüft");
        if start.broken == Some(true) {
            register_failure(sim.world_mut(), object, FailureOrigin::Start);
        }
        report.corrections.push(Correction::ObjectAdded {
            object,
            type_id,
            place: name,
        });
    }
    settle_queues(sim.world_mut());
}

/// Die Abbauraten laufender Status-Effekte stehen mit ihren Faktoren im Stand
/// ([`crate::needs::NeedModifiers`]); neu bestimmt werden sie sonst erst beim Ende.
fn refresh_status(world: &mut World) {
    let agents: Vec<Entity> = world.resource::<AgentIndex>().0.values().copied().collect();
    for entity in agents {
        if world.get::<StatusEffects>(entity).is_some() {
            refresh_modifiers(world, entity);
        }
    }
}

/// Typ und Zustandsteil eines Objekts, dazu ob es einen eigenen Zufall braucht.
fn object_parts(sim: &SimWorld, entity: Entity) -> Option<(&ObjectType, &ObjectState, bool)> {
    let world = sim.world();
    let object = world.get::<SmartObject>(entity)?;
    let catalog = world.resource::<ObjectCatalog>();
    Some((
        catalog.objects.get(&object.type_id)?,
        world.get::<ObjectState>(entity)?,
        sim.has_wear_rng(&object.type_id, object.place),
    ))
}

/// Führt der Typ Zustände, die dem Objekt fehlen, oder passt sein eigener Zufall
/// nicht zur Regel des Aufstellens?
fn is_outdated(sim: &SimWorld, entity: Entity) -> bool {
    object_parts(sim, entity).is_some_and(|(def, state, wears_out)| {
        state.wear_rng.is_some() != wears_out
            || def.state.keys().any(|key| !state.values.contains_key(key))
    })
}

/// Ergänzt fehlende Zustände mit ihrem Startwert und richtet den Zufall ein.
/// Zustände, die der Typ nicht mehr führt, bleiben stehen.
fn update_object(sim: &mut SimWorld, object: ObjectId, entity: Entity) -> Correction {
    let (def, _, wears_out) = object_parts(sim, entity).expect("gerade geprüft");
    let (type_id, defaults) = (def.id.clone(), def.state.clone());
    let seed = sim.seed();
    let mut state = sim
        .world_mut()
        .get_mut::<ObjectState>(entity)
        .expect("gerade geprüft");
    for (key, value) in defaults {
        state.values.entry(key).or_insert(value);
    }
    if !wears_out {
        state.wear_rng = None;
    } else if state.wear_rng.is_none() {
        state.wear_rng = Some(object_rng(seed, object));
    }
    Correction::ObjectUpdated { object, type_id }
}

/// Rufe, eingereihte Ereignisse und Marken zu verschwundenen Objekten oder
/// geänderten Interaktionen fallen weg, ebenso Nachrichten zu verschwundenen
/// Objekten.
fn forget_events(world: &mut World, lost: &BTreeSet<ObjectId>, changed: &BTreeSet<String>) {
    let stale =
        |key: &CallKey| lost.contains(&key.object) || changed.contains(&task_key(&key.interaction));
    let calls: Vec<(CallKey, PlaceId)> = world
        .resource::<Calls>()
        .iter()
        .filter(|(key, call)| stale(key) || call.queue.is_some_and(|q| lost.contains(&q)))
        .map(|(key, call)| (key.clone(), call.place))
        .collect();
    for (key, place) in calls {
        withdraw(world, &key);
        // Wer noch ansteht, wird gleich neu geprüft und ruft neu.
        world.resource_mut::<Queues>().mark(place);
    }
    let agents: Vec<Entity> = world.resource::<AgentIndex>().0.values().copied().collect();
    for entity in agents {
        let marked = world.get::<Interrupted>(entity).is_some_and(|i| {
            stale(&i.event)
                || changed.contains(&task_key(&i.resume_task))
                || bound_objects(i.resume_bindings.values()).any(|o| lost.contains(&o))
        });
        if marked {
            world.entity_mut(entity).remove::<Interrupted>();
        }
        debug_assert!(
            world
                .get::<Inbox>(entity)
                .is_none_or(|inbox| !inbox.0.iter().any(|e| lost.contains(&e.object))),
            "ein Ereignis gehört immer zu einem Ruf"
        );
    }
    world
        .resource_mut::<SimInputs>()
        .pending_choices
        .retain(|command| match command {
            PlayerCommand::Choose { object, .. }
            | PlayerCommand::ReportDefect { object }
            | PlayerCommand::DecideRepair { object, .. } => !lost.contains(object),
            PlayerCommand::Abort
            | PlayerCommand::Complete { .. }
            | PlayerCommand::Automate
            | PlayerCommand::PayArrears { .. }
            | PlayerCommand::PayBill { .. }
            | PlayerCommand::AdvertiseFlat { .. }
            | PlayerCommand::AnswerApplicant { .. }
            // Fehlt der Behälter, bekommt er eine Absage.
            | PlayerCommand::UseItem { .. } => true,
        });
    world
        .resource_mut::<Mailbox>()
        .forget_objects(|object| lost.contains(&object));
    crate::player::gig::forget_objects(world, |object| lost.contains(&object));
}

/// Entfernt ein Objekt, das niemand mehr nutzt, aus der Welt und allen Indizes.
fn remove_object(world: &mut World, object: SmartObject) -> Correction {
    let SmartObject { id, type_id, place } = object;
    let held: Vec<(ItemId, u32)> = world
        .resource::<Items>()
        .in_object(id)
        .map(|(item, post)| (item, post.qty))
        .collect();
    let departures: Vec<ItemChange> = held
        .iter()
        .map(|&(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::ObjectRemoved,
        })
        .collect();
    world
        .resource_mut::<Items>()
        .apply(&departures)
        .expect("die Posten liegen im Objekt");
    // Wer das Objekt selbst durchsuchte, hat schon abgebrochen. Wer den Raum
    // absucht, macht mit dem übrigen weiter.
    let gone: Vec<ItemId> = held.iter().map(|&(item, _)| item).collect();
    world.resource_mut::<ItemClaims>().forget(&gone);

    let entity = world.resource_mut::<ObjectIndex>().0.remove(&id);
    let by_place = &mut world.resource_mut::<ObjectsByPlace>().0;
    if let Some(objects) = by_place.get_mut(&place) {
        objects.retain(|&(other, _)| other != id);
        // Wie nach dem nächsten Laden: kein Eintrag für einen leeren Ort.
        if objects.is_empty() {
            by_place.remove(&place);
        }
    }
    world.resource_mut::<RoomClimate>().remove_heater(id);
    world.resource_mut::<WearSlots>().0[wear_slot(id)].retain(|&other| other != id);
    if let Some(entity) = entity {
        world.despawn(entity);
    }
    // Eine Schlange davor fragt gleich neu nach einem Objekt.
    world.resource_mut::<Queues>().mark(place);
    Correction::ObjectRemoved {
        object: id,
        type_id,
        place: place_name(world.resource::<PlaceIndex>(), place).unwrap_or_default(),
        goods: held.iter().map(|&(_, qty)| qty).sum(),
    }
}
