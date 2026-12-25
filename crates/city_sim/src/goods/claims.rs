//! Ansprüche auf herrenloses Leergut (Issue #79, Notiz 0046): Wer sammelt,
//! nimmt erst am Ende. Bis dahin sind seine Posten für alle anderen gesperrt.
//!
//! Keine [`Reservations`]: Davon gibt es je Agent eine, sie gilt einem Ziel und
//! verfällt. Ein Anspruch lebt genau so lange wie die Interaktion, die ihn
//! gesetzt hat; ihr Ende steht nur in `ActiveInteraction::ends_at`.

use crate::determinism::StateHasher;
use crate::objects::{ActiveInteraction, ObjectCatalog};
use crate::reservations::{ReservationKey, Reservations};
use crate::scheduler::AgentIndex;
use bevy_ecs::prelude::*;
use city_core::rules::CollectScope;
use city_core::{AgentId, ItemId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Anspruch eines Agenten, solange er sammelt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// Die Posten in der Reihenfolge des Plans. Leer nur beim Absuchen eines
    /// Raums (`CollectScope::Place`), in dem nichts zu holen war.
    pub items: Vec<ItemId>,
    /// Beginn; `ActiveInteraction::started_at` steht nicht im Hash.
    pub from: SimTime,
}

/// Alle laufenden Ansprüche. Zustand der Simulation: im Hash und im
/// Speicherstand (Notiz 0051).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemClaims(pub(crate) BTreeMap<AgentId, Claim>);

impl ItemClaims {
    pub fn of(&self, agent: AgentId) -> Option<&Claim> {
        self.0.get(&agent)
    }

    /// Wer den Posten beansprucht. Ansprüche gibt es wenige und kurz, deshalb
    /// kein Index.
    pub fn holder(&self, item: ItemId) -> Option<AgentId> {
        let mut all = self.0.iter();
        all.find(|(_, claim)| claim.items.contains(&item))
            .map(|(&agent, _)| agent)
    }

    pub(crate) fn claim(&mut self, agent: AgentId, items: Vec<ItemId>, from: SimTime) {
        debug_assert!(items.iter().all(|&item| self.holder(item).is_none()));
        let previous = self.0.insert(agent, Claim { items, from });
        debug_assert!(previous.is_none(), "{agent} sammelt schon: {previous:?}");
    }

    pub(crate) fn release(&mut self, agent: AgentId) -> Option<Claim> {
        self.0.remove(&agent)
    }

    /// Nimmt Posten, die es nicht mehr gibt, aus allen Ansprüchen. Wer nur sie
    /// beanspruchte, sucht mit leerem Anspruch weiter.
    pub(crate) fn forget(&mut self, gone: &[ItemId]) {
        for claim in self.0.values_mut() {
            claim.items.retain(|item| !gone.contains(item));
        }
    }

    /// Kürzt den Anspruch bei einem Abbruch zur Zeit `now` auf den Anteil der
    /// verstrichenen Zeit bis `ends_at`, abgerundet und in der Reihenfolge des
    /// Plans. `false`, wenn nichts davon übrig bleibt.
    pub(crate) fn cut(&mut self, agent: AgentId, now: SimTime, ends_at: SimTime) -> bool {
        let Some(claim) = self.0.get_mut(&agent) else {
            return false;
        };
        let whole = ends_at.ticks().saturating_sub(claim.from.ticks());
        let passed = now.ticks().saturating_sub(claim.from.ticks()).min(whole);
        let n = (claim.items.len() as u64 * passed)
            .checked_div(whole)
            .unwrap_or(0);
        claim.items.truncate(n as usize);
        !claim.items.is_empty()
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (agent, claim) in &self.0 {
            h.write_u64(u64::from(agent.raw()));
            h.write_u64(claim.from.ticks());
            h.write_u64(claim.items.len() as u64);
            for item in &claim.items {
                h.write_u64(u64::from(item.raw()));
            }
        }
    }
}

/// Sperren auf einzelnen Posten: Ansprüche und Reservierungen. Die einzige
/// Stelle, die beide kennt; `item_actions::locked_by` fragt hier.
#[derive(Clone, Copy, Debug)]
pub struct Locks<'a> {
    claims: &'a ItemClaims,
    reservations: &'a Reservations,
}

impl<'a> Locks<'a> {
    pub(crate) fn of(world: &'a World) -> Self {
        Self {
            claims: world.resource::<ItemClaims>(),
            reservations: world.resource::<Reservations>(),
        }
    }

    pub(crate) fn holder(&self, item: ItemId) -> Option<AgentId> {
        self.claims
            .holder(item)
            .or_else(|| self.reservations.holder(&ReservationKey::Item(item)))
    }

    /// Darf `agent` den Posten einsammeln? Wer schon einen Anspruch hat, bekommt
    /// genau den: So nimmt der Abschluss, was der Start versprach.
    pub(crate) fn allows(&self, agent: AgentId, item: ItemId) -> bool {
        match self.claims.of(agent) {
            Some(claim) => claim.items.contains(&item),
            None => self.holder(item).is_none_or(|by| by == agent),
        }
    }
}

/// Widersprüche allein im Zustand: Wer beansprucht, tut gerade etwas, und jeder
/// Posten ist da, herrenlos und nur für ihn gesperrt.
pub(super) fn broken_claims(world: &World) -> Vec<String> {
    let agents = &world.resource::<AgentIndex>().0;
    let items = world.resource::<super::Items>();
    let claims = world.resource::<ItemClaims>();
    let locks = Locks::of(world);
    let mut found = Vec::new();
    for (&agent, claim) in &claims.0 {
        let busy = agents
            .get(&agent)
            .is_some_and(|&entity| world.get::<ActiveInteraction>(entity).is_some());
        if !busy {
            found.push(format!("Anspruch von {agent}, der nichts tut"));
        }
        for (i, &item) in claim.items.iter().enumerate() {
            match items.get(item) {
                None => found.push(format!("{agent} beansprucht {item}, den es nicht gibt")),
                Some(post) if post.owner.is_some() => {
                    found.push(format!("{agent} beansprucht {item} mit Eigentümer"));
                }
                Some(_) => {}
            }
            let reserved = locks.reservations.holder(&ReservationKey::Item(item));
            let twice = claims.holder(item) != Some(agent) || claim.items[..i].contains(&item);
            if twice || reserved.is_some() {
                found.push(format!("{item} ist mehrfach gesperrt"));
            }
        }
    }
    found
}

/// Widersprüche zwischen Zustand und Content: Einen Anspruch hat genau, wer eine
/// Interaktion mit `CollectDeposit` ausführt. An einem Behälter hat er Posten.
pub(crate) fn mismatched_claims(world: &World) -> Vec<String> {
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let claims = world.resource::<ItemClaims>();
    let mut found = Vec::new();
    for (&agent, &entity) in &world.resource::<AgentIndex>().0 {
        let scope = world
            .get::<ActiveInteraction>(entity)
            .and_then(|active| interactions.get(&active.interaction_id))
            .and_then(city_content::collect_scope);
        let claim = claims.of(agent);
        if scope.is_some() != claim.is_some() {
            let what = if scope.is_some() { "ohne" } else { "nur mit" };
            found.push(format!("{agent} sammelt {what} Anspruch"));
        }
        if scope == Some(CollectScope::Container) && claim.is_some_and(|c| c.items.is_empty()) {
            found.push(format!("Anspruch von {agent} ohne Posten"));
        }
    }
    found
}
