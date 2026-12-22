use super::*;
use crate::components::Agent;
use crate::scheduler::{LodLevel, SimLod};
use crate::test_support::{StraightBackend, busy_world};
use city_nav::{AgentShape, NavBackend, NavMeshData};

const T0: SimTime = SimTime(1_000);
const TILE_A: Option<TileId> = Some(TileId(1));
const TILE_B: Option<TileId> = Some(TileId(2));

/// Weg in Kachel A ab [`T0`], ohne Slot am Ende.
fn path(ticks: u64, points: &[[i32; 3]]) -> LegPath {
    let tiles = vec![TILE_A; points.len() - 1];
    LegPath::new(T0, ticks, points.to_vec(), tiles, TILE_A, None)
}

/// Gerader Weg der Länge `len` entlang x.
fn line(len: i32, ticks: u64) -> LegPath {
    path(ticks, &[[0, 0, 0], [len, 0, 0]])
}

/// Größter Schritt je Achse über den ganzen Weg, Tick für Tick.
fn max_step_mm(leg: &LegPath) -> u64 {
    (leg.depart.ticks()..leg.arrive.ticks())
        .map(|t| segment_len_mm(leg.position(SimTime(t)), leg.position(SimTime(t + 1))))
        .max()
        .unwrap()
}

mod leg_math {
    use super::*;
    use proptest::prelude::*;

    /// Issue #119: Für jede Länge und jede Dauer gilt `arrive > depart`,
    /// das Höchsttempo hält immer, das Mindesttempo ab 32 mm Länge. Eine
    /// Dauer dazwischen bleibt, wie die Simulation sie rechnet.
    #[test]
    fn clamp_holds_for_every_length_and_duration() {
        let lengths =
            (0..=5_000).chain([119_999, 120_000, 120_001, 16_000_000, u64::from(u32::MAX)]);
        for len in lengths {
            let (lo, hi) = (clamp_ticks(len, 0), clamp_ticks(len, u64::MAX));
            assert!((1..=hi).contains(&lo), "L={len}: {lo}..={hi}");
            for ticks in [0, 1, 2, 80, 173, lo - 1, lo, hi, hi + 1, u64::MAX] {
                let d = clamp_ticks(len, ticks);
                assert!(len <= d * MAX_MM_PER_TICK, "zu schnell: L={len}, D={ticks}");
                assert!(
                    len < MIN_MM_PER_TICK || len >= d * MIN_MM_PER_TICK,
                    "zu langsam: L={len}, D={ticks}"
                );
                if (lo..=hi).contains(&ticks) {
                    assert_eq!(d, ticks, "L={len}: gültige Dauer verändert");
                }
            }
        }
    }

    proptest! {
        /// Ein Weg steht nie: Nach 48 Ticks ist er zu Ende oder auf seiner
        /// Strecke mindestens 1,5 m weiter, auf einer Kante wie im Raum. Ein
        /// Wächter, der laufende Wege auf Fortschritt prüft, fände nichts.
        #[test]
        fn weg_steht_nie(
            points in prop::collection::vec([-40_000..40_000_i32, 0..6_000, -40_000..40_000], 1..8),
            ticks in 1..20_000_u64,
            inside: bool,
            at in 0..1_000_u64,
        ) {
            let mut leg = path(ticks, &points);
            match inside {
                true => leg.arrive = leg.depart + (leg.total_mm() * 16).div_ceil(1_000).max(1),
                false => drop(leg.clamp_speed()),
            }
            let walked = |t: SimTime| match leg.progress(t) {
                Progress::Segment { index, offset_mm } => leg.cum_len_mm[index] + offset_mm,
                Progress::End => leg.total_mm(),
            };
            let now = leg.depart + (leg.arrive - leg.depart) * at / 1_000;
            let later = now + 48;
            prop_assert!(
                later >= leg.arrive || walked(later) >= walked(now) + 1_500,
                "{} → {} mm von {:?}", walked(now), walked(later), leg
            );
        }
    }

    #[test]
    fn clamp_at_the_edges() {
        for (len, sim_ticks, expected) in [
            // Kein Weg oder kürzer als ein Tick Mindesttempo: ein Tick.
            (0, 0, 1),
            (0, 173, 1),
            (1, 173, 1),
            (31, 80, 1),
            (32, 80, 1),
            (63, 80, 1),
            (64, 80, 2),
            // Höchsttempo: genau 120 mm passen in einen Tick.
            (119, 0, 1),
            (120, 1, 1),
            (121, 1, 2),
            (121, 80, 3),
            // Sehr lang (16 km), Dauer 0 und unbegrenzt.
            (16_000_000, 0, 133_334),
            (16_000_000, u64::MAX, 500_000),
        ] {
            assert_eq!(
                clamp_ticks(len, sim_ticks),
                expected,
                "L={len}, D={sim_ticks}"
            );
        }
    }

    #[test]
    fn every_length_and_duration_yields_a_walkable_leg() {
        for len in [0, 1, 31, 32, 33, 34, 119, 120, 121, 5_000] {
            for ticks in [0, 1, 80, 173] {
                let mut leg = line(len, ticks);
                assert_eq!(leg.arrive, T0 + ticks.max(1));
                let clamped = leg.clamp_speed();
                assert!(leg.arrive > leg.depart, "L={len}, D={ticks}");
                assert_eq!(clamped, leg.arrive != T0 + ticks.max(1));
                assert!(!leg.clamp_speed(), "zweite Klemme ändert nichts");
                assert_eq!(leg.position(T0), [0; 3]);
                assert_eq!(leg.position(leg.arrive), [len, 0, 0]);
                assert!(max_step_mm(&leg) <= MAX_MM_PER_TICK, "L={len}, D={ticks}");
            }
        }
    }

    #[test]
    fn a_single_point_waits_there() {
        let leg = LegPath::new(T0, 5, vec![[7, 8, 9]], vec![], TILE_B, Some(3));
        assert_eq!(leg.points_mm, [[7, 8, 9]; 2]);
        assert_eq!(leg.cum_len_mm, [0, 0]);
        assert_eq!(leg.tiles, [TILE_B]);
        for t in 0..10 {
            assert_eq!(leg.position(T0 + t), [7, 8, 9]);
        }
    }

    #[test]
    #[should_panic(expected = "ein Weg hat einen Punkt mehr als Segmente")]
    fn tiles_must_match_the_segments() {
        LegPath::new(T0, 5, vec![[0; 3], [1; 3]], vec![], None, None);
    }

    /// Segmente der Länge 0 am Anfang, in der Mitte und am Ende ändern den
    /// Verlauf nicht.
    #[test]
    fn zero_length_segments_are_skipped() {
        let (a, b, c) = ([0, 0, 0], [300, 0, 0], [300, 0, 400]);
        let plain = path(70, &[a, b, c]);
        let padded = path(70, &[a, a, a, b, b, c, c]);
        assert_eq!(padded.cum_len_mm, [0, 0, 0, 300, 300, 700, 700]);
        for t in 0..=71 {
            assert_eq!(padded.position(T0 + t), plain.position(T0 + t), "Tick {t}");
        }
        assert_eq!(plain.position(T0 + 30), b, "Knick genau erreicht");
        assert_eq!(plain.position(T0 + 50), [300, 0, 200]);
    }

    /// Rundung zu −∞ auf beiden Seiten des Ursprungs: Ein um ganze Meter
    /// verschobener Weg verläuft gleich.
    #[test]
    fn negative_coordinates_round_like_positive_ones() {
        let near = path(97, &[[10, 0, 20], [3_010, 200, -980], [10, 0, 20]]);
        let far = path(
            97,
            &[
                [-8_990, -6_000, -8_980],
                [-5_990, -5_800, -9_980],
                [-8_990, -6_000, -8_980],
            ],
        );
        for t in 0..=97 {
            let (p, q) = (near.position(T0 + t), far.position(T0 + t));
            assert_eq!([p[0] - 9_000, p[1] - 6_000, p[2] - 9_000], q, "Tick {t}");
        }
        // −1 × 1/3 wird −1, nicht 0.
        assert_eq!(lerp(0, -1, 1, 3), -1);
        assert_eq!(lerp(0, 1, 1, 3), 0);
    }

    #[test]
    fn outside_the_time_span_the_body_stands_at_the_ends() {
        let leg = line(1_000, 1);
        assert_eq!(leg.position(SimTime(0)), [0, 0, 0], "vor der Abfahrt");
        assert_eq!(leg.position(T0), [0, 0, 0]);
        assert_eq!(leg.position(T0 + 1), [1_000, 0, 0], "d = 1");
        assert_eq!(leg.position(SimTime(u64::MAX)), [1_000, 0, 0]);
    }

    /// Diagonale über den ganzen erlaubten Bereich (28 km) und eine Dauer von
    /// Jahren: kein Überlauf, monotoner Verlauf.
    #[test]
    fn very_long_legs_do_not_overflow() {
        let m = MAX_COORD_MM;
        let mut leg = path(u64::from(u32::MAX), &[[-m; 3], [m; 3], [-m; 3]]);
        assert_eq!(leg.cum_len_mm[1], 28_377_916);
        let d = leg.arrive - leg.depart;
        assert_eq!(leg.position(T0 + (d - 1)), [-m; 3]);
        let quarter = leg.position(T0 + d / 4);
        assert!(quarter.iter().all(|c| c.abs() <= 1), "{quarter:?}");
        assert!(leg.clamp_speed());
        let mut last = i32::MIN;
        for t in (0..(leg.arrive - T0) / 2).step_by(997) {
            let x = leg.position(T0 + t)[0];
            assert!(x > last);
            last = x;
        }
    }

    /// mm → `f32`-Meter → mm ist im erlaubten Bereich verlustfrei, auch über
    /// den Trait.
    #[test]
    fn transport_to_the_backend_is_lossless() {
        let samples = (0..=MAX_COORD_MM).step_by(997);
        let edge = MAX_COORD_MM - 5_000..=MAX_COORD_MM;
        for v in samples.chain(edge) {
            assert_eq!(world_to_mm(mm_to_world([v, -v, 0])), [v, -v, 0]);
        }
        let (from, to) = ([-8_191_999, 0, 4_321], [3_001, -2_636, 8_191_999]);
        let shape = AgentShape {
            radius: 0.28,
            height: 1.8,
        };
        let found = StraightBackend::default()
            .find_path(
                &NavMeshData::default(),
                mm_to_world(from),
                mm_to_world(to),
                &shape,
            )
            .unwrap();
        let points: Vec<_> = found.points.into_iter().map(world_to_mm).collect();
        assert_eq!(points, [from, to]);
    }
}

mod settle_body {
    use super::*;

    fn yaw(slot: u32) -> Option<i32> {
        (slot == 4).then_some(9_000)
    }

    /// A → Schwelle → B → festes Endstück zum Slot, 100 mm je Tick.
    fn walking(end_slot: Option<u32>) -> Body {
        let points = vec![[0, 0, 0], [1_000, 0, 0], [2_000, 0, 0], [2_500, 0, 0]];
        let tiles = vec![TILE_A, TILE_B, None];
        let mut body = Body::standing([0; 3], 1_234, TILE_A);
        body.at_slot = Some(9);
        body.start_leg(LegPath::new(T0, 25, points, tiles, TILE_B, end_slot));
        body
    }

    #[test]
    fn position_and_tile_follow_the_leg() {
        let mut body = walking(Some(4));
        assert_eq!(body.at_slot, None, "Abfahrt löscht den Slot");
        for (t, x, tile) in [
            (0, 0, TILE_A),
            (9, 900, TILE_A),
            (10, 1_000, TILE_B),
            (19, 1_900, TILE_B),
            // Festes Stück: die zuletzt durchlaufene Kachel bleibt.
            (24, 2_400, TILE_B),
        ] {
            body.settle_body(T0 + t, yaw);
            assert_eq!((body.pos_mm, body.tile), ([x, 0, 0], tile), "Tick {t}");
            assert_eq!((body.yaw_cdeg, body.at_slot), (1_234, None), "Tick {t}");
            assert!(body.leg.is_some());
        }
    }

    /// Der Stand hängt nur von `now` ab, nicht von den Zwischenschritten:
    /// Auch wer erst auf dem festen Stück nachsieht, kennt die Kachel davor.
    #[test]
    fn skipping_ticks_gives_the_same_body() {
        let mut stepped = walking(Some(4));
        for t in 0..30 {
            stepped.settle_body(T0 + t, yaw);
            let once = stepped.clone();
            stepped.settle_body(T0 + t, yaw);
            assert_eq!(stepped, once, "zweimal bei Tick {t}");
            let mut jumped = walking(Some(4));
            jumped.settle_body(T0 + t, yaw);
            assert_eq!(jumped, stepped, "Sprung zu Tick {t}");
        }
    }

    #[test]
    fn a_leading_fixed_piece_keeps_the_old_tile() {
        let mut body = Body::standing([0; 3], 0, TILE_B);
        let points = vec![[0, 0, 0], [500, 0, 0], [500, 0, 0], [1_000, 0, 0]];
        body.start_leg(LegPath::new(
            T0,
            10,
            points,
            vec![None, TILE_A, None],
            TILE_A,
            None,
        ));
        body.settle_body(T0 + 4, yaw);
        assert_eq!(body.tile, TILE_B);
        // Auch ein Stück der Länge 0 zählt als durchlaufen.
        body.settle_body(T0 + 5, yaw);
        assert_eq!(body.tile, TILE_A);
    }

    #[test]
    fn the_end_sets_slot_and_yaw() {
        for (end_slot, yaw_cdeg) in [(Some(4), 9_000), (Some(5), 1_234), (None, 1_234)] {
            let mut body = walking(end_slot);
            body.settle_body(T0 + 25, yaw);
            let expected = Body {
                at_slot: end_slot,
                ..Body::standing([2_500, 0, 0], yaw_cdeg, TILE_B)
            };
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn a_standing_body_does_not_change() {
        let mut body = Body::standing([1, 2, 3], 5, TILE_A);
        body.at_slot = Some(4);
        let before = body.clone();
        body.settle_body(T0, yaw);
        assert_eq!(body, before);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic]
    fn a_leg_must_start_at_the_body() {
        Body::standing([1, 0, 0], 0, TILE_A).start_leg(line(100, 1));
    }
}

/// Abnahme 5a (Issue #119): Nur ein Körper schreibt in den Hash. Der
/// Byte-Strom eines Agenten ohne Körper bleibt der alte.
mod body_only_for_full {
    use super::*;

    fn hash_of(write: impl FnOnce(&mut StateHasher)) -> u64 {
        let mut h = StateHasher::default();
        write(&mut h);
        h.finish()
    }

    #[test]
    fn without_a_body_nothing_is_written() {
        assert_eq!(
            hash_of(|h| hash_body(h, None)),
            StateHasher::default().finish()
        );
    }

    /// Feste Kodierung im Hash, hier unabhängig ausgeschrieben.
    #[test]
    fn encoding_is_fixed() {
        let neg = |v: i64| v as u64;
        let mut body = Body::standing([-1, 2, -3], -9_000, Some(TileId(7)));
        let standing = [1, neg(-1), 2, neg(-3), neg(-9_000), 1, 7, 0, 0];
        let words = |list: &[u64]| hash_of(|h| list.iter().for_each(|&w| h.write_u64(w)));
        assert_eq!(hash_of(|h| hash_body(h, Some(&body))), words(&standing));

        let points = vec![[-1, 2, -3], [-1, 2, 0], [3, 2, 0]];
        body.start_leg(LegPath::new(
            SimTime(10),
            5,
            points,
            vec![None, TILE_A],
            TILE_B,
            Some(6),
        ));
        #[rustfmt::skip]
        let walking = [
            1, neg(-1), 2, neg(-3), neg(-9_000), 1, 7, 0, 1,
            10, 15, 3,
            neg(-1), 2, neg(-3), neg(-1), 2, 0, 3, 2, 0,
            0, 3, 7,
            0, 1, 1,
            1, 2, 1, 6,
        ];
        assert_eq!(hash_of(|h| hash_body(h, Some(&body))), words(&walking));
    }

    #[test]
    fn every_field_is_hashed() {
        let mut base = Body::standing([1, 2, 3], 4, TILE_A);
        base.start_leg(path(5, &[[1, 2, 3], [100, 2, 3]]));
        type Edit = (&'static str, fn(&mut Body));
        let edits: [Edit; 12] = [
            ("pos", |b| b.pos_mm[2] = 0),
            ("yaw", |b| b.yaw_cdeg = 0),
            ("tile", |b| b.tile = None),
            ("at_slot", |b| b.at_slot = Some(0)),
            ("leg", |b| b.leg = None),
            ("depart", |b| b.leg.as_mut().unwrap().depart = SimTime(0)),
            ("arrive", |b| b.leg.as_mut().unwrap().arrive = SimTime(0)),
            ("points", |b| b.leg.as_mut().unwrap().points_mm[1][0] = 0),
            ("cum_len", |b| b.leg.as_mut().unwrap().cum_len_mm[1] = 0),
            ("tiles", |b| b.leg.as_mut().unwrap().tiles[0] = None),
            ("end_tile", |b| b.leg.as_mut().unwrap().end_tile = None),
            ("end_slot", |b| b.leg.as_mut().unwrap().end_slot = Some(0)),
        ];
        let base_hash = hash_of(|h| hash_body(h, Some(&base)));
        for (name, edit) in edits {
            let mut body = base.clone();
            edit(&mut body);
            assert_ne!(
                hash_of(|h| hash_body(h, Some(&body))),
                base_hash,
                "{name} fehlt im Hash"
            );
        }
    }

    /// Ein Körper an einem Agenten ändert den Welt-Hash; der maskierte Hash
    /// ist der des Laufs ohne LOD 0.
    #[test]
    fn masked_hash_hides_lod_0() {
        let mut sim = busy_world(3, false);
        let abstract_hash = sim.state_hash();
        assert_eq!(sim.state_hash_masked(), abstract_hash);

        let entity = sim
            .world_mut()
            .query_filtered::<Entity, With<Agent>>()
            .iter(sim.world())
            .next()
            .unwrap();
        sim.world_mut().get_mut::<SimLod>(entity).unwrap().level = LodLevel::Full;
        let full = sim.state_hash();
        assert_ne!(full, abstract_hash);
        assert_eq!(sim.state_hash_masked(), abstract_hash);

        let body = Body::standing([1, 2, 3], 0, TILE_A);
        sim.world_mut().entity_mut(entity).insert(body);
        let with_body = sim.state_hash();
        assert!(with_body != full && with_body != abstract_hash);
        assert_eq!(sim.state_hash_masked(), abstract_hash);

        sim.world_mut().entity_mut(entity).remove::<Body>();
        assert_eq!(sim.state_hash(), full);
    }
}
