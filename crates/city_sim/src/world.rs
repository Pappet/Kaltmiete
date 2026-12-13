use crate::components::{Agent, Needs};
use crate::day_plan::{
    DayPlan, Role, RoleCatalog, generate_day_plans_system, next_day_plan_window_tick,
};
use crate::determinism::StateHasher;
use crate::needs::{NeedRates, decay_needs};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, PlaceId, SimTime};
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
        world.insert_resource(RoleCatalog::from_registry(registry));
        world.insert_resource(NeedRates(
            registry
                .needs
                .values()
                .map(|n| (n.id.clone(), n.decay_per_hour))
                .collect(),
        ));

        let mut schedule = Schedule::default();
        schedule.add_systems((generate_day_plans_system, decay_needs).chain());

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

    /// Erzeugt einen Agenten mit den Startwerten aller Bedürfnisse.
    pub fn spawn_agent(&mut self, id: AgentId) -> Entity {
        let values = self.start_needs.iter().cloned().collect();
        self.world.spawn((Agent { id }, Needs { values })).id()
    }

    /// Erzeugt einen Agenten mit Rolle, optionalem Arbeitsort und leerem `DayPlan`
    /// (wird täglich ab 04:00 deterministisch erzeugt).
    pub fn spawn_agent_with_role(
        &mut self,
        id: AgentId,
        role_id: impl Into<String>,
        workplace: Option<PlaceId>,
    ) -> Entity {
        let values = self.start_needs.iter().cloned().collect();
        self.world
            .spawn((
                Agent { id },
                Needs { values },
                Role {
                    role_id: role_id.into(),
                    workplace,
                },
                DayPlan::default(),
            ))
            .id()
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
    /// periodischen Bedürfnis-Takt, dem nächsten 04:00-Tagesplan-Fenster und `target`.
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

    fn next_event_tick(&self, now: SimTime) -> SimTime {
        let needs_tick = if now.is_aligned(SimTime::NEEDS_PERIOD) {
            now
        } else {
            now.next_aligned(SimTime::NEEDS_PERIOD)
        };
        let plan_tick = next_day_plan_window_tick(now);
        needs_tick.min(plan_tick)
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

    /// Hash über den deterministischen Zustand, nach `AgentId` sortiert.
    /// Debug-Daten (`DecisionLog`, Monitor-Statistiken) gehen nicht ein.
    pub fn state_hash(&mut self) -> u64 {
        let mut h = StateHasher::default();
        h.write_u64(self.now().ticks());
        h.write_u64(self.world.resource::<WorldSeed>().0);

        let mut query = self
            .world
            .query::<(&Agent, &Needs, Option<&Role>, Option<&DayPlan>)>();
        let mut rows: Vec<(&Agent, &Needs, Option<&Role>, Option<&DayPlan>)> =
            query.iter(&self.world).collect();
        rows.sort_by_key(|(a, _, _, _)| a.id);
        for (agent, needs, role, plan) in rows {
            h.write_u64(u64::from(agent.id.raw()));
            for (id, value) in &needs.values {
                h.write_str(id);
                h.write_f32(*value);
            }
            match role {
                Some(r) => {
                    h.write_u64(1);
                    h.write_str(&r.role_id);
                    match r.workplace {
                        Some(p) => {
                            h.write_u64(1);
                            h.write_u64(u64::from(p.raw()));
                        }
                        None => h.write_u64(0),
                    }
                }
                None => h.write_u64(0),
            }
            match plan {
                Some(p) => {
                    h.write_u64(1);
                    p.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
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
