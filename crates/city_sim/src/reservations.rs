//! Slot-Reservierungen (Umsetzungsplan M1, Aufgabe 1.9; Projektplan
//! „Reservierung und Warteschlangen“).
//!
//! Bevor ein Agent zu einem Slot losgeht, reserviert er ihn. Die Reservierung
//! gilt bis zur Ankunft plus [`RESERVATION_TOLERANCE`] und verfällt danach
//! automatisch. Konflikte im selben Tick löst die Aktionswahl
//! (`ai::decide_actions`): früheste geschätzte Ankunft gewinnt, bei Gleichstand
//! die kleinere `AgentId`.
//!
//! Invariante: Eine Reservierung besteht genau so lange, wie ihr Inhaber einen
//! reisenden [`CurrentTask`](crate::execution::CurrentTask) zu diesem Slot hat.
//! Beim Start der Interaktion geht sie in die Belegung
//! (`ObjectState::occupied_slots`) über.

use crate::determinism::StateHasher;
use crate::objects::InteractionError;
use bevy_ecs::prelude::*;
use city_core::{AgentId, ObjectId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Spielraum nach der geschätzten Ankunft, bevor eine Reservierung verfällt
/// (5 Spielminuten).
pub const RESERVATION_TOLERANCE: u64 = 5 * SimTime::TICKS_PER_MINUTE;

/// Ein Slot an einem Smart Object.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SlotKey {
    pub object: ObjectId,
    pub slot: String,
}

impl SlotKey {
    pub fn new(object: ObjectId, slot: impl Into<String>) -> Self {
        Self {
            object,
            slot: slot.into(),
        }
    }
}

/// Reservierung eines Agenten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub key: SlotKey,
    /// Geschätzte Ankunft am Slot.
    pub eta: SimTime,
    /// Ab diesem Tick gilt die Reservierung nicht mehr.
    pub expires_at: SimTime,
}

/// Alle Reservierungen. Gehört zum Zustand und geht in den Hash.
/// Ein Agent hält höchstens eine Reservierung (Ein-Schritt-Tasks in M1).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Reservations {
    by_agent: BTreeMap<AgentId, Reservation>,
    /// Abgeleitet aus `by_agent`: Inhaber je Slot.
    by_slot: BTreeMap<SlotKey, AgentId>,
    /// Abgeleitet aus `by_agent`: Verfallszeitpunkte.
    expiry: BTreeSet<(SimTime, AgentId)>,
}

impl Reservations {
    /// Für den Speicherstand (Notiz 0051), ohne die Indizes.
    pub(crate) fn saved(&self) -> BTreeMap<AgentId, Reservation> {
        let Self {
            by_agent,
            by_slot: _,
            expiry: _,
        } = self;
        by_agent.clone()
    }

    /// Umkehrung von [`Self::saved`].
    pub(crate) fn restored(by_agent: BTreeMap<AgentId, Reservation>) -> Self {
        let by_slot = by_agent.iter().map(|(&a, r)| (r.key.clone(), a)).collect();
        let expiry = by_agent.iter().map(|(&a, r)| (r.expires_at, a)).collect();
        Self {
            by_agent,
            by_slot,
            expiry,
        }
    }

    /// Inhaber der Reservierung eines Slots.
    pub fn holder(&self, key: &SlotKey) -> Option<AgentId> {
        self.by_slot.get(key).copied()
    }

    /// Reservierung eines Agenten.
    pub fn of(&self, agent: AgentId) -> Option<&Reservation> {
        self.by_agent.get(&agent)
    }

    /// Alle Reservierungen, nach `AgentId` sortiert.
    pub fn iter(&self) -> impl Iterator<Item = (AgentId, &Reservation)> {
        self.by_agent.iter().map(|(&a, r)| (a, r))
    }

    pub fn len(&self) -> usize {
        self.by_agent.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_agent.is_empty()
    }

    /// Reserviert `key` für `agent` bis `eta + RESERVATION_TOLERANCE`. Eine
    /// frühere Reservierung des Agenten wird ersetzt. Hält ein anderer Agent
    /// den Slot, bleibt alles unverändert und dessen `AgentId` kommt zurück.
    pub(crate) fn reserve(
        &mut self,
        agent: AgentId,
        key: SlotKey,
        eta: SimTime,
    ) -> Result<(), AgentId> {
        if let Some(holder) = self.holder(&key).filter(|&h| h != agent) {
            return Err(holder);
        }
        self.release(agent);
        let expires_at = eta + RESERVATION_TOLERANCE;
        self.by_slot.insert(key.clone(), agent);
        self.expiry.insert((expires_at, agent));
        self.by_agent.insert(
            agent,
            Reservation {
                key,
                eta,
                expires_at,
            },
        );
        Ok(())
    }

    /// Verschiebt die geschätzte Ankunft (z. B. nach einem Umweg); der Verfall
    /// folgt ihr.
    pub(crate) fn renew(&mut self, agent: AgentId, eta: SimTime) {
        let Some(r) = self.by_agent.get_mut(&agent) else {
            return;
        };
        self.expiry.remove(&(r.expires_at, agent));
        r.eta = eta;
        r.expires_at = eta + RESERVATION_TOLERANCE;
        self.expiry.insert((r.expires_at, agent));
    }

    /// Gibt die Reservierung eines Agenten frei.
    pub(crate) fn release(&mut self, agent: AgentId) -> Option<Reservation> {
        let r = self.by_agent.remove(&agent)?;
        self.by_slot.remove(&r.key);
        self.expiry.remove(&(r.expires_at, agent));
        Some(r)
    }

    /// Frühester Verfallszeitpunkt (für den Ereignissprung).
    pub fn next_expiry(&self) -> Option<SimTime> {
        self.expiry.first().map(|&(t, _)| t)
    }

    /// Inhaber aller bis `now` verfallenen Reservierungen, nach `AgentId`.
    pub(crate) fn expired(&self, now: SimTime) -> Vec<AgentId> {
        let mut out: Vec<AgentId> = self
            .expiry
            .iter()
            .take_while(|&&(t, _)| t <= now)
            .map(|&(_, a)| a)
            .collect();
        out.sort();
        out
    }

    /// Prüft, ob `agent` den Slot benutzen darf: frei oder von ihm selbst
    /// reserviert.
    pub fn check(&self, key: &SlotKey, agent: AgentId) -> Result<(), InteractionError> {
        match self.holder(key) {
            Some(by) if by != agent => Err(InteractionError::SlotReserved {
                slot: key.slot.clone(),
                by,
            }),
            _ => Ok(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_expiry(&mut self, agent: AgentId, expires_at: SimTime) {
        let Some(r) = self.by_agent.get_mut(&agent) else {
            return;
        };
        self.expiry.remove(&(r.expires_at, agent));
        r.expires_at = expires_at;
        self.expiry.insert((expires_at, agent));
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_agent.len() as u64);
        for (agent, r) in &self.by_agent {
            h.write_u64(u64::from(agent.raw()));
            h.write_u64(u64::from(r.key.object.raw()));
            h.write_str(&r.key.slot);
            h.write_u64(r.eta.ticks());
            h.write_u64(r.expires_at.ticks());
        }
    }
}

#[cfg(test)]
mod tests;
