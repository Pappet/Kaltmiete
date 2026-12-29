//! Warteschlangen vor Theken und anderen bedienten Objekten (Umsetzungsplan
//! M2, Aufgabe 2.2, Issue #48; Projektplan „Reservierung und
//! Warteschlangen“).
//!
//! Eine Warteschlange ist ein Smart Object mit dem Tag `queue`; ihre Slots
//! sind die Warteplätze (Kapazität = Zahl der Slots). Sie bedient die Objekte
//! **im selben Raum**, die die Interaktion des `Queue`-Schritts anbieten.
//! Belegt werden die Warteplätze nicht in `ObjectState::occupied_slots`; der
//! Platz ist der Index in [`QueueState::members`].
//!
//! - **Sammelstelle:** Wer einen `Queue`-Schritt am Ort der Schlange
//!   erreicht, kommt zuerst unter die Ankünfte des Ticks. [`settle_queues`]
//!   schreibt sie am Ende von `SimSet::Execute` fest, nach
//!   `(Ankunft, AgentId)` (Notiz 0009). So hängt die Reihenfolge nicht davon
//!   ab, ob ein Agent über die Aktionswahl, eine Ankunft oder das Ende einer
//!   Interaktion kommt.
//! - **Ein Haken für alle Änderungen am bedienten Ort:** [`touch`] markiert
//!   einen Ort mit nicht leerer Schlange, offenem Ruf oder auf Personal
//!   wartendem Joint; `settle_queues` weckt dann den Vordersten, wenn sein
//!   Dienst bereit ist ([`service_ready`]) oder er hier gar nicht bedient
//!   werden kann ([`admissible_objects`] leer), und ruft sonst Personal
//!   (Ruf „Kunde wartet“, [`crate::events`]): zustellen, umleiten oder
//!   zurückziehen. Es gibt kein Polling: Alle Fristen sind Weckungen, der
//!   Ereignissprung braucht keinen neuen Term.
//! - **Ungeduld** ohne Zufall ([`patience_ticks`]).
//! - **Vordrängeln:** Solange eine Schlange nicht leer ist, darf niemand
//!   außerhalb eines `Queue`-Schritts die Kundenseite einer
//!   Mehrpersonen-Interaktion ihres Raums nehmen ([`queue_ahead`]).

use crate::ai::{NeedCurves, Personality, PlaceIndex, Routes, agent_access, agent_is_staff_at};
use crate::components::Needs;
use crate::determinism::StateHasher;
use crate::events::{self, CallKey, Calls};
use crate::execution::{
    AbortReason, CurrentTask, TaskEventKind, TaskPhase, abort_task, emit, schedule_wake,
};
use crate::goods::{ActorGoods, ActorInWorld, ObjectInWorld};
use crate::joint::{JointKey, Joints, QueueRules};
use crate::objects::{
    InteractionContext, InteractionError, ObjectCatalog, ObjectIndex, ObjectState, ObjectsByPlace,
    SmartObject, check_contract,
};
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::AgentIndex;
use crate::tasks::{ActorSide, Binding, StepTarget, actor_slot, expected_ticks, goods_rules};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, AccessPurpose, Interaction, SlotBinding};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Tag eines Objekttyps, der als Warteschlange dient.
pub const QUEUE_TAG: &str = "queue";

/// Ein Mitglied einer Warteschlange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueMember {
    pub agent: AgentId,
    /// Tick der Ankunft an der Schlange.
    pub joined_at: SimTime,
    /// Ungeduldsgrenze: spätestens hier bricht der Task ab.
    pub patience_until: SimTime,
}

/// Zustand einer nicht leeren Warteschlange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueState {
    /// Ort (Raum) der Schlange und der bedienten Objekte.
    pub place: PlaceId,
    /// Interaktions-ID aus dem `Queue`-Schritt.
    pub serves: String,
    /// Index = Warteplatz; vorne steht `members[0]`.
    pub members: Vec<QueueMember>,
}

/// Ankunft an einer Schlange in diesem Tick, noch nicht eingereiht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub at: SimTime,
    pub agent: AgentId,
    pub queue: ObjectId,
    pub place: PlaceId,
    pub serves: String,
    pub patience_until: SimTime,
}

/// Ergebnis von [`Queues::leave`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub queue: ObjectId,
    /// `true`: war festgeschriebenes Mitglied (mit `QueueJoined`), sonst eine
    /// Ankunft dieses Ticks.
    pub committed: bool,
}

/// Alle Warteschlangen. Zustand, geht in den Hash: je nicht leerer Schlange
/// Ort, `serves` und die Mitglieder in Reihenfolge. `by_agent` und
/// `by_place` sind abgeleitet; Ankünfte und markierte Orte sind am Tickende
/// leer (nur ihre Längen gehen zur Sicherheit ein).
///
/// Invarianten: Ein Agent steht in höchstens einer Schlange (Mitglied oder
/// Ankunft). Leere Schlangen fallen aus `by_queue` und `by_place` heraus.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Queues {
    /// Festgeschriebene Mitglieder; nur nicht leere Schlangen.
    by_queue: BTreeMap<ObjectId, QueueState>,
    /// Abgeleitet: Schlange jedes Mitglieds und jeder Ankunft.
    by_agent: BTreeMap<AgentId, ObjectId>,
    /// Abgeleitet: Schlangen mit Mitgliedern oder Ankünften je Ort.
    by_place: BTreeMap<PlaceId, BTreeSet<ObjectId>>,
    /// Ankünfte dieses Ticks (Sammelstelle).
    arrivals: Vec<Arrival>,
    /// In diesem Tick berührte Orte, die `settle_queues` prüft.
    dirty: BTreeSet<PlaceId>,
}

impl Queues {
    /// Ankunft an einer Schlange (Sammelstelle). Der Agent darf in keiner
    /// Schlange stehen.
    pub(crate) fn arrive(&mut self, arrival: Arrival) {
        debug_assert!(
            !self.by_agent.contains_key(&arrival.agent),
            "{:?} steht schon in einer Schlange",
            arrival.agent
        );
        self.by_agent.insert(arrival.agent, arrival.queue);
        self.by_place
            .entry(arrival.place)
            .or_default()
            .insert(arrival.queue);
        self.arrivals.push(arrival);
    }

    /// Schreibt die Ankünfte fest: nach `(Ankunft, AgentId)` hinten
    /// angehängt, ihr Ort wird markiert. Liefert je Ankunft Agent, Schlange
    /// und Platz (ab 0) in dieser Reihenfolge.
    pub(crate) fn commit_arrivals(&mut self) -> Vec<(AgentId, ObjectId, u16)> {
        let mut arrivals = std::mem::take(&mut self.arrivals);
        arrivals.sort_by_key(|a| (a.at, a.agent));
        let mut out = Vec::with_capacity(arrivals.len());
        for a in arrivals {
            let state = self.by_queue.entry(a.queue).or_insert_with(|| QueueState {
                place: a.place,
                serves: a.serves.clone(),
                members: Vec::new(),
            });
            let position = state.members.len() as u16;
            state.members.push(QueueMember {
                agent: a.agent,
                joined_at: a.at,
                patience_until: a.patience_until,
            });
            self.dirty.insert(a.place);
            out.push((a.agent, a.queue, position));
        }
        out
    }

    /// Nimmt `agent` aus seiner Schlange (Mitglied oder Ankunft) und markiert
    /// ihren Ort. `None`, wenn er in keiner steht.
    pub(crate) fn leave(&mut self, agent: AgentId) -> Option<Left> {
        let queue = self.by_agent.remove(&agent)?;
        let (place, committed) = match self.arrivals.iter().position(|a| a.agent == agent) {
            Some(i) => (self.arrivals.remove(i).place, false),
            None => {
                let state = self.by_queue.get_mut(&queue)?;
                state.members.retain(|m| m.agent != agent);
                (state.place, true)
            }
        };
        self.dirty.insert(place);
        self.reindex(queue, place);
        Some(Left { queue, committed })
    }

    /// Neue Ungeduldsgrenze eines Mitglieds. Der Platz bleibt.
    pub(crate) fn set_patience(&mut self, agent: AgentId, until: SimTime) {
        let state = self
            .by_agent
            .get(&agent)
            .and_then(|queue| self.by_queue.get_mut(queue));
        let member = state.and_then(|s| s.members.iter_mut().find(|m| m.agent == agent));
        debug_assert!(member.is_some(), "{agent:?} steht nicht an");
        if let Some(member) = member {
            member.patience_until = until;
        }
    }

    /// Entfernt eine leer gewordene Schlange aus `by_queue` und `by_place`.
    fn reindex(&mut self, queue: ObjectId, place: PlaceId) {
        if self
            .by_queue
            .get(&queue)
            .is_some_and(|s| s.members.is_empty())
        {
            self.by_queue.remove(&queue);
        }
        if self.by_queue.contains_key(&queue) || self.arrivals.iter().any(|a| a.queue == queue) {
            return;
        }
        if let Some(set) = self.by_place.get_mut(&place) {
            set.remove(&queue);
            if set.is_empty() {
                self.by_place.remove(&place);
            }
        }
    }

    /// Für den Speicherstand (Notiz 0051): die Mitglieder; der Rest ist
    /// abgeleitet oder zwischen zwei Ticks leer.
    pub(crate) fn saved(&self) -> BTreeMap<ObjectId, QueueState> {
        let Self {
            by_queue,
            by_agent: _,
            by_place: _,
            arrivals,
            dirty,
        } = self;
        debug_assert!(arrivals.is_empty() && dirty.is_empty(), "mitten im Tick");
        by_queue.clone()
    }

    /// Umkehrung von [`Self::saved`]: baut die Indizes neu.
    pub(crate) fn restored(by_queue: BTreeMap<ObjectId, QueueState>) -> Self {
        let mut queues = Self::default();
        for (&queue, state) in &by_queue {
            queues
                .by_place
                .entry(state.place)
                .or_default()
                .insert(queue);
            let agents = state.members.iter().map(|m| (m.agent, queue));
            queues.by_agent.extend(agents);
        }
        queues.by_queue = by_queue;
        queues
    }

    /// Vorderstes festgeschriebenes Mitglied.
    pub fn front(&self, queue: ObjectId) -> Option<AgentId> {
        self.by_queue
            .get(&queue)
            .and_then(|s| s.members.first())
            .map(|m| m.agent)
    }

    /// Platz (ab 0) eines festgeschriebenen Mitglieds.
    pub fn position(&self, agent: AgentId) -> Option<usize> {
        let queue = self.by_agent.get(&agent)?;
        self.by_queue
            .get(queue)?
            .members
            .iter()
            .position(|m| m.agent == agent)
    }

    /// Schlange, in der `agent` steht (Mitglied oder Ankunft).
    pub fn queue_of(&self, agent: AgentId) -> Option<ObjectId> {
        self.by_agent.get(&agent).copied()
    }

    /// Länge: Mitglieder plus noch nicht festgeschriebene Ankünfte.
    pub fn len(&self, queue: ObjectId) -> usize {
        self.members(queue).len() + self.arrivals.iter().filter(|a| a.queue == queue).count()
    }

    /// Festgeschriebene Mitglieder in Reihenfolge.
    pub fn members(&self, queue: ObjectId) -> &[QueueMember] {
        self.by_queue
            .get(&queue)
            .map_or(&[], |s| s.members.as_slice())
    }

    /// Zustand einer Schlange mit Mitgliedern.
    pub fn get(&self, queue: ObjectId) -> Option<&QueueState> {
        self.by_queue.get(&queue)
    }

    /// Alle Schlangen mit Mitgliedern, nach `ObjectId`.
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, &QueueState)> {
        self.by_queue.iter().map(|(&q, s)| (q, s))
    }

    /// Interaktion, die eine Schlange gerade bedient (auch bei nur
    /// Ankünften).
    pub fn serves(&self, queue: ObjectId) -> Option<&str> {
        match self.by_queue.get(&queue) {
            Some(s) => Some(s.serves.as_str()),
            None => self
                .arrivals
                .iter()
                .find(|a| a.queue == queue)
                .map(|a| a.serves.as_str()),
        }
    }

    /// Steht an `place` eine nicht leere Schlange (Ankünfte mitgezählt)?
    pub fn nonempty_at(&self, place: PlaceId) -> bool {
        self.by_place.contains_key(&place)
    }

    /// Nicht leere Schlangen an `place`, nach `ObjectId`.
    pub fn at_place(&self, place: PlaceId) -> Vec<ObjectId> {
        self.by_place
            .get(&place)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.by_agent.is_empty()
    }

    /// Markiert `place`, wenn dort eine nicht leere Schlange steht (nur der
    /// Modelltest; in der Welt markiert [`touch`] auch Orte mit Rufen und
    /// auf Personal wartenden Joints).
    #[cfg(test)]
    pub(crate) fn touch(&mut self, place: PlaceId) {
        if self.by_place.contains_key(&place) {
            self.dirty.insert(place);
        }
    }

    /// Testhilfe: vertauscht die beiden Vordersten von `queue`.
    #[cfg(test)]
    pub(crate) fn swap_front_for_test(&mut self, queue: ObjectId) {
        self.by_queue
            .get_mut(&queue)
            .expect("Schlange besteht")
            .members
            .swap(0, 1);
    }

    /// Markiert `place` für `settle_queues` (Rufe, offene Joints).
    pub(crate) fn mark(&mut self, place: PlaceId) {
        self.dirty.insert(place);
    }

    /// Ort der Schlange, in der `agent` steht (Mitglied oder Ankunft).
    pub fn place_of(&self, agent: AgentId) -> Option<PlaceId> {
        let queue = self.by_agent.get(&agent)?;
        match self.by_queue.get(queue) {
            Some(state) if state.members.iter().any(|m| m.agent == agent) => Some(state.place),
            _ => self
                .arrivals
                .iter()
                .find(|a| a.agent == agent)
                .map(|a| a.place),
        }
    }

    /// Keine Ankünfte und keine markierten Orte: `settle_queues` hat nichts
    /// zu tun. Am Ende jedes Ticks gilt das.
    pub fn is_settled(&self) -> bool {
        self.arrivals.is_empty() && self.dirty.is_empty()
    }

    fn pop_dirty(&mut self) -> Option<PlaceId> {
        self.dirty.pop_first()
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_queue.len() as u64);
        for (queue, state) in &self.by_queue {
            h.write_u64(u64::from(queue.raw()));
            h.write_u64(u64::from(state.place.raw()));
            h.write_str(&state.serves);
            h.write_u64(state.members.len() as u64);
            for m in &state.members {
                h.write_u64(u64::from(m.agent.raw()));
                h.write_u64(m.joined_at.ticks());
                h.write_u64(m.patience_until.ticks());
            }
        }
        // Am Tickende leer; zur Sicherheit im Hash.
        h.write_u64(self.arrivals.len() as u64);
        h.write_u64(self.dirty.len() as u64);
    }
}

/// Haken für jede Änderung am bedienten Ort (Belegung, Reservierung, Joint,
/// Personal kommt an): markiert `place`, wenn dort eine Schlange steht, ein
/// Ruf besteht oder ein Joint auf Personal wartet. Sonst passiert nichts.
pub(crate) fn touch(world: &mut World, place: PlaceId) {
    if watched(world, place) {
        world.resource_mut::<Queues>().mark(place);
    }
}

/// Gibt es irgendwo etwas, das `settle_queues` prüfen müsste?
fn anything_watched(world: &World) -> bool {
    !world.resource::<Queues>().is_empty()
        || !world.resource::<Calls>().is_empty()
        || !world.resource::<Joints>().is_empty()
}

/// Schlange, Ruf oder auf Personal wartender Joint an `place`?
fn watched(world: &World, place: PlaceId) -> bool {
    world.resource::<Queues>().nonempty_at(place)
        || world.resource::<Calls>().has_place(place)
        || !joints_awaiting_staff(world, place).is_empty()
}

/// Offene Joints an Objekten von `place`, denen ein Staff-Slot fehlt, mit
/// diesem Slot (Rufe ohne Schlange, Entwurf #48, Abschnitt 2.2 Schritt 5).
fn joints_awaiting_staff(world: &World, place: PlaceId) -> Vec<(CallKey, String)> {
    let joints = world.resource::<Joints>();
    if joints.is_empty() {
        return Vec::new();
    }
    let index = &world.resource::<ObjectIndex>().0;
    joints
        .iter()
        .filter(|(_, joint)| joint.ends_at.is_none())
        .filter(|(key, _)| {
            index
                .get(&key.object)
                .and_then(|&e| world.get::<SmartObject>(e))
                .is_some_and(|o| o.place == place)
        })
        .filter_map(|(key, joint)| {
            let slot = events::staff_slot(world, key.object, &key.interaction)?;
            (!joint.members.contains_key(&slot)).then(|| {
                (
                    CallKey {
                        object: key.object,
                        interaction: key.interaction.clone(),
                    },
                    slot,
                )
            })
        })
        .collect()
}

/// [`touch`] für den Ort eines Objekts.
pub(crate) fn touch_object(world: &mut World, object: ObjectId) {
    if !anything_watched(world) {
        return;
    }
    let place = world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place);
    if let Some(place) = place {
        touch(world, place);
    }
}

/// [`touch`] für alle Orte der Einheit von `place` (Personal betritt den
/// Laden).
pub(crate) fn touch_unit(world: &mut World, place: PlaceId) {
    if !anything_watched(world) {
        return;
    }
    for p in world.resource::<PlaceIndex>().places_in_unit(place) {
        touch(world, p);
    }
}

/// Kapazität einer Schlange: Zahl der Warteplätze (Slots) ihres Typs.
pub(crate) fn capacity(world: &World, queue: ObjectId) -> usize {
    world
        .resource::<ObjectIndex>()
        .0
        .get(&queue)
        .and_then(|&e| world.get::<SmartObject>(e))
        .and_then(|o| world.resource::<ObjectCatalog>().objects.get(&o.type_id))
        .map_or(0, |def| def.slots.len())
}

/// Slot des Warteplatzes `position` (ab 0): Die Slots des Typs sind die
/// Warteplätze in ihrer Reihenfolge, der erste ist vorn.
pub(crate) fn waiting_slot(world: &World, queue: ObjectId, position: usize) -> Option<String> {
    let &entity = world.resource::<ObjectIndex>().0.get(&queue)?;
    let object = world.get::<SmartObject>(entity)?;
    let def = world
        .resource::<ObjectCatalog>()
        .objects
        .get(&object.type_id)?;
    Some(def.slots.get(position)?.id.clone())
}

/// Alle Warteplätze vergeben (Ankünfte mitgezählt)?
pub(crate) fn is_full(world: &World, queue: ObjectId) -> bool {
    world.resource::<Queues>().len(queue) >= capacity(world, queue)
}

/// Bietet ein Objekt an `place` die Interaktion `serves` an?
fn serves_at(world: &World, place: PlaceId, serves: &str) -> bool {
    let catalog = world.resource::<ObjectCatalog>();
    world
        .resource::<ObjectsByPlace>()
        .0
        .get(&place)
        .is_some_and(|objects| {
            objects.iter().any(|&(_, e)| {
                world
                    .get::<SmartObject>(e)
                    .and_then(|o| catalog.objects.get(&o.type_id))
                    .is_some_and(|def| def.interactions.iter().any(|i| i == serves))
            })
        })
}

/// Ist `object` eine Warteschlange (Tag `queue`)?
fn is_queue(world: &World, entity: Entity) -> bool {
    world
        .get::<SmartObject>(entity)
        .and_then(|o| world.resource::<ObjectCatalog>().objects.get(&o.type_id))
        .is_some_and(|def| def.tags.iter().any(|t| t == QUEUE_TAG))
}

/// Schlange eines `Queue`-Schritts mit Ort und Weg von `from` bei Abfahrt
/// `depart`. `at` ist ein Ort-Binding (die Schlangen in seiner Einheit, in
/// deren Raum ein Objekt `serves` anbietet; die mit dem kürzesten Weg, dann
/// nach `ObjectId`) oder ein Objekt-Binding (die Schlange selbst). Der Ort
/// muss erreichbar und bei Ankunft zugänglich sein
/// ([`PlaceIndex::route_ticks_on_arrival`]). Eine Schlange, die gerade eine
/// andere Interaktion bedient, scheidet aus. Bewertung und Ausführung nutzen
/// dieselbe Funktion.
pub(crate) fn select_queue(
    world: &World,
    from: PlaceId,
    depart: SimTime,
    at: Binding,
    serves: &str,
    routes: &Routes,
) -> Option<(ObjectId, PlaceId, u64)> {
    let places = routes.places;
    let queues = world.resource::<Queues>();
    let usable = |queue: ObjectId, entity: Entity, place: PlaceId| {
        is_queue(world, entity)
            && queues.serves(queue).is_none_or(|s| s == serves)
            && serves_at(world, place, serves)
    };
    match at {
        Binding::Object(queue) => {
            let &entity = world.resource::<ObjectIndex>().0.get(&queue)?;
            let place = world.get::<SmartObject>(entity)?.place;
            if !usable(queue, entity, place) {
                return None;
            }
            let route = routes.ticks_on_arrival(from, place, depart)?;
            Some((queue, place, route))
        }
        // Eine Ware ist keine Schlange und kein Ort (in #49, Validator).
        Binding::Item(_) => None,
        Binding::Place(at) => {
            let by_place = &world.resource::<ObjectsByPlace>().0;
            let mut best: Option<(u64, ObjectId, PlaceId)> = None;
            for place in places.places_in_unit(at) {
                let Some(objects) = by_place.get(&place) else {
                    continue;
                };
                let candidates: Vec<ObjectId> = objects
                    .iter()
                    .filter(|&&(q, e)| usable(q, e, place))
                    .map(|&(q, _)| q)
                    .collect();
                if candidates.is_empty() {
                    continue;
                }
                let Some(route) = routes.ticks_on_arrival(from, place, depart) else {
                    continue;
                };
                for queue in candidates {
                    if best.is_none_or(|b| (route, queue) < (b.0, b.1)) {
                        best = Some((route, queue, place));
                    }
                }
            }
            best.map(|(route, queue, place)| (queue, place, route))
        }
    }
}

/// Geschätzte Wartezeit hinter `ahead` Wartenden: `ahead` mal mittlere
/// Bediendauer von `serves` ([`expected_ticks`]). Bewertung und Ereignis
/// `QueueJoined` rechnen damit.
pub(crate) fn wait_ticks(world: &World, serves: &str, ahead: usize) -> u64 {
    let per_member = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(serves)
        .map_or(0, expected_ticks);
    ahead as u64 * per_member
}

/// Geschätzte Wartezeit an der Schlange `queue` für eine, die jetzt
/// hinzukommt: ihre Länge (Ankünfte mitgezählt) mal mittlere Bediendauer.
/// Die Schätzung rechnet damit, `QueueJoined` mit demselben [`wait_ticks`].
pub(crate) fn expected_wait_ticks(world: &World, queue: ObjectId, serves: &str) -> u64 {
    wait_ticks(world, serves, world.resource::<Queues>().len(queue))
}

/// Ungeduldsgrenze in Ticks (Entwurf #48, Abschnitt 2.3), ohne Zufall:
///
/// ```text
/// u        = größte Dringlichkeit unter den beworbenen Bedürfnissen
/// factor   = (1 + pc·Gewissenhaftigkeit − pa·Aktivität) · (1 + pu·u)
/// patience = clamp(base · factor, min, max)   (Minuten aus balance.ron)
/// ```
///
/// pc, pa und pu sind `patience_conscientiousness`, `patience_activity` und
/// `patience_urgency`. Wer Hunger hat, wartet länger, wer gewissenhaft ist
/// auch; wer aktiv ist, wartet kürzer. `needs` gilt zum Zeitpunkt des
/// Einreihens bzw. der Bewertung; der Pflichtdruck (`duty`) ist kein Bedürfnis.
pub(crate) fn patience_ticks(
    personality: &Personality,
    needs: &Needs,
    advertises: &BTreeMap<String, i32>,
    curves: &NeedCurves,
    rules: &QueueRules,
) -> u64 {
    let urgency = advertises
        .keys()
        .filter_map(|need| {
            let curve = curves.0.get(need)?;
            let value = *needs.values.get(need)?;
            Some(curve.urgency_at(value))
        })
        .fold(0.0_f32, f32::max);
    let b = &rules.0;
    let factor = (1.0 + b.patience_conscientiousness * personality.conscientiousness
        - b.patience_activity * personality.activity)
        * (1.0 + b.patience_urgency * urgency);
    let minutes = (b.patience_base_minutes as f32 * factor)
        .clamp(b.patience_min_minutes as f32, b.patience_max_minutes as f32);
    (minutes * SimTime::TICKS_PER_MINUTE as f32) as u64
}

/// Bediente Objekte an `place`, deren Vertrag für einen Agenten an der
/// Kundenseite gilt, **ohne** Belegung, Reservierung, Vordrängeln und
/// fehlende Partner (Modus, Flags, Slot-Bindung, Geld und Waren mit der
/// Sicht `actor`), nach `ObjectId`. Den Raumzugang prüft der Aufrufer.
/// Bewertung und Ausführung nutzen dieselbe Prüfung.
pub(crate) fn admissible_targets(
    world: &World,
    place: PlaceId,
    serves: &str,
    is_staff: bool,
    actor: &ActorGoods<'_>,
) -> Vec<StepTarget> {
    let catalog = world.resource::<ObjectCatalog>();
    let goods = goods_rules(world);
    let Some(interaction) = catalog.interactions.get(serves) else {
        return Vec::new();
    };
    let Some(objects) = world.resource::<ObjectsByPlace>().0.get(&place) else {
        return Vec::new();
    };
    let ctx = InteractionContext {
        mode: crate::player::auto_mode_of(world, actor.agent),
        ..InteractionContext::npc(true, is_staff)
    };
    objects
        .iter()
        .filter_map(|&(object_id, entity)| {
            let smart = world.get::<SmartObject>(entity)?;
            let state = world.get::<ObjectState>(entity)?;
            let def = catalog.objects.get(&smart.type_id)?;
            if !def.interactions.iter().any(|i| i == serves) {
                return None;
            }
            let slot = actor_slot(def, interaction, ActorSide::Customer)?;
            let object = ObjectInWorld::of(world, entity, interaction)?;
            check_contract(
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
            .ok()?;
            Some(StepTarget {
                object_id,
                object_entity: entity,
                interaction_id: interaction.id.clone(),
                slot: slot.id.clone(),
                item: None,
            })
        })
        .collect()
}

/// Ort, bediente Interaktion und Entity des Agenten zu einer Schlange.
fn queue_context(
    world: &World,
    queue: ObjectId,
    agent: AgentId,
) -> Option<(PlaceId, String, Entity)> {
    let state = world.resource::<Queues>();
    let place = state.get(queue).map(|s| s.place).or_else(|| {
        world
            .resource::<ObjectIndex>()
            .0
            .get(&queue)
            .and_then(|&e| world.get::<SmartObject>(e))
            .map(|o| o.place)
    })?;
    let serves = state.serves(queue)?.to_owned();
    let &entity = world.resource::<AgentIndex>().0.get(&agent)?;
    Some((place, serves, entity))
}

/// Raumzugang in der Schlange (Notiz 0008: Zugang gilt beim Betreten). An
/// Orten eines Betriebs **ohne Uhr** (Issue #51, F1, K6): Wer schon ansteht,
/// wird auch nach dem Ladenschluss bedient, solange Personal im Dienst ist;
/// Sperren und statische Regeln gelten weiter. An Orten ohne Betrieb (Tafel,
/// Maklerbüro) mit Uhr wie bisher.
fn queue_access(world: &World, entity: Entity, place: PlaceId) -> AccessContext {
    let now = world.resource::<Clock>().now;
    AccessContext {
        time: (!crate::business::is_business_place(world, place)).then_some(now),
        purpose: AccessPurpose::Activity,
        ..agent_access(world, entity)
    }
}

/// Zulässige Ziele für `agent` an der Schlange: [`admissible_targets`] im
/// Ort der Schlange, mit Raumzugang jetzt. Leer heißt: Der Agent kann hier
/// gar nicht bedient werden (z. B. Laden geschlossen, Theke defekt).
fn admissible_for(world: &World, queue: ObjectId, agent: AgentId) -> Vec<StepTarget> {
    let Some((place, serves, entity)) = queue_context(world, queue, agent) else {
        return Vec::new();
    };
    let access = queue_access(world, entity, place);
    if !world.resource::<PlaceIndex>().can_enter(place, &access) {
        return Vec::new();
    }
    // Warensicht aus der Welt (Issue #49); Waren-Bindings des Tasks spielen
    // für die Zulässigkeit keine Rolle.
    let Some(actor) = ActorInWorld::of(world, entity, &[]) else {
        return Vec::new();
    };
    admissible_targets(
        world,
        place,
        &serves,
        agent_is_staff_at(world, entity, place),
        &actor.view(),
    )
}

/// Warum `agent` an der Schlange kein zulässiges Objekt hat (Issue #49,
/// Entwurf 4.3): der Vertragsfehler der Kundenseite am ersten bedienten
/// Objekt (nach `ObjectId`). `None`, wenn der Ort nicht zugänglich ist, es
/// kein bedientes Objekt gibt oder es zulässig ist. Nur für den
/// Abbruchgrund; die Zulässigkeit selbst prüft [`admissible_objects`].
pub(crate) fn admission_failure(
    world: &World,
    queue: ObjectId,
    agent: AgentId,
) -> Option<InteractionError> {
    let (place, serves, _) = queue_context(world, queue, agent)?;
    customer_failure(world, place, &serves, agent, None)
}

/// Wie [`admission_failure`], ohne dass jemand ansteht: der Vertragsfehler von
/// `serves` auf der Kundenseite an `only` oder am ersten Objekt des Orts. Belegte
/// Slots und fehlende Mitakteure zählen nicht.
pub(crate) fn customer_failure(
    world: &World,
    place: PlaceId,
    serves: &str,
    agent: AgentId,
    only: Option<ObjectId>,
) -> Option<InteractionError> {
    let &entity = world.resource::<AgentIndex>().0.get(&agent)?;
    let access = queue_access(world, entity, place);
    if !world.resource::<PlaceIndex>().can_enter(place, &access) {
        return None;
    }
    let actor = ActorInWorld::of(world, entity, &[])?;
    let catalog = world.resource::<ObjectCatalog>();
    let interaction = catalog.interactions.get(serves)?;
    let is_staff = agent_is_staff_at(world, entity, place);
    let ctx = InteractionContext {
        mode: crate::player::auto_mode_of(world, agent),
        ..InteractionContext::npc(true, is_staff)
    };
    let objects = world.resource::<ObjectsByPlace>().0.get(&place)?;
    objects.iter().find_map(|&(object_id, object_entity)| {
        if only.is_some_and(|o| o != object_id) {
            return None;
        }
        let smart = world.get::<SmartObject>(object_entity)?;
        let state = world.get::<ObjectState>(object_entity)?;
        let def = catalog.objects.get(&smart.type_id)?;
        if !def.interactions.iter().any(|i| i == serves) {
            return None;
        }
        let slot = actor_slot(def, interaction, ActorSide::Customer)?;
        let object = ObjectInWorld::of(world, object_entity, interaction)?;
        Some(
            check_contract(
                interaction,
                state,
                &slot.id,
                slot.binding,
                ctx,
                &actor.view(),
                &object.view(),
                goods_rules(world),
                false,
            )
            .err(),
        )
    })?
}

/// Bediente Objekte im Ort der Schlange, an denen `agent` bedient werden
/// könnte, sobald Slot und Partner frei sind (nach `ObjectId`).
pub(crate) fn admissible_objects(world: &World, queue: ObjectId, agent: AgentId) -> Vec<ObjectId> {
    admissible_for(world, queue, agent)
        .into_iter()
        .map(|t| t.object_id)
        .collect()
}

/// Ist der Kunden-Slot des Ziels frei und nicht von anderen reserviert?
fn customer_slot_free(world: &World, target: &StepTarget, agent: AgentId) -> bool {
    world
        .get::<ObjectState>(target.object_entity)
        .is_some_and(|s| s.is_slot_free(&target.slot))
        && world
            .resource::<Reservations>()
            .check(
                &SlotKey::new(target.object_id, target.slot.clone()).into(),
                agent,
            )
            .is_ok()
}

/// Dienst bereit für `agent` an der Schlange: das erste zulässige Objekt
/// (nach `ObjectId`), dessen Kunden-Slot frei und nicht von anderen
/// reserviert ist und bei dem alle anderen Pflicht-Slots im offenen Joint
/// dieser Interaktion besetzt sind (bei einem Akteur entfällt das). Das Ziel
/// trägt den Slot der Kundenseite.
pub(crate) fn service_ready(world: &World, queue: ObjectId, agent: AgentId) -> Option<StepTarget> {
    let catalog = world.resource::<ObjectCatalog>();
    let joints = world.resource::<Joints>();
    admissible_for(world, queue, agent)
        .into_iter()
        .find(|target| {
            if !customer_slot_free(world, target, agent) {
                return false;
            }
            let Some(interaction) = catalog.interactions.get(&target.interaction_id) else {
                return false;
            };
            partners_present(joints, target, interaction)
        })
}

/// Alle anderen Akteure stehen im offenen (nicht gestarteten) Joint.
fn partners_present(joints: &Joints, target: &StepTarget, interaction: &Interaction) -> bool {
    if interaction.actors.len() <= 1 {
        return true;
    }
    let key = JointKey {
        object: target.object_id,
        interaction: target.interaction_id.clone(),
    };
    joints.get(&key).is_some_and(|joint| {
        joint.ends_at.is_none()
            && interaction
                .actors
                .iter()
                .filter(|a| a.slot != target.slot)
                .all(|a| joint.members.contains_key(&a.slot))
    })
}

/// Objekt, für das der Vorderste `front` Personal bräuchte: das erste
/// zulässige Objekt mit freiem, nicht von anderen reserviertem Kunden-Slot
/// (im Kiosk mit zwei Theken also die freie). Grundlage des Rufs „Kunde
/// wartet“.
pub(crate) fn call_target(world: &World, queue: ObjectId, front: AgentId) -> Option<ObjectId> {
    admissible_for(world, queue, front)
        .into_iter()
        .find(|t| customer_slot_free(world, t, front))
        .map(|t| t.object_id)
}

/// Vordrängeln (Entwurf #48, Abschnitt 2.2): die Schlange, die an `place`
/// vor der Kundenseite einer Mehrpersonen-Interaktion steht. Nur für
/// Interaktionen mit mehr als einem Akteur, nicht für den Staff-Slot und nie
/// für Agenten, die aus einer Schlange kommen (`from_queue`).
pub(crate) fn queue_ahead(
    world: &World,
    place: PlaceId,
    interaction: &Interaction,
    slot_binding: SlotBinding,
    from_queue: bool,
) -> Option<ObjectId> {
    if interaction.actors.len() <= 1 || slot_binding == SlotBinding::Staff || from_queue {
        return None;
    }
    let queues = world.resource::<Queues>();
    queues
        .at_place(place)
        .into_iter()
        .find(|&q| queues.serves(q) == Some(interaction.id.as_str()))
}

/// Sammelstelle am Ende von `SimSet::Execute` (Entwurf #48, Abschnitt 2.2),
/// sequentiell:
///
/// 1. Ohne Ankünfte und markierte Orte sofort zurück (der Normalfall).
/// 2. Ankünfte nach `(Ankunft, AgentId)` festschreiben, je Ankunft
///    `QueueJoined` mit Platz und geschätzter Wartezeit.
/// 3. Markierte Orte der Reihe nach (kleinste `PlaceId` zuerst) abarbeiten
///    ([`settle_place`]), bis keiner mehr markiert ist. Zustellungen können
///    Orte neu markieren (frei gewordene Slots); jede Unterbrechung und jede
///    Umkehr macht einen Agenten untätig, der danach nur noch eingereiht
///    wird, also endet die Schleife.
pub fn settle_queues(world: &mut World) {
    if world.resource::<Queues>().is_settled() {
        return;
    }
    crate::trace_span!("settle_queues");
    let now = world.resource::<Clock>().now;
    let committed = world.resource_mut::<Queues>().commit_arrivals();
    let mut changed = BTreeSet::new();
    for (agent, queue, position) in committed {
        changed.insert(queue);
        let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
            continue;
        };
        let Some(task) = world.get::<CurrentTask>(entity).cloned() else {
            continue;
        };
        let serves = world
            .resource::<Queues>()
            .serves(queue)
            .unwrap_or_default()
            .to_owned();
        let kind = TaskEventKind::QueueJoined {
            queue,
            position,
            expected_wait_ticks: wait_ticks(world, &serves, usize::from(position)),
        };
        emit(world, agent, &task, kind);
    }
    // Neue Mitglieder: Abgelehnte dürfen wieder gerufen werden.
    for queue in changed {
        events::sources_changed(world, Some(queue), None);
    }
    let limit = 4
        * (world.resource::<AgentIndex>().0.len()
            + world.resource::<Queues>().dirty.len()
            + world.resource::<Calls>().len())
        + 4;
    let mut rounds = 0;
    while let Some(place) = world.resource_mut::<Queues>().pop_dirty() {
        rounds += 1;
        debug_assert!(rounds <= limit, "settle_queues endet nicht");
        settle_place(world, place, now);
    }
}

/// Ein markierter Ort (Schritt 3 von [`settle_queues`]):
///
/// - Je Schlange (nach `ObjectId`): Hat der Vorderste kein zulässiges Objekt
///   oder ist sein Dienst bereit, wird er im nächsten Tick geweckt; sein
///   `Queued`-Zweig in `advance_tasks` entscheidet. Sonst braucht das Objekt
///   aus [`call_target`] Personal: Ruf „Kunde wartet“.
/// - Je offenem Joint, dem ein Staff-Slot fehlt: ebenso ein Ruf (Quelle ohne
///   Schlange).
/// - Rufe des Orts, die keiner mehr braucht (Quelle weg, Dienst bereit),
///   werden zurückgezogen; die übrigen zugestellt oder umgeleitet
///   ([`events::ensure_call`]).
/// - Personal, das einen Ruf angenommen hat und hier niemanden mehr zu
///   bedienen hat, kehrt um ([`recall_unneeded_staff`]).
fn settle_place(world: &mut World, place: PlaceId, now: SimTime) {
    let mut wanted: BTreeMap<CallKey, (String, Option<ObjectId>)> = BTreeMap::new();
    for queue in world.resource::<Queues>().at_place(place) {
        let Some(front) = world.resource::<Queues>().front(queue) else {
            continue;
        };
        let Some(&entity) = world.resource::<AgentIndex>().0.get(&front) else {
            continue;
        };
        if admissible_objects(world, queue, front).is_empty()
            || service_ready(world, queue, front).is_some()
        {
            schedule_wake(world, front, entity, now + 1);
            continue;
        }
        let Some(serves) = world.resource::<Queues>().serves(queue).map(str::to_owned) else {
            continue;
        };
        if let Some(object) = call_target(world, queue, front)
            && let Some(slot) = events::staff_slot(world, object, &serves)
        {
            wanted
                .entry(CallKey {
                    object,
                    interaction: serves,
                })
                .or_insert((slot, Some(queue)));
        }
    }
    for (key, slot) in joints_awaiting_staff(world, place) {
        wanted.entry(key).or_insert((slot, None));
    }
    for key in world.resource::<Calls>().at_place(place) {
        if !wanted.contains_key(&key) {
            events::withdraw(world, &key);
        }
    }
    recall_unneeded_staff(world, place);
    for (key, (slot, queue)) in wanted {
        events::ensure_call(world, key, place, slot, queue);
    }
}

/// Umkehr nach einem erledigten Ruf (Issue #99, Notiz 0052): Wer an `place`
/// zum Staff-Slot einer Mehrpersonen-Interaktion unterwegs ist oder dort
/// allein wartet, bricht mit [`AbortReason::CallWithdrawn`] ab (ohne Malus),
/// wenn keine Schlange des Orts diese Interaktion mehr bedient und am Objekt
/// niemand im Joint steht. Steht noch jemand an, bleibt er: Der Vorderste
/// wird vielleicht gleich hier bedient. Nach `AgentId`.
///
/// Das Personal kommt nur über einen Ruf in diese Lage (die Interaktionen
/// sind keine impliziten Kandidaten). Gebraucht wird es nicht mehr, sobald
/// das letzte Mitglied die Schlange verlässt, und das markiert den Ort; ein
/// eigener Auslöser ist deshalb nicht nötig.
pub(crate) fn recall_unneeded_staff(world: &mut World, place: PlaceId) {
    let unneeded = |agent: AgentId| -> Option<(AgentId, Entity, CurrentTask)> {
        let entity = *world.resource::<AgentIndex>().0.get(&agent)?;
        let task = world.get::<CurrentTask>(entity)?;
        let target = task.target.as_ref()?;
        // Der Spieler im Dienst bleibt an seiner Kasse, auch wenn niemand ansteht.
        let on_call = task.place == place
            && !crate::player::till::on_duty(world, entity)
            && matches!(
                task.phase,
                TaskPhase::Travelling { .. } | TaskPhase::AwaitingPartners { .. }
            )
            && events::staff_slot(world, target.object_id, &target.interaction_id)
                .is_some_and(|slot| slot == target.slot);
        if !on_call {
            return None;
        }
        let queues = world.resource::<Queues>();
        let queue_waits = queues
            .at_place(place)
            .into_iter()
            .any(|q| queues.serves(q) == Some(target.interaction_id.as_str()));
        let key = JointKey {
            object: target.object_id,
            interaction: target.interaction_id.clone(),
        };
        let partner_waits = world
            .resource::<Joints>()
            .get(&key)
            .is_some_and(|joint| joint.members.values().any(|m| m.agent != agent));
        (!queue_waits && !partner_waits).then(|| (agent, entity, task.clone()))
    };
    // Unterwegs hält er die Reservierung des Slots, am Slot steht er im Joint.
    let agents: BTreeSet<AgentId> = world
        .resource::<Reservations>()
        .iter()
        .map(|(agent, _)| agent)
        .chain(
            world
                .resource::<Joints>()
                .iter()
                .filter(|(_, joint)| joint.ends_at.is_none())
                .flat_map(|(_, joint)| joint.agents()),
        )
        .collect();
    let recalled: Vec<_> = agents.into_iter().filter_map(unneeded).collect();
    for (agent, entity, task) in recalled {
        abort_task(world, agent, entity, &task, AbortReason::CallWithdrawn);
    }
}

/// Ungeduldsgrenze eines Agenten beim Einreihen jetzt: Bedürfnisse mit
/// seinen Abbauraten, Werbung des obersten Tasks.
pub(crate) fn patience_in_world(world: &World, entity: Entity, task: &CurrentTask) -> u64 {
    let now = world.resource::<Clock>().now;
    let personality = world
        .get::<Personality>(entity)
        .copied()
        .unwrap_or_default();
    let needs = world
        .get::<Needs>(entity)
        .map(|n| {
            crate::needs::needs_at(
                n,
                now,
                &crate::needs::agent_rates(world, entity),
                &crate::needs::NeedGains::new(),
            )
        })
        .unwrap_or_default();
    let advertises = task
        .frames
        .first()
        .and_then(|f| crate::tasks::task_spec(world, &f.task_id))
        .map(|spec| spec.def.advertises.clone())
        .unwrap_or_default();
    patience_ticks(
        &personality,
        &needs,
        &advertises,
        world.resource::<NeedCurves>(),
        world.resource::<QueueRules>(),
    )
}

#[cfg(test)]
mod tests;
