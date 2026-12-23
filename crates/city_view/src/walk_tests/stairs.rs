//! Treppenhaus mit Wänden: Niemand stürzt mehr ab, und hinter keiner Wand
//! bleibt jemand hängen.

use super::*;
use city_graybox::stairs::{RISERS_PER_FLIGHT, riser_height_mm};

/// Tiefster erlaubter Fall: eine Stufe und die Bodenhaftung des Zustands.
pub(super) const MAX_DROP: f32 = 0.167 + 0.015;

/// Standplätze rund um eine Treppe auf beiden Stockwerken: Boden ringsum und
/// darunter, beide Läufe, Podest. Belegtes fällt heraus, auf den Läufen auch
/// die Plätze an ihren Enden, wo die Kapsel schon den Boden oder das Podest
/// berührt.
fn standing_places(mini: &mut Mini, st: &city_graybox::Stair) -> Vec<WalkState> {
    let f = st.footprint;
    let base = floor_elevation_mm(st.floor);
    let landing = base + riser_height_mm(RISERS_PER_FLIGHT);
    let ramps = stair_ramps(st);
    let mut out = Vec::new();
    for x in (f.x0 - 1_000..=f.x1).step_by(250) {
        for z in (f.y0 - 1_000..=f.y1 + 750).step_by(250) {
            let mut heights = vec![base, base + 3_000, landing];
            for ((from, to), (v0, v1)) in ramps.iter().zip(st.lanes()) {
                let t = f64::from(z - from[2]) / f64::from(to[2] - from[2]);
                if (0.0..=1.0).contains(&t) && (v0..=v1).contains(&x) {
                    // Die runde Kapsel (0,3 m Radius samt Haut) berührt die Rampe
                    // neben dem Fuß, der Fuß schwebt rund 50 mm darüber.
                    let slope = f64::from(to[1] - from[1]) / f64::from(to[2] - from[2]);
                    let lift = 300.0 * (slope.hypot(1.0) - 1.0);
                    let y = t * f64::from(to[1] - from[1]) + lift;
                    heights.push(from[1] + y.round() as i32);
                }
            }
            for y in heights {
                if let Ok(state) = mini.stand(world([x, y, z])) {
                    out.push(state);
                }
            }
        }
    }
    out
}

/// Kommt der Spieler binnen einer Sekunde 0,2 m weit, zuerst in Richtung `back`,
/// sonst in einer der sieben anderen?
fn leaves(mini: &mut Mini, from: &WalkState, back: Vec3) -> bool {
    (0..8).any(|i| {
        let mut probe = *from;
        let wish = Quat::from_rotation_y((i as f32 * 45.0).to_radians()) * back;
        (0..64).any(|_| {
            mini.step(&mut probe, wish, false);
            (probe.foot - from.foot).length() > 0.2
        })
    })
}

/// Aus jeder Lage in einem Treppenhaus 3 m weit gegen jede Kante und Wand,
/// gehend und rennend, je Platz in acht Richtungen, von Platz zu Platz um 22,5°
/// gedreht: Kein Fall geht tiefer als eine Stufe. Wer am Ende auf, unter oder
/// zwischen den Wänden der Treppe steht, kommt auch wieder weg.
#[test]
fn mini_kein_absturz() {
    let mut mini = Mini::new();
    let stairs = mini.gb.stairs.clone();
    let mut problems = Vec::new();
    let (mut total, mut runs, mut airborne, mut deepest) = (0, 0_u32, 0_u32, 0.0_f32);
    for st in &stairs {
        let places = standing_places(&mut mini, st);
        let base = mm_to_meters(floor_elevation_mm(st.floor));
        let count = |from: f32, to: f32| {
            let within = |s: &&WalkState| (from..to).contains(&(s.foot.y - base));
            places.iter().filter(within).count()
        };
        let label = format!("{} → {}", st.lower_key, st.upper_key);
        let level = [0.0, 1.5, 3.0].map(|y| count(y - 0.02, y + 0.02));
        let flights = [0.0, 1.5].map(|y| count(y + 0.02, y + 1.48));
        eprintln!(
            "{label}: {} Plätze, unten/Podest/oben {level:?}, Lauf 1/2 {flights:?}",
            places.len()
        );
        assert!(
            level[0] > 40 && level[1] >= 8 && level[2] > 40 && flights.iter().all(|&n| n >= 12),
            "{label}: {level:?} {flights:?}"
        );
        total += places.len();
        let f = st.footprint;
        for (i, start) in places.into_iter().enumerate() {
            for turn in 0..8 {
                let degrees = turn as f32 * 45.0 + (i % 2) as f32 * 22.5;
                let wish = Quat::from_rotation_y(degrees.to_radians()) * Vec3::X;
                for run in [false, true] {
                    let mut state = start;
                    runs += 1;
                    for _ in 0..if run { 64 } else { 128 } {
                        let safe = state.last_safe.y;
                        let report = mini.step(&mut state, wish, run);
                        airborne += u32::from(!report.grounded);
                        // Auch der Schritt, der wieder aufsetzt, zählt.
                        let drop = safe - state.foot.y;
                        deepest = deepest.max(drop);
                        if drop > MAX_DROP || report.reset {
                            problems.push(format!(
                                "{label}: von {} nach {wish}, {} m/s: {drop:.3} m tief bei {}",
                                start.foot,
                                mini.speed(run),
                                state.foot
                            ));
                            break;
                        }
                    }
                    let [x, z] = [state.foot.x, state.foot.z].map(|v| (v * 1_000.0) as i32);
                    if f.contains_point(x, z) && !leaves(&mut mini, &state, -wish) {
                        problems.push(format!("{label}: sitzt fest, {state:?}"));
                    }
                }
            }
        }
    }
    eprintln!(
        "{total} Plätze, {runs} Wege, {airborne} Schritte in der Luft, tiefster Fall \
         {deepest:.3} m"
    );
    let some = &problems[..problems.len().min(10)];
    assert!(
        problems.is_empty(),
        "{} Befunde:\n{}",
        problems.len(),
        some.join("\n")
    );
}
