//! Hilfen für deterministische Simulation (Projektplan, „Regeln für Determinismus“).

use crate::economy::AccountId;
pub use city_core::hash::{StateHasher, splitmix64};
use city_core::{AgentId, ObjectId, SimTime};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

/// Eigener RNG pro Agent, abgeleitet aus Welt-Seed und stabiler ID.
/// Systeme nutzen nie einen globalen Zufallsgenerator.
pub fn agent_rng(world_seed: u64, id: AgentId) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(splitmix64(world_seed ^ (u64::from(id.raw()) << 1 | 1)))
}

/// Strom des Objekt-RNG (Issue #54). Gerade Werte (`id << 1`), die Agenten
/// nutzen ungerade ([`agent_rng`]); dazu ein eigener Strom, damit auch ein
/// zufällig gleiches `ObjectId`/`AgentId`-Paar nie dieselbe Folge zieht.
pub const WEAR_STREAM: u64 = 0x5745_4152_5f30_3534; // "WEAR_054"

/// Eigener RNG je Objekt für Ausfallwürfe (Issue #54, Entwurf 1.1),
/// abgeleitet aus Welt-Seed und stabiler `ObjectId`.
pub fn object_rng(world_seed: u64, id: ObjectId) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(splitmix64(
        world_seed ^ WEAR_STREAM ^ (u64::from(id.raw()) << 1),
    ))
}

/// Strom der Ablagepose (Issue #79).
pub const DROP_STREAM: u64 = 0x4954_454D_5F44_524F; // "ITEM_DRO"

/// Zufall für die Pose, an der `id` im Tick `tick` etwas ablegt (Issue #79).
/// Zustandslos: Der `AgentRng` des Agenten rückt nicht vor, und die Regel ist
/// in jeder LOD-Stufe dieselbe. Tick und Agent genügen, denn niemand legt
/// zwei Dinge im selben Tick ab.
pub fn drop_rng(world_seed: u64, tick: SimTime, id: AgentId) -> ChaCha8Rng {
    agent_rng(world_seed ^ DROP_STREAM ^ splitmix64(tick.ticks()), id)
}

/// Strom der gewichteten Wahl (Issue #79).
pub const CHOICE_STREAM: u64 = 0x5745_4947_4854_4544; // "WEIGHTED"

/// Zufall für die Wahl eines `WeightedOf`-Schritts von `id` (Issue #79).
/// `started_at` ist der Beginn des Tasks und `step` benennt den Schritt darin:
/// Ein wiederholter Abstieg zieht so dasselbe, und der `AgentRng` rückt nicht
/// vor.
pub fn choice_rng(world_seed: u64, started_at: SimTime, step: u64, id: AgentId) -> ChaCha8Rng {
    let key = splitmix64(splitmix64(started_at.ticks()) ^ step);
    agent_rng(world_seed ^ CHOICE_STREAM ^ key, id)
}

/// Strom der Freizeit (Issue #246).
pub const PASTIME_STREAM: u64 = 0x5041_5354_494D_4531; // "PASTIME1"

/// Zufall für die Freizeit von `id` (Issue #246). `key` benennt, wofür gezogen wird, etwa
/// einen Abschnitt oder den Beginn eines Spaziergangs. Zustandslos: Der `AgentRng` rückt
/// nicht vor, und was gerade dran ist, folgt aus Seed, ID und Zeit.
pub fn pastime_rng(world_seed: u64, key: u64, id: AgentId) -> ChaCha8Rng {
    agent_rng(world_seed ^ PASTIME_STREAM ^ splitmix64(key), id)
}

/// Strom der Laufkundschaft mit Getränken (Issue #79).
pub const DRINKS_STREAM: u64 = 0x4452_494E_4B53_5F30; // "DRINKS_0"

/// Strom des Kastens, den Laufkundschaft stehen lässt (Issue #79).
pub const CRATE_STREAM: u64 = 0x4352_4154_455F_3739; // "CRATE_79"

/// Zufall eines Betriebs im Tick `tick` für den Strom `stream` (Issue #79).
/// Zustandslos wie [`drop_rng`]. Der Schlüssel ist das Konto, nicht die Stelle
/// im Katalog: Ein weiterer Betrieb verschiebt keine Folge.
pub fn business_rng(
    world_seed: u64,
    stream: u64,
    tick: SimTime,
    business: &AccountId,
) -> ChaCha8Rng {
    let mut key = StateHasher::default();
    business.hash_into(&mut key);
    key.write_u64(tick.ticks());
    ChaCha8Rng::seed_from_u64(splitmix64(world_seed ^ stream ^ splitmix64(key.finish())))
}

/// Strom der Bewerber auf ein Inserat des Spielers (Notiz 0098).
pub const LETTING_STREAM: u64 = 0x4C45_5454_494E_4731; // "LETTING1"

/// Zufall für die Bewerber, die sich im Tick `tick` auf die Wohnung `unit` melden. Zustandslos
/// wie [`business_rng`].
pub fn letting_rng(world_seed: u64, unit: &str, tick: SimTime) -> ChaCha8Rng {
    let mut key = StateHasher::default();
    key.write_str(unit);
    key.write_u64(tick.ticks());
    ChaCha8Rng::seed_from_u64(splitmix64(
        world_seed ^ LETTING_STREAM ^ splitmix64(key.finish()),
    ))
}

/// Prüfsumme über alle Felder eines Werts, gebildet aus seiner Debug-Ausgabe.
/// Gleich nur im selben Build; für den Vergleich von Definitionen und Geometrie
/// im Speicherstand (Notiz 0051).
pub(crate) fn fingerprint(value: &impl std::fmt::Debug) -> u64 {
    struct Sink(StateHasher);
    impl std::fmt::Write for Sink {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut sink = Sink(StateHasher::default());
    std::fmt::Write::write_fmt(&mut sink, format_args!("{value:?}"))
        .expect("Schreiben in den Hasher gelingt immer");
    sink.0.finish()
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

    /// Issue #54: Der Objekt-RNG ist stabil, je Objekt verschieden und nie
    /// die Folge des Agenten mit derselben Roh-ID.
    #[test]
    fn object_rng_is_stable_and_distinct_from_agent_rng() {
        let o1 = object_rng(42, ObjectId(1)).next_u64();
        assert_eq!(o1, object_rng(42, ObjectId(1)).next_u64());
        assert_ne!(o1, object_rng(42, ObjectId(2)).next_u64());
        assert_ne!(o1, object_rng(43, ObjectId(1)).next_u64());
        for raw in 0..64 {
            assert_ne!(
                object_rng(42, ObjectId(raw)).next_u64(),
                agent_rng(42, AgentId(raw)).next_u64(),
                "ID {raw}"
            );
        }
    }

    /// Issue #79: Der Ablage-RNG hängt an Seed, Tick und Agent und ist nie die
    /// Folge des Agenten selbst.
    #[test]
    fn drop_rng_depends_on_seed_tick_and_agent() {
        let draw = |seed, tick, id| drop_rng(seed, SimTime(tick), AgentId(id)).next_u64();
        let base = draw(42, 100, 1);
        assert_eq!(base, draw(42, 100, 1));
        for other in [draw(43, 100, 1), draw(42, 101, 1), draw(42, 100, 2)] {
            assert_ne!(base, other);
        }
        assert_ne!(draw(42, 0, 1), agent_rng(42, AgentId(1)).next_u64());
    }

    /// Issue #79: Die Wahl hängt an Seed, Beginn, Schritt und Agent.
    #[test]
    fn choice_rng_depends_on_seed_start_step_and_agent() {
        let draw =
            |seed, tick, step, id| choice_rng(seed, SimTime(tick), step, AgentId(id)).next_u64();
        let base = draw(42, 100, 7, 1);
        assert_eq!(base, draw(42, 100, 7, 1));
        for other in [
            draw(43, 100, 7, 1),
            draw(42, 101, 7, 1),
            draw(42, 100, 8, 1),
            draw(42, 100, 7, 2),
            drop_rng(42, SimTime(100), AgentId(1)).next_u64(),
        ] {
            assert_ne!(base, other);
        }
    }

    /// Issue #79: Der Betriebs-RNG hängt an Seed, Strom, Tick und Konto.
    #[test]
    fn business_rng_depends_on_seed_stream_tick_and_account() {
        let draw = |seed, stream, tick, unit| {
            let account = AccountId::business("mini", unit);
            business_rng(seed, stream, SimTime(tick), &account).next_u64()
        };
        let base = draw(42, DRINKS_STREAM, 100, "kiosk");
        assert_eq!(base, draw(42, DRINKS_STREAM, 100, "kiosk"));
        for other in [
            draw(43, DRINKS_STREAM, 100, "kiosk"),
            draw(42, CRATE_STREAM, 100, "kiosk"),
            draw(42, DRINKS_STREAM, 101, "kiosk"),
            draw(42, DRINKS_STREAM, 100, "bakery"),
        ] {
            assert_ne!(base, other);
        }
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
