//! Hilfen für deterministische Simulation (Projektplan, „Regeln für Determinismus“).

use city_core::AgentId;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

/// Eigener RNG pro Agent, abgeleitet aus Welt-Seed und stabiler ID.
/// Systeme nutzen nie einen globalen Zufallsgenerator.
pub fn agent_rng(world_seed: u64, id: AgentId) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(splitmix64(world_seed ^ (u64::from(id.raw()) << 1 | 1)))
}

/// SplitMix64 – verteilt benachbarte IDs auf unkorrelierte Seeds.
pub const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// FNV-1a (64 Bit). Stabil über Rust-Versionen hinweg, anders als `DefaultHasher`.
#[derive(Clone, Copy, Debug)]
pub struct StateHasher(u64);

impl Default for StateHasher {
    fn default() -> Self {
        Self(0xCBF2_9CE4_8422_2325)
    }
}

impl StateHasher {
    pub fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01B3);
        }
    }

    pub fn write_u64(&mut self, v: u64) {
        self.write(&v.to_le_bytes());
    }

    pub fn write_f32(&mut self, v: f32) {
        self.write(&v.to_bits().to_le_bytes());
    }

    pub fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write(s.as_bytes());
    }

    pub fn finish(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Agent;
    use bevy_ecs::prelude::*;
    use rand_chacha::rand_core::Rng;

    #[test]
    fn agent_rng_is_stable_and_distinct() {
        let a1 = agent_rng(42, AgentId(1)).next_u64();
        let a1_again = agent_rng(42, AgentId(1)).next_u64();
        let a2 = agent_rng(42, AgentId(2)).next_u64();
        assert_eq!(a1, a1_again);
        assert_ne!(a1, a2);
    }

    #[derive(Component)]
    struct Marker;

    /// Spike „Query-Determinismus“: Die Iterationsreihenfolge von bevy_ecs
    /// hängt an Archetypen und Speicherreihenfolge. Nach Sortierung über die
    /// stabile ID ist sie unabhängig davon.
    #[test]
    fn sorted_query_order_survives_archetype_changes() {
        let mut world = World::new();
        let entities: Vec<Entity> = (0..20)
            .map(|i| world.spawn(Agent { id: AgentId(i) }).id())
            .collect();

        // Archetypen umsortieren: Komponenten hinzufügen und entfernen, Despawns.
        for (i, &e) in entities.iter().enumerate() {
            if i % 3 == 0 {
                world.entity_mut(e).insert(Marker);
            }
        }
        world.despawn(entities[5]);
        world.entity_mut(entities[6]).insert(Marker);
        world.entity_mut(entities[0]).remove::<Marker>();
        world.spawn(Agent { id: AgentId(5) });

        let mut query = world.query::<&Agent>();
        let raw: Vec<u32> = query.iter(&world).map(|a| a.id.raw()).collect();
        let mut sorted = raw.clone();
        sorted.sort_unstable();

        let expected: Vec<u32> = (0..20).collect();
        assert_eq!(sorted, expected, "sortierte Reihenfolge ist stabil");
        // Unsortiert ist die Reihenfolge nach den Archetyp-Wechseln nicht mehr
        // aufsteigend – genau deshalb ist die Sortierung Pflicht.
        assert_ne!(raw, expected);
    }
}
