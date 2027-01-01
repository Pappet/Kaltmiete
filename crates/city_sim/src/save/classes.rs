//! Klasse jeder Komponente und Ressource im Speicherstand (Notiz 0051).
//!
//! Wer einen Typ ergänzt, trägt ihn hier ein und entscheidet dabei:
//!
//! - [`Class::Saved`]: Der Verlauf hängt davon ab, und er folgt nicht aus
//!   anderem Zustand. Dann gehört er in `SimState` oder `SavedAgent`.
//! - [`Class::Derived`]: folgt aus gespeichertem Zustand und Content. Dann baut
//!   `SimWorld::restore` ihn neu, und `tests::same_indexes` vergleicht ihn.
//! - [`Class::Content`]: steht schon nach `SimWorld::new` fertig aus der Registry
//!   da. Das Laden hat nichts zu tun.
//! - [`Class::Omitted`]: Debug-Daten, Statistik, Testhaken. Nichts entscheidet
//!   danach.

use super::tests::{busy_days, mini, reload};
use bevy_ecs::prelude::World;
use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Saved,
    Derived,
    Content,
    Omitted,
}

struct Entry {
    name: &'static str,
    type_id: TypeId,
    class: Class,
}

macro_rules! classes {
    ($($class:ident { $($path:path),* $(,)? })*) => {
        vec![$($(Entry {
            name: stringify!($path).rsplit(' ').next().unwrap().rsplit("::").next().unwrap(),
            type_id: TypeId::of::<$path>(),
            class: Class::$class,
        }),*),*]
    };
}

fn table() -> Vec<Entry> {
    use crate::*;
    classes! {
        Saved {
            // Agenten und Objekte
            components::Agent, components::Needs, components::PlayerControlled,
            player::PlayerActivity, player::autopilot::Autopilot,
            player::till::Till, player::job::Employment,
            scheduler::SimLod, scheduler::AgentRng, scheduler::WakeStats,
            ai::Personality, ai::Location, ai::KnownPlaces, ai::VisitedPlaces,
            day_plan::Role, day_plan::DayPlans,
            population::Identity, population::HouseholdMember,
            execution::CurrentTask, objects::ActiveInteraction, tasks::TaskPenalties,
            events::Inbox, events::Interrupted,
            needs::NeedModifiers, climate::ClimateExposure, body::Body,
            status::StatusEffects, status::SickLeave,
            objects::SmartObject, objects::ObjectState,
            // Welt
            world::Clock, world::WorldSeed, world::Districts,
            intents::IntentQueue, intents::SimInputs,
            scheduler::WakeQueue, scheduler::WakeCounter,
            execution::PlaceLocks, reservations::Reservations, queues::Queues,
            joint::Joints, events::Calls,
            population::Households, household::HouseholdChores,
            economy::Ledger, economy::StandingOrders, economy::BenefitStats,
            goods::Items, goods::ItemClaims, business::Businesses,
            maintenance::Defects, craft::CraftJobs, rent::Contracts, departure::Departures,
            satisfaction::Satisfaction, player::mailbox::Mailbox,
            player::lapse::Lapse, player::gig::GigBoard, player::lodging::Lodging,
            player::estate::Estate, player::letting::Letting,
            player::lamp::HandLamps, player::door::OpenDoors,
            // Mit abgeleiteten Teilen: Temperaturen, Personal, Melder
            climate::RoomClimate, craft::CraftCatalog, maintenance::UnitIndex,
        }
        Derived {
            // Aus Vierteln und Navigation, beim Bevölkern oder Laden gebaut
            business::BusinessCatalog, maintenance::OwnerDirectory,
            maintenance::OwnerPolicies, economy::AccountDirectory, nav::Nav,
            // Aus dem Zustand
            scheduler::AgentIndex, objects::ObjectIndex, objects::ObjectsByPlace,
            objects::InteractionSchedule, day_plan::DayPlanTracker, nav::FullCount,
            goods::BusinessStaff, goods::CarryCapacity, maintenance::WearSlots,
            business::CustomerHoursView, business::BusinessSchedule,
            player::Player, goods::ground::Ground,
        }
        Content {
            day_plan::RoleCatalog, objects::ObjectCatalog, tasks::TaskCatalog,
            goods::GoodsCatalog, goods::GoodsRules, goods::ItemRules, choice::ChoiceRules, ai::NeedCurves, ai::PlaceIndex,
            ai::DecisionRules, pastime::PastimeRules,
            needs::NeedRates, joint::QueueRules, economy::MoneyRules, climate::ClimateRules,
            household::EligibilityRules, household::ChoreRules, household::ShelterNeeds,
            business::BusinessRules,
            maintenance::WearCatalog, maintenance::MaintenanceRules, rent::RentRules,
            satisfaction::RequiredObjects, satisfaction::SatisfactionRules,
            status::StatusCatalog, player::mailbox::MailboxRules,
            player::lapse::LapseRules, player::recap::RecapRules,
            player::gig::GigRules, player::lodging::LodgingRules, player::estate::EstateRules,
            player::letting::LettingRules,
        }
        Omitted {
            ai::DecisionLog, ai::DecisionLogging,
            execution::TaskEvents, economy::Bookings, maintenance::MaintenanceEvents,
            rent::RentEvents, satisfaction::SatisfactionDetails, status::StatusEvents,
            goods::empties::EmptiesEvents,
            player::PlayerEvents, player::lapse::LastHalt, nav::NavStats, nav::lod::LodStats,
            // Nur innerhalb eines Ticks gefüllt
            scheduler::DueAgents, player::lamp::SwitchRequests,
            player::door::DoorRequests,
            // Testhaken
            nav::hooks::LodPins, goods::CraftedGoodsForTest, goods::ground::BodyDrops,
        }
    }
}

const HINT: &str = "neue Komponente oder Ressource: in `save/classes.rs` einordnen und, wenn sie \
                    zum Zustand gehört, in `save.rs` speichern (Notiz 0051)";

/// Alles, was eine Welt nach mehreren Spieltagen registriert hat, steht in der
/// Tabelle; alles Gespeicherte kommt dort auch vor.
#[test]
fn registered_types_are_classified() {
    let table = table();
    let known: BTreeSet<TypeId> = table.iter().map(|e| e.type_id).collect();
    assert_eq!(known.len(), table.len(), "Typ doppelt eingetragen");

    let (registry, mut sim) = mini();
    busy_days(&registry, &mut sim);
    let mut registered = BTreeSet::new();
    let mut unknown = Vec::new();
    for (_, info) in sim.world().components().iter_registered() {
        let Some(type_id) = info.type_id() else {
            continue;
        };
        registered.insert(type_id);
        let name = info.name().to_string();
        if !known.contains(&type_id) && !name.starts_with("bevy_ecs::") {
            unknown.push(name);
        }
    }
    assert!(unknown.is_empty(), "{HINT}: {unknown:?}");
    // Ohne diese Gegenprobe bliebe der Test grün, wenn nichts registriert wäre.
    let absent: Vec<&str> = table
        .iter()
        .filter(|e| e.class == Class::Saved && !registered.contains(&e.type_id))
        .map(|e| e.name)
        .collect();
    assert!(absent.is_empty(), "nie registriert: {absent:?}");
}

/// Jeder `derive(Component)` und `derive(Resource)` im Quelltext steht in der
/// Tabelle, auch wenn kein Testlauf ihn je registriert.
#[test]
fn types_in_the_source_are_classified() {
    let mut found = BTreeMap::new();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    collect(&src, &mut found);
    // Nur im Test des Determinismus.
    assert!(found.remove("Marker").is_some());
    let known: BTreeSet<String> = table().iter().map(|e| e.name.to_owned()).collect();
    let missing: Vec<_> = found.iter().filter(|(n, _)| !known.contains(*n)).collect();
    assert!(missing.is_empty(), "{HINT}: {missing:?}");
    let gone: Vec<_> = known.iter().filter(|n| !found.contains_key(*n)).collect();
    assert!(gone.is_empty(), "steht nur noch in der Tabelle: {gone:?}");
}

/// Was in der Tabelle als gespeichert oder abgeleitet steht, ist nach dem Laden
/// auch da: gleich viele Entities je Komponente, dieselben Ressourcen.
pub(super) fn same_presence(before: &World, after: &World) {
    let count = |world: &World, type_id| {
        let Some(id) = world.components().get_id(type_id) else {
            return (0, false);
        };
        let holders = world.archetypes().iter().filter(|a| a.contains(id));
        let entities: usize = holders.map(|a| a.len() as usize).sum();
        (entities, world.contains_resource_by_id(id))
    };
    for entry in table()
        .iter()
        .filter(|e| matches!(e.class, Class::Saved | Class::Derived))
    {
        let [had, has] = [before, after].map(|w| count(w, entry.type_id));
        assert_eq!(
            has,
            had,
            "`{}` ist nach dem Laden nicht wieder da (Zahl der Entities, Ressource). {}",
            entry.name,
            match entry.class {
                Class::Saved =>
                    "In `save.rs` speichern: Komponente als Feld von `SavedAgent` oder \
                     `SavedObject`, Ressource als Feld von `SimState`",
                _ => "In `SimWorld::restore` neu bauen (`derive_district` oder `fill`)",
            }
        );
    }
}

/// Jede gespeicherte oder abgeleitete Ressource muss `tests::same_indexes`
/// verglichen haben: Fast alle legt schon `SimWorld::new` an, dass es sie gibt,
/// beweist also nichts.
pub(super) fn all_resources_compared(world: &World, compared: &BTreeSet<TypeId>) {
    let missing: Vec<&str> = table()
        .iter()
        .filter(|e| matches!(e.class, Class::Saved | Class::Derived))
        .filter(|e| {
            let id = world.components().get_id(e.type_id);
            id.is_some_and(|id| world.contains_resource_by_id(id))
        })
        .filter(|e| !compared.contains(&e.type_id))
        .map(|e| e.name)
        .collect();
    assert!(
        missing.is_empty(),
        "in `tests::same_indexes` vergleichen: {missing:?}"
    );
}

/// Gespeicherte Komponenten, die nur für Augenblicke oder nur mit Navigation
/// bestehen; `rare_state_survives` und `city_headless` prüfen sie.
const FLEETING: [&str; 3] = ["Inbox", "Interrupted", "Body"];

/// In der vollen Testwelt kommt alles Gespeicherte wirklich vor, sonst liefe
/// [`same_presence`] für einen neuen Typ leer.
#[test]
fn saved_types_occur_and_survive() {
    let (registry, mut sim) = mini();
    busy_days(&registry, &mut sim);
    let world = sim.world();
    let absent: Vec<&str> = table()
        .iter()
        .filter(|e| e.class == Class::Saved && !FLEETING.contains(&e.name))
        .filter(|e| {
            let id = world.components().get_id(e.type_id).unwrap();
            let on_entities = world
                .archetypes()
                .iter()
                .any(|a| a.contains(id) && !a.is_empty());
            !on_entities && !world.contains_resource_by_id(id)
        })
        .map(|e| e.name)
        .collect();
    assert!(
        absent.is_empty(),
        "kommt in `tests::busy_days` nicht vor, dort anlegen: {absent:?}"
    );
    same_presence(sim.world(), reload(&sim, &registry).world());
}

/// Name → Datei aller Typen mit `Component` oder `Resource` im `derive`.
fn collect(dir: &Path, found: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, found);
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let derives = text.split("#[derive(").skip(1);
        for (list, rest) in derives.filter_map(|d| d.split_once(")]")) {
            let mut names = list.split(',').map(str::trim);
            if !names.any(|n| n == "Component" || n == "Resource") {
                continue;
            }
            let item = rest.lines().map(str::trim).find(|line| {
                ["struct ", "enum "].iter().any(|kind| {
                    let after = line.find(kind);
                    after.is_some_and(|at| at == 0 || line.starts_with("pub"))
                })
            });
            let item = item.expect("nach dem `derive` steht ein Typ");
            let name = item
                .split_once("struct ")
                .or_else(|| item.split_once("enum "))
                .unwrap()
                .1
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap();
            found.insert(name.to_owned(), path.display().to_string());
        }
        for by_hand in ["impl Component for", "impl Resource for"] {
            let own = path.ends_with("save/classes.rs");
            assert!(own || !text.contains(by_hand), "{HINT}: {}", path.display());
        }
    }
}
