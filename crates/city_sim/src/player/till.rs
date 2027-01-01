//! Der Spieler an der Kasse (Issue #169, Notiz 0061).
//!
//! Das Recht dazu kommt aus seiner Stelle ([`super::job`]) oder für eine einzelne Kasse aus
//! dem Szenario. Wo es gilt, sagt [`covers`]. Übernimmt er die Kasse, steht er **im Dienst**:
//! Er belegt den Personalplatz im offenen Joint und tritt nach jedem Kunden im selben Tick
//! wieder an. Weil der Platz belegt ist, ruft die Regel „Kunde wartet“ dort niemanden; die
//! Bewohner wissen nichts von ihm.
//!
//! Beginnt eine Bezahlung, führt er sie aktiv aus, **ohne Zeitlimit** (Notiz 0066): Sie dauert,
//! bis `CompleteInteraction` sie beendet oder er sie abgibt. Dann gilt das Ende, das der
//! Beitritt gezogen hat, als hätte er sie nie ausgeführt.
//!
//! Dazu steht ihr Ende immer höchstens [`STEP`] entfernt, und kurz davor schiebt [`serve`] es
//! weiter. Um dieselbe Zeit verlängert es die Fristen der Kundin und aller in der Schlange
//! ([`grant`]): Solange er kassiert, wird niemand ungeduldig, danach läuft jede Frist weiter,
//! wo sie stand. Hört er auf, egal wie, hört das Schieben auf, und alles geht seinen Gang.

use super::interact::{self, PlayerEvent, PlayerEventKind, PlayerEvents, set_end};
use super::{Lapse, Player, by_hand, job};
use crate::ai::{DecisionRules, PlaceIndex, is_staff_at};
use crate::business::open_at;
use crate::components::Agent;
use crate::determinism::StateHasher;
use crate::events::{current_interruptibility, interrupts};
use crate::execution::{AbortReason, CurrentTask, TaskPhase, abort_task, grant_time};
use crate::goods::{GoodsCatalog, ItemStatus, Items, price_of};
use crate::intents::SimInputs;
use crate::joint::Joints;
use crate::objects::{
    ActiveInteraction, InteractionError, ObjectCatalog, ObjectIndex, ObjectState, SmartObject,
};
use crate::queues::Queues;
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::AgentIndex;
use crate::status::work_permille;
use crate::tasks::{ActorSide, actor_slot};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{ExecutionMode, Interaction, ObjectType, SlotBinding};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime, TimeScale};
use serde::{Deserialize, Serialize};

/// In solchen Schritten geht eine Bezahlung weiter, die er ausführt: eine Spielminute.
const STEP: u64 = SimTime::TICKS_PER_MINUTE;

/// Kasse, an der der Spieler Personal ist, und sein Stand dort. Gehört zum Zustand. Mit
/// einer Stelle, aber ohne Kasse aus dem Szenario gibt es sie nur im Dienst.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Till {
    /// Kasse aus dem Szenario.
    #[serde(rename = "object")]
    pub(crate) granted: Option<ObjectId>,
    /// Er steht im Dienst.
    pub(crate) on_duty: bool,
    /// Die laufende Bezahlung.
    pub(crate) serving: Option<Serving>,
    /// Wo er im Dienst steht, wenn das nicht `granted` ist.
    #[serde(default)]
    pub(crate) at: Option<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Serving {
    pub(crate) since: SimTime,
    /// Ende ohne sein Zutun.
    pub(crate) auto_end: SimTime,
    /// Er führt sie noch aus.
    pub(crate) active: bool,
}

impl Till {
    pub(crate) fn new(object: ObjectId) -> Self {
        Self::with(Some(object))
    }

    fn with(granted: Option<ObjectId>) -> Self {
        Self {
            granted,
            on_duty: false,
            serving: None,
            at: None,
        }
    }

    /// Die Kasse, um die es geht.
    fn counter(self) -> Option<ObjectId> {
        self.at.or(self.granted)
    }

    pub(crate) fn hash_into(self, h: &mut StateHasher) {
        h.write_str("till");
        h.write_u64(u64::from(self.granted.map_or(0, ObjectId::raw)));
        h.write_u64(u64::from(self.on_duty));
        if let Some(at) = self.at {
            h.write_str("at");
            h.write_u64(u64::from(at.raw()));
        }
        if let Some(serving) = self.serving {
            h.write_u64(serving.since.ticks());
            h.write_u64(serving.auto_end.ticks());
            h.write_u64(u64::from(serving.active));
        }
    }
}

/// Ist das eine Bezahlung mit Personalplatz an diesem Objekt? Liefert den Slot.
pub(crate) fn staff_slot<'d>(def: &'d ObjectType, interaction: &Interaction) -> Option<&'d str> {
    if !interaction.effects.contains(&Effect::PayForGoods) {
        return None;
    }
    let slot = actor_slot(def, interaction, ActorSide::Staff)?;
    (slot.binding == SlotBinding::Staff).then_some(slot.id.as_str())
}

/// Steht seine Kasse aus dem Szenario in `place`? Nur von Hand; mit unbezahlter Ware ist er
/// Kunde.
pub(crate) fn works_at(world: &World, entity: Entity, place: PlaceId) -> bool {
    let granted = world.get::<Till>(entity).and_then(|t| t.granted);
    let index = &world.resource::<ObjectIndex>().0;
    let object = granted.and_then(|object| index.get(&object));
    object
        .and_then(|&o| world.get::<SmartObject>(o))
        .is_some_and(|o| o.place == place)
        && by_hand(world, entity)
        && !job::is_customer(world, entity)
}

/// Schlüssel des Verkaufsraums, in dem er Personal ist: Er darf hinein, bevor geöffnet ist.
pub(crate) fn shop_of(world: &World, entity: Entity) -> Option<String> {
    let granted = world.get::<Till>(entity)?.granted?;
    let &object = world.resource::<ObjectIndex>().0.get(&granted)?;
    let place = world.get::<SmartObject>(object)?.place;
    let meta = world.resource::<PlaceIndex>().meta(place)?;
    works_at(world, entity, place).then(|| meta.key.clone())
}

/// Ist er an `object` in `place` Personal? Von Hand kassiert er nur; an allem anderen ist er
/// Kunde. Das gilt an seiner Kasse aus dem Szenario und um seine Schicht herum an jeder
/// Kasse seines Betriebs.
pub(super) fn covers(world: &World, entity: Entity, object: ObjectId, place: PlaceId) -> bool {
    if pays_at(world, object).is_none() {
        return false;
    }
    let granted = world.get::<Till>(entity).and_then(|t| t.granted);
    let places = world.resource::<PlaceIndex>();
    granted == Some(object) && works_at(world, entity, place)
        || is_staff_at(places, job::staff_role(world, entity), place)
}

/// Steht er im Dienst? Dann wartet er ohne Frist und wird nicht zurückgerufen.
pub(crate) fn on_duty(world: &World, entity: Entity) -> bool {
    world.get::<Till>(entity).is_some_and(|t| t.on_duty)
}

/// Tick ab `now`, den der Ereignissprung für ihn rechnen muss: Im Dienst ohne Task stellt
/// ihn der nächste wieder hin, und eine Bezahlung schiebt [`serve`] vor ihrem Ende weiter.
pub(crate) fn next_turn(world: &World, now: SimTime) -> Option<SimTime> {
    let player = world.get_resource::<Player>()?.entity;
    let till = world.get::<Till>(player).filter(|t| t.on_duty)?;
    if world.get::<CurrentTask>(player).is_none() {
        return Some(now);
    }
    till.serving.filter(|s| s.active)?;
    let active = world.get::<ActiveInteraction>(player)?;
    Some(SimTime(active.ends_at.ticks().saturating_sub(1)).max(now))
}

/// Begann in `now` eine Bezahlung, die er ausführt?
pub(super) fn began_serving(world: &World, entity: Entity, now: SimTime) -> bool {
    let serving = world.get::<Till>(entity).and_then(|t| t.serving);
    serving.is_some_and(|s| s.active && s.since == now)
}

/// Wer den Platz hat und ihm weichen muss: Personal mit einer Tätigkeit, die auch „Kunde
/// wartet“ unterbricht.
pub(super) fn relieves(world: &World, error: &InteractionError) -> Option<(AgentId, Entity)> {
    let (InteractionError::SlotOccupied { by, .. } | InteractionError::SlotReserved { by, .. }) =
        error
    else {
        return None;
    };
    let &entity = world.resource::<AgentIndex>().0.get(by)?;
    world.get::<CurrentTask>(entity)?;
    let priority = world
        .resource::<DecisionRules>()
        .0
        .customer_waiting_priority;
    let gives_way = interrupts(current_interruptibility(world, entity), priority);
    gives_way.then_some((*by, entity))
}

/// Wer außer `player` den Platz `slot` belegt oder reserviert hat.
pub(super) fn holder(
    world: &World,
    player: Entity,
    object: ObjectId,
    slot: &str,
) -> Option<(AgentId, Entity)> {
    let entity = world.resource::<ObjectIndex>().0.get(&object)?;
    let me = world.get::<Agent>(player)?.id;
    let occupied = world.get::<ObjectState>(*entity)?.occupied_slots.get(slot);
    let key = SlotKey::new(object, slot.to_owned()).into();
    let by = occupied
        .copied()
        .or_else(|| world.resource::<Reservations>().holder(&key))
        .filter(|&by| by != me)?;
    Some((by, *world.resource::<AgentIndex>().0.get(&by)?))
}

/// Unterbricht, wer den Platz hat, ohne Malus.
pub(super) fn relieve(world: &mut World, (id, entity): (AgentId, Entity)) {
    if let Some(task) = world.get::<CurrentTask>(entity).cloned() {
        abort_task(world, id, entity, &task, AbortReason::Interrupted);
    }
}

pub(super) fn begin_duty(world: &mut World, player: Entity, object: ObjectId) {
    let till = world.get::<Till>(player).copied();
    let mut till = till.unwrap_or(Till::with(None));
    till.on_duty = true;
    till.at = (till.granted != Some(object)).then_some(object);
    world.entity_mut(player).insert(till);
}

/// Beendet den Dienst. Was läuft, läuft weiter.
pub(super) fn end_duty(world: &mut World, player: Entity) {
    let Some(&till) = world.get::<Till>(player).filter(|t| t.on_duty) else {
        return;
    };
    let mut player = world.entity_mut(player);
    match till.granted {
        Some(object) => player.insert(Till::new(object)),
        None => player.remove::<Till>(),
    };
}

/// Hält ihn im Dienst, am Ende seines Zugs: tritt nach einem Kunden wieder an und
/// übernimmt eine Bezahlung, die eben begann. Geht das nicht mehr, endet der Dienst mit
/// der Antwort, warum. Nach seiner Schicht bedient er noch zu Ende und hört dann auf.
pub(super) fn keep(world: &mut World, id: AgentId, player: Entity) {
    let Some(&till) = world.get::<Till>(player).filter(|t| t.on_duty) else {
        return;
    };
    let task = world.get::<CurrentTask>(player);
    let idle = task.is_none();
    if till.at.is_some() && job::staff_role(world, player).is_none() {
        let waits = task.is_some_and(waits);
        if waits {
            interact::abort(world, id, player, AbortReason::PlayerAborted);
        }
        if idle || waits {
            return end_duty(world, player);
        }
    }
    if idle {
        // Ohne Kasse, etwa nach neuem Content, gibt es keinen Dienst mehr.
        let found = till.counter();
        let found = found.and_then(|object| Some((object, pays_at(world, object)?)));
        let Some((object, interaction)) = found else {
            return end_duty(world, player);
        };
        if let Err(error) = interact::begin(world, id, player, object, &interaction) {
            end_duty(world, player);
            let at = world.resource::<Clock>().now;
            world.resource_mut::<PlayerEvents>().push(PlayerEvent {
                at,
                object,
                interaction,
                kind: PlayerEventKind::Rejected(error),
            });
            return;
        }
    }
    serve(world, id, player);
}

/// Bedient der Spieler gerade `customer`? Dann darf der auch nach Ladenschluss zu Ende
/// bezahlen, wie beim Personal.
pub(crate) fn attends(world: &World, customer: AgentId) -> bool {
    let Some(player) = world.get_resource::<Player>() else {
        return false;
    };
    on_duty(world, player.entity)
        && world
            .resource::<Joints>()
            .of_agent(customer)
            .is_some_and(|(_, joint)| joint.agents().contains(&player.id))
}

/// Die Bezahlung, die `object` anbietet.
pub(super) fn pays_at(world: &World, object: ObjectId) -> Option<String> {
    let &entity = world.resource::<ObjectIndex>().0.get(&object)?;
    let catalog = world.resource::<ObjectCatalog>();
    let def = catalog
        .objects
        .get(&world.get::<SmartObject>(entity)?.type_id)?;
    let mut offered = def.interactions.iter();
    let pays = |id: &&String| {
        let interaction = catalog.interactions.get(*id);
        interaction.is_some_and(|i| staff_slot(def, i).is_some())
    };
    offered.find(pays).cloned()
}

/// Übernimmt eine neue Bezahlung und schiebt das Ende der laufenden weiter.
///
/// Ohne Zeitraffer über 1× sieht er niemandem zu: Dann läuft sie von selbst. Mit Zeitraffer
/// hält der beim Beginn (`lapse::watch`). Stellt er mittendrin ein höheres Tempo ein, gibt
/// er sie beim nächsten Schritt ab, sonst stünde der Laden im Nu stundenlang.
fn serve(world: &mut World, id: AgentId, player: Entity) {
    let active = world.get::<ActiveInteraction>(player).cloned();
    let known = world.get::<Till>(player).and_then(|t| t.serving);
    let Some(active) = active else {
        if known.is_some()
            && let Some(mut till) = world.get_mut::<Till>(player)
        {
            till.serving = None;
        }
        return;
    };
    let now = world.resource::<Clock>().now;
    let at_x1 = world.resource::<SimInputs>().time_scale == TimeScale::X1;
    let lapses = world.resource::<Lapse>().0.is_some();
    if let Some(serving) = known.filter(|s| s.since == active.started_at) {
        if serving.active && now + 1 >= active.ends_at {
            if at_x1 && !lapses {
                extend(world, id, active.ends_at + STEP);
            } else {
                automate(world, id, player);
            }
        }
        return;
    }
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let by_hand = interactions
        .get(&active.interaction_id)
        .is_some_and(|i| i.modes.contains(&ExecutionMode::PlayerActive));
    let serving = Serving {
        since: active.started_at,
        auto_end: active.ends_at,
        active: by_hand && (at_x1 || lapses),
    };
    if let Some(mut till) = world.get_mut::<Till>(player) {
        till.serving = Some(serving);
    }
    if serving.active {
        extend(world, id, active.started_at + STEP);
    }
}

/// Neues Ende der Bezahlung, solange er noch dabei ist, mit einem Schritt mehr Zeit für
/// alle, die auf ihn warten.
fn extend(world: &mut World, id: AgentId, ends_at: SimTime) {
    grant(world, id);
    set_end(world, id, ends_at, None);
}

/// Schiebt die Fristen der Kundin und aller in der Schlange zu dieser Kasse um [`STEP`]. Wer
/// sich eben erst anstellte, bekommt etwas mehr, als er gewartet hat. Nach Ladenschluss gilt
/// das nur noch für die Kundin; wer dann noch ansteht, gibt irgendwann auf.
fn grant(world: &mut World, id: AgentId) {
    let Some(customer) = partner(world, id) else {
        return;
    };
    let mut waiting = vec![customer];
    let index = &world.resource::<AgentIndex>().0;
    let target = index
        .get(&id)
        .and_then(|&e| world.get::<ActiveInteraction>(e));
    let place = target.and_then(|t| {
        let smart = world.get::<SmartObject>(t.object_entity)?;
        Some((smart.place, t.interaction_id.as_str()))
    });
    let now = world.resource::<Clock>().now;
    if let Some((place, interaction)) = place.filter(|&(p, _)| open_at(world, p, now)) {
        let queues = world.resource::<Queues>();
        for queue in queues.at_place(place) {
            if queues.serves(queue) == Some(interaction) {
                waiting.extend(queues.members(queue).iter().map(|m| m.agent));
            }
        }
    }
    for agent in waiting {
        grant_time(world, agent, STEP);
    }
}

/// Wer mit ihm im selben Joint steht: die Kundin.
fn partner(world: &World, id: AgentId) -> Option<AgentId> {
    let (_, joint) = world.resource::<Joints>().of_agent(id)?;
    joint.agents().into_iter().find(|&a| a != id)
}

/// Setzt das feste Ende der Bezahlung. Die Kundin läuft bis dahin in keine Höchstdauer.
pub(super) fn settle(world: &mut World, id: AgentId, ends_at: SimTime, quality: Option<u16>) {
    let customer = partner(world, id);
    let index = &world.resource::<AgentIndex>().0;
    if let Some(&entity) = customer.and_then(|c| index.get(&c))
        && let Some(mut task) = world.get_mut::<CurrentTask>(entity)
    {
        task.deadline = task.deadline.map(|d| d.max(ends_at));
    }
    set_end(world, id, ends_at, quality);
}

/// Merkt, dass er mit der laufenden Bezahlung fertig ist. `false`: Er führt gerade keine
/// aus, obwohl er im Dienst steht.
pub(super) fn done(world: &mut World, player: Entity) -> bool {
    let Some(mut till) = world.get_mut::<Till>(player).filter(|t| t.on_duty) else {
        return true;
    };
    match &mut till.serving {
        Some(serving) if serving.active => {
            serving.active = false;
            true
        }
        _ => false,
    }
}

/// Gibt den Rest der laufenden Bezahlung ab: Sie endet, wie sie ohne ihn geendet hätte,
/// frühestens im nächsten Tick und ohne Qualität.
pub(super) fn automate(world: &mut World, id: AgentId, player: Entity) {
    let now = world.resource::<Clock>().now;
    let Some(mut till) = world.get_mut::<Till>(player) else {
        return;
    };
    if let Some(serving) = till.serving.as_mut().filter(|s| s.active) {
        serving.active = false;
        let ends_at = serving.auto_end.max(now + 1);
        settle(world, id, ends_at, None);
    }
}

/// Der Autopilot übernimmt: Die laufende Bezahlung gibt er ab, das Warten bricht ab.
pub(super) fn hand_over(world: &mut World, id: AgentId, player: Entity) {
    if !on_duty(world, player) {
        return;
    }
    automate(world, id, player);
    end_duty(world, player);
    if world.get::<CurrentTask>(player).is_some_and(waits) {
        interact::abort(world, id, player, AbortReason::PlayerAborted);
    }
}

fn waits(task: &CurrentTask) -> bool {
    matches!(task.phase, TaskPhase::AwaitingPartners { .. })
}

/// Was die Ansicht über den Dienst an der Kasse liest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TillView {
    pub object: ObjectId,
    /// `None`, solange er auf Kundschaft wartet.
    pub customer: Option<Customer>,
    /// Wie gut er gerade arbeitet, in Promille; für [`job::rated`].
    pub work: u16,
    /// Stand der laufenden Schicht.
    pub shift: Option<job::ShiftRating>,
}

/// Eine laufende Bezahlung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Customer {
    pub agent: AgentId,
    pub since: SimTime,
    /// Fest erst, wenn er fertig ist oder abgegeben hat. Solange er sie ausführt, rückt es
    /// immer weiter.
    pub ends_at: SimTime,
    /// Dauergrenzen des Vertrags in Ticks.
    pub ticks: (u64, u64),
    /// Er führt sie aus; sonst läuft nur noch der Rest.
    pub active: bool,
    /// Was bezahlt wird: Warentyp, Stück und Preis zusammen.
    pub goods: Vec<(String, u32, Money)>,
}

impl Customer {
    pub fn total(&self) -> Money {
        self.goods.iter().map(|&(_, _, price)| price).sum()
    }
}

impl SimWorld {
    /// Sein Dienst an der Kasse; `None`, wenn er keinen hat.
    pub fn player_till(&self) -> Option<TillView> {
        let world = self.world();
        let id = self.player()?;
        let index = &world.resource::<AgentIndex>().0;
        let &player = index.get(&id)?;
        let till = world.get::<Till>(player).filter(|t| t.on_duty)?;
        Some(TillView {
            object: till.counter()?,
            customer: customer(world, id, player, till),
            work: work_permille(world, player),
            shift: job::rating(world, player),
        })
    }
}

fn customer(world: &World, id: AgentId, player: Entity, till: &Till) -> Option<Customer> {
    let serving = till.serving?;
    let active = world.get::<ActiveInteraction>(player)?;
    let agent = partner(world, id)?;
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let duration = interactions.get(&active.interaction_id)?.duration;
    let catalog = world.resource::<GoodsCatalog>();
    let mut goods: Vec<(String, u32, Money)> = Vec::new();
    for (_, item) in world.resource::<Items>().carried_by(agent) {
        if !matches!(item.status, ItemStatus::Unpaid { .. }) {
            continue;
        }
        let price = price_of(catalog, &item.good, item.qty).unwrap_or(Money::ZERO);
        match goods.iter_mut().find(|(good, ..)| *good == item.good) {
            Some(line) => (line.1, line.2) = (line.1 + item.qty, line.2 + price),
            None => goods.push((item.good.clone(), item.qty, price)),
        }
    }
    Some(Customer {
        agent,
        since: active.started_at,
        ends_at: active.ends_at,
        ticks: (duration.min_ticks(), duration.max_ticks()),
        active: serving.active,
        goods,
    })
}

#[cfg(test)]
mod tests;
