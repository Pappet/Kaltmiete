use crate::components::{Agent, Needs};
use crate::determinism::StateHasher;
use crate::intents::{IntentError, IntentQueue, SimInputs, apply_intents};
use crate::needs::{NeedRates, decay_needs};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, Intent, SimTime};
use std::collections::BTreeMap;

/// Aktuelle Spielzeit. Nur `SimWorld` verändert sie.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Clock {
    pub now: SimTime,
}

/// Feste Reihenfolge der Systemgruppen innerhalb eines Ticks
/// (Projektplan, „Regeln für Determinismus“, Punkt 6).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimSet {
    /// Fällige Intents anwenden – immer zuerst.
    Intents,
    /// An absolute Ticks ausgerichtete periodische Systeme.
    Periodic,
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
        world.insert_resource(IntentQueue::default());
        world.insert_resource(SimInputs::default());
        world.insert_resource(NeedRates(
            registry
                .needs
                .values()
                .map(|n| (n.id.clone(), n.decay_per_hour))
                .collect(),
        ));

        let mut schedule = Schedule::default();
        schedule.configure_sets((SimSet::Intents, SimSet::Periodic).chain());
        schedule.add_systems(apply_intents.in_set(SimSet::Intents));
        schedule.add_systems(decay_needs.in_set(SimSet::Periodic));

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

    /// Zustand, der aus den bisher angewendeten Intents entstanden ist.
    pub fn inputs(&self) -> &SimInputs {
        self.world.resource::<SimInputs>()
    }

    /// Reiht einen Intent für `tick` ein. Erlaubt sind der aktuelle und
    /// spätere Ticks; der Intent wird zu Beginn seines Ticks angewendet.
    pub fn push_intent(&mut self, tick: SimTime, intent: Intent) -> Result<(), IntentError> {
        let now = self.now();
        self.world
            .resource_mut::<IntentQueue>()
            .push(now, tick, intent)
    }

    /// Erzeugt einen Agenten mit den Startwerten aller Bedürfnisse.
    pub fn spawn_agent(&mut self, id: AgentId) -> Entity {
        let values = self.start_needs.iter().cloned().collect();
        self.world.spawn((Agent { id }, Needs { values })).id()
    }

    /// Einen Tick simulieren: Systeme laufen für `now`, danach rückt die Uhr vor.
    pub fn step(&mut self) {
        self.schedule.run(&mut self.world);
        self.world.resource_mut::<Clock>().now = self.now() + 1;
    }

    /// Bis `target` (exklusive) simulieren.
    ///
    /// Mit `fast_path` werden Ticks übersprungen, in denen nachweislich nichts
    /// passiert (Ereignissprung). Sprungziel ist der früheste der Ticks: nächster
    /// periodischer Takt, nächster Intent, `target`. Das Ergebnis ist identisch
    /// zum Lauf ohne Sprung. (Agenten in LOD 0 gibt es noch nicht; sobald es sie
    /// gibt, wird an ihren Ticks nicht gesprungen.)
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

    /// Frühester Tick ab `now` (einschließlich), an dem etwas passiert.
    fn next_event_tick(&self, now: SimTime) -> SimTime {
        let periodic = if now.is_aligned(SimTime::NEEDS_PERIOD) {
            now
        } else {
            now.next_aligned(SimTime::NEEDS_PERIOD)
        };
        match self.world.resource::<IntentQueue>().next_tick() {
            Some(intent_tick) => periodic.min(intent_tick.max(now)),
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

    /// Hash über den deterministischen Zustand, nach `AgentId` sortiert.
    /// Debug-Daten (`DecisionLog`, Monitor-Statistiken) gehen nicht ein.
    pub fn state_hash(&mut self) -> u64 {
        let mut h = StateHasher::default();
        h.write_u64(self.now().ticks());
        h.write_u64(self.world.resource::<WorldSeed>().0);
        self.world.resource::<SimInputs>().hash_into(&mut h);

        let mut query = self.world.query::<(&Agent, &Needs)>();
        let mut rows: Vec<(&Agent, &Needs)> = query.iter(&self.world).collect();
        rows.sort_by_key(|(a, _)| a.id);
        for (agent, needs) in rows {
            h.write_u64(u64::from(agent.id.raw()));
            for (id, value) in &needs.values {
                h.write_str(id);
                h.write_f32(*value);
            }
        }
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_core::{ObjectId, TimeScale, Vec3};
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
    fn fast_path_stops_exactly_at_intent_tick() {
        let mut s = sim(1);
        // Absichtlich nicht an einem periodischen Takt ausgerichtet.
        let tick = SimTime::at(0, 0, 7) + 1;
        assert!(!tick.is_aligned(SimTime::NEEDS_PERIOD));
        s.push_intent(tick, Intent::SetTimeScale(TimeScale::X20))
            .unwrap();
        s.run_until(SimTime::at(0, 1, 0), true);
        assert_eq!(s.inputs().time_scale, TimeScale::X20);
        assert_eq!(s.inputs().last_intent_tick, Some(tick));
    }

    #[test]
    fn intents_with_fast_path_match_full_run() {
        let intents = [
            (
                SimTime(37),
                Intent::SetFocus {
                    position: Vec3::new(1.0, 0.0, 2.0),
                },
            ),
            (
                SimTime(601),
                Intent::PlayerPose {
                    position: Vec3::new(3.0, 1.7, -4.0),
                    yaw: 90.0,
                    pitch: -5.0,
                },
            ),
            (SimTime(601), Intent::SetTimeScale(TimeScale::X5)),
            (
                SimTime(5_000),
                Intent::ChooseInteraction {
                    object: ObjectId(3),
                    interaction: "bed.sleep".into(),
                },
            ),
        ];
        let run = |fast: bool| {
            let mut s = sim(4);
            for (tick, intent) in intents.clone() {
                s.push_intent(tick, intent).unwrap();
            }
            s.run_until(SimTime::at(0, 2, 0), fast);
            s
        };
        let mut full = run(false);
        let mut fast = run(true);
        assert_eq!(full.inputs(), fast.inputs());
        assert_eq!(full.state_hash(), fast.state_hash());
        assert_eq!(fast.inputs().pending_choices.len(), 1);
    }

    #[test]
    fn intents_change_the_hash() {
        let mut with = sim(1);
        let mut without = sim(1);
        with.push_intent(SimTime(10), Intent::SetTimeScale(TimeScale::X5))
            .unwrap();
        with.run_until(SimTime(100), true);
        without.run_until(SimTime(100), true);
        assert_ne!(with.state_hash(), without.state_hash());
    }

    #[test]
    fn intent_for_past_tick_is_an_error() {
        let mut s = sim(1);
        s.run_until(SimTime(100), true);
        assert!(
            s.push_intent(SimTime(99), Intent::SetTimeScale(TimeScale::X5))
                .is_err()
        );
        assert!(
            s.push_intent(SimTime(100), Intent::SetTimeScale(TimeScale::X5))
                .is_ok()
        );
    }

    #[test]
    fn needs_decay_over_time() {
        let mut s = sim(1);
        let before = s.state_hash();
        s.run_until(SimTime::at(0, 1, 0), true);
        assert_ne!(before, s.state_hash());
    }
}
