//! Was der Spieler von seinen Mietern hört (5.5, Notiz 0100).
//!
//! Minderung, Zufriedenheit, Kündigung und Auszug rechnen `satisfaction` und `rent` für jeden
//! Vermieter gleich. Hier entsteht nur die Post dazu, je Schritt ein Brief:
//!
//! 1. Der Mieter meldet den Mangel (`MessageKind::HouseDefect`, 5.3).
//! 2. Er zahlt deshalb weniger ([`MessageKind::RentReduced`]), einmal je Mangel.
//! 3. Er denkt an Auszug ([`MessageKind::TenantUnhappy`]): am ersten Tag unter der Schwelle.
//! 4. Ihm oder durch ihn ist gekündigt ([`MessageKind::TenantLeaves`]).
//! 5. Er ist weg, die Kaution ist abgerechnet ([`MessageKind::TenantMovedOut`]).

use super::estate::Estate;
use super::mailbox::{self, Mailbox, MessageKind};
use crate::rent::{Contract, ContractStatus, Contracts, EndCause, RentEventKind};
use crate::satisfaction::{Satisfaction, SatisfactionRules, reduction};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_core::{ContractId, SimTime};

/// Vertrag `id`, wenn der Spieler der Vermieter ist, auch ein eben beendeter.
fn let_by_player(world: &World, id: ContractId) -> Option<&Contract> {
    let house = world.resource::<Estate>().house.as_ref()?;
    let contracts = world.resource::<Contracts>();
    let contract = contracts.active.get(&id);
    let contract = contract.or_else(|| contracts.ended.get(&id))?;
    (contract.landlord == house.account() && contract.tenant != house.owner).then_some(contract)
}

/// Ereignis eines Mietvertrags in seinem Haus.
pub(super) fn note_rent(world: &mut World, id: ContractId, event: &RentEventKind, now: SimTime) {
    let Some(contract) = let_by_player(world, id) else {
        return;
    };
    let unit = contract.unit.0.clone();
    let kind = match *event {
        RentEventKind::Charged { charge, .. } if charge.reduction.is_positive() => {
            let Some((defect, type_id)) = reduction::cause(world, contract, now) else {
                debug_assert!(false, "Minderung ohne Mangel");
                return;
            };
            let messages = &world.resource::<Mailbox>().messages;
            let told = messages.iter().any(|m| {
                matches!(m.kind, MessageKind::RentReduced { contract, defect: of, .. }
                    if contract == id && of == defect)
            });
            if told {
                return;
            }
            MessageKind::RentReduced {
                contract: id,
                unit,
                defect,
                type_id,
                amount: charge.reduction,
            }
        }
        RentEventKind::NoticeByTenant { moves_out_at, .. } => MessageKind::TenantLeaves {
            contract: id,
            unit,
            moves_out_at,
            cause: EndCause::TenantNotice,
        },
        RentEventKind::Terminated { eviction_at, .. } => MessageKind::TenantLeaves {
            contract: id,
            unit,
            moves_out_at: eviction_at,
            cause: EndCause::Eviction,
        },
        RentEventKind::Ended {
            cause,
            from_deposit,
            refund,
            written_off,
            ..
        } => MessageKind::TenantMovedOut {
            contract: id,
            unit,
            cause,
            from_deposit,
            refund,
            written_off,
        },
        _ => return,
    };
    mailbox::deliver(world, now, kind);
}

/// Der Vertrag `id` ist eben bewertet. Beim ersten Tag in Folge unter der Schwelle warnt ein
/// Brief: Jetzt hilft eine schnelle Reparatur noch.
pub(crate) fn note_rated(world: &mut World, id: ContractId, now: SimTime) {
    let low_days = world.resource::<Satisfaction>().0.get(&id);
    if low_days.is_some_and(|tenant| tenant.low_days == 1) {
        warn(world, id, now);
    }
}

fn warn(world: &mut World, id: ContractId, now: SimTime) {
    let rules = world.resource::<SatisfactionRules>().balance;
    let tenant = world.resource::<Satisfaction>().0.get(&id);
    let Some(low_days) = tenant.map(|t| t.low_days).filter(|&days| days > 0) else {
        return;
    };
    let Some(contract) = let_by_player(world, id) else {
        return;
    };
    if contract.status.moves_out_at().is_some() {
        return;
    }
    let left = rules.notice_after_days.saturating_sub(low_days);
    let kind = MessageKind::TenantUnhappy {
        contract: id,
        unit: contract.unit.0.clone(),
        notice_at: now + u64::from(left) * SimTime::TICKS_PER_DAY,
    };
    mailbox::deliver(world, now, kind);
}

/// Er hat das Haus gekauft: Was seine Mieter schon vorhaben, erfährt er gleich.
pub(super) fn note_bought(world: &mut World) {
    let now = world.resource::<Clock>().now;
    let ids: Vec<ContractId> = world
        .resource::<Contracts>()
        .active
        .keys()
        .copied()
        .collect();
    for id in ids {
        let Some(contract) = let_by_player(world, id) else {
            continue;
        };
        let (moves_out_at, cause) = match contract.status {
            ContractStatus::Active => {
                warn(world, id, now);
                continue;
            }
            ContractStatus::NoticeByTenant { moves_out_at, .. } => {
                (moves_out_at, EndCause::TenantNotice)
            }
            ContractStatus::Terminated { eviction_at, .. } => (eviction_at, EndCause::Eviction),
        };
        let kind = MessageKind::TenantLeaves {
            contract: id,
            unit: contract.unit.0.clone(),
            moves_out_at,
            cause,
        };
        mailbox::deliver(world, now, kind);
    }
}

#[cfg(test)]
pub(crate) mod tests;
