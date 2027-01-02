//! Rechnungen des Handwerkers an den Spieler (Notiz 0097): Eine Reparatur ist nie umsonst, aber er
//! zahlt erst danach und entscheidet innerhalb der Frist selbst, wann.
//!
//! - **Rechnung** ([`issue`]): mit der fertigen Reparatur, für jeden Auftrag auf sein Konto, auch
//!   für seine Mietwohnung.
//! - **Zahlen** ([`pay`]): von überall, so viel, wie da ist.
//! - **Nach der Frist** ([`collect`]): Täglich um 08:00 wird abgebucht, was über dem Grundbedarf
//!   liegt. Was nach der ersten Abbuchung offen bleibt, kostet einmal eine Mahngebühr wie bei der
//!   Miete; auch sie bekommt der Handwerker.
//! - **Im Autopilot** ([`autopilot_pays`]) zahlt er, sobald das Geld für die ganze Rechnung da ist,
//!   nach der Frist mit allem, was er hat.
//! - **Auf Pump** ([`check`]): Ohne das Geld nimmt der Handwerker nur so viele Aufträge an, dass
//!   höchstens `estate.max_unpaid_repairs` zugleich offen sind, und gar keinen, solange eine
//!   Rechnung überfällig ist.

use super::{Estate, EstateRules};
use crate::craft::{CraftJobs, Job, JobId, OrderError};
use crate::economy::{AccountId, BookingPurpose, Ledger, PAYDAY_OFFSET_TICKS, Party};
use crate::player::interact::PlayerEventKind;
use crate::player::mailbox::{self, MessageKind};
use crate::player::{Player, household_of_player, is_on_autopilot, job};
use crate::rent;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_core::{FlowCategory, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};

/// Eine Rechnung, auf der noch etwas offen ist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bill {
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    pub amount: Money,
    /// Samt Mahngebühr.
    pub open: Money,
    /// Mahngebühr, höchstens einmal je Rechnung.
    pub fee: Money,
    pub issued: SimTime,
    /// Bis dahin zahlt er, wann er will; immer 08:00.
    pub due: SimTime,
}

/// Konto des Spielers.
fn account(world: &World) -> Option<AccountId> {
    household_of_player(world).map(AccountId::Household)
}

fn is_player(world: &World, payer: &AccountId) -> bool {
    matches!(payer, AccountId::Household(_)) && account(world).as_ref() == Some(payer)
}

/// Erster Termin um 08:00, zu dem `days` volle Tage vergangen sind.
fn due(now: SimTime, days: u32) -> SimTime {
    let earliest = now + u64::from(days) * SimTime::TICKS_PER_DAY;
    let morning = SimTime::at(earliest.day(), 8, 0);
    if earliest <= morning {
        morning
    } else {
        morning + SimTime::TICKS_PER_DAY
    }
}

/// Schreibt die Rechnung zum erledigten Auftrag `job`, wenn der Spieler ihn zahlt.
pub(crate) fn issue(world: &mut World, job: &Job, now: SimTime) -> bool {
    if !is_player(world, &job.payer) {
        return false;
    }
    let amount = job.price.total();
    let due = due(now, world.resource::<EstateRules>().0.bill_days);
    let bill = Bill {
        object: job.object,
        type_id: job.type_id.clone(),
        place: job.place,
        amount,
        open: amount,
        fee: Money::ZERO,
        issued: now,
        due,
    };
    let message = MessageKind::RepairBill {
        job: job.id,
        type_id: bill.type_id.clone(),
        place: bill.place,
        amount,
        due,
    };
    world.resource_mut::<Estate>().bills.insert(job.id, bill);
    mailbox::deliver(world, now, message);
    true
}

/// Kam zu `object` eben eine Rechnung? Sie sagt schon, dass es repariert ist.
pub(crate) fn just_issued(world: &World, object: ObjectId, now: SimTime) -> bool {
    let mut bills = world.resource::<Estate>().bills.values();
    bills.any(|bill| bill.object == object && bill.issued == now)
}

/// Nimmt der Handwerker einen Auftrag über `price` auf `payer` an, der nach allen Aufträgen noch
/// `free` auf dem Konto hat? Andere als der Spieler zahlen wie immer gleich. `credit`: Der Spieler
/// bestellt von Hand und darf später zahlen.
pub(crate) fn check(
    world: &World,
    payer: &AccountId,
    (free, price): (Money, Money),
    credit: bool,
) -> Result<(), OrderError> {
    let covered = |free: Money| {
        if free < price {
            Err(OrderError::InsufficientFunds)
        } else {
            Ok(())
        }
    };
    if !is_player(world, payer) {
        return covered(free);
    }
    let bills = &world.resource::<Estate>().bills;
    let now = world.resource::<Clock>().now;
    if bills.values().any(|bill| now > bill.due) {
        return Err(OrderError::Overdue);
    }
    let open: Money = bills.values().map(|bill| bill.open).sum();
    let jobs = world.resource::<CraftJobs>().active.values();
    let unpaid = bills.len() + jobs.filter(|job| job.payer == *payer).count();
    let most = world.resource::<EstateRules>().0.max_unpaid_repairs as usize;
    if credit && unpaid < most {
        return Ok(());
    }
    covered(free - open)
}

/// Zahlt bis zu `limit` auf die Rechnung und liefert, was gezahlt ist und offen bleibt.
fn book(world: &mut World, id: JobId, limit: Money, now: SimTime) -> (Money, Money) {
    let (Some(from), Some(bill)) = (
        account(world),
        world.resource::<Estate>().bills.get(&id).cloned(),
    ) else {
        return (Money::ZERO, Money::ZERO);
    };
    let amount = bill.open.min(limit);
    let to = Party::OutsideWorld(FlowCategory::CraftServices);
    let purpose = BookingPurpose::Repair {
        job: id,
        object: bill.object,
    };
    if !rent::book(world, now, from.clone(), to, amount, purpose) {
        return (Money::ZERO, bill.open);
    }
    let bills = &mut world.resource_mut::<Estate>().into_inner().bills;
    let open = bill.open - amount;
    if open == Money::ZERO {
        bills.remove(&id);
    } else if let Some(bill) = bills.get_mut(&id) {
        bill.open = open;
    }
    crate::goods::funds_changed(world, &from);
    (amount, open)
}

fn funds(world: &World) -> Money {
    let balance = account(world).and_then(|a| world.resource::<Ledger>().balance(&a));
    balance.unwrap_or_default()
}

/// Er zahlt die Rechnung von Hand, so weit das Geld reicht, und bekommt eine Antwort.
pub(crate) fn pay(world: &mut World, id: JobId, now: SimTime) {
    let (paid, open) = book(world, id, funds(world), now);
    job::reply(world, PlayerEventKind::BillPaid { paid, open });
}

fn on_autopilot(world: &World) -> bool {
    let player = world.get_resource::<Player>();
    player.is_some_and(|player| is_on_autopilot(world, player.id))
}

/// Im Autopilot, alle 5 Minuten: zahlt jede Rechnung, für die das Geld ganz reicht, die älteste
/// zuerst. Er bestellt nur mit Deckung, also meist gleich: So fehlt es nicht am Zahltag.
pub(super) fn autopilot_pays(world: &mut World, now: SimTime) {
    if world.resource::<Estate>().bills.is_empty() || !on_autopilot(world) {
        return;
    }
    let bills = world.resource::<Estate>().bills.iter();
    let open: Vec<(JobId, Money)> = bills.map(|(&id, bill)| (id, bill.open)).collect();
    for (id, open) in open {
        if funds(world) >= open {
            book(world, id, open, now);
        }
    }
}

/// Um 08:00: bucht überfällige Rechnungen ab, die älteste zuerst. Was fehlt, versucht der nächste
/// Morgen. Am Ende der Frist, also einmal je Rechnung, kommen Mahngebühr und Post dazu.
pub(super) fn collect(world: &mut World, now: SimTime) {
    debug_assert_eq!(now.tick_of_day(), PAYDAY_OFFSET_TICKS);
    let Some(household) = household_of_player(world) else {
        return;
    };
    let bills = world.resource::<Estate>().bills.iter();
    let due: Vec<JobId> = bills
        .filter(|(_, b)| now >= b.due)
        .map(|(&id, _)| id)
        .collect();
    let autopilot = on_autopilot(world);
    for id in due {
        let limit = if autopilot {
            funds(world)
        } else {
            rent::payable(world, household)
        };
        book(world, id, limit, now);
        let percent = i64::from(world.resource::<EstateRules>().0.bill_late_fee_percent);
        let bills = &mut world.resource_mut::<Estate>().into_inner().bills;
        if let Some(bill) = bills.get_mut(&id).filter(|bill| bill.due == now) {
            bill.fee = bill.open.percent(percent);
            bill.open += bill.fee;
            let message = MessageKind::BillOverdue {
                job: id,
                type_id: bill.type_id.clone(),
                place: bill.place,
                open: bill.open,
                fee: bill.fee,
            };
            mailbox::deliver(world, now, message);
        }
    }
}

impl SimWorld {
    /// Offene Rechnungen des Handwerkers, die älteste zuerst.
    pub fn player_bills(&self) -> impl Iterator<Item = (JobId, &Bill)> {
        let bills = self.world().resource::<Estate>().bills.iter();
        bills.map(|(&id, bill)| (id, bill))
    }
}

#[cfg(test)]
pub(crate) mod tests;
