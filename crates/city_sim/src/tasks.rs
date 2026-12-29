//! Task-Schicht im Simulationszustand (Umsetzungsplan M2, Aufgabe 2.1;
//! Projektplan „Zusammengesetzte Aktionen (Tasks)“; Entscheidungsnotiz 0021).
//!
//! Zwischen Aktionswahl (`ai`) und Ausführung (`execution`) liegt die
//! Task-Schicht: Ein Task ist eine Folge von Schritten aus `content/tasks.ron`
//! ([`TaskDef`]). Jede Interaktion ist zugleich ein impliziter Task mit einem
//! Schritt `Interact(id: <Interaktion>, at: "$object")`; das Objekt bindet die
//! Aktionswahl beim Start. Es gibt keinen Sonderweg für Ein-Schritt-Tasks.
//!
//! Hier liegen die Bausteine, die beide Seiten teilen: Bindings, der
//! Task-Katalog, Rahmen und Kompensationen des laufenden Tasks, der Malus nach
//! einem Abbruch und die Objektwahl eines `Interact`-Schritts.

use crate::determinism::StateHasher;
use crate::goods::{ActorGoods, GoodsCatalog, GoodsRules, ItemLocation, Items, ObjectInWorld};
use crate::household::EligibilityRules;
use crate::objects::ContractRules;
use crate::objects::{
    ActiveInteraction, InteractionContext, ObjectCatalog, ObjectIndex, ObjectState, ObjectsByPlace,
    SmartObject, check_contract, check_interaction_conditions,
};
use crate::queues::queue_ahead;
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{
    Actor, CompensationDef, Interaction, ObjectType, Registry, Slot, SlotBinding, StepDef, TaskDef,
    WaitCondition, binding_name,
};
use city_core::{AgentId, ItemId, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Binding des impliziten Ein-Schritt-Tasks: das Objekt der Interaktion.
pub const OBJECT_BINDING: &str = "object";
/// Malus nach einem Abbruch (Projektplan „Abbruch und Kompensationen“). Größer
/// als übliche Scores: Der Task wird in dieser Zeit nicht gewählt, bleibt aber
/// als Kandidat mit Teilscore im Protokoll sichtbar. Nicht abgesichert:
/// Bedürfnisgewinne sind je Bedürfnis auf 100 begrenzt, der Pflicht-Term
/// wächst mit `advertises` ohne Obergrenze (Notiz 0021).
pub const ABORT_PENALTY: f32 = 1000.0;
/// Takt, in dem ein `Wait`-Schritt seine Bedingung prüft (an absoluten Ticks
/// ausgerichtet, damit Lauf mit und ohne Ereignissprung gleich bleiben).
pub const WAIT_POLL_TICKS: u64 = SimTime::TICKS_PER_MINUTE;

/// Wert eines Bindings: ein Ort, ein Smart Object oder ein Warenposten.
/// Varianten nur anhängen (Hash-Kennung je Variante).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Binding {
    Place(PlaceId),
    Object(ObjectId),
    /// Warenposten aus `TakeGoods` (Issue #49). Nie Objekt; als Ort nur über
    /// den Ort des Postens ([`binding_place`]). Die Schätzung setzt
    /// [`ItemId::ESTIMATED`].
    Item(ItemId),
}

impl Binding {
    pub fn hash_into(&self, h: &mut StateHasher) {
        match self {
            Binding::Place(p) => {
                h.write_u64(0);
                h.write_u64(u64::from(p.raw()));
            }
            Binding::Object(o) => {
                h.write_u64(1);
                h.write_u64(u64::from(o.raw()));
            }
            Binding::Item(i) => {
                h.write_u64(2);
                h.write_u64(u64::from(i.raw()));
            }
        }
    }
}

/// Ein Task, wie die Simulation ihn ausführt.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskSpec {
    pub def: TaskDef,
    /// Höchstdauer in Ticks; implizite Ein-Schritt-Tasks haben keine (ihre
    /// Grenzen setzt der Interaktionsvertrag).
    pub max_ticks: Option<u64>,
}

impl TaskSpec {
    /// Impliziter Task einer Interaktion: ein Schritt am gebundenen Objekt,
    /// Werbung und Tags der Interaktion.
    pub fn implicit(interaction: &Interaction) -> Self {
        Self {
            def: TaskDef {
                id: interaction.id.clone(),
                name: interaction.name.clone(),
                bind_at_start: BTreeMap::new(),
                inputs: Vec::new(),
                conditions: Vec::new(),
                advertises: interaction.advertises.clone(),
                allowed_in: interaction.tags.clone(),
                steps: vec![StepDef::Interact {
                    id: Some(interaction.id.clone()),
                    tag: None,
                    at: format!("${OBJECT_BINDING}"),
                    item: None,
                    bind: None,
                    compensate: None,
                    discharges: Vec::new(),
                }],
                max_duration: city_content::GameDuration::Seconds(0),
                household: None,
            },
            max_ticks: None,
        }
    }
}

/// Zusammengesetzte Tasks aus der Registry, nach ID sortiert. Die impliziten
/// Ein-Schritt-Tasks entstehen bei Bedarf aus dem [`ObjectCatalog`].
#[derive(Resource, Clone, Debug, Default)]
pub struct TaskCatalog {
    pub tasks: BTreeMap<String, Arc<TaskSpec>>,
}

impl TaskCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            tasks: registry
                .tasks
                .values()
                .map(|def| {
                    let spec = TaskSpec {
                        def: def.clone(),
                        max_ticks: Some(def.max_duration.to_ticks()),
                    };
                    (def.id.clone(), Arc::new(spec))
                })
                .collect(),
        }
    }
}

/// Task nach ID: zusammengesetzt aus dem Katalog oder implizit aus der
/// gleichnamigen Interaktion.
pub(crate) fn task_spec(world: &World, id: &str) -> Option<Arc<TaskSpec>> {
    if let Some(spec) = world.resource::<TaskCatalog>().tasks.get(id) {
        return Some(spec.clone());
    }
    world
        .resource::<ObjectCatalog>()
        .interactions
        .get(id)
        .map(|i| Arc::new(TaskSpec::implicit(i)))
}

/// Rahmen eines laufenden Tasks oder Untertasks: Position und Bindings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFrame {
    pub task_id: String,
    /// Index des aktuellen Schritts in `TaskDef::steps`.
    pub index: u16,
    /// Gewählte Alternativen verschachtelter `FirstOf` im aktuellen Schritt.
    pub alternatives: Vec<u16>,
    /// Benannte Ziele dieses Rahmens.
    pub bindings: BTreeMap<String, Binding>,
}

impl TaskFrame {
    pub fn new(task_id: impl Into<String>, bindings: BTreeMap<String, Binding>) -> Self {
        Self {
            task_id: task_id.into(),
            index: 0,
            alternatives: Vec::new(),
            bindings,
        }
    }

    /// Wert eines Verweises `"$name"` in diesem Rahmen.
    pub fn resolve(&self, reference: &str) -> Option<Binding> {
        self.bindings.get(binding_name(reference)?).copied()
    }

    /// Posten, auf die ein Waren-Binding dieses Rahmens zeigt (Issue #49).
    pub fn items(&self) -> impl Iterator<Item = ItemId> + '_ {
        self.bindings.values().filter_map(|b| match b {
            Binding::Item(item) => Some(*item),
            Binding::Place(_) | Binding::Object(_) => None,
        })
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_str(&self.task_id);
        h.write_u64(u64::from(self.index));
        h.write_u64(self.alternatives.len() as u64);
        for &a in &self.alternatives {
            h.write_u64(u64::from(a));
        }
        h.write_u64(self.bindings.len() as u64);
        for (name, value) in &self.bindings {
            h.write_str(name);
            value.hash_into(h);
        }
    }
}

/// Art einer Kompensation (Spiegel von [`CompensationDef`] ohne Verweis).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompensationKind {
    /// Test-Kompensation: wirkt nicht auf die Welt, nur ein Task-Ereignis.
    Test,
    /// Unbezahlte Ware zurück in die Auslage (Issue #49).
    ReturnGoods,
    /// Auftrag an den Handwerksbetrieb stornieren (Issue #54).
    CancelOrder,
}

impl CompensationKind {
    pub fn of(def: &CompensationDef) -> Self {
        match def {
            CompensationDef::Test(_) => CompensationKind::Test,
            CompensationDef::ReturnGoods(_) => CompensationKind::ReturnGoods,
            CompensationDef::CancelOrder(_) => CompensationKind::CancelOrder,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            CompensationKind::Test => "Test",
            CompensationKind::ReturnGoods => "ReturnGoods",
            CompensationKind::CancelOrder => "CancelOrder",
        }
    }
}

/// Von einem abgeschlossenen Schritt registrierte Kompensation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredCompensation {
    pub kind: CompensationKind,
    /// Wert des Bindings, auf das sie sich bezieht.
    pub target: Binding,
    /// Schritt (`CurrentTask::step`), der sie registriert hat.
    pub step: u16,
    /// Von einem späteren Schritt erledigt (`discharges`); läuft dann nie.
    pub discharged: bool,
}

impl RegisteredCompensation {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_str(self.kind.as_str());
        self.target.hash_into(h);
        h.write_u64(u64::from(self.step));
        h.write_u64(u64::from(self.discharged));
    }
}

/// Malus nach Abbrüchen: Task-ID → Ende des Malus. Gehört zum Zustand und
/// geht in den Hash. Abgelaufene Einträge fallen beim nächsten Abbruch
/// desselben Agenten heraus (nie in einem eigenen System, damit Lauf mit und
/// ohne Ereignissprung gleich bleiben).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPenalties(pub BTreeMap<String, SimTime>);

impl TaskPenalties {
    /// Gilt für `task` zum Zeitpunkt `now` ein Malus?
    pub fn active(&self, task: &str, now: SimTime) -> bool {
        self.0.get(task).is_some_and(|&until| now < until)
    }

    /// Malus für `task` bis `now + cooldown_ticks`
    /// (`DecisionRules::abort_cooldown_ticks`).
    pub(crate) fn penalize(&mut self, task: &str, now: SimTime, cooldown_ticks: u64) {
        self.0.retain(|_, until| *until > now);
        self.0.insert(task.to_owned(), now + cooldown_ticks);
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (task, until) in &self.0 {
            h.write_str(task);
            h.write_u64(until.ticks());
        }
    }
}

/// Ziel eines `Interact`-Schritts: ein Slot an einem Objekt oder ein
/// Gegenstand (Issue #79).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepTarget {
    /// [`ObjectId::NONE`] bei einem losen oder getragenen Gegenstand; lesen
    /// über [`Self::object`].
    pub object_id: ObjectId,
    /// Nicht im Speicherstand: Das Laden bestimmt sie aus `object_id`.
    #[serde(skip, default = "crate::save::unlinked")]
    pub object_entity: Entity,
    pub interaction_id: String,
    /// Slot des Agenten in der Interaktion ([`actor_slot`]; bei einem Akteur
    /// dessen Slot); während der Reise reserviert. Leer bei einem Gegenstand.
    pub slot: String,
    /// Gegenstand, auf den die Interaktion wirkt; im Behälter zusammen mit
    /// dem Objekt.
    pub item: Option<ItemId>,
}

impl StepTarget {
    /// Ziel `item`: lose oder getragen ohne `container`, sonst im Behälter
    /// `container` oder auf dem Weg dorthin.
    pub fn item(
        item: ItemId,
        interaction_id: impl Into<String>,
        container: Option<(ObjectId, Entity)>,
    ) -> Self {
        let (object_id, object_entity) = container.unwrap_or((ObjectId::NONE, Entity::PLACEHOLDER));
        Self {
            object_id,
            object_entity,
            interaction_id: interaction_id.into(),
            slot: String::new(),
            item: Some(item),
        }
    }

    /// Objekt des Ziels; `None` bei einem losen oder getragenen Gegenstand.
    pub fn object(&self) -> Option<ObjectId> {
        (self.object_id != ObjectId::NONE).then_some(self.object_id)
    }

    /// Ort des Ziels: der des Objekts, sonst der des Gegenstands.
    pub fn place(&self, world: &World) -> Option<PlaceId> {
        let binding = match self.object() {
            Some(object) => Binding::Object(object),
            None => Binding::Item(self.item?),
        };
        binding_place(world, binding)
    }
}

/// Welche Interaktion ein `Interact`-Schritt sucht.
#[derive(Clone, Copy, Debug)]
pub(crate) enum InteractionMatch<'a> {
    Id(&'a str),
    Tag(&'a str),
}

impl<'a> InteractionMatch<'a> {
    pub(crate) fn of(id: &'a Option<String>, tag: &'a Option<String>) -> Option<Self> {
        match (id, tag) {
            (Some(id), _) => Some(Self::Id(id)),
            (None, Some(tag)) => Some(Self::Tag(tag)),
            (None, None) => None,
        }
    }

    /// Passt `interaction`? Über einen Tag nie eine Mehrpersonen-Interaktion
    /// (Issue #48): Eine Ein-Akteur-Pflicht per Tag (`counter.serve`) findet
    /// so nie die Variante mit Kundschaft (`counter.handover`).
    pub(crate) fn matches(self, interaction: &Interaction) -> bool {
        match self {
            Self::Id(id) => interaction.id == id,
            Self::Tag(tag) => {
                interaction.actors.len() <= 1 && interaction.tags.iter().any(|t| t == tag)
            }
        }
    }
}

/// Seite eines Akteurs bei Mehrpersonen-Interaktionen (Issue #48). Sie folgt
/// aus dem Weg, auf dem der Agent kommt, nicht nur aus seinem
/// Personalstatus: Wer ansteht, ist Kundschaft, auch im eigenen Laden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActorSide {
    /// Aus einem `Queue`-Schritt: immer der erste Slot, der nicht `Staff` ist.
    Customer,
    /// Aus einem Ereignis-Kandidaten: immer der erste `Staff`-Slot.
    Staff,
    /// Sonst: Personal am Ort den ersten `Staff`-Slot (gibt es keinen, den
    /// ersten anderen), alle anderen den ersten Slot, der nicht `Staff` ist.
    Auto { is_staff: bool },
}

/// Akteur, dessen Rolle ein Agent in `interaction` an einem Objekt vom Typ
/// `def` einnimmt. Bei einem Akteur immer dieser (unverändert gegenüber der
/// Zeit vor Mehrpersonen-Interaktionen), unabhängig von `side`. Ein Akteur,
/// dessen Slot der Typ nicht hat, zählt als „nicht `Staff`“.
pub(crate) fn actor_of<'i>(
    def: &ObjectType,
    interaction: &'i Interaction,
    side: ActorSide,
) -> Option<&'i Actor> {
    let actors = &interaction.actors;
    if actors.len() <= 1 {
        return actors.first();
    }
    let staff_slot = |a: &Actor| {
        def.slot(&a.slot)
            .is_some_and(|s| s.binding == SlotBinding::Staff)
    };
    let staff = || actors.iter().find(|a| staff_slot(a));
    let other = || actors.iter().find(|a| !staff_slot(a));
    match side {
        ActorSide::Customer | ActorSide::Auto { is_staff: false } => other(),
        ActorSide::Staff => staff(),
        ActorSide::Auto { is_staff: true } => staff().or_else(other),
    }
}

/// Slot, den ein Agent in `interaction` an einem Objekt vom Typ `def`
/// einnimmt ([`actor_of`]); `None`, wenn es keinen passenden Akteur gibt oder
/// der Typ dessen Slot nicht hat.
pub(crate) fn actor_slot<'d>(
    def: &'d ObjectType,
    interaction: &Interaction,
    side: ActorSide,
) -> Option<&'d Slot> {
    actor_of(def, interaction, side).and_then(|a| def.slot(&a.slot))
}

/// Ziel am gebundenen Objekt: die passende Interaktion, die sein Typ anbietet
/// (bei einem Tag die mit der kleinsten ID), mit dem Slot der Seite `side`
/// ([`actor_slot`]). Ohne Vertragsprüfung; die folgt beim Start. Liefert auch
/// den Ort des Objekts.
pub(crate) fn target_at_object(
    world: &World,
    object: ObjectId,
    matcher: InteractionMatch,
    side: ActorSide,
) -> Option<(StepTarget, PlaceId)> {
    let &entity = world.resource::<ObjectIndex>().0.get(&object)?;
    let smart = world.get::<SmartObject>(entity)?;
    let catalog = world.resource::<ObjectCatalog>();
    let def = catalog.objects.get(&smart.type_id)?;
    let interaction = def
        .interactions
        .iter()
        .filter_map(|id| catalog.interactions.get(id))
        .filter(|i| matcher.matches(i))
        .min_by(|a, b| a.id.cmp(&b.id))?;
    let slot = actor_slot(def, interaction, side)?.id.clone();
    Some((
        StepTarget {
            object_id: object,
            object_entity: entity,
            interaction_id: interaction.id.clone(),
            slot,
            item: None,
        },
        smart.place,
    ))
}

/// Ist `slot` von `object` für `agent` frei (weder belegt noch von einem
/// anderen reserviert)? `Err(Some(t))`: nein, aber ab `t` lohnt ein neuer Blick
/// (Notiz 0022), immer nach `now`:
///
/// - belegt: der Tick nach dem Ende der laufenden Interaktion;
/// - reserviert: der Tick nach der geschätzten Ankunft. Dann läuft die
///   Interaktion, und ihr Ende steht fest; vorher ist ihre Dauer nicht gezogen.
///   Ist die Ankunft überfällig, der Tick nach dem Verfall.
///
/// `Err(None)`: Ende unbekannt (z. B. wartet dort jemand auf einen Partner).
pub(crate) fn slot_free_for(
    world: &World,
    agent: AgentId,
    object: ObjectId,
    state: &ObjectState,
    slot: &str,
) -> Result<(), Option<SimTime>> {
    let now = world.resource::<Clock>().now;
    let next_look = |times: &[SimTime]| times.iter().map(|&t| t + 1).find(|&t| t > now);
    if let Some(by) = state.occupied_slots.get(slot) {
        let occupant = world.resource::<AgentIndex>().0.get(by);
        let active = occupant.and_then(|&e| world.get::<ActiveInteraction>(e));
        return Err(active.and_then(|a| next_look(&[a.ends_at])));
    }
    let reservations = world.resource::<Reservations>();
    match reservations.holder(&SlotKey::new(object, slot).into()) {
        Some(by) if by != agent => Err(reservations
            .of(by)
            .and_then(|r| next_look(&[r.eta, r.expires_at]))),
        _ => Ok(()),
    }
}

/// Slot für `agent` unter denen, die `actor` nehmen darf: der erste freie, sonst
/// der, bei dem der neue Blick als erstes lohnt ([`slot_free_for`]), mit dieser
/// Zeit. `None`, wenn keiner frei und kein Ende bekannt ist. Ohne
/// [`Actor::or_slots`] zählt nur der eine Slot.
fn pick_slot<'d>(
    world: &World,
    agent: AgentId,
    object: ObjectId,
    state: &ObjectState,
    def: &'d ObjectType,
    actor: &Actor,
) -> Option<(&'d Slot, Option<SimTime>)> {
    let mut soonest: Option<(&Slot, SimTime)> = None;
    for slot in actor.slots().filter_map(|id| def.slot(id)) {
        match slot_free_for(world, agent, object, state, &slot.id) {
            Ok(()) => return Some((slot, None)),
            Err(Some(at)) if soonest.is_none_or(|(_, t)| at < t) => soonest = Some((slot, at)),
            Err(_) => {}
        }
    }
    soonest.map(|(slot, at)| (slot, Some(at)))
}

/// Ergebnis der Objektwahl eines `Interact`-Schritts an einem Ort.
#[derive(Clone, Debug)]
pub(crate) struct SelectedObject {
    pub target: StepTarget,
    pub place: PlaceId,
    pub route_ticks: u64,
    /// Kein passendes Objekt ist frei; bei diesem lohnt der neue Blick als
    /// erstes ([`slot_free_for`]). Nur zum Warten, nicht zum Beginnen.
    pub free_at: Option<SimTime>,
}

/// Objektwahl eines `Interact`-Schritts an einem gebundenen Ort: unter den
/// Objekten der Einheit von `at` das nächstgelegene, dessen Interaktion den
/// Vertrag erfüllt (Modus, Slot-Bindung, freier und nicht von anderen
/// reservierter Slot, Objekt-Flags, Geld- und Warenbedingungen mit der
/// Sicht `actor` auf Kasse und Tasche) und dessen Raum bei Ankunft zugänglich
/// ist. Kunden-Slots nimmt Personal nur, wenn die Kundensicht bei Ankunft sie
/// zulässt (Issue #65). Gleichstand nach `ObjectId`, dann Interaktions-ID. Bewertung und
/// Ausführung nutzen dieselbe Funktion, damit die geschätzte Wahl der echten
/// entspricht.
///
/// Fehlt allen nur der freie Slot, kommt das am frühesten freie, mit
/// [`SelectedObject::free_at`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_object(
    world: &World,
    agent: AgentId,
    from: PlaceId,
    depart: SimTime,
    at: PlaceId,
    matcher: InteractionMatch,
    routes: &crate::ai::Routes,
    is_staff: &dyn Fn(PlaceId) -> bool,
    actor: &ActorGoods<'_>,
) -> Option<SelectedObject> {
    let places = world.resource::<crate::ai::PlaceIndex>();
    let catalog = world.resource::<ObjectCatalog>();
    let goods = goods_rules(world);
    let by_place = &world.resource::<ObjectsByPlace>().0;
    // Eine gesuchte ID wird nur einmal nachgeschlagen, nicht je Objekt.
    let wanted = match matcher {
        InteractionMatch::Id(id) => Some(catalog.interactions.get(id)?),
        InteractionMatch::Tag(_) => None,
    };
    let matching = |def: &ObjectType| {
        let ids = def.interactions.iter();
        ids.filter_map(|id| match wanted {
            Some(wanted) => (*id == wanted.id).then_some(wanted),
            None => (catalog.interactions.get(id)).filter(|i| matcher.matches(i)),
        })
        .collect::<Vec<_>>()
    };
    let mut best: Option<(Option<SimTime>, u64, ObjectId, String, SelectedObject)> = None;
    for place in places.places_in_unit(at) {
        let Some(objects) = by_place.get(&place) else {
            continue;
        };
        // Ohne passende Interaktion hier keine Wegsuche (reine Abkürzung).
        let offers = |&(_, entity): &(ObjectId, Entity)| {
            world
                .get::<SmartObject>(entity)
                .and_then(|smart| catalog.objects.get(&smart.type_id))
                .is_some_and(|def| !matching(def).is_empty())
        };
        if !objects.iter().any(offers) {
            continue;
        }
        let Some(route_ticks) = routes.ticks_on_arrival(from, place, depart) else {
            continue;
        };
        let staff_here = is_staff(place);
        let ctx = InteractionContext::npc(true, staff_here);
        for &(object_id, entity) in objects {
            let (Some(smart), Some(state)) = (
                world.get::<SmartObject>(entity),
                world.get::<ObjectState>(entity),
            ) else {
                continue;
            };
            let Some(def) = catalog.objects.get(&smart.type_id) else {
                continue;
            };
            for interaction in matching(def) {
                let side = ActorSide::Auto {
                    is_staff: staff_here,
                };
                let Some(taking) = actor_of(def, interaction, side) else {
                    continue;
                };
                // Alle Slots eines Akteurs haben dieselbe Bindung.
                let Some(slot) = def.slot(&taking.slot) else {
                    continue;
                };
                // Kunden-Slots für Personal nur zur Kundenzeit (Issue #65,
                // Notiz 0030), wie in der Kandidatenwahl. Betreten wird von
                // `from` aus wie in `ticks_on_arrival`, damit Schätzung und
                // Ausführung dasselbe Ziel wählen.
                let ctx = InteractionContext {
                    customer_admitted: !staff_here
                        || slot.binding != SlotBinding::Customer
                        || crate::ai::customer_admits(
                            places,
                            routes.access,
                            place,
                            depart + route_ticks,
                            Some(from),
                        ),
                    ..ctx
                };
                let Some(object) = ObjectInWorld::of(world, entity, interaction) else {
                    continue;
                };
                let Some((slot, free_at)) = pick_slot(world, agent, object_id, state, def, taking)
                else {
                    continue;
                };
                if check_contract(
                    interaction,
                    state,
                    &slot.id,
                    slot.binding,
                    ctx,
                    actor,
                    &object.view(),
                    goods,
                    false,
                )
                .is_err()
                    || queue_ahead(world, place, interaction, slot.binding, false).is_some()
                {
                    continue;
                }
                // Freie zuerst (`None` ist kleiner als jede Zeit).
                let key = (free_at, route_ticks, object_id, &interaction.id);
                if best
                    .as_ref()
                    .is_some_and(|(f, r, o, i, _)| (*f, *r, *o, i) <= key)
                {
                    continue;
                }
                let selected = SelectedObject {
                    target: StepTarget {
                        object_id,
                        object_entity: entity,
                        interaction_id: interaction.id.clone(),
                        slot: slot.id.clone(),
                        item: None,
                    },
                    place,
                    route_ticks,
                    free_at,
                };
                best = Some((
                    free_at,
                    route_ticks,
                    object_id,
                    interaction.id.clone(),
                    selected,
                ));
            }
        }
    }
    best.map(|(.., s)| s)
}

/// Ort eines Bindings (bei einem Objekt dessen Ort; bei einem Warenposten
/// der Ort, an dem er liegt: Objekt, Träger oder Raum). Der erwartete Posten
/// der Schätzung ([`ItemId::ESTIMATED`]) hat keinen Ort.
pub(crate) fn binding_place(world: &World, binding: Binding) -> Option<PlaceId> {
    match binding {
        Binding::Place(p) => Some(p),
        Binding::Object(o) => {
            let &e = world.resource::<ObjectIndex>().0.get(&o)?;
            world.get::<SmartObject>(e).map(|obj| obj.place)
        }
        Binding::Item(item) => match world.resource::<Items>().get(item)?.location {
            ItemLocation::InObject { object } => binding_place(world, Binding::Object(object)),
            ItemLocation::Carried { agent, .. } => {
                let &e = world.resource::<AgentIndex>().0.get(&agent)?;
                world.get::<crate::ai::Location>(e).map(|l| l.place)
            }
            ItemLocation::Loose { room, .. } => Some(room),
        },
    }
}

/// Gilt die Bedingung eines `Wait`-Schritts mit diesen Bindings jetzt?
pub(crate) fn wait_condition_holds(
    world: &World,
    bindings: &BTreeMap<String, Binding>,
    until: &WaitCondition,
) -> bool {
    match until {
        WaitCondition::ObjectFlag(target, flag, value) => {
            let Some(Binding::Object(object)) =
                binding_name(target).and_then(|n| bindings.get(n).copied())
            else {
                return false;
            };
            world
                .resource::<ObjectIndex>()
                .0
                .get(&object)
                .and_then(|&e| world.get::<ObjectState>(e))
                .is_some_and(|s| s.flag(flag) == *value)
        }
    }
}

/// Vertragsprüfung ohne Start: Slot frei und nicht von anderen reserviert,
/// Objekt-Flags, Slot-Bindung, Geld- und Warenbedingungen (Sicht `actor`)
/// erfüllt, keine Warteschlange vor der Kundenseite (Vordrängeln).
pub(crate) fn target_startable(
    world: &World,
    target: &StepTarget,
    is_staff: bool,
    actor: &ActorGoods<'_>,
) -> bool {
    let catalog = world.resource::<ObjectCatalog>();
    let (Some(interaction), Some(state), Some(smart)) = (
        catalog.interactions.get(&target.interaction_id),
        world.get::<ObjectState>(target.object_entity),
        world.get::<SmartObject>(target.object_entity),
    ) else {
        return false;
    };
    let Some(slot) = catalog
        .objects
        .get(&smart.type_id)
        .and_then(|d| d.slot(&target.slot))
    else {
        return false;
    };
    let Some(object) = ObjectInWorld::of(world, target.object_entity, interaction) else {
        return false;
    };
    let ctx = InteractionContext::npc(true, is_staff);
    check_interaction_conditions(
        interaction,
        state,
        &slot.id,
        slot.binding,
        ctx,
        actor,
        &object.view(),
        goods_rules(world),
    )
    .is_ok()
        && world
            .resource::<Reservations>()
            .check(
                &SlotKey::new(target.object_id, target.slot.clone()).into(),
                actor.agent,
            )
            .is_ok()
        && queue_ahead(world, smart.place, interaction, slot.binding, false).is_none()
}

/// Nur der Vertrag eines Ziels, **ohne** Belegung, Reservierung,
/// Vordrängeln und fehlende Partner: Objekt-Flags, Slot-Bindung, Modus,
/// Geld und Waren (Sicht `actor`). Die Schätzung prüft so ein `Interact`
/// hinter einer Warteschlange (Entwurf #48, Abschnitt 3); dieselbe Prüfung
/// wie `queues::admissible_targets`.
pub(crate) fn target_admissible(
    world: &World,
    target: &StepTarget,
    is_staff: bool,
    actor: &ActorGoods<'_>,
) -> bool {
    let catalog = world.resource::<ObjectCatalog>();
    let (Some(interaction), Some(state), Some(smart)) = (
        catalog.interactions.get(&target.interaction_id),
        world.get::<ObjectState>(target.object_entity),
        world.get::<SmartObject>(target.object_entity),
    ) else {
        return false;
    };
    let Some(slot) = catalog
        .objects
        .get(&smart.type_id)
        .and_then(|d| d.slot(&target.slot))
    else {
        return false;
    };
    let Some(object) = ObjectInWorld::of(world, target.object_entity, interaction) else {
        return false;
    };
    let ctx = InteractionContext::npc(true, is_staff);
    check_contract(
        interaction,
        state,
        &slot.id,
        slot.binding,
        ctx,
        actor,
        &object.view(),
        goods_rules(world),
        false,
    )
    .is_ok()
}

/// Warenkatalog, Warenregeln und Schwellen (Tafel, Issue #52) der Welt für
/// die Vertragsprüfung.
pub(crate) fn goods_rules(world: &World) -> ContractRules<'_> {
    (
        world.resource::<GoodsCatalog>(),
        world.resource::<GoodsRules>(),
        world.resource::<EligibilityRules>(),
    )
}

/// Erwartete Dauer einer Interaktion: Mitte ihres Bereichs (Notiz 0021).
/// Schätzung und geschätzte Wartezeit in Warteschlangen rechnen damit.
pub(crate) fn expected_ticks(interaction: &Interaction) -> u64 {
    (interaction.duration.min_ticks() + interaction.duration.max_ticks()) / 2
}

#[cfg(test)]
mod tests;
