//! Der Morgen des Auszugs (Notiz 0080): Wer räumt oder gekündigt hat, bleibt an dem Tag zu
//! Hause und geht um 08:00 von dort mit dem Koffer zur Tram.
//!
//! Alles folgt aus dem Vertrag ([`ContractStatus::moving_day`]), eigenen Zustand gibt es nicht:
//!
//! - **Keine Schicht** an dem Tag. Im Tagesplan steht dafür Freizeit, und sein Betrieb plant
//!   ohne ihn wie bei einer Krankmeldung, auch mit Vertretung (Notiz 0094).
//! - **Nichts außer Haus**, von dem er nicht bis 08:00 zurück wäre ([`HomeBy`]). Untätige gehen
//!   heim statt spazieren (`crate::pastime`).
//!
//! Der Auszug selbst hängt davon nicht ab: Wer trotzdem nicht zu Hause ist, geht von dort los,
//! wo er ist. Für den Haushalt des Spielers gilt nichts davon; geräumt bleibt er im Viertel
//! (Notiz 0070).

use super::{ContractStatus, Contracts};
use crate::ai::{PlaceIndex, Routes};
use crate::day_plan::DayPlans;
use crate::population::{HouseholdMember, Households};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_core::{AgentId, ContractId, HouseholdId, PlaceId, SimTime};

impl ContractStatus {
    /// Spieltag des Auszugs, an dem der Haushalt zu Hause bleibt. `None` ohne Kündigung und
    /// wenn sie erst am selben Tag kam: Dann ist er vielleicht schon bei der Arbeit.
    pub const fn moving_day(&self) -> Option<u64> {
        let (at, leaves) = match self {
            ContractStatus::Active => return None,
            ContractStatus::Terminated { at, eviction_at } => (at, eviction_at),
            ContractStatus::NoticeByTenant { at, moves_out_at } => (at, moves_out_at),
        };
        if at.day() < leaves.day() {
            Some(leaves.day())
        } else {
            None
        }
    }
}

/// Wann `household` auszieht, wenn er an dem Tag zu Hause bleibt.
fn moves_out_at(world: &World, household: HouseholdId) -> Option<SimTime> {
    let status = world.resource::<Contracts>().of_tenant(household)?.status;
    status.moving_day()?;
    let stays = crate::player::household_of_player(world) == Some(household);
    status.moves_out_at().filter(|_| !stays)
}

/// Auszug von `entity`, wenn er an dem Tag zu Hause bleibt.
pub(crate) fn moving_at(world: &World, entity: Entity) -> Option<SimTime> {
    moves_out_at(world, world.get::<HouseholdMember>(entity)?.0)
}

/// Zieht `entity` am Spieltag `day` aus und hat deshalb keine Schicht?
pub(crate) fn moves_on(world: &World, entity: Entity, day: u64) -> bool {
    moving_at(world, entity).is_some_and(|at| at.day() == day)
}

/// Bis wann jemand vor dem Auszug wieder zu Hause sein muss.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HomeBy {
    at: SimTime,
    home: PlaceId,
}

impl HomeBy {
    /// Gilt ab 24 Stunden vor dem Auszug; so lange dauert nichts.
    pub(crate) fn of(world: &World, entity: Entity, home: Option<PlaceId>) -> Option<Self> {
        let now = world.resource::<Clock>().now;
        let at = moving_at(world, entity)?;
        (at <= now + SimTime::TICKS_PER_DAY).then_some(Self { at, home: home? })
    }

    pub(crate) fn is_at_home(&self, places: &PlaceIndex, place: PlaceId) -> bool {
        place == self.home || places.unit_of(&self.home).contains(&place)
    }

    /// Käme er von `place`, wo er spätestens um `end` fertig ist, zu spät nach Hause?
    pub(crate) fn is_missed(
        &self,
        places: &PlaceIndex,
        routes: &Routes,
        place: PlaceId,
        end: SimTime,
    ) -> bool {
        !self.is_at_home(places, place)
            && (routes.ticks(place, self.home)).is_none_or(|back| end + back > self.at)
    }
}

/// Nimmt `household` am Tag des Auszugs die Schicht aus dem Plan, wenn es den schon gibt.
fn clear_shifts(world: &mut World, household: HouseholdId) -> Vec<(AgentId, u64)> {
    let Some(day) = moves_out_at(world, household).map(SimTime::day) else {
        return Vec::new();
    };
    let members = world.resource::<Households>().0.get(&household);
    let mut members = members.map(|h| h.members.clone()).unwrap_or_default();
    members.sort_unstable();
    members.retain(|id| {
        let entity = world.resource::<AgentIndex>().0.get(id).copied();
        let plans = entity.and_then(|e| world.get_mut::<DayPlans>(e));
        plans.is_some_and(|mut plans| plans.for_day_mut(day).is_some_and(|p| p.take_day_off()))
    });
    members.into_iter().map(|id| (id, day)).collect()
}

/// Direkt nach der Tagesplanung: Wer morgen auszieht, hat morgen keine Schicht. Sein Betrieb
/// baut den Tag erst danach und weiß es dann schon.
pub(crate) fn plan_moving_days(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !crate::day_plan::is_planning(now) {
        return;
    }
    let contracts = world.resource::<Contracts>().active.values();
    let leaving: Vec<HouseholdId> = contracts
        .filter(|c| c.status.moving_day() == Some(now.day() + 1))
        .map(|c| c.tenant)
        .collect();
    for household in leaving {
        clear_shifts(world, household);
    }
}

/// Die Kündigung von `id` kam erst nach der Planung für den Tag des Auszugs: Plan und Betrieb
/// ziehen nach. `from` wie in `business::refresh_derived`.
pub(super) fn on_notice(world: &mut World, id: ContractId, from: SimTime) {
    let household = world.resource::<Contracts>().active[&id].tenant;
    let absent = clear_shifts(world, household);
    if !absent.is_empty() {
        crate::business::staff_absent(world, &absent, from);
    }
}

#[cfg(test)]
mod tests;
