use super::*;
use crate::test_support::registry;

fn person(thrift: f32, conscientiousness: f32) -> Personality {
    Personality {
        thrift,
        conscientiousness,
        ..Personality::default()
    }
}

#[test]
fn weight_follows_personality_and_volume() {
    let row = ChoiceWeight {
        base: 20.0,
        thrift: 10.0,
        conscientiousness: -30.0,
        max_empties_volume: Some(4),
    };
    assert_eq!(weight(&row, &person(0.0, 0.0), 0), 20_000);
    assert_eq!(weight(&row, &person(0.5, 0.0), 4), 25_000);
    assert_eq!(weight(&row, &person(-1.0, -1.0), 4), 40_000);
    // Nie negativ, über der Grenze null.
    assert_eq!(weight(&row, &person(0.0, 1.0), 0), 0);
    assert_eq!(weight(&row, &person(1.0, -1.0), 5), 0);
}

#[test]
fn pick_covers_all_shares_and_falls_back_to_the_last() {
    assert_eq!(pick(&[], 5), None);
    assert_eq!(pick(&[(1, 0), (3, 0)], u64::MAX), Some(3));
    let weights = [(0, 1), (2, 0), (3, 2), (5, 1)];
    // Vier gleiche Teile des Wertebereichs, je Anfang und Ende.
    let quarter = 1u64 << 62;
    for (n, index) in [(0, 0), (1, 3), (2, 3), (3, 5)] {
        let first = n * quarter;
        assert_eq!(pick(&weights, first), Some(index));
        assert_eq!(pick(&weights, first + (quarter - 1)), Some(index));
    }
}

/// Bei festen Zügen: Mit der Sparsamkeit behalten mehr ihr Leergut, mit der
/// Gewissenhaftigkeit kommt mehr in den Mülleimer und weniger bleibt liegen.
#[test]
fn empties_shares_are_monotonic_per_trait() {
    let rows = &registry().balance.choices["empties"];
    let counts = |p: Personality| {
        let weights: Vec<_> = rows.iter().map(|r| weight(r, &p, 1)).enumerate().collect();
        let mut counts = [0u32; 4];
        for n in 0..1_000u64 {
            counts[pick(&weights, n * (u64::MAX / 1_000)).unwrap()] += 1;
        }
        counts
    };
    let grid = || (-10i8..=10).map(|n| f32::from(n) / 10.0);
    let (bin, leave, keep) = (0, 2, 3);
    for fixed in grid() {
        let by_thrift: Vec<_> = grid().map(|t| counts(person(t, fixed))).collect();
        assert!(by_thrift.is_sorted_by_key(|c| c[keep]), "{by_thrift:?}");
        assert!(by_thrift[0][keep] < by_thrift[20][keep]);
        let by_care: Vec<_> = grid().map(|c| counts(person(fixed, c))).collect();
        assert!(by_care.is_sorted_by_key(|c| c[bin]), "{by_care:?}");
        assert!(by_care.iter().rev().is_sorted_by_key(|c| c[leave]));
        assert!(by_care[0][bin] < by_care[20][bin]);
        assert!(by_care[0][leave] > by_care[20][leave]);
    }
}
