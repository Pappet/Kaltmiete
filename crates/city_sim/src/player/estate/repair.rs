//! Mängel im eigenen Haus (5.3, Notiz 0097): Der Spieler entscheidet selbst.
//!
//! - **Erfahren** ([`is_known`]): Der Mieter meldet wie immer, und die Meldung kommt als Post.
//!   Wo niemand melden kann (leere Wohnung, Treppenhaus), muss er den Mangel selbst sehen
//!   ([`discover`]). Seine leeren Wohnungen stehen ihm offen ([`empty_flats`]).
//! - **Selbst machen:** Er nimmt sich höchstens einen Mangel vor ([`House::own_repair`]). Nur
//!   dafür darf er in die Wohnung, wie bei einem Gelegenheitsjob, und repariert dort mit
//!   `repair.*` wie der Handwerker: eigenes Werkzeug, ein Ersatzteil je Reparatur.
//! - **Handwerker:** ein gewöhnlicher Auftrag (`craft::place_order_with`); danach kommt die
//!   Rechnung ([`super::bills`]).
//! - **Nichts tun:** Der Mangel bleibt. Von selbst bestellt für ihn niemand
//!   (`craft::owner_orders`), nur der Autopilot ([`autopilot_orders`]).

use super::{Estate, House};
use crate::craft::{self, CraftJobs, Job, JobOrigin, JobStatus, OrderError, OrderRequest};
use crate::economy::AccountId;
use crate::execution::{AbortReason, CurrentTask};
use crate::maintenance::{Defect, DefectId, Defects, UnitIndex};
use crate::objects::ObjectCatalog;
use crate::player::interact::{self, PlayerEvent, PlayerEventKind, PlayerEvents};
use crate::player::mailbox::{Mailbox, MessageKind};
use crate::player::{Player, is_on_autopilot, place_of};
use crate::rent::Contracts;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{Interaction, gig_steps};
use city_core::rules::Condition;
use city_core::{AgentId, Money, ObjectId, PlaceId, RepairBy, SimTime};
use thiserror::Error;

/// Warum eine Entscheidung über einen Mangel nicht zählt.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum RepairError {
    /// Dort ist nichts kaputt, oder es gehört ihm nicht, oder er weiß nichts davon.
    #[error("kein Mangel in seinem Haus")]
    NoDefect,
    /// Der Handwerker ist zugeteilt, oder jemand anderes hat ihn beauftragt.
    #[error("schon beauftragt")]
    AlreadyOrdered,
    #[error("kostet {needed}")]
    TooExpensive { needed: Money },
    /// Das Geld fehlt, und es sind schon zu viele Reparaturen unbezahlt.
    #[error("zu viele Reparaturen unbezahlt")]
    TooManyUnpaid,
    /// Eine Rechnung ist überfällig.
    #[error("Rechnung überfällig")]
    Overdue,
    #[error("kein Handwerker macht das")]
    NoCraftsman,
}

/// Wie es um einen Mangel in seinem Haus steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairState {
    /// Niemand kümmert sich. `price` verlangt der Handwerker; `None`, wenn es keinen gibt.
    Open { price: Option<Money> },
    /// Der Spieler macht es selbst.
    Myself { price: Option<Money> },
    /// Der Handwerker ist beauftragt und beginnt voraussichtlich um `start`. `fixed`: Er ist
    /// schon zugeteilt, oder der Auftrag ist nicht vom Spieler.
    Ordered { start: SimTime, fixed: bool },
}

/// Ein Mangel in seinem Haus, von dem er weiß.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HouseDefect {
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    pub since: SimTime,
    pub state: RepairState,
}

fn house(world: &World) -> Option<&House> {
    world.resource::<Estate>().house.as_ref()
}

/// Ist der Mangel in seinem Haus, und weiß er davon? Gemeldet, selbst gesehen, oder er kümmert
/// sich schon darum. Stände von früher kennen die Post zu leeren Wohnungen noch.
pub(crate) fn is_known(world: &World, defect: &Defect) -> bool {
    let Some(house) = house(world) else {
        return false;
    };
    let ordered = || {
        let job = world.resource::<CraftJobs>().for_object(defect.object);
        job.is_some_and(|job| job.payer == house.account())
    };
    let told = || {
        let mut messages = world.resource::<Mailbox>().messages.iter();
        messages.any(
            |m| matches!(m.kind, MessageKind::HouseDefect { defect: id, .. } if id == defect.id),
        )
    };
    defect.owner.as_ref() == Some(&house.account())
        && (defect.report.is_some()
            || house.seen.contains(&defect.id)
            || house.own_repair == Some(defect.id)
            || ordered()
            || told())
}

/// Er sieht, was in seinem Haus im selben Raum kaputt ist. Läuft, wenn er den Raum betritt, und im
/// 5-Minuten-Takt, falls es vor seinen Augen kaputtgeht.
pub(crate) fn discover(world: &mut World) {
    let Some(house) = house(world) else {
        return;
    };
    let here = player(world).and_then(|(_, entity)| place_of(world, entity));
    let open = world.resource::<Defects>().open.values();
    let found: Vec<(DefectId, ObjectId)> = open
        .filter(|d| Some(d.place) == here && d.owner.as_ref() == Some(&house.account()))
        .filter(|d| !is_known(world, d))
        .map(|d| (d.id, d.object))
        .collect();
    for (defect, object) in found {
        super::house_mut(world).seen.insert(defect);
        let at = world.resource::<Clock>().now;
        world.resource_mut::<PlayerEvents>().push(PlayerEvent {
            at,
            object,
            interaction: String::new(),
            kind: PlayerEventKind::DefectFound,
        });
    }
}

/// Räume der Wohnungen in seinem Haus, die gerade niemand mietet: Dort darf er hinein. Leer für
/// alle anderen.
pub(crate) fn empty_flats(world: &World, agent: AgentId) -> Vec<PlaceId> {
    let is_player = world
        .get_resource::<Player>()
        .is_some_and(|player| player.id == agent);
    let Some(house) = house(world).filter(|_| is_player) else {
        return Vec::new();
    };
    let units = world.resource::<UnitIndex>();
    let let_out = &world.resource::<Contracts>().by_unit;
    let places = super::places_of(world, &house.building).into_iter();
    places
        .filter(|&place| {
            let unit = units.unit_of(place).and_then(|nr| units.key(nr));
            unit.is_some_and(|unit| !let_out.contains_key(unit))
        })
        .collect()
}

/// Der Mangel, den `agent` sich im eigenen Haus vorgenommen hat.
fn own(world: &World, agent: AgentId) -> Option<&Defect> {
    world
        .get_resource::<Player>()
        .filter(|player| player.id == agent)?;
    let defect = house(world)?.own_repair?;
    world.resource::<Defects>().open.get(&defect)
}

/// Objekt, das er dort reparieren darf (`MayModify`).
pub(crate) fn own_object(world: &World, agent: AgentId) -> Option<ObjectId> {
    own(world, agent).map(|d| d.object)
}

/// Ort, zu dessen Einheit er dafür Zutritt hat.
pub(crate) fn own_place(world: &World, agent: AgentId) -> Option<PlaceId> {
    own(world, agent).map(|d| d.place)
}

/// Repariert `interaction` mit eigenem Werkzeug, also nicht als Gelegenheitsjob?
pub(crate) fn repairs(interaction: &Interaction) -> bool {
    interaction.conditions.contains(&Condition::MayModify)
        && gig_steps(interaction).next().is_none()
}

/// Gibt es `interaction` an `object` für ihn? Repariert wird nur, was er sich vorgenommen hat.
pub(crate) fn offers(
    world: &World,
    agent: AgentId,
    object: ObjectId,
    interaction: &Interaction,
) -> bool {
    !repairs(interaction) || own_object(world, agent) == Some(object)
}

/// Nimmt sich nichts mehr vor. Repariert er gerade von Hand, bricht das ab; das Ersatzteil
/// behält er.
pub(super) fn drop_own(world: &mut World) {
    let Some((id, entity)) = player(world) else {
        return;
    };
    let busy = {
        let interactions = &world.resource::<ObjectCatalog>().interactions;
        let task = world.get::<CurrentTask>(entity);
        task.and_then(|t| interactions.get(&t.task_id))
            .is_some_and(repairs)
    };
    if busy {
        interact::abort(world, id, entity, AbortReason::OrderCancelled);
    }
    if let Some(house) = &mut world.resource_mut::<Estate>().house {
        house.own_repair = None;
    }
}

fn player(world: &World) -> Option<(AgentId, Entity)> {
    let id = world.get_resource::<Player>()?.id;
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    Some((id, entity))
}

/// Der Mangel ist behoben oder mit seinem Objekt verschwunden.
pub(crate) fn defect_closed(world: &mut World, defect: DefectId) {
    let concerns = |house: &House| house.own_repair == Some(defect) || house.seen.contains(&defect);
    if house(world).is_some_and(concerns) {
        let house = super::house_mut(world);
        house.seen.remove(&defect);
        house.own_repair = house.own_repair.filter(|&own| own != defect);
    }
}

/// Der Spieler entscheidet über den Mangel an `object`, von wo auch immer, und bekommt eine
/// Antwort.
pub(crate) fn decide(world: &mut World, object: ObjectId, by: RepairBy) {
    let now = world.resource::<Clock>().now;
    let result = match by {
        RepairBy::Craftsman => order(world, object, true, now),
        RepairBy::Myself => take(world, object, now),
    };
    let kind = match result {
        Ok(()) => PlayerEventKind::RepairDecided { by },
        Err(error) => PlayerEventKind::RepairRejected(error),
    };
    world.resource_mut::<PlayerEvents>().push(PlayerEvent {
        at: now,
        object,
        interaction: String::new(),
        kind,
    });
}

fn known_at(world: &World, object: ObjectId) -> Result<DefectId, RepairError> {
    let defect = world.resource::<Defects>().open_at(object);
    defect
        .filter(|defect| is_known(world, defect))
        .map(|defect| defect.id)
        .ok_or(RepairError::NoDefect)
}

/// Er macht es selbst. Ein eigener Auftrag, für den noch kein Handwerker zugeteilt ist, ist
/// damit kostenlos zurückgezogen, und ein anderes Vorhaben ist vergessen.
fn take(world: &mut World, object: ObjectId, now: SimTime) -> Result<(), RepairError> {
    let defect = known_at(world, object)?;
    if house(world).is_some_and(|house| house.own_repair == Some(defect)) {
        return Ok(());
    }
    if let Some(job) = world.resource::<CraftJobs>().for_object(object) {
        let mine = house(world).is_some_and(|house| house.account() == job.payer);
        if !mine || job.status != JobStatus::Queued {
            return Err(RepairError::AlreadyOrdered);
        }
        craft::withdraw_queued(world, object, now);
    }
    drop_own(world);
    super::house_mut(world).own_repair = Some(defect);
    Ok(())
}

/// Beauftragt den Handwerker; danach kommt die Rechnung. Mit `credit` muss das Geld noch nicht da
/// sein. Geht es nicht, bleibt alles, wie es war.
fn order(
    world: &mut World,
    object: ObjectId,
    credit: bool,
    now: SimTime,
) -> Result<(), RepairError> {
    let defect = known_at(world, object)?;
    let payer = house(world).ok_or(RepairError::NoDefect)?.account();
    let (id, _) = player(world).ok_or(RepairError::NoDefect)?;
    let price = craft::order_estimate(world, object, now).map(|(price, _)| price);
    let request = OrderRequest {
        object,
        payer,
        origin: JobOrigin::Task(id),
        defect: Some(defect),
    };
    craft::place_order_with(world, request, credit, now).map_err(|error| match error {
        OrderError::AlreadyOrdered => RepairError::AlreadyOrdered,
        OrderError::Overdue => RepairError::Overdue,
        OrderError::InsufficientFunds if credit => RepairError::TooManyUnpaid,
        OrderError::InsufficientFunds => RepairError::TooExpensive {
            needed: price.unwrap_or_default(),
        },
        OrderError::NoCraftBusiness | OrderError::NoPrice => RepairError::NoCraftsman,
        OrderError::UnknownObject | OrderError::NotBroken => RepairError::NoDefect,
    })?;
    if house(world).is_some_and(|house| house.own_repair == Some(defect)) {
        drop_own(world);
    }
    Ok(())
}

/// Hat er den Auftrag als Eigentümer vergeben, nicht als Mieter?
pub(crate) fn is_own_order(world: &World, job: &Job) -> bool {
    let defects = &world.resource::<Defects>().open;
    let defect = job.defect.and_then(|id| defects.get(&id));
    let player = matches!(job.payer, AccountId::Household(_));
    player && defect.is_some_and(|d| d.owner.as_ref() == Some(&job.payer))
}

/// Im Autopilot, alle 5 Minuten: Für jeden Mangel, von dem er weiß, kommt der Handwerker,
/// sobald das Geld dafür reicht, der älteste zuerst. Mieter sollen nicht warten, bis er reich
/// ist (Notiz 0099). Das gilt auch für das, was der Spieler sich vorgenommen hat, außer er ist
/// gerade dabei.
pub(super) fn autopilot_orders(world: &mut World, now: SimTime) {
    let Some((id, entity)) = player(world).filter(|&(id, _)| is_on_autopilot(world, id)) else {
        return;
    };
    let task = world
        .get::<CurrentTask>(entity)
        .and_then(|t| t.target.as_ref());
    let busy = task.map(|target| target.object_id);
    let open = world.resource::<Defects>().open.values();
    let open: Vec<ObjectId> = open
        .filter(|d| Some(d.object) != busy || own_object(world, id) != busy)
        .filter(|d| is_known(world, d))
        .map(|d| d.object)
        .collect();
    for object in open {
        if world.resource::<CraftJobs>().for_object(object).is_none() {
            // Fehlt das Geld, bleibt es beim Mangel, und er versucht es wieder.
            let _ = order(world, object, false, now);
        }
    }
}

/// Das Haus geht zurück: Seine eigenen Aufträge, für die noch niemand zugeteilt ist, zieht er
/// zurück, nicht aber den für seine Mietwohnung. Alle anderen zahlt, wer sie vergeben hat. Läuft
/// vor `hand_over`: Noch gehören ihm die Mängel.
pub(super) fn withdraw_orders(world: &mut World, payer: &AccountId, now: SimTime) {
    let jobs = world.resource::<CraftJobs>().active.values();
    let queued = jobs.filter(|j| j.payer == *payer && j.status == JobStatus::Queued);
    let queued = queued.filter(|j| is_own_order(world, j));
    let queued: Vec<ObjectId> = queued.map(|j| j.object).collect();
    for object in queued {
        craft::withdraw_queued(world, object, now);
    }
}

impl SimWorld {
    /// Mängel in seinem Haus, von denen er weiß, der älteste zuerst.
    pub fn player_house_defects(&self) -> Vec<HouseDefect> {
        let (world, now) = (self.world(), self.now());
        let Some(house) = house(world) else {
            return Vec::new();
        };
        let jobs = world.resource::<CraftJobs>();
        let open = world.resource::<Defects>().open.values();
        open.filter(|d| is_known(world, d))
            .map(|d| {
                let price = || craft::order_estimate(world, d.object, now).map(|(price, _)| price);
                let state = match jobs.for_object(d.object) {
                    Some(job) => RepairState::Ordered {
                        start: job.quoted_start,
                        fixed: job.status != JobStatus::Queued || job.payer != house.account(),
                    },
                    None if house.own_repair == Some(d.id) => {
                        RepairState::Myself { price: price() }
                    }
                    None => RepairState::Open { price: price() },
                };
                HouseDefect {
                    object: d.object,
                    type_id: d.type_id.clone(),
                    place: d.place,
                    since: d.failed_at,
                    state,
                }
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
