//! Was jeder Bereich des Reports von Lauf, Content und Bewohnern braucht.

use city_content::Registry;
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId};
use city_sim::components::PlayerControlled;
use city_sim::scheduler::AgentIndex;
use city_sim::{HouseholdMember, ObjectIndex, PlaceIndex, Role, SimWorld, SmartObject};
use std::collections::{BTreeMap, BTreeSet};

/// Agent mit Rolle und Pflicht-Tags.
pub(crate) struct Resident {
    pub(crate) role: Option<String>,
    pub(crate) duty_tags: Vec<String>,
    /// Haushalt beim Start; sein Abgang beendet die Schichten.
    pub(crate) household: Option<HouseholdId>,
    /// Orte der Einheit seines Arbeitsorts (Laden mit Personalraum bzw.
    /// Lager), leer ohne Arbeitsort im Viertel. Für die Schichtzeit: Das
    /// Personalessen zählt nur hier (Notiz 0025, E2).
    pub(crate) workplace: BTreeSet<PlaceId>,
}

/// Bewohner mit Ort (ohne Last-Agenten ohne `Location` und ohne Spieler, denn
/// der entscheidet nicht selbst), je mit Rolle,
/// Pflicht-Tags und den Orten der Einheit des Arbeitsorts.
pub(crate) fn residents_of(sim: &SimWorld, registry: &Registry) -> BTreeMap<AgentId, Resident> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .filter_map(|(&id, &e)| {
            world.get::<city_sim::Location>(e)?;
            if world.get::<PlayerControlled>(e).is_some() {
                return None;
            }
            let role_component = world.get::<Role>(e);
            let role = role_component.map(|r| r.role_id.clone());
            let duty_tags = role
                .as_ref()
                .and_then(|r| registry.roles.get(r))
                .map(|def| def.duty_tags.clone())
                .unwrap_or_default();
            let workplace = role_component
                .and_then(|r| r.workplace)
                .map(|w| places.places_in_unit(w).into_iter().collect())
                .unwrap_or_default();
            Some((
                id,
                Resident {
                    role,
                    duty_tags,
                    household: world.get::<HouseholdMember>(e).map(|m| m.0),
                    workplace,
                },
            ))
        })
        .collect()
}

/// Ort eines platzierten Objekts.
pub(crate) fn place_of_object(sim: &SimWorld, object: ObjectId) -> Option<PlaceId> {
    let world = sim.world();
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place)
}

/// Tags einer Interaktion oder, für einen zusammengesetzten Task ohne
/// bekannte Interaktion, seine Planblock-Tags (`allowed_in`).
pub(crate) fn tags_of<'a>(registry: &'a Registry, interaction: &str) -> &'a [String] {
    match registry.interactions.get(interaction) {
        Some(i) => i.tags.as_slice(),
        None => registry
            .tasks
            .get(interaction)
            .map_or(&[], |t| t.allowed_in.as_slice()),
    }
}
