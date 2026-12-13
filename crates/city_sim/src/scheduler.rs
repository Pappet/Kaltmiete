//! Ereignisgetriebener Scheduler (Projektplan, „Ereignisgetriebener Scheduler
//! für LOD 2“ und „Ereignissprung“).
//!
//! Jeder Agent hat einen Weckzeitpunkt `next_wake`. Alle Weckzeitpunkte stehen
//! in einer Prioritätswarteschlange, sortiert nach `(next_wake, AgentId)`. Pro
//! Tick werden nur fällige Agenten geweckt, immer in `AgentId`-Reihenfolge.
//!
//! In M1 laufen alle Agenten in LOD 2. Bis die Aktionswahl (Issue #10) steht,
//! „wartet“ ein geweckter Agent nur eine zufällige Zeit und legt sich wieder
//! schlafen (`idle_until_next_wake`). Das reicht, um Reihenfolge, Zufall und
//! Ereignissprung zu prüfen.

use crate::determinism::StateHasher;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_core::{AgentId, SimTime};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// Simulations-Detailstufe eines Agenten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LodLevel {
    /// Voll simuliert, jeder Tick (ab M3).
    Full,
    /// Ereignisgetrieben; Start und Ende von Tätigkeiten sind Ereignisse.
    #[default]
    Abstract,
}

/// LOD-Stufe und nächster Weckzeitpunkt eines Agenten.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimLod {
    pub level: LodLevel,
    pub next_wake: SimTime,
}

/// Eigener Zufallsgenerator des Agenten, abgeleitet aus Welt-Seed und `AgentId`
/// (`determinism::agent_rng`). Sein Fortschritt gehört zum Zustand.
#[derive(Component, Clone, Debug)]
pub struct AgentRng(pub ChaCha8Rng);

/// Wie oft der Agent bisher geweckt wurde und an welcher Stelle der globalen
/// Weckreihenfolge zuletzt. Platzhalter-Zustand, bis echte Tasks existieren;
/// macht die Verarbeitungsreihenfolge im Zustands-Hash sichtbar.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeStats {
    pub wakes: u64,
    pub last_order: u64,
}

/// Prioritätswarteschlange aller Weckzeitpunkte.
///
/// Einträge werden nicht entfernt, wenn sich `next_wake` ändert; veraltete
/// Einträge werden beim Entnehmen gegen `SimLod::next_wake` geprüft und
/// verworfen (lazy deletion).
#[derive(Resource, Debug, Default)]
pub struct WakeQueue {
    heap: BinaryHeap<Reverse<(SimTime, AgentId)>>,
}

impl WakeQueue {
    pub fn schedule(&mut self, id: AgentId, at: SimTime) {
        self.heap.push(Reverse((at, id)));
    }

    /// Frühester eingetragener Weckzeitpunkt (kann veraltet sein; dann wird
    /// höchstens ein Tick zu früh angehalten, nie zu spät).
    pub fn next_wake(&self) -> Option<SimTime> {
        self.heap.peek().map(|Reverse((t, _))| *t)
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    /// Entnimmt alle Einträge bis einschließlich `now`, sortiert nach
    /// `(Zeit, AgentId)`.
    fn pop_due(&mut self, now: SimTime) -> Vec<(SimTime, AgentId)> {
        let mut due = Vec::new();
        while let Some(Reverse((t, id))) = self.heap.peek().copied() {
            if t > now {
                break;
            }
            self.heap.pop();
            due.push((t, id));
        }
        due
    }
}

/// Zuordnung stabile ID → Entity. Entity-IDs hängen von der Spawn-Reihenfolge
/// ab und dürfen deshalb nie entscheidungsrelevant sein.
#[derive(Resource, Debug, Default)]
pub struct AgentIndex(pub BTreeMap<AgentId, Entity>);

/// In diesem Tick geweckte Agenten, aufsteigend nach `AgentId`.
#[derive(Resource, Debug, Default)]
pub struct DueAgents(pub Vec<AgentId>);

/// Laufende Nummer für `WakeStats::last_order`.
#[derive(Resource, Debug, Default)]
pub struct WakeCounter(pub u64);

/// Wecken: fällige Einträge entnehmen, veraltete verwerfen, nach `AgentId` sortieren.
pub fn wake_agents(
    clock: Res<Clock>,
    mut queue: ResMut<WakeQueue>,
    index: Res<AgentIndex>,
    mut due: ResMut<DueAgents>,
    lods: Query<&SimLod>,
) {
    due.0.clear();
    for (t, id) in queue.pop_due(clock.now) {
        let Some(&entity) = index.0.get(&id) else {
            continue; // Agent existiert nicht mehr.
        };
        match lods.get(entity) {
            Ok(lod) if lod.level == LodLevel::Abstract && lod.next_wake == t => due.0.push(id),
            _ => {} // veralteter Eintrag
        }
    }
    due.0.sort_unstable();
    due.0.dedup();
}

/// Kürzeste und längste Wartezeit des Platzhalter-Verhaltens in Spielminuten.
const IDLE_MINUTES: (u64, u64) = (10, 60);

/// Platzhalter für die Aktionswahl (Issue #10): Der Agent wartet eine zufällige
/// Zeit und wird dann erneut geweckt. Läuft sequentiell in `AgentId`-Reihenfolge.
pub fn idle_until_next_wake(
    clock: Res<Clock>,
    due: Res<DueAgents>,
    index: Res<AgentIndex>,
    mut queue: ResMut<WakeQueue>,
    mut counter: ResMut<WakeCounter>,
    mut agents: Query<(&mut SimLod, &mut AgentRng, &mut WakeStats)>,
) {
    for id in &due.0 {
        let Ok((mut lod, mut rng, mut stats)) = agents.get_mut(index.0[id]) else {
            continue;
        };
        counter.0 += 1;
        stats.wakes += 1;
        stats.last_order = counter.0;

        let wait = random_minutes(&mut rng.0, IDLE_MINUTES) * SimTime::TICKS_PER_MINUTE;
        lod.next_wake = clock.now + wait;
        queue.schedule(*id, lod.next_wake);
    }
}

/// Gleichverteilte ganze Spielminuten in `[min, max]`.
pub fn random_minutes(rng: &mut ChaCha8Rng, (min, max): (u64, u64)) -> u64 {
    min + rng.next_u64() % (max - min + 1)
}

/// Erster Weckzeitpunkt eines neuen Agenten: über die erste Stunde verteilt,
/// damit nicht alle im selben Tick aufwachen.
pub fn initial_wake(now: SimTime, rng: &mut ChaCha8Rng) -> SimTime {
    now + rng.next_u64() % SimTime::TICKS_PER_HOUR
}

/// Schreibt den Scheduler-Zustand eines Agenten in den Hash.
pub fn hash_agent(h: &mut StateHasher, lod: &SimLod, rng: &AgentRng, stats: &WakeStats) {
    h.write_u64(lod.level as u64);
    h.write_u64(lod.next_wake.ticks());
    h.write(&rng.0.get_word_pos().to_le_bytes());
    h.write_u64(stats.wakes);
    h.write_u64(stats.last_order);
}

/// Periodische Takte als `(Periode, Versatz)` in Ticks. Alle sind an absolute
/// Tick-Nummern ausgerichtet (Projektplan, „Ereignissprung“, Determinismus).
pub const PERIODIC_TICKS: [(u64, u64); 4] = [
    // Bedürfnisse, Status-Effekte, Raumklima: alle 5 Spielminuten.
    (SimTime::NEEDS_PERIOD, 0),
    // Wetter, Ladenbestände, Lieferungen: stündlich.
    (SimTime::TICKS_PER_HOUR, 0),
    // Tagesplanung, Verschleiß, Zufriedenheit: täglich ab 04:00.
    (SimTime::TICKS_PER_DAY, 4 * SimTime::TICKS_PER_HOUR),
    // Mieten, Löhne, Grundsteuer: wöchentlich Montag 08:00 (Tag 0 ist Montag).
    (SimTime::TICKS_PER_WEEK, 8 * SimTime::TICKS_PER_HOUR),
];

/// Frühester periodischer Takt ab `now` (einschließlich).
pub fn next_periodic_tick(now: SimTime) -> SimTime {
    PERIODIC_TICKS
        .iter()
        .map(|&(period, offset)| next_at_or_after(now, period, offset))
        .min()
        .expect("PERIODIC_TICKS ist nicht leer")
}

fn next_at_or_after(now: SimTime, period: u64, offset: u64) -> SimTime {
    let t = now.ticks();
    if t <= offset {
        return SimTime(offset);
    }
    let k = (t - offset).div_ceil(period);
    SimTime(offset + k * period)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::determinism::agent_rng;

    #[test]
    fn periodic_ticks_are_absolute() {
        assert_eq!(next_periodic_tick(SimTime(0)), SimTime(0));
        assert_eq!(next_periodic_tick(SimTime(1)), SimTime(600));
        assert_eq!(next_periodic_tick(SimTime(600)), SimTime(600));
        // Der Wochentakt (Montag 08:00) liegt ebenfalls auf einem 5-Minuten-Takt.
        assert_eq!(
            next_at_or_after(
                SimTime::at(0, 8, 0) + 1,
                SimTime::TICKS_PER_WEEK,
                8 * SimTime::TICKS_PER_HOUR
            ),
            SimTime::at(7, 8, 0)
        );
        assert_eq!(
            next_at_or_after(
                SimTime::at(2, 3, 0),
                SimTime::TICKS_PER_DAY,
                4 * SimTime::TICKS_PER_HOUR
            ),
            SimTime::at(2, 4, 0)
        );
    }

    #[test]
    fn pop_due_orders_by_time_then_id() {
        let mut q = WakeQueue::default();
        q.schedule(AgentId(5), SimTime(10));
        q.schedule(AgentId(2), SimTime(10));
        q.schedule(AgentId(9), SimTime(7));
        q.schedule(AgentId(1), SimTime(11));
        assert_eq!(
            q.pop_due(SimTime(10)),
            vec![
                (SimTime(7), AgentId(9)),
                (SimTime(10), AgentId(2)),
                (SimTime(10), AgentId(5))
            ]
        );
        assert_eq!(q.next_wake(), Some(SimTime(11)));
    }

    #[test]
    fn random_minutes_stay_in_range() {
        let mut rng = agent_rng(1, AgentId(1));
        for _ in 0..1000 {
            let m = random_minutes(&mut rng, IDLE_MINUTES);
            assert!((IDLE_MINUTES.0..=IDLE_MINUTES.1).contains(&m));
        }
    }
}
