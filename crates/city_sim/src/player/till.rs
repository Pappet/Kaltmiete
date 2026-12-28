//! Der Spieler an der Kasse (Issue #169, Notiz 0061).
//!
//! Das Recht dazu kommt aus dem Szenario, bis es Stellen für ihn gibt (#168). Übernimmt er
//! die Kasse, steht er **im Dienst**: Er belegt den Personalplatz im offenen Joint und tritt
//! nach jedem Kunden im selben Tick wieder an. Weil der Platz belegt ist, ruft die Regel
//! „Kunde wartet“ dort niemanden; die Bewohner wissen nichts von ihm.
//!
//! Beginnt eine Bezahlung, führt er sie aktiv aus: Sie endet spätestens nach dem
//! [`OVERTIME`]-Fachen der Höchstdauer, dann mit [`TIMEOUT_QUALITY`]. Vorher beendet sie
//! `CompleteInteraction`, oder er gibt sie ab. Dann gilt das Ende, das der Beitritt gezogen
//! hat, als hätte er sie nie ausgeführt.

use super::interact::{self, PlayerEvent, PlayerEventKind, PlayerEvents, set_end};
use super::{Lapse, Player, by_hand, shop};
use crate::ai::{DecisionRules, PlaceIndex};
use crate::components::Agent;
use crate::determinism::StateHasher;
use crate::events::{current_interruptibility, interrupts};
use crate::execution::{AbortReason, CurrentTask, TaskPhase, abort_task};
use crate::goods::{GoodsCatalog, ItemStatus, Items, price_of};
use crate::intents::SimInputs;
use crate::joint::Joints;
use crate::objects::{
    ActiveInteraction, InteractionError, ObjectCatalog, ObjectIndex, ObjectState, SmartObject,
};
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::AgentIndex;
use crate::tasks::{ActorSide, actor_slot};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{ExecutionMode, Interaction, ObjectType, SlotBinding};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime, TimeScale};
use serde::{Deserialize, Serialize};

/// So weit darf er die Höchstdauer überziehen, als Bruch: 50 % mehr (Projektplan).
pub const OVERTIME: (u64, u64) = (3, 2);
/// Qualität in Promille, wenn er bis dahin nicht fertig ist.
pub const TIMEOUT_QUALITY: u16 = 500;

/// Kasse, an der der Spieler Personal ist, und sein Stand dort. Gehört zum Zustand.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Till {
    pub object: ObjectId,
    /// Er steht im Dienst.
    pub(crate) on_duty: bool,
    /// Die laufende Bezahlung.
    pub(crate) serving: Option<Serving>,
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
        Self {
            object,
            on_duty: false,
            serving: None,
        }
    }

    pub(crate) fn hash_into(self, h: &mut StateHasher) {
        h.write_str("till");
        h.write_u64(u64::from(self.object.raw()));
        h.write_u64(u64::from(self.on_duty));
        if let Some(serving) = self.serving {
            h.write_u64(serving.since.ticks());
            h.write_u64(serving.auto_end.ticks());
            h.write_u64(u64::from(serving.active));
        }
    }
}

/// Spätestes Ende einer aktiven Ausführung in Ticks nach dem Beginn.
pub fn limit_ticks(max_ticks: u64) -> u64 {
    max_ticks * OVERTIME.0 / OVERTIME.1
}

/// Ist das eine Bezahlung mit Personalplatz an diesem Objekt? Liefert den Slot.
pub(crate) fn staff_slot<'d>(def: &'d ObjectType, interaction: &Interaction) -> Option<&'d str> {
    if !interaction.effects.contains(&Effect::PayForGoods) {
        return None;
    }
    let slot = actor_slot(def, interaction, ActorSide::Staff)?;
    (slot.binding == SlotBinding::Staff).then_some(slot.id.as_str())
}

/// Ist der Spieler Personal an `place`? Nur von Hand; mit unbezahlter Ware ist er Kunde.
pub(crate) fn works_at(world: &World, entity: Entity, place: PlaceId) -> bool {
    let Some(till) = world.get::<Till>(entity) else {
        return false;
    };
    let index = &world.resource::<ObjectIndex>().0;
    let object = index.get(&till.object);
    object
        .and_then(|&o| world.get::<SmartObject>(o))
        .is_some_and(|o| o.place == place)
        && by_hand(world, entity)
        && !world
            .get::<Agent>(entity)
            .is_some_and(|a| shop::carries_unpaid(world, a.id))
}

/// Schlüssel des Verkaufsraums, in dem er Personal ist: Er darf hinein, bevor geöffnet ist.
pub(crate) fn shop_of(world: &World, entity: Entity) -> Option<String> {
    let till = world.get::<Till>(entity)?;
    let &object = world.resource::<ObjectIndex>().0.get(&till.object)?;
    let place = world.get::<SmartObject>(object)?.place;
    let meta = world.resource::<PlaceIndex>().meta(place)?;
    works_at(world, entity, place).then(|| meta.key.clone())
}

/// Gilt sein Recht an `object`? Ohne [`Till`] entscheidet allein der Ort.
pub(super) fn covers(world: &World, entity: Entity, object: ObjectId) -> bool {
    world.get::<Till>(entity).is_none_or(|t| t.object == object)
}

/// Steht er im Dienst? Dann wartet er ohne Frist und wird nicht zurückgerufen.
pub(crate) fn on_duty(world: &World, entity: Entity) -> bool {
    world.get::<Till>(entity).is_some_and(|t| t.on_duty)
}

/// Im Dienst ohne Task: Der nächste Tick stellt ihn wieder hin, der Ereignissprung muss ihn
/// rechnen.
pub(crate) fn must_return(world: &World) -> bool {
    world
        .get_resource::<Player>()
        .is_some_and(|p| on_duty(world, p.entity) && world.get::<CurrentTask>(p.entity).is_none())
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

pub(super) fn begin_duty(world: &mut World, player: Entity) {
    if let Some(mut till) = world.get_mut::<Till>(player) {
        till.on_duty = true;
    }
}

/// Beendet den Dienst. Was läuft, läuft weiter.
pub(super) fn end_duty(world: &mut World, player: Entity) {
    if on_duty(world, player)
        && let Some(mut till) = world.get_mut::<Till>(player)
    {
        (till.on_duty, till.serving) = (false, None);
    }
}

/// Hält ihn im Dienst, am Ende seines Zugs: tritt nach einem Kunden wieder an und
/// übernimmt eine Bezahlung, die eben begann. Geht das nicht mehr, endet der Dienst mit
/// der Antwort, warum.
pub(super) fn keep(world: &mut World, id: AgentId, player: Entity) {
    let Some(&till) = world.get::<Till>(player).filter(|t| t.on_duty) else {
        return;
    };
    if world.get::<CurrentTask>(player).is_none() {
        // Ohne Kasse, etwa nach neuem Content, gibt es keinen Dienst mehr.
        let Some(interaction) = pays_at(world, till.object) else {
            return end_duty(world, player);
        };
        if let Err(error) = interact::begin(world, id, player, till.object, &interaction) {
            end_duty(world, player);
            let at = world.resource::<Clock>().now;
            world.resource_mut::<PlayerEvents>().push(PlayerEvent {
                at,
                object: till.object,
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
fn pays_at(world: &World, object: ObjectId) -> Option<String> {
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

/// Verlängert eine neue Bezahlung bis zur Grenze der aktiven Ausführung.
///
/// Ohne Zeitraffer über 1× sieht er niemandem zu: Dann läuft sie von selbst. Mit Zeitraffer
/// hält der beim Beginn (`lapse::watch`).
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
    if known.is_some_and(|s| s.since == active.started_at) {
        return;
    }
    let attends = world.resource::<SimInputs>().time_scale == TimeScale::X1
        || world.resource::<Lapse>().0.is_some();
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let max = interactions
        .get(&active.interaction_id)
        .filter(|i| i.modes.contains(&ExecutionMode::PlayerActive))
        .map(|i| i.duration.max_ticks());
    let serving = Serving {
        since: active.started_at,
        auto_end: active.ends_at,
        active: attends && max.is_some(),
    };
    if let Some(mut till) = world.get_mut::<Till>(player) {
        till.serving = Some(serving);
    }
    if let Some(max) = max.filter(|_| serving.active) {
        let limit = active.started_at + limit_ticks(max);
        let ends_at = limit.min(patience(world, id)).max(active.ends_at);
        set_end(world, id, ends_at, Some(TIMEOUT_QUALITY));
    }
}

/// Früheste Höchstdauer der Tasks aller, die mitmachen: Länger darf er sie nicht aufhalten.
fn patience(world: &World, id: AgentId) -> SimTime {
    let joint = world.resource::<Joints>().of_agent(id);
    let members = joint.map(|(_, j)| j.agents()).unwrap_or_default();
    let index = &world.resource::<AgentIndex>().0;
    let deadlines = members
        .iter()
        .filter_map(|m| world.get::<CurrentTask>(*index.get(m)?)?.deadline);
    deadlines.min().unwrap_or(SimTime(u64::MAX))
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
        set_end(world, id, ends_at, None);
    }
}

/// Der Autopilot übernimmt: Die laufende Bezahlung gibt er ab, das Warten bricht ab.
pub(super) fn hand_over(world: &mut World, id: AgentId, player: Entity) {
    if !on_duty(world, player) {
        return;
    }
    automate(world, id, player);
    end_duty(world, player);
    let waits = |t: &CurrentTask| matches!(t.phase, TaskPhase::AwaitingPartners { .. });
    if world.get::<CurrentTask>(player).is_some_and(waits) {
        interact::abort(world, id, player, AbortReason::PlayerAborted);
    }
}

/// Was die Ansicht über den Dienst an der Kasse liest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TillView {
    pub object: ObjectId,
    /// `None`, solange er auf Kundschaft wartet.
    pub customer: Option<Customer>,
}

/// Eine laufende Bezahlung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Customer {
    pub agent: AgentId,
    pub since: SimTime,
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
            object: till.object,
            customer: customer(world, id, player, till),
        })
    }
}

fn customer(world: &World, id: AgentId, player: Entity, till: &Till) -> Option<Customer> {
    let serving = till.serving?;
    let active = world.get::<ActiveInteraction>(player)?;
    let (_, joint) = world.resource::<Joints>().of_agent(id)?;
    let agent = joint.agents().into_iter().find(|&a| a != id)?;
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
