//! Smart Objects, Slot-Belegung und Auswertung von Ein-Schritt-Interaktionen
//! (Umsetzungsplan M1, Aufgabe 1.3; Projektplan „Smart Objects und Interaktionsvertrag“).
//!
//! Der Vertrag gilt identisch für NPCs und den Spieler (Leitprinzip 2).

use crate::components::{Agent, Needs};
use crate::determinism::{StateHasher, agent_rng};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{Interaction, ObjectType, Registry, StateValue};
use city_core::rules::{Condition, Effect};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use rand_chacha::rand_core::Rng;
use std::collections::BTreeMap;
use thiserror::Error;

/// Katalog aller Objekttypen und Interaktionen aus der `Registry`.
#[derive(Resource, Clone, Debug, Default)]
pub struct ObjectCatalog {
    pub objects: BTreeMap<String, ObjectType>,
    pub interactions: BTreeMap<String, Interaction>,
}

impl ObjectCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            objects: registry.objects.clone(),
            interactions: registry.interactions.clone(),
        }
    }
}

/// Instanz eines Smart Objects in der Simulationswelt.
#[derive(Component, Clone, Debug)]
pub struct SmartObject {
    pub id: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
}

/// Dynamischer Zustand eines Smart Objects (Flags, Zustandswert, belegte Slots).
#[derive(Component, Clone, Debug, Default)]
pub struct ObjectState {
    pub values: BTreeMap<String, StateValue>,
    pub occupied_slots: BTreeMap<String, AgentId>,
    pub condition: u8,
}

impl ObjectState {
    pub fn from_type(def: &ObjectType) -> Self {
        Self {
            values: def.state.clone(),
            occupied_slots: BTreeMap::new(),
            condition: 100,
        }
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.values.get(key), Some(StateValue::Bool(true)))
    }

    pub fn set_flag(&mut self, key: impl Into<String>, value: bool) {
        self.values.insert(key.into(), StateValue::Bool(value));
    }

    pub fn is_slot_free(&self, slot: &str) -> bool {
        !self.occupied_slots.contains_key(slot)
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.condition));
        h.write_u64(self.values.len() as u64);
        for (k, v) in &self.values {
            h.write_str(k);
            match v {
                StateValue::Bool(b) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(*b));
                }
                StateValue::Int(i) => {
                    h.write_u64(2);
                    h.write_u64(*i as u64);
                }
                StateValue::Float(f) => {
                    h.write_u64(3);
                    h.write_f32(*f);
                }
                StateValue::Text(s) => {
                    h.write_u64(4);
                    h.write_str(s);
                }
            }
        }
        h.write_u64(self.occupied_slots.len() as u64);
        for (slot, agent) in &self.occupied_slots {
            h.write_str(slot);
            h.write_u64(u64::from(agent.raw()));
        }
    }
}

/// Laufende Ein-Schritt-Interaktion eines Agenten.
#[derive(Component, Clone, Debug)]
pub struct ActiveInteraction {
    pub object_id: ObjectId,
    pub object_entity: Entity,
    pub interaction_id: String,
    pub slot: String,
    pub started_at: SimTime,
    pub ends_at: SimTime,
    pub last_applied_at: SimTime,
}

/// Grund, warum eine Interaktion nicht gestartet werden darf.
#[derive(Debug, Error, PartialEq)]
pub enum InteractionError {
    #[error("unbekannter Objekttyp `{0}`")]
    UnknownObjectType(String),
    #[error("unbekannte Interaktion `{0}`")]
    UnknownInteraction(String),
    #[error("Objekttyp `{object_type}` bietet Interaktion `{interaction}` nicht an")]
    InteractionNotOffered {
        object_type: String,
        interaction: String,
    },
    #[error("Slot `{slot}` existiert nicht an Objekttyp `{object_type}`")]
    MissingSlot { object_type: String, slot: String },
    #[error("Raum des Objekts ist nicht zugänglich")]
    RoomInaccessible,
    #[error("Slot `{slot}` ist bereits von {by} belegt")]
    SlotOccupied { slot: String, by: AgentId },
    #[error("Bedingung nicht erfüllt: {0:?}")]
    ConditionFailed(Condition),
    #[error("Agent {0} führt bereits eine Interaktion aus")]
    AgentBusy(AgentId),
    #[error("Agent-Entity nicht gefunden")]
    AgentNotFound,
    #[error("Objekt-Entity nicht gefunden")]
    ObjectNotFound,
}

/// Prüft die in M1 relevanten Vertragsbedingungen einer Interaktion:
/// Raumzugang, freier Slot sowie Objekt-Flags (`ObjectFlag`, `NotObjectFlag`).
pub fn check_interaction_conditions(
    interaction: &Interaction,
    state: &ObjectState,
    slot: &str,
    room_accessible: bool,
) -> Result<(), InteractionError> {
    if !room_accessible {
        return Err(InteractionError::RoomInaccessible);
    }
    if let Some(&occupant) = state.occupied_slots.get(slot) {
        return Err(InteractionError::SlotOccupied {
            slot: slot.to_owned(),
            by: occupant,
        });
    }
    for cond in &interaction.conditions {
        match cond {
            Condition::ObjectFlag(flag) => {
                if !state.flag(flag) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::NotObjectFlag(flag) => {
                if state.flag(flag) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            // M2-Bedingungen (Inventar, Eigentum/Rechte) werden ab M2 ausgewertet.
            Condition::InventoryHasTag(_) | Condition::MayModify => {}
        }
    }
    Ok(())
}

/// Zieht eine deterministische Dauer in Ticks innerhalb `[min, max]` über `agent_rng`.
pub fn draw_duration_ticks(
    world_seed: u64,
    agent_id: AgentId,
    now: SimTime,
    interaction: &Interaction,
) -> u64 {
    let min = interaction.duration.min_ticks();
    let max = interaction.duration.max_ticks();
    if min >= max {
        return min;
    }
    let mut rng = agent_rng(world_seed ^ now.ticks(), agent_id);
    let span = max - min + 1;
    min + (rng.next_u64() % span)
}

/// Wendet kontinuierliche Effekte (`ChangeNeedOverTime`) für `elapsed_ticks` an.
pub fn apply_over_time_effects(interaction: &Interaction, needs: &mut Needs, elapsed_ticks: u64) {
    if elapsed_ticks == 0 {
        return;
    }
    let hours = elapsed_ticks as f32 / SimTime::TICKS_PER_HOUR as f32;
    for effect in &interaction.effects {
        if let Effect::ChangeNeedOverTime(need_id, rate_per_hour) = effect {
            let entry = needs.values.entry(need_id.clone()).or_insert(0.0);
            *entry = (*entry + rate_per_hour * hours).clamp(0.0, 100.0);
        }
    }
}

/// Wendet Abschlusseffekte einer Interaktion genau einmal an.
pub fn apply_completion_effects(
    interaction: &Interaction,
    needs: &mut Needs,
    state: &mut ObjectState,
) {
    for effect in &interaction.effects {
        match effect {
            Effect::ChangeNeed(need_id, delta) => {
                let entry = needs.values.entry(need_id.clone()).or_insert(0.0);
                *entry = (*entry + *delta as f32).clamp(0.0, 100.0);
            }
            Effect::SetFlag(flag, value) => {
                state.set_flag(flag.clone(), *value);
            }
            Effect::SetCondition { max, .. } => {
                state.condition = (*max).min(100);
            }
            Effect::ChangeNeedOverTime(_, _) | Effect::ConsumeTag(_) => {}
        }
    }
}

/// Verarbeitet laufende Interaktionen in fester `AgentId`-Reihenfolge:
/// - `ChangeNeedOverTime` wird an `NEEDS_PERIOD`-ausgerichteten Ticks und beim Abschluss
///   angewendet (identisch mit und ohne Ereignissprung).
/// - Bei `now >= ends_at` werden Abschlusseffekte genau einmal angewendet, der Slot
///   freigegeben und `ActiveInteraction` entfernt.
pub fn advance_interactions(world: &mut World) {
    let now = world.resource::<Clock>().now;
    let is_aligned = now.is_aligned(SimTime::NEEDS_PERIOD);

    let mut active_rows: Vec<(AgentId, Entity, ActiveInteraction)> = {
        let mut q = world.query::<(Entity, &Agent, &ActiveInteraction)>();
        q.iter(world)
            .map(|(e, a, act)| (a.id, e, act.clone()))
            .collect()
    };
    active_rows.sort_by_key(|(id, _, _)| *id);

    for (_agent_id, agent_entity, mut active) in active_rows {
        let finished = now >= active.ends_at;
        if !finished && !is_aligned {
            continue;
        }
        let Some(interaction) = world
            .resource::<ObjectCatalog>()
            .interactions
            .get(&active.interaction_id)
            .cloned()
        else {
            continue;
        };

        let target_tick = now.min(active.ends_at);
        let elapsed = target_tick
            .ticks()
            .saturating_sub(active.last_applied_at.ticks());

        if elapsed > 0
            && let Some(mut needs) = world.get_mut::<Needs>(agent_entity)
        {
            apply_over_time_effects(&interaction, &mut needs, elapsed);
        }
        active.last_applied_at = target_tick;

        if finished {
            let mut needs_snapshot = world
                .get::<Needs>(agent_entity)
                .cloned()
                .unwrap_or_default();
            if let Some(mut obj_state) = world.get_mut::<ObjectState>(active.object_entity) {
                apply_completion_effects(&interaction, &mut needs_snapshot, &mut obj_state);
                obj_state.occupied_slots.remove(&active.slot);
            }
            if let Some(mut needs) = world.get_mut::<Needs>(agent_entity) {
                *needs = needs_snapshot;
            }
            world.entity_mut(agent_entity).remove::<ActiveInteraction>();
        } else if let Some(mut act) = world.get_mut::<ActiveInteraction>(agent_entity) {
            act.last_applied_at = active.last_applied_at;
        }
    }
}

/// Startet eine Ein-Schritt-Interaktion für `agent_entity` an `object_entity`,
/// nachdem alle Vertragsbedingungen geprüft wurden.
pub fn start_interaction_in_world(
    world: &mut World,
    agent_entity: Entity,
    object_entity: Entity,
    interaction_id: &str,
    room_accessible: bool,
    override_duration_ticks: Option<u64>,
) -> Result<SimTime, InteractionError> {
    let agent_id = world
        .get::<Agent>(agent_entity)
        .ok_or(InteractionError::AgentNotFound)?
        .id;
    if world.get::<ActiveInteraction>(agent_entity).is_some() {
        return Err(InteractionError::AgentBusy(agent_id));
    }

    let (object_id, object_type_id) = {
        let obj = world
            .get::<SmartObject>(object_entity)
            .ok_or(InteractionError::ObjectNotFound)?;
        (obj.id, obj.type_id.clone())
    };

    let (object_def, interaction) = {
        let catalog = world.resource::<ObjectCatalog>();
        let object_def = catalog
            .objects
            .get(&object_type_id)
            .cloned()
            .ok_or_else(|| InteractionError::UnknownObjectType(object_type_id.clone()))?;
        if !object_def
            .interactions
            .iter()
            .any(|id| id == interaction_id)
        {
            return Err(InteractionError::InteractionNotOffered {
                object_type: object_type_id,
                interaction: interaction_id.to_owned(),
            });
        }
        let interaction = catalog
            .interactions
            .get(interaction_id)
            .cloned()
            .ok_or_else(|| InteractionError::UnknownInteraction(interaction_id.to_owned()))?;
        (object_def, interaction)
    };

    let slot_id = interaction
        .actors
        .first()
        .map(|a| a.slot.clone())
        .ok_or_else(|| InteractionError::MissingSlot {
            object_type: object_def.id.clone(),
            slot: String::new(),
        })?;
    if object_def.slot(&slot_id).is_none() {
        return Err(InteractionError::MissingSlot {
            object_type: object_def.id,
            slot: slot_id,
        });
    }

    let now = world.resource::<Clock>().now;
    let seed = world.resource::<WorldSeed>().0;

    {
        let state = world
            .get::<ObjectState>(object_entity)
            .ok_or(InteractionError::ObjectNotFound)?;
        check_interaction_conditions(&interaction, state, &slot_id, room_accessible)?;
    }

    let duration_ticks = override_duration_ticks
        .unwrap_or_else(|| draw_duration_ticks(seed, agent_id, now, &interaction));
    let ends_at = now + duration_ticks;

    if let Some(mut state) = world.get_mut::<ObjectState>(object_entity) {
        state.occupied_slots.insert(slot_id.clone(), agent_id);
    }

    world.entity_mut(agent_entity).insert(ActiveInteraction {
        object_id,
        object_entity,
        interaction_id: interaction.id,
        slot: slot_id,
        started_at: now,
        ends_at,
        last_applied_at: now,
    });

    Ok(ends_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::SimWorld;
    use city_content::{Actor, DurationSpec, ExecutionMode, GameDuration, Interruptibility};
    use std::path::Path;

    fn repo_registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    #[test]
    fn sleeping_raises_energy_over_time_and_applies_completion_once() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(42, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();

        // Startwerte senken, damit Energie- und Komfortgewinn nicht am Deckel (100) abgeschnitten werden.
        {
            let mut needs = sim.world_mut().get_mut::<Needs>(agent).unwrap();
            needs.values.insert("energy".into(), 20.0);
            needs.values.insert("comfort".into(), 40.0);
        }

        // Exakt 7 Spielstunden schlafen.
        let sleep_ticks = 7 * SimTime::TICKS_PER_HOUR;
        let ends_at = sim
            .start_interaction_with_duration(agent, bed, "bed.sleep", true, Some(sleep_ticks))
            .unwrap();
        assert_eq!(ends_at, SimTime(sleep_ticks));

        // Nach 3,5 Stunden: Energie ist gestiegen (+12/h minus 4/h regulärer Abbau = +8/h -> ~+28),
        // aber der Abschlusseffekt (+10 Komfort) wurde noch NICHT angewendet.
        sim.run_until(SimTime(sleep_ticks / 2), true);
        let mid_needs = sim.world().get::<Needs>(agent).unwrap().clone();
        assert!(
            mid_needs.values["energy"] > 45.0 && mid_needs.values["energy"] < 51.0,
            "Energie zur Halbzeit unerwartet: {}",
            mid_needs.values["energy"]
        );
        assert!(
            (mid_needs.values["comfort"] - 40.0).abs() < 0.01,
            "Abschlusseffekt darf vor Ende nicht greifen: {}",
            mid_needs.values["comfort"]
        );
        assert!(
            !sim.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );

        // Bis über das Ende hinaus laufen lassen (weitere 30 Minuten danach):
        // Abschlusseffekt (+10 Komfort) muss genau einmal greifen (40 -> 50) und der Slot frei sein.
        sim.run_until(ends_at + 30 * SimTime::TICKS_PER_MINUTE, true);
        let end_needs = sim.world().get::<Needs>(agent).unwrap().clone();
        assert!(
            (end_needs.values["comfort"] - 50.0).abs() < 0.01,
            "Abschlusseffekt (+10 Komfort) muss genau einmal greifen, ist {}",
            end_needs.values["comfort"]
        );
        assert!(
            end_needs.values["energy"] > 70.0,
            "Energie nach 7 h Schlaf muss deutlich gestiegen sein, ist {}",
            end_needs.values["energy"]
        );
        assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
        assert!(
            sim.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );
    }

    #[test]
    fn object_flag_broken_blocks_interactions() {
        let mut reg = repo_registry();
        // Reparatur-Interaktion mit Condition::ObjectFlag("broken") registrieren.
        reg.insert_interaction(Interaction {
            id: "bed.repair".into(),
            name: "Bett reparieren".into(),
            tags: vec!["repair".into()],
            actors: vec![Actor {
                slot: "sleep".into(),
                animation: "repair".into(),
            }],
            conditions: vec![Condition::ObjectFlag("broken".into())],
            duration: DurationSpec::Fixed(GameDuration::Minutes(20)),
            modes: vec![ExecutionMode::Npc, ExecutionMode::PlayerAuto],
            interruptible: Interruptibility::Priority(50),
            effects: vec![Effect::SetFlag("broken".into(), false)],
            advertises: BTreeMap::new(),
        })
        .unwrap();
        reg.objects
            .get_mut("bed")
            .unwrap()
            .interactions
            .push("bed.repair".into());
        reg.validate().unwrap();

        let mut sim = SimWorld::new(7, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();

        // 1. Intaktes Bett (broken == false): ObjectFlag("broken") sperrt `bed.repair`.
        let err = sim
            .start_interaction(agent, bed, "bed.repair", true)
            .unwrap_err();
        assert_eq!(
            err,
            InteractionError::ConditionFailed(Condition::ObjectFlag("broken".into()))
        );

        // 2. Defektes Bett (broken == true): NotObjectFlag("broken") sperrt `bed.sleep`,
        //    während `bed.repair` nun erlaubt ist und das Flag nach Abschluss wieder löscht.
        sim.world_mut()
            .get_mut::<ObjectState>(bed)
            .unwrap()
            .set_flag("broken", true);
        let err_sleep = sim
            .start_interaction(agent, bed, "bed.sleep", true)
            .unwrap_err();
        assert_eq!(
            err_sleep,
            InteractionError::ConditionFailed(Condition::NotObjectFlag("broken".into()))
        );

        let repair_end = sim
            .start_interaction(agent, bed, "bed.repair", true)
            .unwrap();
        sim.run_until(repair_end + 1, true);
        assert!(
            !sim.world().get::<ObjectState>(bed).unwrap().flag("broken"),
            "SetFlag(\"broken\", false) muss nach Abschluss greifen"
        );
    }

    #[test]
    fn slot_occupied_and_inaccessible_room_block_interaction() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(11, &reg);
        let a1 = sim.spawn_agent(AgentId(1));
        let a2 = sim.spawn_agent(AgentId(2));
        let toilet = sim.spawn_object(ObjectId(1), "toilet", PlaceId(0)).unwrap();

        assert_eq!(
            sim.start_interaction(a1, toilet, "toilet.use", false),
            Err(InteractionError::RoomInaccessible)
        );
        sim.start_interaction(a1, toilet, "toilet.use", true)
            .unwrap();
        assert_eq!(
            sim.start_interaction(a2, toilet, "toilet.use", true),
            Err(InteractionError::SlotOccupied {
                slot: "use".into(),
                by: AgentId(1),
            })
        );
    }

    #[test]
    fn interaction_fast_path_matches_full_run() {
        let reg = repo_registry();
        let run = |fast: bool| {
            let mut sim = SimWorld::new(99, &reg);
            let agent = sim.spawn_agent(AgentId(1));
            let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
            sim.world_mut()
                .get_mut::<Needs>(agent)
                .unwrap()
                .values
                .insert("energy".into(), 25.0);
            // Absichtlich ungerade Dauer (nicht an NEEDS_PERIOD ausgerichtet).
            sim.start_interaction_with_duration(agent, bed, "bed.sleep", true, Some(1_337))
                .unwrap();
            sim.run_until(SimTime(2_500), fast);
            sim.state_hash()
        };
        assert_eq!(run(false), run(true));
    }
}
