//! Reservierungen von Slots und Gegenständen (Umsetzungsplan M1, Aufgabe 1.9;
//! Projektplan „Reservierung und Warteschlangen“; Gegenstände: Issue #79).
//!
//! Bevor ein Agent zu einem Slot losgeht, reserviert er ihn. Die Reservierung
//! gilt bis zur Ankunft plus [`RESERVATION_TOLERANCE`] und verfällt danach
//! automatisch. Konflikte im selben Tick löst die Aktionswahl
//! (`ai::decide_actions`): früheste geschätzte Ankunft gewinnt, bei Gleichstand
//! die kleinere `AgentId`.
//!
//! Invariante für Slots: Eine Reservierung besteht genau so lange, wie ihr
//! Inhaber einen reisenden [`CurrentTask`](crate::execution::CurrentTask) zu
//! diesem Slot hat. Beim Start der Interaktion geht sie in die Belegung
//! (`ObjectState::occupied_slots`) über.
//!
//! Invariante für Gegenstände: Nur `item.pick_up` reserviert. Der Inhaber
//! reist zu genau diesem Gegenstand oder hebt ihn gerade auf
//! (`ActiveInteraction::item`). Ein Gegenstand kennt keine Belegung, deshalb
//! bleibt die Reservierung beim Aufheben bestehen, mit
//! `expires_at == ends_at + RESERVATION_TOLERANCE`; Abschluss, Abbruch und
//! Entfernen geben sie frei. Andere Interaktionen mit einem Gegenstand reisen
//! ohne Reservierung.

use crate::determinism::StateHasher;
use crate::objects::{InteractionError, ObjectCatalog};
use crate::tasks::StepTarget;
use bevy_ecs::prelude::*;
use city_content::item_effect;
use city_core::rules::Effect;
use city_core::{AgentId, ItemId, ObjectId, SimTime};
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

/// Was reserviert ist: ein Slot oder ein einzelner Gegenstand (Issue #79).
/// Varianten nur anhängen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReservationKey {
    Slot(SlotKey),
    Item(ItemId),
}

impl ReservationKey {
    /// Was ein Agent vor dem Weg zu `target` reserviert: den Slot, beim
    /// Aufheben den Gegenstand. `None` bei jeder anderen Interaktion mit
    /// einem Gegenstand.
    pub(crate) fn of(world: &World, target: &StepTarget) -> Option<Self> {
        let Some(item) = target.item else {
            return Some(SlotKey::new(target.object_id, target.slot.clone()).into());
        };
        let interactions = &world.resource::<ObjectCatalog>().interactions;
        interactions
            .get(&target.interaction_id)
            .is_some_and(|i| item_effect(i) == Some(&Effect::PickUpItem))
            .then_some(Self::Item(item))
    }

    /// Objekt des Slots; `None` bei einem Gegenstand.
    pub fn object(&self) -> Option<ObjectId> {
        match self {
            Self::Slot(slot) => Some(slot.object),
            Self::Item(_) => None,
        }
    }

    fn hash_into(&self, h: &mut StateHasher) {
        match self {
            Self::Slot(slot) => {
                h.write_u64(u64::from(slot.object.raw()));
                h.write_str(&slot.slot);
            }
            Self::Item(item) => hash_item_target(*item, h),
        }
    }
}

impl From<SlotKey> for ReservationKey {
    fn from(key: SlotKey) -> Self {
        Self::Slot(key)
    }
}

impl From<ItemId> for ReservationKey {
    fn from(item: ItemId) -> Self {
        Self::Item(item)
    }
}

/// Kennung im Hash, dass ein Gegenstand folgt. Liegt über jeder `u32`-ID, die
/// sonst an dieser Stelle steht.
const ITEM_TARGET_TAG: u64 = 1 << 40;

/// Schreibt einen Gegenstand als Ziel oder Reservierung in den Hash. Ohne
/// Gegenstand schreiben die Aufrufer nichts.
pub(crate) fn hash_item_target(item: ItemId, h: &mut StateHasher) {
    h.write_u64(ITEM_TARGET_TAG);
    h.write_u64(u64::from(item.raw()));
}

/// Reservierung eines Agenten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub key: ReservationKey,
    /// Geschätzte Ankunft am Slot oder Gegenstand.
    pub eta: SimTime,
    /// Ab diesem Tick gilt die Reservierung nicht mehr.
    pub expires_at: SimTime,
}

/// Alle Reservierungen. Gehört zum Zustand und geht in den Hash.
/// Ein Agent hält höchstens eine Reservierung (Ein-Schritt-Tasks in M1).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Reservations {
    by_agent: BTreeMap<AgentId, Reservation>,
    /// Abgeleitet aus `by_agent`: Inhaber je Slot oder Gegenstand.
    by_key: BTreeMap<ReservationKey, AgentId>,
    /// Abgeleitet aus `by_agent`: Verfallszeitpunkte.
    expiry: BTreeSet<(SimTime, AgentId)>,
}

impl Reservations {
    /// Für den Speicherstand (Notiz 0051), ohne die Indizes.
    pub(crate) fn saved(&self) -> BTreeMap<AgentId, Reservation> {
        let Self {
            by_agent,
            by_key: _,
            expiry: _,
        } = self;
        by_agent.clone()
    }

    /// Umkehrung von [`Self::saved`].
    pub(crate) fn restored(by_agent: BTreeMap<AgentId, Reservation>) -> Self {
        let by_key = by_agent.iter().map(|(&a, r)| (r.key.clone(), a)).collect();
        let expiry = by_agent.iter().map(|(&a, r)| (r.expires_at, a)).collect();
        Self {
            by_agent,
            by_key,
            expiry,
        }
    }

    /// Inhaber der Reservierung eines Slots oder Gegenstands.
    pub fn holder(&self, key: &ReservationKey) -> Option<AgentId> {
        self.by_key.get(key).copied()
    }

    /// [`Self::holder`] für einen Slot, ohne einen Schlüssel anzulegen.
    pub(crate) fn slot_holder(&self, object: ObjectId, slot: &str) -> Option<AgentId> {
        // Der leere Name ist der kleinste Schlüssel des Objekts.
        let first = ReservationKey::from(SlotKey::new(object, String::new()));
        self.by_key
            .range(first..)
            .map_while(|(key, &agent)| match key {
                ReservationKey::Slot(key) if key.object == object => Some((key, agent)),
                _ => None,
            })
            .find_map(|(key, agent)| (key.slot == slot).then_some(agent))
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
    /// frühere Reservierung des Agenten wird ersetzt. Hält sie ein anderer
    /// Agent, bleibt alles unverändert und dessen `AgentId` kommt zurück.
    pub(crate) fn reserve(
        &mut self,
        agent: AgentId,
        key: impl Into<ReservationKey>,
        eta: SimTime,
    ) -> Result<(), AgentId> {
        let key = key.into();
        if let Some(holder) = self.holder(&key).filter(|&h| h != agent) {
            return Err(holder);
        }
        self.release(agent);
        let expires_at = eta + RESERVATION_TOLERANCE;
        self.by_key.insert(key.clone(), agent);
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
        self.by_key.remove(&r.key);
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

    /// Prüft, ob `agent` den Slot oder Gegenstand benutzen darf: frei oder
    /// von ihm selbst reserviert.
    pub fn check(&self, key: &ReservationKey, agent: AgentId) -> Result<(), InteractionError> {
        match self.holder(key) {
            Some(by) if by != agent => Err(match key {
                ReservationKey::Slot(key) => InteractionError::SlotReserved {
                    slot: key.slot.clone(),
                    by,
                },
                ReservationKey::Item(item) => InteractionError::ItemReserved { item: *item, by },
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
            r.key.hash_into(h);
            h.write_u64(r.eta.ticks());
            h.write_u64(r.expires_at.ticks());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
