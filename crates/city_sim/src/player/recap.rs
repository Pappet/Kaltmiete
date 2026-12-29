//! Tagesrückblick des Spielers (Notiz 0062): was seit dem letzten Rückblick in seine
//! Kasse kam und hinausging, nach Art, und welche Nachrichten in die Zeit fallen.
//!
//! Ein Zeitraum beginnt mit dem Einzug und endet jedes Mal, wenn der Spieler nach langem
//! Schlaf aufwacht; der letzte endet mit seinem Auszug. Er schließt am Ende des Ticks
//! ([`close_due`]) und enthält alles, was darin noch gebucht wurde: Wer am Zahltag um
//! 08:00 aufwacht, sieht die Miete. Der Zustand steht im [`Ledger`],
//! weil dort jede Buchung ankommt: Der Ringpuffer `Bookings` verdrängt und fehlt im
//! Speicherstand. Ohne Spieler gibt es ihn nicht.

use super::{household_of_player, is_player, mailbox::Mailbox};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, BookingPurpose, Ledger, Party};
use crate::objects::{ActiveInteraction, ObjectCatalog};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{HouseholdId, Money, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Wofür Geld kam oder ging. Nur anhängen: Der Name steht im Speicherstand, die Nummer
/// im Hash. Die Reihenfolge ist auch die der Anzeige.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RecapKind {
    Wage,
    Pension,
    SocialBenefit,
    HousingBenefit,
    BottleDeposit,
    RentDeposit,
    Rent,
    RentArrears,
    Purchase,
    Repair,
    MovingAway,
    Other,
    Gig,
}

impl RecapKind {
    /// Ohne `_`: Eine neue Buchungsart übersetzt erst, wenn sie hier steht.
    pub fn of(purpose: &BookingPurpose) -> Self {
        match purpose {
            BookingPurpose::Wage(_) => Self::Wage,
            BookingPurpose::Pension(_) => Self::Pension,
            BookingPurpose::SocialBenefit => Self::SocialBenefit,
            BookingPurpose::HousingBenefit { .. } => Self::HousingBenefit,
            BookingPurpose::DepositPayout => Self::BottleDeposit,
            BookingPurpose::RentDepositSettlement { .. }
            | BookingPurpose::RentDepositRefund { .. } => Self::RentDeposit,
            BookingPurpose::Rent { late: false, .. } => Self::Rent,
            BookingPurpose::Rent { late: true, .. } => Self::RentArrears,
            BookingPurpose::Purchase { .. } => Self::Purchase,
            BookingPurpose::Repair { .. } | BookingPurpose::CallOut { .. } => Self::Repair,
            BookingPurpose::MovingAway => Self::MovingAway,
            BookingPurpose::Gig => Self::Gig,
            BookingPurpose::StandingOrder(_) | BookingPurpose::Interaction(_) => Self::Other,
            // Nur zwischen Betrieben, Eigentümern und der Außenwelt.
            BookingPurpose::Wholesale { .. }
            | BookingPurpose::Ingredients { .. }
            | BookingPurpose::WalkIn
            | BookingPurpose::Utilities { .. }
            | BookingPurpose::DepositDelivery { .. }
            | BookingPurpose::DepositRefund
            | BookingPurpose::WalkInDrinks
            | BookingPurpose::WalkInDeposit => Self::Other,
        }
    }
}

/// Beträge je Art, alle positiv.
pub type RecapSums = BTreeMap<RecapKind, Money>;

/// Ein Zeitraum nach dem Tick `since`; der erste beginnt mit ihm.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecapPeriod {
    pub since: SimTime,
    /// Kontostand bei `since`.
    pub opening: Money,
    pub income: RecapSums,
    pub expenses: RecapSums,
    /// `id` der ersten Nachricht, die in ihn fällt.
    pub first_message: u64,
}

impl RecapPeriod {
    fn new(since: SimTime, opening: Money, first_message: u64) -> Self {
        Self {
            since,
            opening,
            income: RecapSums::new(),
            expenses: RecapSums::new(),
            first_message,
        }
    }

    /// Einnahmen minus Ausgaben.
    pub fn change(&self) -> Money {
        self.income.values().sum::<Money>() - self.expenses.values().sum::<Money>()
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.since.ticks());
        h.write_u64(self.opening.cents() as u64);
        for sums in [&self.income, &self.expenses] {
            h.write_u64(sums.len() as u64);
            for (kind, sum) in sums {
                h.write_u64(*kind as u64);
                h.write_u64(sum.cents() as u64);
            }
        }
        h.write_u64(self.first_message);
    }
}

/// Ein abgeschlossener Zeitraum: das, was der Rückblick zeigt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedPeriod {
    pub period: RecapPeriod,
    pub until: SimTime,
    /// Kontostand bei `until`.
    pub closing: Money,
    /// `id` der ersten Nachricht danach. Das Postfach kann inzwischen weniger
    /// Nachrichten haben, als dazwischen liegen.
    pub end_message: u64,
}

/// Der laufende und der vorige Zeitraum des Haushalts `household`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recap {
    pub household: HouseholdId,
    pub open: RecapPeriod,
    pub last: Option<ClosedPeriod>,
    /// In diesem Tick aufgewacht: [`close_due`] schließt gleich. Zwischen zwei Ticks nie
    /// gesetzt, deshalb weder im Stand noch im Hash.
    #[serde(skip)]
    due: bool,
}

impl Recap {
    /// Zählt eine gelungene Buchung mit, wenn sie die Kasse betrifft.
    pub(crate) fn count(
        &mut self,
        from: &Party,
        to: &Party,
        amount: Money,
        purpose: &BookingPurpose,
    ) {
        let own = Party::Account(AccountId::Household(self.household));
        let sums = if *to == own {
            &mut self.open.income
        } else if *from == own {
            &mut self.open.expenses
        } else {
            return;
        };
        *sums.entry(RecapKind::of(purpose)).or_default() += amount;
    }

    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.household.raw()));
        self.open.hash_into(h);
        h.write_u64(u64::from(self.last.is_some()));
        if let Some(last) = &self.last {
            last.period.hash_into(h);
            h.write_u64(last.until.ticks());
            h.write_u64(last.closing.cents() as u64);
            h.write_u64(last.end_message);
        }
    }
}

/// Aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecapRules {
    /// Kürzerer Schlaf schließt keinen Zeitraum ab (Ticks).
    pub min_sleep: u64,
}

impl RecapRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let minutes = registry.balance.player.recap_sleep_minutes;
        Self {
            min_sleep: u64::from(minutes) * SimTime::TICKS_PER_MINUTE,
        }
    }
}

/// Beginnt den ersten Zeitraum, falls es einen Spieler und noch keinen gibt: beim Einzug
/// und beim Laden eines Stands von vor dem Rückblick.
pub(crate) fn begin(world: &mut World, now: SimTime) {
    let Some(household) = household_of_player(world) else {
        return;
    };
    let first_message = world.resource::<Mailbox>().next_id;
    let mut ledger = world.resource_mut::<Ledger>();
    if ledger.recap.is_none()
        && let Some(balance) = ledger.balance(&AccountId::Household(household))
    {
        ledger.recap = Some(Recap {
            household,
            open: RecapPeriod::new(now, balance, first_message),
            last: None,
            due: false,
        });
    }
}

/// Die Interaktion `active` von `entity` ist zu Ende, regulär oder abgebrochen. War es
/// langer Schlaf des Spielers, schließt der Zeitraum am Ende des Ticks. Dass der Zeitraffer hält, genügt
/// nicht: Dabei schläft er weiter.
pub(crate) fn interaction_ended(
    world: &mut World,
    entity: Entity,
    active: &ActiveInteraction,
    now: SimTime,
) {
    if !is_player(world, entity) {
        return;
    }
    let catalog = &world.resource::<ObjectCatalog>().interactions;
    let sleep = catalog.get(&active.interaction_id);
    let slept = now.ticks().saturating_sub(active.started_at.ticks());
    if sleep.is_some_and(|i| i.ends_before_work)
        && slept >= world.resource::<RecapRules>().min_sleep
        && let Some(household) = household_of_player(world)
    {
        let recap = world.resource_mut::<Ledger>().into_inner().recap.as_mut();
        if let Some(recap) = recap.filter(|r| r.household == household) {
            recap.due = true;
        }
    }
}

/// Wartet ein Zeitraum auf [`close_due`]?
pub(crate) fn is_due(ledger: Res<Ledger>) -> bool {
    ledger.recap.as_ref().is_some_and(|r| r.due)
}

/// Letztes System des Ticks, nach Zahltag und Miete: schließt, wenn er darin aufgewacht ist.
/// Kam die Räumung dazwischen, hat [`close`] schon alles in einem Zeitraum.
pub(crate) fn close_due(world: &mut World) {
    let recap = world.resource::<Ledger>().recap.as_ref();
    if let Some(household) = recap.filter(|r| r.due).map(|r| r.household) {
        let now = world.resource::<Clock>().now;
        close(world, household, now);
    }
}

/// Schließt den laufenden Zeitraum von `household` und beginnt den nächsten. Für andere
/// Haushalte passiert nichts.
pub(crate) fn close(world: &mut World, household: HouseholdId, now: SimTime) {
    let end_message = world.resource::<Mailbox>().next_id;
    let mut ledger = world.resource_mut::<Ledger>();
    let closing = ledger.balance(&AccountId::Household(household));
    let recap = ledger.recap.as_mut().filter(|r| r.household == household);
    let (Some(recap), Some(closing)) = (recap, closing) else {
        return;
    };
    recap.due = false;
    let next = RecapPeriod::new(now, closing, end_message);
    let period = std::mem::replace(&mut recap.open, next);
    debug_assert_eq!(
        period.opening + period.change(),
        closing,
        "eine Änderung der Kasse fehlt im Rückblick"
    );
    recap.last = Some(ClosedPeriod {
        period,
        until: now,
        closing,
        end_message,
    });
}

impl SimWorld {
    /// Laufender und voriger Zeitraum des Spielers; bleibt nach einer Räumung lesbar.
    pub fn player_recap(&self) -> Option<&Recap> {
        self.ledger().recap.as_ref()
    }
}

#[cfg(test)]
mod tests;
