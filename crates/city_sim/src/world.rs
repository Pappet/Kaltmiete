use crate::components::{Agent, Needs};
use crate::determinism::StateHasher;
use crate::needs::{NeedRates, decay_needs};
use crate::objects::{
    ActiveInteraction, InteractionError, ObjectCatalog, ObjectState, SmartObject,
    advance_interactions, start_interaction_in_world,
};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use std::collections::BTreeMap;

/// Aktuelle Spielzeit. Nur `SimWorld` verändert sie.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Clock {
    pub now: SimTime,
}

/// Welt-Seed, aus dem alle RNGs abgeleitet werden.
#[derive(Resource, Clone, Copy, Debug)]
pub struct WorldSeed(pub u64);

/// Die Simulationswelt: ECS-Welt plus feste Systemreihenfolge.
pub struct SimWorld {
    world: World,
    schedule: Schedule,
    /// Startwerte der Bedürfnisse für neue Agenten (aus der Registry).
    start_needs: Vec<(String, f32)>,
}

impl SimWorld {
    pub fn new(seed: u64, registry: &Registry) -> Self {
        let mut world = World::new();
        world.insert_resource(Clock::default());
        world.insert_resource(WorldSeed(seed));
        world.insert_resource(ObjectCatalog::from_registry(registry));
        world.insert_resource(NeedRates(
            registry
                .needs
                .values()
                .map(|n| (n.id.clone(), n.decay_per_hour))
                .collect(),
        ));

        let mut schedule = Schedule::default();
        schedule.add_systems((decay_needs, advance_interactions).chain());

        let start_needs = registry
            .needs
            .values()
            .map(|n| (n.id.clone(), n.start))
            .collect();

        Self {
            world,
            schedule,
            start_needs,
        }
    }

    pub fn now(&self) -> SimTime {
        self.world.resource::<Clock>().now
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    #[cfg(test)]
    pub(crate) fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Erzeugt einen Agenten mit den Startwerten aller Bedürfnisse.
    pub fn spawn_agent(&mut self, id: AgentId) -> Entity {
        let values = self.start_needs.iter().cloned().collect();
        self.world.spawn((Agent { id }, Needs { values })).id()
    }

    /// Erzeugt eine Instanz eines Smart Objects aus dem Katalog der `Registry`.
    pub fn spawn_object(
        &mut self,
        id: ObjectId,
        type_id: &str,
        place: PlaceId,
    ) -> Result<Entity, InteractionError> {
        let def = self
            .world
            .resource::<ObjectCatalog>()
            .objects
            .get(type_id)
            .cloned()
            .ok_or_else(|| InteractionError::UnknownObjectType(type_id.to_owned()))?;
        let state = ObjectState::from_type(&def);
        Ok(self
            .world
            .spawn((
                SmartObject {
                    id,
                    type_id: def.id,
                    place,
                },
                state,
            ))
            .id())
    }

    /// Startet eine Ein-Schritt-Interaktion nach dem Vertragsschema.
    pub fn start_interaction(
        &mut self,
        agent: Entity,
        object: Entity,
        interaction_id: &str,
        room_accessible: bool,
    ) -> Result<SimTime, InteractionError> {
        start_interaction_in_world(
            &mut self.world,
            agent,
            object,
            interaction_id,
            room_accessible,
            None,
        )
    }

    /// Startet eine Interaktion mit expliziter Dauer (z. B. für deterministische Tests).
    pub fn start_interaction_with_duration(
        &mut self,
        agent: Entity,
        object: Entity,
        interaction_id: &str,
        room_accessible: bool,
        duration_ticks: Option<u64>,
    ) -> Result<SimTime, InteractionError> {
        start_interaction_in_world(
            &mut self.world,
            agent,
            object,
            interaction_id,
            room_accessible,
            duration_ticks,
        )
    }

    /// Einen Tick simulieren: Systeme laufen für `now`, danach rückt die Uhr vor.
    pub fn step(&mut self) {
        self.schedule.run(&mut self.world);
        self.world.resource_mut::<Clock>().now = self.now() + 1;
    }

    /// Bis `target` (exklusive) simulieren.
    ///
    /// Mit `fast_path` werden Ticks übersprungen, in denen nachweislich nichts
    /// passiert (Ereignissprung). Sprungziel ist das Minimum aus dem nächsten
    /// periodischen Takt, dem frühesten Abschluss einer laufenden Interaktion
    /// und `target`.
    pub fn run_until(&mut self, target: SimTime, fast_path: bool) {
        while self.now() < target {
            let now = self.now();
            if fast_path {
                let next = self.next_event_tick(now).min(target);
                if next > now {
                    self.world.resource_mut::<Clock>().now = next;
                    continue;
                }
            }
            self.step();
        }
    }

    fn next_event_tick(&mut self, now: SimTime) -> SimTime {
        let periodic = if now.is_aligned(SimTime::NEEDS_PERIOD) {
            now
        } else {
            now.next_aligned(SimTime::NEEDS_PERIOD)
        };
        let mut q = self.world.query::<&ActiveInteraction>();
        let next_interaction_end = q.iter(&self.world).map(|a| a.ends_at.max(now)).min();
        match next_interaction_end {
            Some(end) => periodic.min(end),
            None => periodic,
        }
    }

    /// Anzahl der Agenten.
    pub fn agent_count(&mut self) -> usize {
        self.world.query::<&Agent>().iter(&self.world).count()
    }

    /// Mittelwert jedes Bedürfnisses über alle Agenten (für Monitor und Reports).
    pub fn need_averages(&mut self) -> BTreeMap<String, f32> {
        let mut sums: BTreeMap<String, (f32, u32)> = BTreeMap::new();
        let mut query = self.world.query::<(&Agent, &Needs)>();
        let mut rows: Vec<(&Agent, &Needs)> = query.iter(&self.world).collect();
        // Fließkomma-Akkumulation in fester Reihenfolge.
        rows.sort_by_key(|(a, _)| a.id);
        for (_, needs) in rows {
            for (id, value) in &needs.values {
                let entry = sums.entry(id.clone()).or_default();
                entry.0 += value;
                entry.1 += 1;
            }
        }
        sums.into_iter()
            .map(|(id, (sum, n))| (id, sum / n as f32))
            .collect()
    }

    /// Hash über den deterministischen Zustand, nach stabiler ID sortiert.
    /// Debug-Daten (`DecisionLog`, Monitor-Statistiken) gehen nicht ein.
    pub fn state_hash(&mut self) -> u64 {
        let mut h = StateHasher::default();
        h.write_u64(self.now().ticks());
        h.write_u64(self.world.resource::<WorldSeed>().0);

        let mut query = self
            .world
            .query::<(&Agent, &Needs, Option<&ActiveInteraction>)>();
        let mut rows: Vec<(&Agent, &Needs, Option<&ActiveInteraction>)> =
            query.iter(&self.world).collect();
        rows.sort_by_key(|(a, _, _)| a.id);
        for (agent, needs, active) in rows {
            h.write_u64(u64::from(agent.id.raw()));
            for (id, value) in &needs.values {
                h.write_str(id);
                h.write_f32(*value);
            }
            match active {
                Some(act) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(act.object_id.raw()));
                    h.write_str(&act.interaction_id);
                    h.write_str(&act.slot);
                    h.write_u64(act.ends_at.ticks());
                    h.write_u64(act.last_applied_at.ticks());
                }
                None => h.write_u64(0),
            }
        }

        let mut obj_query = self.world.query::<(&SmartObject, &ObjectState)>();
        let mut obj_rows: Vec<(&SmartObject, &ObjectState)> = obj_query.iter(&self.world).collect();
        obj_rows.sort_by_key(|(o, _)| o.id);
        h.write_u64(obj_rows.len() as u64);
        for (obj, state) in obj_rows {
            h.write_u64(u64::from(obj.id.raw()));
            h.write_str(&obj.type_id);
            h.write_u64(u64::from(obj.place.raw()));
            state.hash_into(&mut h);
        }

        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    fn sim(seed: u64) -> SimWorld {
        let mut sim = SimWorld::new(seed, &registry());
        for i in 0..10 {
            sim.spawn_agent(AgentId(i));
        }
        sim
    }

    #[test]
    fn same_seed_same_hash() {
        let mut a = sim(7);
        let mut b = sim(7);
        a.run_until(SimTime::at(0, 6, 0), true);
        b.run_until(SimTime::at(0, 6, 0), true);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn fast_path_matches_full_run() {
        let mut full = sim(1);
        let mut fast = sim(1);
        let target = SimTime::at(0, 2, 0);
        full.run_until(target, false);
        fast.run_until(target, true);
        assert_eq!(full.now(), fast.now());
        assert_eq!(full.state_hash(), fast.state_hash());
    }

    #[test]
    fn needs_decay_over_time() {
        let mut s = sim(1);
        let before = s.state_hash();
        s.run_until(SimTime::at(0, 1, 0), true);
        assert_ne!(before, s.state_hash());
    }
}
