//! Mehrpersonen-Interaktionen (Umsetzungsplan M2, Aufgabe 2.2, Issue #48;
//! Projektplan „Smart Objects und Interaktionsvertrag“).
//!
//! Eine Interaktion mit mehreren Akteuren (z. B. `counter.handover`: Kundin
//! und Personal) beginnt erst, wenn alle Pflicht-Slots besetzt sind. Wer
//! zuerst kommt, belegt seinen Slot und wartet höchstens `partner_wait`
//! (`balance.ron`, Abschnitt `queues`); der Beitritt, der den letzten Slot
//! füllt, startet die Interaktion für alle mit einem gemeinsamen Ende
//! (`objects::start_or_join`).
//!
//! - **Dauer:** genau einmal aus dem `AgentRng` des Agenten gezogen, dessen
//!   Beitritt die Slots vervollständigt. Wer wartet, zieht nichts.
//! - **Ende:** das Minimum der Klemmen je Mitglied (Wecker, Weckreiz,
//!   Feierabend). Alle Mitglieder enden im selben Tick.
//! - **Effekte:** Bedürfnisse wirken auf jeden Akteur, Objekt- und
//!   Geldeffekte genau einmal beim Mitglied im ersten Slot der Akteurliste.
//! - **Abbruch:** Verlässt ein Mitglied eine laufende Interaktion vorzeitig,
//!   brechen alle anderen im selben Tick mit „Mitakteur fehlt“ ab, ohne
//!   Malus ([`leave_joint`], ohne Rekursion). Verlässt jemand einen noch nicht
//!   gestarteten Joint, warten die anderen bis zu ihrer eigenen Frist.
//!
//! Mehrpersonen-Interaktionen sind keine impliziten Kandidaten der
//! Aktionswahl und werden bei der Auflösung über einen Tag übersprungen;
//! erreichbar sind sie über `Interact` mit ihrer ID.

use crate::determinism::StateHasher;
use crate::execution::{AbortReason, CurrentTask, abort_task};
use crate::objects::{ObjectIndex, ObjectState, cancel_interaction};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{ExecutionMode, QueueBalance, Registry};
use city_core::{AgentId, ObjectId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Regeln für Warteschlangen und Mehrpersonen-Interaktionen aus
/// `balance.ron` (Abschnitt `queues`). Konfiguration, nicht im Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct QueueRules(pub QueueBalance);

impl QueueRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.queues)
    }

    /// Höchste Wartezeit am Slot auf fehlende Mitakteure in Ticks.
    pub fn partner_wait_ticks(&self) -> u64 {
        u64::from(self.0.partner_wait_minutes) * SimTime::TICKS_PER_MINUTE
    }
}

/// Schlüssel eines Joints: Objekt und Interaktion.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JointKey {
    pub object: ObjectId,
    pub interaction: String,
}

/// Ein Mitglied eines Joints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JointMember {
    pub agent: AgentId,
    /// Ausführungsmodus je Akteur (M4: Der Spieler spielt nur seinen Anteil).
    pub mode: ExecutionMode,
    pub joined_at: SimTime,
}

/// Offene oder laufende Mehrpersonen-Interaktion an einem Objekt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joint {
    /// Slot → Mitglied.
    pub members: BTreeMap<String, JointMember>,
    pub opened_at: SimTime,
    /// Gemeinsames Ende, sobald alle Pflicht-Slots besetzt sind; `None`,
    /// solange Mitglieder warten.
    pub ends_at: Option<SimTime>,
}

impl Joint {
    /// Mitglieder nach `AgentId`.
    pub fn agents(&self) -> Vec<AgentId> {
        let mut agents: Vec<AgentId> = self.members.values().map(|m| m.agent).collect();
        agents.sort_unstable();
        agents
    }
}

/// Offene und laufende Mehrpersonen-Interaktionen. Zustand, geht in den
/// Hash (`by_agent` ist abgeleitet und geht nicht ein).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Joints {
    by_key: BTreeMap<JointKey, Joint>,
    /// Abgeleitet: höchstens ein Joint je Agent.
    by_agent: BTreeMap<AgentId, JointKey>,
}

impl Joints {
    /// Für den Speicherstand (Notiz 0051), ohne den Index.
    pub(crate) fn saved(&self) -> BTreeMap<JointKey, Joint> {
        let Self {
            by_key,
            by_agent: _,
        } = self;
        by_key.clone()
    }

    /// Umkehrung von [`Self::saved`].
    pub(crate) fn restored(by_key: BTreeMap<JointKey, Joint>) -> Self {
        let by_agent = by_key
            .iter()
            .flat_map(|(key, joint)| joint.members.values().map(|m| (m.agent, key.clone())))
            .collect();
        Self { by_key, by_agent }
    }

    pub fn get(&self, key: &JointKey) -> Option<&Joint> {
        self.by_key.get(key)
    }

    /// Joint, in dem `agent` Mitglied ist.
    pub fn of_agent(&self, agent: AgentId) -> Option<(&JointKey, &Joint)> {
        let key = self.by_agent.get(&agent)?;
        self.by_key.get(key).map(|j| (key, j))
    }

    pub fn contains(&self, agent: AgentId) -> bool {
        self.by_agent.contains_key(&agent)
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// Alle Joints nach Schlüssel.
    pub fn iter(&self) -> impl Iterator<Item = (&JointKey, &Joint)> {
        self.by_key.iter()
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    /// Trägt `member` auf `slot` ein und eröffnet den Joint bei Bedarf.
    pub(crate) fn join(
        &mut self,
        key: JointKey,
        slot: String,
        member: JointMember,
        now: SimTime,
    ) -> &Joint {
        self.by_agent.insert(member.agent, key.clone());
        let joint = self.by_key.entry(key).or_insert_with(|| Joint {
            members: BTreeMap::new(),
            opened_at: now,
            ends_at: None,
        });
        joint.members.insert(slot, member);
        joint
    }

    pub(crate) fn set_ends_at(&mut self, key: &JointKey, ends_at: SimTime) {
        if let Some(joint) = self.by_key.get_mut(key) {
            joint.ends_at = Some(ends_at);
        }
    }

    /// Entfernt den ganzen Joint mit allen Mitgliedern.
    fn remove(&mut self, key: &JointKey) -> Option<Joint> {
        let joint = self.by_key.remove(key)?;
        for member in joint.members.values() {
            self.by_agent.remove(&member.agent);
        }
        Some(joint)
    }

    /// Entfernt ein Mitglied; ein leerer Joint fällt weg. Liefert Schlüssel
    /// und Slot des Mitglieds.
    fn remove_member(&mut self, agent: AgentId) -> Option<(JointKey, String)> {
        let key = self.by_agent.remove(&agent)?;
        let joint = self.by_key.get_mut(&key)?;
        let slot = joint
            .members
            .iter()
            .find(|(_, m)| m.agent == agent)
            .map(|(s, _)| s.clone())?;
        joint.members.remove(&slot);
        if joint.members.is_empty() {
            self.by_key.remove(&key);
        }
        Some((key, slot))
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_key.len() as u64);
        for (key, joint) in &self.by_key {
            h.write_u64(u64::from(key.object.raw()));
            h.write_str(&key.interaction);
            h.write_u64(joint.opened_at.ticks());
            match joint.ends_at {
                Some(t) => {
                    h.write_u64(1);
                    h.write_u64(t.ticks());
                }
                None => h.write_u64(0),
            }
            h.write_u64(joint.members.len() as u64);
            for (slot, member) in &joint.members {
                h.write_str(slot);
                h.write_u64(u64::from(member.agent.raw()));
                h.write_u64(match member.mode {
                    ExecutionMode::Npc => 0,
                    ExecutionMode::PlayerActive => 1,
                    ExecutionMode::PlayerAuto => 2,
                });
                h.write_u64(member.joined_at.ticks());
            }
        }
    }
}

/// `agent` verlässt seinen Joint (Taskende, Abbruch, Abschluss der
/// Interaktion, Entfernen des Agenten). Ohne Joint passiert nichts.
///
/// Ohne Rekursion (Kette `abort_task` → `drop_task` → `leave_joint` →
/// Abbruch des Partners → …):
///
/// 1. Läuft der Joint noch (`ends_at > now`), wird zuerst der ganze Eintrag
///    entfernt. Danach brechen die übrigen Mitglieder nach `AgentId` mit
///    [`AbortReason::PartnerMissing`] ab (in der Phase `Interacting`, also
///    ohne Malus); ihr eigenes `leave_joint` findet keinen Eintrag mehr. Ihre
///    Slots gibt ihr eigener `cancel_interaction` frei, Effekte über die Zeit
///    gelten anteilig.
/// 2. Regulär beendet (`ends_at <= now`): Alle Mitglieder enden in diesem
///    Tick; der ganze Eintrag fällt beim ersten weg. Ihre Slots gibt
///    `advance_interactions` frei. So tritt ein Mitglied, dessen nächster
///    Schritt dieselbe Interaktion am selben Objekt ist, einem neuen Joint
///    bei statt dem beendeten.
/// 3. Noch nicht gestartet: Nur das Mitglied selbst geht und gibt seinen
///    Slot frei (es hat keine `ActiveInteraction`); die anderen warten weiter.
///
/// In jedem Fall wird der Ort des Objekts für die Warteschlangen markiert
/// (`queues::touch`), und Abgelehnte eines Rufs an diesem Objekt dürfen
/// wieder gerufen werden (`events::sources_changed`).
pub(crate) fn leave_joint(world: &mut World, id: AgentId) {
    let now = world.resource::<Clock>().now;
    let Some((key, joint)) = world
        .resource::<Joints>()
        .of_agent(id)
        .map(|(k, j)| (k.clone(), j.clone()))
    else {
        return;
    };
    if joint.ends_at.is_some_and(|end| end <= now) {
        world.resource_mut::<Joints>().remove(&key);
        crate::events::sources_changed(world, None, Some(key.object));
        crate::queues::touch_object(world, key.object);
        return;
    }
    if joint.ends_at.is_some() {
        world.resource_mut::<Joints>().remove(&key);
        for partner in joint.agents().into_iter().filter(|&a| a != id) {
            let Some(&entity) = world.resource::<AgentIndex>().0.get(&partner) else {
                continue;
            };
            // Den Task frisch lesen: Die Phase ist `Interacting`, also ohne Malus.
            match world.get::<CurrentTask>(entity).cloned() {
                Some(task) => {
                    abort_task(world, partner, entity, &task, AbortReason::PartnerMissing)
                }
                // Ohne Task (nur in Tests): nur die Interaktion beenden.
                None => cancel_interaction(world, partner, entity),
            }
        }
        crate::events::sources_changed(world, None, Some(key.object));
        crate::queues::touch_object(world, key.object);
        return;
    }
    let Some((key, slot)) = world.resource_mut::<Joints>().remove_member(id) else {
        return;
    };
    let object = world.resource::<ObjectIndex>().0.get(&key.object).copied();
    if let Some(mut state) = object.and_then(|e| world.get_mut::<ObjectState>(e))
        && state.occupied_slots.get(&slot) == Some(&id)
    {
        state.occupied_slots.remove(&slot);
    }
    // Ein Wartender geht: Wer vorne in einer Schlange steht, wird neu geprüft.
    crate::events::sources_changed(world, None, Some(key.object));
    crate::queues::touch_object(world, key.object);
}

#[cfg(test)]
mod tests;
