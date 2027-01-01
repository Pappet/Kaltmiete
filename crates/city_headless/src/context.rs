//! Was jeder Bereich des Reports von Lauf, Content und Bewohnern braucht.

use crate::RunConfig;
use city_content::Registry;
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, SimTime};
use city_sim::components::PlayerControlled;
use city_sim::scheduler::AgentIndex;
use city_sim::{HouseholdMember, ObjectIndex, PlaceIndex, Role, SimWorld, SmartObject};
use std::collections::{BTreeMap, BTreeSet};

/// Was über den ganzen Lauf gleich bleibt.
pub(crate) struct RunContext<'a> {
    pub(crate) config: &'a RunConfig,
    pub(crate) registry: &'a Registry,
    /// Bewohner beim Start und wer später einzog (Notiz 0098), auch nach einem Auszug.
    pub(crate) residents: BTreeMap<AgentId, Resident>,
    /// Wie viele von ihnen eine Rolle mit Schichten haben, je Rolle.
    pub(crate) shift_roles: BTreeMap<String, usize>,
    /// Schlüssel `<viertel>/<objekt>` je platziertem Objekt, auch in Kopien des Viertels.
    pub(crate) object_keys: BTreeMap<ObjectId, String>,
}

impl<'a> RunContext<'a> {
    /// `sim` ist die Welt beim Start.
    pub(crate) fn new(config: &'a RunConfig, registry: &'a Registry, sim: &SimWorld) -> Self {
        let residents = residents_of(sim, registry);
        let mut shift_roles: BTreeMap<String, usize> = BTreeMap::new();
        for role in residents.values().filter_map(|r| r.role.as_ref()) {
            let def = registry.roles.get(role);
            if def.is_some_and(|def| !def.shifts.is_empty()) {
                *shift_roles.entry(role.clone()).or_default() += 1;
            }
        }
        let layouts = config.districts.iter();
        let layouts = layouts.filter_map(|d| Some((d, registry.district_layout(d)?)));
        let object_keys = layouts
            .flat_map(|(d, layout)| {
                let objects = layout.placed_objects().iter();
                objects.map(move |o| (city_sim::object_id(d, &o.key), format!("{d}/{}", o.key)))
            })
            .collect();
        Self {
            config,
            registry,
            residents,
            shift_roles,
            object_keys,
        }
    }

    /// Nimmt auf, wer seit dem letzten Mal eingezogen ist. Gibt es jemanden?
    pub(crate) fn add_newcomers(&mut self, sim: &SimWorld) -> bool {
        let known = self.residents.len();
        let agents = sim.world().resource::<AgentIndex>();
        let player = sim.player();
        // Billig, solange niemand neu ist: In jedem Messabschnitt gefragt.
        let new = |id: &&AgentId| player != Some(**id) && !self.residents.contains_key(id);
        if !agents.0.keys().any(|id| new(&id)) {
            return false;
        }
        for (id, mut resident) in residents_of(sim, self.registry) {
            let household = resident.household;
            let contract = household.and_then(|h| sim.contracts().of_tenant(h));
            resident.since = contract.map_or(SimTime::ZERO, |c| c.start);
            self.residents.entry(id).or_insert(resident);
        }
        self.residents.len() > known
    }

    /// Name eines Agenten in Meldungen, mit seiner Rolle.
    pub(crate) fn label(&self, id: AgentId) -> String {
        let role = self.residents.get(&id).and_then(|r| r.role.as_deref());
        match role.and_then(|r| self.registry.roles.get(r)) {
            Some(def) => format!("{id} ({})", def.name),
            None => id.to_string(),
        }
    }

    /// Name eines Orts in Meldungen.
    pub(crate) fn place_key(&self, place: PlaceId) -> String {
        let mut layouts = self.config.districts.iter();
        let key = layouts.find_map(|d| self.registry.district_layout(d)?.place_key(place));
        key.map_or_else(|| format!("{place:?}"), str::to_owned)
    }
}

/// Agent mit Rolle und Pflicht-Tags.
pub(crate) struct Resident {
    /// Einzug; 0 für alle vom Start. Schichten davor sind nicht seine.
    pub(crate) since: SimTime,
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
                    since: SimTime::ZERO,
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
