//! Ereignisse mit Priorität, die laufende Interaktionen unterbrechen können
//! (Umsetzungsplan M2, Aufgabe 2.2, Issue #48; Projektplan „Unterbrechungen“).
//!
//! Fehlt an einem bedienten Objekt ein Pflicht-Akteur auf der Personalseite
//! (Kundin steht vorne in der Schlange oder wartet im Joint), entsteht ein
//! **Ruf** ([`Call`], in [`Calls`] je Objekt und Interaktion). Er geht an
//! genau einen Empfänger: einen Rolleninhaber im Dienst, der am Ort Personal
//! ist ([`can_take_call`], Wahl nach Klasse, Weg und `AgentId`). Zugestellt
//! wird das Ereignis in die [`Inbox`] des Empfängers:
//!
//! - **untätig:** Er wird im nächsten Tick geweckt und wählt neu.
//! - **unterbrechbar** (`Interruptibility` der laufenden Interaktion bzw. des
//!   Ziels unter der Priorität): Der Task bricht mit „Unterbrochen“ ab
//!   (Kompensationen, kein Malus), die Marke [`Interrupted`] beschränkt die
//!   nächste Wahl auf den Ereignis-Task und das Weitermachen.
//! - **sonst** bleibt das Ereignis eingereiht ([`Deferral::Enqueue`]) oder
//!   wird verworfen ([`Deferral::Drop`]).
//!
//! Lebenszyklus eines Rufs: *zugestellt* (Empfänger gesetzt, Ereignis in der
//! `Inbox`), *angenommen* (der Empfänger hat den Ereignis-Task begonnen; das
//! Ereignis fällt aus der `Inbox`), *zurückgezogen* (Quelle weg oder Dienst
//! bereit: Eintrag weg), *abgelehnt* (Ereignis-Task ungültig oder nicht
//! begonnen, oder ein angenommener Ruf endet ohne Dienst: Empfänger nach
//! `declined`, Eintrag ruht ohne Empfänger). Abgelehnte werden erst wieder
//! gerufen, wenn sich Schlange oder Joint am Objekt ändern. Zustellen,
//! Umleiten und Zurückziehen geschieht nur in `queues::settle_queues`.

use crate::ai::{
    DecisionLog, DecisionTrigger, Location, PlaceIndex, agent_access, agent_is_staff_at,
};
use crate::components::PlayerControlled;
use crate::day_plan::{BlockHardness, BlockKind, DayPlans, Role};
use crate::determinism::StateHasher;
use crate::execution::{
    AbortReason, CurrentTask, TaskEventKind, TaskPhase, abort_task, emit, schedule_wake,
};
use crate::joint::{JointKey, Joints};
use crate::objects::{ActiveInteraction, ObjectCatalog, ObjectIndex, ObjectState, SmartObject};
use crate::queues::Queues;
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::AgentIndex;
use crate::tasks::{ActorSide, Binding, actor_slot};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{Interruptibility, SlotBinding};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Art eines Ereignisses. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventKind {
    /// Vor einer Theke wartet Kundschaft, und ein Pflicht-Akteur (Personal)
    /// fehlt.
    CustomerWaiting,
    /// Der Laden schließt (Issue #51, Randfall-Regel 1). Wird nicht
    /// zugestellt: Der Ladenschluss bricht die Kundschaft direkt mit
    /// `AbortReason::ShopClosing` ab; die Art steht nur in `InterruptedBy`
    /// für Monitor, Report und Tagesablauf.
    ShopClosing,
    /// Dringender Mangel (Issue #54): angelegt für die Unterbrechungen aus
    /// 2.2, aber ohne Empfänger, solange Eigentümer keine Agenten sind. Die
    /// Zustellung kommt mit 5.5 (Spieler als Vermieter); bis dahin steht die
    /// Dringlichkeit nur in der Zeitleiste der Instandhaltung
    /// (`MaintenanceEventKind::Reported { urgent }`).
    UrgentDefect,
}

/// Was mit einem Ereignis geschieht, das nicht unterbricht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deferral {
    /// Bleibt in der [`Inbox`]; die nächste Wahl nach dem laufenden Task
    /// sieht es.
    Enqueue,
    /// Wird verworfen.
    Drop,
}

impl EventKind {
    pub const fn deferral(self) -> Deferral {
        match self {
            EventKind::CustomerWaiting => Deferral::Enqueue,
            EventKind::ShopClosing => Deferral::Drop,
            EventKind::UrgentDefect => Deferral::Drop,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            EventKind::CustomerWaiting => "Kunde wartet",
            EventKind::ShopClosing => "Laden schließt",
            EventKind::UrgentDefect => "Dringender Mangel",
        }
    }

    const fn hash_tag(self) -> u64 {
        match self {
            EventKind::CustomerWaiting => 0,
            EventKind::ShopClosing => 1,
            EventKind::UrgentDefect => 2,
        }
    }
}

/// Priorität von „Kunde wartet“ (Projektplan, Durchspiel „Einkaufen mit
/// Kasse“): über dem Backen (40) und der Thekenarbeit (60).
pub const CUSTOMER_WAITING_PRIORITY: u8 = 80;

/// Priorität von „Laden schließt“ (Issue #51): über allem, was Kundschaft im
/// Laden tut. Der Abbruch hängt nicht an der Unterbrechbarkeit; die Zahl
/// steht nur in `InterruptedBy`.
pub const SHOP_CLOSING_PRIORITY: u8 = 100;

/// Priorität von „Dringender Mangel“ (Issue #54, Entwurf 1.11): über „Kunde
/// wartet“ (80), unter „Laden schließt“ (100). Bis 5.5 ohne Empfänger.
pub const URGENT_DEFECT_PRIORITY: u8 = 85;

/// Bonus des Ereignis-Kandidaten je Prioritätspunkt. Mit 80 sind das 160
/// Punkte: mehr als das Doppelte jedes Pflicht-Terms, nach einer
/// Unterbrechung steht also nur der Ereignis-Task im Auswahlpool (Entwurf
/// #48, Abschnitt 4.3).
pub const EVENT_POINTS_PER_PRIORITY: f32 = 2.0;

/// Schlüssel eines Rufs: das bediente Objekt mit dem fehlenden Pflicht-Slot
/// und die Interaktion.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallKey {
    pub object: ObjectId,
    pub interaction: String,
}

impl CallKey {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.object.raw()));
        h.write_str(&self.interaction);
    }

    fn joint(&self) -> JointKey {
        JointKey {
            object: self.object,
            interaction: self.interaction.clone(),
        }
    }
}

/// Ein zugestelltes Ereignis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimEvent {
    pub kind: EventKind,
    pub priority: u8,
    pub raised_at: SimTime,
    /// Quelle: das bediente Objekt mit dem fehlenden Pflicht-Slot.
    pub object: ObjectId,
    pub interaction: String,
    /// Fehlender Slot (Personalseite).
    pub slot: String,
}

impl SimEvent {
    pub fn key(&self) -> CallKey {
        CallKey {
            object: self.object,
            interaction: self.interaction.clone(),
        }
    }

    fn order(&self) -> (Reverse<u8>, SimTime, ObjectId, &str) {
        (
            Reverse(self.priority),
            self.raised_at,
            self.object,
            self.interaction.as_str(),
        )
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.kind.hash_tag());
        h.write_u64(u64::from(self.priority));
        h.write_u64(self.raised_at.ticks());
        h.write_u64(u64::from(self.object.raw()));
        h.write_str(&self.interaction);
        h.write_str(&self.slot);
    }
}

/// Eingereihte und zugestellte Ereignisse eines Agenten, sortiert nach
/// Priorität (absteigend), Zeitpunkt, Objekt und Interaktion; höchstens eins
/// je Ruf. Zustand, im Hash; ohne Ereignisse fehlt die Komponente.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox(pub Vec<SimEvent>);

impl Inbox {
    pub fn contains(&self, key: &CallKey) -> bool {
        self.0
            .iter()
            .any(|e| e.object == key.object && e.interaction == key.interaction)
    }

    fn insert(&mut self, event: SimEvent) {
        let key = event.key();
        self.remove(&key);
        self.0.push(event);
        self.0.sort_by(|a, b| a.order().cmp(&b.order()));
    }

    fn remove(&mut self, key: &CallKey) -> bool {
        let before = self.0.len();
        self.0
            .retain(|e| !(e.object == key.object && e.interaction == key.interaction));
        self.0.len() != before
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for e in &self.0 {
            e.hash_into(h);
        }
    }
}

/// Marke nach einer Unterbrechung: Die nächste Wahl kennt nur den
/// Ereignis-Task `event` und das Weitermachen (`resume_task` mit den
/// Bindings seines Starts). Zustand, im Hash; die nächste Wahl verbraucht
/// sie. Das Ereignis selbst liegt in der [`Inbox`].
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interrupted {
    pub event: CallKey,
    pub resume_task: String,
    pub resume_bindings: BTreeMap<String, Binding>,
}

impl Interrupted {
    pub fn hash_into(&self, h: &mut StateHasher) {
        self.event.hash_into(h);
        h.write_str(&self.resume_task);
        h.write_u64(self.resume_bindings.len() as u64);
        for (name, binding) in &self.resume_bindings {
            h.write_str(name);
            binding.hash_into(h);
        }
    }
}

/// Ein Ruf an einem bedienten Objekt. Er besteht, solange er einen Empfänger
/// hat oder `declined` nicht leer ist (ruhender Eintrag).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub kind: EventKind,
    /// Ort des Objekts.
    pub place: PlaceId,
    /// Fehlender Staff-Slot.
    pub slot: String,
    /// Quelle: Warteschlange oder `None` (Wartende im Joint).
    pub queue: Option<ObjectId>,
    /// Aktueller Empfänger; `None` bei einem ruhenden Eintrag.
    pub recipient: Option<AgentId>,
    pub raised_at: SimTime,
    pub priority: u8,
    /// Empfänger, die den Ruf nicht angenommen haben. Sie werden nicht
    /// erneut gerufen, bis sich Schlange oder Joint am Objekt ändern.
    pub declined: BTreeSet<AgentId>,
}

impl Call {
    fn event(&self, key: &CallKey) -> SimEvent {
        SimEvent {
            kind: self.kind,
            priority: self.priority,
            raised_at: self.raised_at,
            object: key.object,
            interaction: key.interaction.clone(),
            slot: self.slot.clone(),
        }
    }
}

/// Alle Rufe. Zustand, im Hash (`by_place` ist abgeleitet und geht nicht
/// ein).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Calls {
    by_key: BTreeMap<CallKey, Call>,
    by_place: BTreeMap<PlaceId, BTreeSet<CallKey>>,
}

impl Calls {
    /// Für den Speicherstand (Notiz 0051), ohne den Index.
    pub(crate) fn saved(&self) -> BTreeMap<CallKey, Call> {
        let Self {
            by_key,
            by_place: _,
        } = self;
        by_key.clone()
    }

    /// Umkehrung von [`Self::saved`].
    pub(crate) fn restored(by_key: BTreeMap<CallKey, Call>) -> Self {
        let mut calls = Self::default();
        for (key, call) in by_key {
            calls.insert(key, call);
        }
        calls
    }

    pub fn get(&self, key: &CallKey) -> Option<&Call> {
        self.by_key.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&CallKey, &Call)> {
        self.by_key.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    /// Gibt es an `place` einen Ruf?
    pub fn has_place(&self, place: PlaceId) -> bool {
        self.by_place.contains_key(&place)
    }

    /// Rufe an `place`, nach Schlüssel.
    pub fn at_place(&self, place: PlaceId) -> Vec<CallKey> {
        self.by_place
            .get(&place)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Trägt einen Ruf ein oder ersetzt ihn (der Ort eines Schlüssels ändert
    /// sich nie: Er ist der Ort des Objekts).
    pub(crate) fn insert(&mut self, key: CallKey, call: Call) {
        self.by_place
            .entry(call.place)
            .or_default()
            .insert(key.clone());
        self.by_key.insert(key, call);
    }

    pub(crate) fn remove(&mut self, key: &CallKey) -> Option<Call> {
        let call = self.by_key.remove(key)?;
        if let Some(set) = self.by_place.get_mut(&call.place) {
            set.remove(key);
            if set.is_empty() {
                self.by_place.remove(&call.place);
            }
        }
        Some(call)
    }

    fn get_mut(&mut self, key: &CallKey) -> Option<&mut Call> {
        self.by_key.get_mut(key)
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_key.len() as u64);
        for (key, call) in &self.by_key {
            key.hash_into(h);
            h.write_u64(call.kind.hash_tag());
            h.write_u64(u64::from(call.place.raw()));
            h.write_str(&call.slot);
            match call.queue {
                Some(q) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(q.raw()));
                }
                None => h.write_u64(0),
            }
            match call.recipient {
                Some(r) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(r.raw()));
                }
                None => h.write_u64(0),
            }
            h.write_u64(call.raised_at.ticks());
            h.write_u64(u64::from(call.priority));
            h.write_u64(call.declined.len() as u64);
            for a in &call.declined {
                h.write_u64(u64::from(a.raw()));
            }
        }
    }
}

/// Unterbricht ein Ereignis mit Priorität `priority` bei dieser
/// Unterbrechbarkeit? `Never` nie, `Always` immer, `Priority(n)` bei
/// `priority > n`.
pub fn interrupts(i: Interruptibility, priority: u8) -> bool {
    match i {
        Interruptibility::Never => false,
        Interruptibility::Always => true,
        Interruptibility::Priority(n) => priority > n,
    }
}

/// Unterbrechbarkeit eines Agenten jetzt, je Phase seines Tasks: bei einer
/// laufenden Interaktion deren Wert; auf dem Weg zu einem `Interact`-Ziel und
/// beim Warten auf Mitakteure der Wert der Ziel-Interaktion (der Weg zum Ofen
/// zählt wie das Backen); bei `GoTo`, `Queue`, `Wait` und ohne Task
/// `Always`, denn es läuft keine Interaktion.
pub(crate) fn current_interruptibility(world: &World, entity: Entity) -> Interruptibility {
    let Some(task) = world.get::<CurrentTask>(entity) else {
        return Interruptibility::Always;
    };
    let catalog = world.resource::<ObjectCatalog>();
    let of = |id: &str| {
        catalog
            .interactions
            .get(id)
            .map_or(Interruptibility::Always, |i| i.interruptible)
    };
    match task.phase {
        TaskPhase::Interacting { .. } => world
            .get::<ActiveInteraction>(entity)
            .map(|a| a.interaction_id.as_str())
            .or(task.interaction_id())
            .map_or(Interruptibility::Always, of),
        TaskPhase::Travelling { .. } | TaskPhase::AwaitingPartners { .. } => {
            task.interaction_id().map_or(Interruptibility::Always, of)
        }
        TaskPhase::Waiting { .. } | TaskPhase::Queued { .. } => Interruptibility::Always,
    }
}

/// Staff-Slot von `interaction` am Objekt `object`, wenn sie mehrere Akteure
/// hat (nur dann kann Personal fehlen).
pub(crate) fn staff_slot(world: &World, object: ObjectId, interaction: &str) -> Option<String> {
    let catalog = world.resource::<ObjectCatalog>();
    let interaction = catalog.interactions.get(interaction)?;
    if interaction.actors.len() <= 1 {
        return None;
    }
    let &entity = world.resource::<ObjectIndex>().0.get(&object)?;
    let def = catalog
        .objects
        .get(&world.get::<SmartObject>(entity)?.type_id)?;
    actor_slot(def, interaction, ActorSide::Staff)
        .filter(|s| s.binding == SlotBinding::Staff)
        .map(|s| s.id.clone())
}

/// Was für alle Anwärter eines Rufs gleich ist.
struct CallSite<'a> {
    key: &'a CallKey,
    call: &'a Call,
    now: SimTime,
    /// Orte der Einheit des Objekts (Anwesenheit).
    unit: Vec<PlaceId>,
    object_entity: Entity,
    /// Höchstdauer der Interaktion.
    max_ticks: u64,
}

impl<'a> CallSite<'a> {
    fn new(world: &World, key: &'a CallKey, call: &'a Call) -> Option<Self> {
        let max_ticks = world
            .resource::<ObjectCatalog>()
            .interactions
            .get(&key.interaction)?
            .duration
            .max_ticks();
        Some(Self {
            key,
            call,
            now: world.resource::<Clock>().now,
            unit: world.resource::<PlaceIndex>().places_in_unit(call.place),
            object_entity: *world.resource::<ObjectIndex>().0.get(&key.object)?,
            max_ticks,
        })
    }

    /// Klasse und Weg eines Anwärters (Entwurf #48, Abschnitt 5); `None`,
    /// wenn er den Ruf nicht annehmen kann. Billige Prüfungen zuerst, die
    /// Wegsuche zuletzt.
    fn check(&self, world: &World, agent: AgentId, entity: Entity) -> Option<(u8, u64)> {
        if world.get::<Role>(entity).is_none() || world.get::<PlayerControlled>(entity).is_some() {
            return None;
        }
        // Anwesend: in der Einheit des Objekts.
        let here = world.get::<Location>(entity)?.place;
        if !self.unit.contains(&here) {
            return None;
        }
        if !agent_is_staff_at(world, entity, self.call.place) {
            return None;
        }
        // Im Dienst: harter Arbeitsblock jetzt.
        let block = world.get::<DayPlans>(entity)?.block_at(self.now)?;
        if block.kind != BlockKind::Work || block.hardness != BlockHardness::Hard {
            return None;
        }
        let block_end = SimTime(self.now.day() * SimTime::TICKS_PER_DAY)
            + u64::from(block.end_minute) * SimTime::TICKS_PER_MINUTE;
        // Nicht selbst Kundschaft hier: weder in einer Schlange dieses Orts
        // noch auf der Kundenseite eines Joints an diesem Objekt.
        if world.resource::<Queues>().place_of(agent) == Some(self.call.place) {
            return None;
        }
        // Nicht schon am Staff-Slot (im Joint) und nicht auf dem Weg dorthin.
        if world
            .resource::<Joints>()
            .of_agent(agent)
            .is_some_and(|(k, _)| k.object == self.key.object)
        {
            return None;
        }
        let task = world.get::<CurrentTask>(entity);
        if task.is_some_and(|t| {
            t.is_travelling()
                && t.target
                    .as_ref()
                    .is_some_and(|g| g.object_id == self.key.object && g.slot == self.call.slot)
        }) {
            return None;
        }
        if self.call.declined.contains(&agent) {
            return None;
        }
        // Staff-Slot frei und nicht von anderen reserviert, oder von ihm
        // selbst belegt (Klasse 0).
        let occupant = world
            .get::<ObjectState>(self.object_entity)?
            .occupied_slots
            .get(&self.call.slot)
            .copied();
        if occupant.is_some_and(|o| o != agent) {
            return None;
        }
        if world
            .resource::<Reservations>()
            .check(
                &SlotKey::new(self.key.object, self.call.slot.clone()).into(),
                agent,
            )
            .is_err()
        {
            return None;
        }
        let route = world.resource::<PlaceIndex>().route_ticks(
            here,
            self.call.place,
            &agent_access(world, entity),
        )?;
        // Der Dienst dauert noch Weg plus Höchstdauer, sonst schnitte der
        // Feierabend die Übergabe ab.
        if block_end < self.now + route + self.max_ticks {
            return None;
        }
        let class = if occupant == Some(agent) {
            0
        } else if task.is_none() {
            1
        } else if interrupts(current_interruptibility(world, entity), self.call.priority) {
            2
        } else {
            3
        };
        Some((class, route))
    }
}

/// Kann `agent` den Ruf `key` (Eintrag `call`) annehmen? Klasse
/// (0 = belegt den gerufenen Slot selbst, 1 = untätig, 2 = jetzt
/// unterbrechbar, 3 = beschäftigt) und Weg. Empfängerwahl und Gültigkeit des
/// Ereignis-Kandidaten prüfen dasselbe.
pub(crate) fn can_take_call(
    world: &World,
    agent: AgentId,
    entity: Entity,
    key: &CallKey,
    call: &Call,
) -> Option<(u8, u64)> {
    CallSite::new(world, key, call)?.check(world, agent, entity)
}

/// Empfänger eines Rufs: unter allen Anwärtern das kleinste
/// `(Klasse, Weg, AgentId)`; genau einer.
fn choose_recipient(world: &World, key: &CallKey, call: &Call) -> Option<(AgentId, Entity, u8)> {
    let site = CallSite::new(world, key, call)?;
    let mut best: Option<(u8, u64, AgentId, Entity)> = None;
    for (&id, &entity) in &world.resource::<AgentIndex>().0 {
        if let Some((class, route)) = site.check(world, id, entity)
            && best.is_none_or(|b| (class, route, id) < (b.0, b.1, b.2))
        {
            best = Some((class, route, id, entity));
        }
    }
    best.map(|(class, _, id, entity)| (id, entity, class))
}

fn entity_of(world: &World, id: AgentId) -> Option<Entity> {
    world.resource::<AgentIndex>().0.get(&id).copied()
}

/// Nimmt das Ereignis `key` aus der `Inbox` von `entity`; eine leere `Inbox`
/// fällt weg.
fn remove_from_inbox(world: &mut World, entity: Entity, key: &CallKey) {
    let empty = match world.get_mut::<Inbox>(entity) {
        Some(mut inbox) => {
            inbox.remove(key);
            inbox.0.is_empty()
        }
        None => return,
    };
    if empty {
        world.entity_mut(entity).remove::<Inbox>();
    }
}

fn inbox_contains(world: &World, entity: Entity, key: &CallKey) -> bool {
    world
        .get::<Inbox>(entity)
        .is_some_and(|inbox| inbox.contains(key))
}

/// Stellt `event` zu (Entwurf #48, Abschnitt 4.1): immer in die `Inbox`;
/// Untätige werden im nächsten Tick geweckt, Unterbrechbare brechen ab
/// (Marke [`Interrupted`]), sonst bleibt es eingereiht oder fällt weg.
fn deliver(world: &mut World, id: AgentId, entity: Entity, event: SimEvent) {
    let now = world.resource::<Clock>().now;
    let key = event.key();
    let (kind, priority) = (event.kind, event.priority);
    match world.get_mut::<Inbox>(entity) {
        Some(mut inbox) => inbox.insert(event),
        None => {
            let mut inbox = Inbox::default();
            inbox.insert(event);
            world.entity_mut(entity).insert(inbox);
        }
    }
    let Some(task) = world.get::<CurrentTask>(entity).cloned() else {
        // Untätige schlafen sonst 10 bis 60 Minuten.
        if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
            log.next_trigger = DecisionTrigger::EventReceived;
        }
        schedule_wake(world, id, entity, now + 1);
        return;
    };
    if interrupts(current_interruptibility(world, entity), priority) {
        emit(
            world,
            id,
            &task,
            TaskEventKind::InterruptedBy { kind, priority },
        );
        let resume_bindings = start_bindings(world, &task);
        let resume_task = task.task_id.clone();
        // Kompensationen, anteilige Effekte, kein Malus; weckt bei now + 1.
        abort_task(world, id, entity, &task, AbortReason::Interrupted);
        world.entity_mut(entity).insert(Interrupted {
            event: key,
            resume_task,
            resume_bindings,
        });
        if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
            log.next_trigger = DecisionTrigger::Interrupted;
        }
        return;
    }
    match kind.deferral() {
        Deferral::Enqueue => {}
        Deferral::Drop => {
            remove_from_inbox(world, entity, &key);
            world.resource_mut::<Calls>().remove(&key);
        }
    }
}

/// Bindings, mit denen der Task `task` begonnen hat (Marke [`Interrupted`]):
/// die Werte des obersten Rahmens zu den Schlüsseln aus `bind_at_start`,
/// beim impliziten Ein-Schritt-Task das Objekt. Was erst ein Schritt per
/// `bind` setzt (Objekt hinter der Schlange, Warenposten), gehört nicht dazu,
/// denn die Kandidaten der Aktionswahl tragen nur die Start-Bindings; ein
/// `Binding::Item` steht nie in der Marke (Issue #49, Entwurf 4.1), auch
/// keines aus `CarriedGoods`: Der Vergleich lässt Posten aus.
pub(crate) fn start_bindings(world: &World, task: &CurrentTask) -> BTreeMap<String, Binding> {
    let Some(frame) = task.frames.first() else {
        return BTreeMap::new();
    };
    let catalog = world.resource::<crate::tasks::TaskCatalog>();
    let keep = |name: &str| match catalog.tasks.get(&frame.task_id) {
        Some(spec) => spec.def.bind_at_start.contains_key(name),
        None => name == crate::tasks::OBJECT_BINDING,
    };
    frame
        .bindings
        .iter()
        .filter(|(name, b)| keep(name) && !matches!(b, Binding::Item(_)))
        .map(|(name, b)| (name.clone(), *b))
        .collect()
}

/// Ruf für `key` sicherstellen (aus `queues::settle_queues`): Ohne offenen
/// Ruf einen Empfänger wählen (ohne die Abgelehnten) und zustellen; findet
/// sich keiner, bleibt ein ruhender Eintrag stehen, sonst entsteht keiner.
/// Hat der Empfänger das Ereignis nur eingereiht (beschäftigt, nicht
/// unterbrechbar) und erlaubt sein Schritt jetzt die Unterbrechung, wird er
/// unterbrochen; sonst wird umgeleitet, wenn es jetzt einen anderen der
/// Klassen 0 bis 2 gibt.
pub(crate) fn ensure_call(
    world: &mut World,
    key: CallKey,
    place: PlaceId,
    slot: String,
    queue: Option<ObjectId>,
) {
    let now = world.resource::<Clock>().now;
    let existing = world.resource::<Calls>().get(&key).cloned();
    if let Some(call) = &existing
        && let Some(recipient) = call.recipient
    {
        let Some(r_entity) = entity_of(world, recipient) else {
            return;
        };
        if !inbox_contains(world, r_entity, &key) {
            return; // angenommen: Er ist auf dem Weg
        }
        let r_class = can_take_call(world, recipient, r_entity, &key, call).map(|(c, _)| c);
        if r_class.is_some_and(|c| c < 3) {
            // Nur eingereiht, aber inzwischen unterbrechbar (neuer Schritt,
            // `step_changing`): jetzt unterbrechen wie beim Zustellen.
            if world.get::<CurrentTask>(r_entity).is_some()
                && interrupts(current_interruptibility(world, r_entity), call.priority)
            {
                deliver(world, recipient, r_entity, call.event(&key));
            }
            return;
        }
        if let Some((next, next_entity, class)) = choose_recipient(world, &key, call)
            && next != recipient
            && class <= 2
        {
            remove_from_inbox(world, r_entity, &key);
            let event = call.event(&key);
            if let Some(c) = world.resource_mut::<Calls>().get_mut(&key) {
                c.recipient = Some(next);
            }
            deliver(world, next, next_entity, event);
        }
        return;
    }
    let mut call = existing.unwrap_or(Call {
        kind: EventKind::CustomerWaiting,
        place,
        slot: slot.clone(),
        queue,
        recipient: None,
        raised_at: now,
        priority: CUSTOMER_WAITING_PRIORITY,
        declined: BTreeSet::new(),
    });
    call.slot = slot;
    call.queue = queue;
    let Some((next, next_entity, _)) = choose_recipient(world, &key, &call) else {
        return; // ein ruhender Eintrag bleibt, sonst entsteht keiner
    };
    call.recipient = Some(next);
    call.raised_at = now;
    let event = call.event(&key);
    world.resource_mut::<Calls>().insert(key, call);
    deliver(world, next, next_entity, event);
}

/// Zieht den Ruf `key` zurück (Quelle weg oder Dienst bereit): Eintrag
/// entfernen, Ereignis aus der `Inbox` des Empfängers. Wer ihn schon
/// angenommen hat, geht weiter zum Slot, solange dort jemand ansteht; ist die
/// Schlange leer, kehrt er um (`queues::recall_unneeded_staff`, Issue #99,
/// Notiz 0052).
pub(crate) fn withdraw(world: &mut World, key: &CallKey) {
    let Some(call) = world.resource_mut::<Calls>().remove(key) else {
        return;
    };
    if let Some(entity) = call.recipient.and_then(|r| entity_of(world, r)) {
        remove_from_inbox(world, entity, key);
    }
}

/// Der Empfänger `id` hat den Ruf nicht angenommen: Ereignis aus seiner
/// `Inbox`, er kommt nach `declined`, der Eintrag ruht ohne Empfänger, der
/// Ort wird markiert (`settle_queues` ruft einen anderen oder keinen).
pub(crate) fn decline(world: &mut World, id: AgentId, entity: Entity, key: &CallKey) {
    remove_from_inbox(world, entity, key);
    let place = match world.resource_mut::<Calls>().get_mut(key) {
        Some(call) if call.recipient == Some(id) => {
            call.recipient = None;
            call.declined.insert(id);
            call.place
        }
        _ => return,
    };
    world.resource_mut::<Queues>().mark(place);
}

/// Der Empfänger `id` hat den Ereignis-Task begonnen: Das Ereignis fällt aus
/// seiner `Inbox`, der Ruf behält ihn als Empfänger.
pub(crate) fn accept(world: &mut World, entity: Entity, key: &CallKey) {
    remove_from_inbox(world, entity, key);
}

/// Taskende von `id` (`execution::drop_task`): Ein angenommener Ruf
/// (Empfänger `id`, Ereignis nicht mehr in der `Inbox`) gilt als abgelehnt,
/// wenn `id` nicht am gerufenen Slot steht; steht er dort im Joint, ist der
/// Dienst da und der Ruf fällt weg. Eingereihte Ereignisse bleiben.
pub(crate) fn release_call(world: &mut World, id: AgentId, entity: Entity) {
    if world.resource::<Calls>().is_empty() {
        return;
    }
    let mine: Vec<(CallKey, String)> = world
        .resource::<Calls>()
        .iter()
        .filter(|(_, c)| c.recipient == Some(id))
        .map(|(k, c)| (k.clone(), c.slot.clone()))
        .collect();
    for (key, slot) in mine {
        if inbox_contains(world, entity, &key) {
            continue;
        }
        let joined = world
            .resource::<Joints>()
            .get(&key.joint())
            .is_some_and(|j| j.members.get(&slot).is_some_and(|m| m.agent == id));
        if joined {
            withdraw(world, &key);
        } else {
            decline(world, id, entity, &key);
        }
    }
}

/// Mitglieder der Schlange `queue` oder der Joint am Objekt `object` haben
/// sich geändert: Abgelehnte dürfen wieder gerufen werden, ein ruhender
/// Eintrag fällt weg (der Ort wird markiert).
pub(crate) fn sources_changed(
    world: &mut World,
    queue: Option<ObjectId>,
    object: Option<ObjectId>,
) {
    if world.resource::<Calls>().is_empty() {
        return;
    }
    let affected: Vec<CallKey> = world
        .resource::<Calls>()
        .iter()
        .filter(|(k, c)| {
            !c.declined.is_empty()
                && ((queue.is_some() && c.queue == queue) || object == Some(k.object))
        })
        .map(|(k, _)| k.clone())
        .collect();
    for key in affected {
        let place = {
            let mut calls = world.resource_mut::<Calls>();
            let Some(call) = calls.get_mut(&key) else {
                continue;
            };
            call.declined.clear();
            let place = call.place;
            if call.recipient.is_none() {
                calls.remove(&key);
            }
            place
        };
        world.resource_mut::<Queues>().mark(place);
    }
}

/// Der laufende Task von `entity` geht zum nächsten Schritt über
/// (`execution::run_steps`): Seine Unterbrechbarkeit kann sich ändern. Die
/// Orte der Rufe, deren Ereignis er nur eingereiht hat, werden markiert;
/// `settle_queues` unterbricht ihn dann, wenn der neue Schritt es erlaubt
/// ([`ensure_call`]).
pub(crate) fn step_changing(world: &mut World, entity: Entity) {
    let Some(inbox) = world.get::<Inbox>(entity) else {
        return;
    };
    let calls = world.resource::<Calls>();
    let places: BTreeSet<PlaceId> = inbox
        .0
        .iter()
        .filter_map(|event| calls.get(&event.key()).map(|c| c.place))
        .collect();
    let mut queues = world.resource_mut::<Queues>();
    for place in places {
        queues.mark(place);
    }
}

/// Der Agent `id` verschwindet (`SimWorld::despawn_agent`): Rufe an ihn
/// ruhen (auch eingereihte), er fällt aus allen `declined`; Einträge ohne
/// Empfänger und Abgelehnte fallen weg. Die Orte werden markiert.
pub(crate) fn forget_agent(world: &mut World, id: AgentId) {
    if world.resource::<Calls>().is_empty() {
        return;
    }
    let keys: Vec<CallKey> = world
        .resource::<Calls>()
        .iter()
        .filter(|(_, c)| c.recipient == Some(id) || c.declined.contains(&id))
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        let place = {
            let mut calls = world.resource_mut::<Calls>();
            let Some(call) = calls.get_mut(&key) else {
                continue;
            };
            if call.recipient == Some(id) {
                call.recipient = None;
            }
            call.declined.remove(&id);
            let place = call.place;
            if call.recipient.is_none() && call.declined.is_empty() {
                calls.remove(&key);
            }
            place
        };
        world.resource_mut::<Queues>().mark(place);
    }
}

/// Testhilfe: legt für `event` einen Ruf mit Empfänger `id` (Quelle
/// `queue`) an, stellt ihn zu und schließt die Schlangen ab (Entwurf #48,
/// Abschnitt 2.4). Für Prioritäten außer [`CUSTOMER_WAITING_PRIORITY`].
#[cfg(test)]
pub(crate) fn deliver_event_for_test(
    world: &mut World,
    id: AgentId,
    event: SimEvent,
    queue: Option<ObjectId>,
) {
    let entity = entity_of(world, id).expect("Agent existiert");
    let place = world
        .resource::<ObjectIndex>()
        .0
        .get(&event.object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place)
        .expect("Objekt existiert");
    let call = Call {
        kind: event.kind,
        place,
        slot: event.slot.clone(),
        queue,
        recipient: Some(id),
        raised_at: event.raised_at,
        priority: event.priority,
        declined: BTreeSet::new(),
    };
    world.resource_mut::<Calls>().insert(event.key(), call);
    deliver(world, id, entity, event);
    crate::queues::settle_queues(world);
}

#[cfg(test)]
mod tests;
