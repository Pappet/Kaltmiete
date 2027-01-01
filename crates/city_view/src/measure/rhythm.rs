//! Folgen lange Bilder einem Takt (Issue #255)?
//!
//! Gesucht wird der Abstand, in dem die meisten langen Bilder an derselben Stelle liegen.
//! Ob der Takt aus dem Programm kommt, zeigt seine Stelle in der Sekunde: Jede Szene ist ein
//! eigenes Programm. Ein Takt, der in allen Szenen gleich zur Uhr des Rechners liegt, kommt
//! von außerhalb; einer, der gleich zum Programmstart liegt, von innen.
//!
//! Gerechnet wird erst nach dem Messfenster. Am 1-%-Tief der Szene ändert sich nichts.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::frames::FrameTimes;

/// Lang ist ein Bild ab so vielen mittleren Bildzeiten (Median).
pub const LONG: f32 = 1.5;
/// Abstände, die gesucht werden (Sekunden).
const PERIODS: [f32; 2] = [0.25, 10.0];
/// So viel länger ist je Schritt der nächste gesuchte Abstand, über das Messfenster
/// gerechnet: So verschiebt er sich um höchstens 20 ms.
const STEP: f32 = 0.02;
/// So weit dürfen Bilder eines Takts auseinanderliegen (Sekunden), höchstens aber ein
/// Zehntel des Abstands.
const WIDTH: f32 = 0.1;
/// Seltener ist es kein Takt, sondern Zufall.
const MIN_BEATS: u32 = 6;
/// So viele der möglichen Schläge müssen ein langes Bild haben.
const MIN_SHARE: f32 = 0.75;
/// So selten lägen zufällig verteilte Bilder so dicht. Klein, denn gesucht wird an vielen
/// Stellen.
const MAX_CHANCE: f64 = 1e-7;

/// Ein Bild der Messung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timed {
    /// Sekunden seit Beginn des Messfensters, am Ende des Bilds.
    pub at: f32,
    pub ms: f32,
    /// Warten auf ein freies Bild; `None`, wenn es sich nicht zuordnen ließ.
    pub wait_ms: Option<f32>,
}

/// Beginn des Messfensters auf zwei Uhren.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Began {
    /// Uhr des Rechners seit 1970.
    pub clock: Duration,
    /// Seit dem Start der Ansicht.
    pub program: Duration,
}

/// Was über die langen Bilder einer Szene zu sagen ist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LongFrames {
    /// Ab so vielen Millisekunden zählt ein Bild als lang.
    pub from_ms: f32,
    pub count: u32,
    pub beat: Option<Beat>,
}

/// Takt, dem lange Bilder folgen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    /// Abstand in Sekunden.
    pub period: f32,
    /// Schläge mit einem langen Bild und alle im Messfenster.
    pub hit: u32,
    pub beats: u32,
    /// Lange Bilder im Takt.
    pub frames: u32,
    /// Ihre Dauer im Mittel und darin das Warten auf ein freies Bild.
    pub ms: f32,
    pub wait_ms: Option<f32>,
    /// 1-%-Tief der Szene ohne diese Bilder, nur als Hinweis.
    pub low1_without: f32,
    /// Stelle in der Sekunde (0 bis 1), zur Uhr des Rechners und zum Programmstart. `None`,
    /// wenn der Abstand keine ganzen Sekunden sind.
    pub clock_phase: Option<f32>,
    pub program_phase: Option<f32>,
}

/// Untersucht alle Bilder einer Szene, in ihrer Reihenfolge; `None` ohne Bilder.
pub fn study(frames: &[Timed], began: Began) -> Option<LongFrames> {
    let seconds = frames.last()?.at;
    let mut all: Vec<f32> = frames.iter().map(|f| f.ms).collect();
    let middle = all.len() / 2;
    let (_, median, _) = all.select_nth_unstable_by(middle, f32::total_cmp);
    let from_ms = LONG * *median;
    let long: Vec<Timed> = frames.iter().filter(|f| f.ms >= from_ms).copied().collect();
    let at: Vec<f32> = long.iter().map(|f| f.at).collect();
    let beat = search(&at, seconds).map(|(period, start)| {
        let on = |f: &Timed| f.ms >= from_ms && hits(f.at, period, start);
        let on_beat: Vec<&Timed> = long.iter().filter(|f| on(f)).collect();
        let (hit, beats) = count_beats(&at, period, start, seconds);
        let mut rest = FrameTimes::default();
        frames
            .iter()
            .filter(|f| !on(f))
            .for_each(|f| rest.push(f.ms));
        let waits: Vec<f32> = on_beat.iter().filter_map(|f| f.wait_ms).collect();
        let whole = (period - period.round()).abs() * beats as f32 <= 2.0 * WIDTH;
        let phase = |began: Duration| {
            let phases = on_beat
                .iter()
                .map(|f| (began.as_secs_f64() + f64::from(f.at)).fract() as f32);
            (whole && period >= 0.9).then(|| mean_phase(phases))
        };
        Beat {
            period,
            hit,
            beats,
            frames: on_beat.len() as u32,
            ms: mean(on_beat.iter().map(|f| f.ms)).unwrap_or(0.0),
            wait_ms: mean(waits.into_iter()),
            low1_without: rest.stats().map_or(0.0, |s| s.low1_fps),
            clock_phase: phase(began.clock),
            program_phase: phase(began.program),
        }
    });
    Some(LongFrames {
        from_ms,
        count: long.len() as u32,
        beat,
    })
}

fn mean(values: impl ExactSizeIterator<Item = f32>) -> Option<f32> {
    let n = values.len();
    (n > 0).then(|| values.sum::<f32>() / n as f32)
}

/// Mittlere Stelle auf einem Kreis der Länge 1: 0,98 und 0,02 ergeben 0.
fn mean_phase(phases: impl Iterator<Item = f32>) -> f32 {
    let turn = std::f32::consts::TAU;
    let (x, y) = phases.fold((0.0, 0.0), |(x, y), p| {
        (x + (p * turn).cos(), y + (p * turn).sin())
    });
    (y.atan2(x) / turn).rem_euclid(1.0)
}

fn width(period: f32) -> f32 {
    WIDTH.min(0.1 * period)
}

/// Liegt `at` im Takt, dessen Schläge bei `start` beginnen?
fn hits(at: f32, period: f32, start: f32) -> bool {
    (at - start).rem_euclid(period) <= width(period)
}

/// Schläge mit langem Bild und alle, die ganz im Messfenster liegen.
fn count_beats(at: &[f32], period: f32, start: f32, seconds: f32) -> (u32, u32) {
    let first = start.rem_euclid(period);
    let beats = ((seconds - first - width(period)) / period).floor() + 1.0;
    let beats = beats.max(0.0) as u32;
    let mut seen = vec![false; beats as usize];
    for &at in at.iter().filter(|&&at| hits(at, period, first)) {
        let no = ((at - first) / period).floor();
        if let Some(seen) = seen.get_mut(no as usize).filter(|_| no >= 0.0) {
            *seen = true;
        }
    }
    (seen.iter().filter(|s| **s).count() as u32, beats)
}

/// Wahrscheinlichkeit von mindestens `n` Treffern, wenn im Mittel `mean` zu erwarten sind
/// (Poisson).
fn at_least(n: usize, mean: f64) -> f64 {
    if n as f64 <= mean {
        return 1.0;
    }
    // Über Logarithmen, sonst wird das erste Glied bei vielen Bildern zu null.
    let first = (1..=n).fold(-mean, |p, k| p + (mean / k as f64).ln());
    let first = first.exp();
    let terms = std::iter::successors(Some((first, n)), |&(p, k)| {
        Some((p * mean / (k + 1) as f64, k + 1))
    });
    // Ab hier, über dem Mittel, fallen die Glieder.
    terms.take(1_000).map(|(p, _)| p).sum()
}

/// Abstand und Beginn des deutlichsten Takts. Ein Takt von 1 s liegt auch jede halbe Sekunde
/// an derselben Stelle, trifft dort aber nur jeden zweiten Schlag; bei 2 s fehlt die Hälfte
/// der Bilder. Beides zusammen wählt also den richtigen Abstand.
fn search(at: &[f32], seconds: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32, f32)> = None;
    let mut period = PERIODS[0];
    while period <= PERIODS[1] && seconds / period >= MIN_BEATS as f32 {
        if let Some((start, inside)) = densest(at, period) {
            let (hit, beats) = count_beats(at, period, start, seconds);
            let share = hit as f32 / beats.max(1) as f32;
            let chance = at.len() as f32 * width(period) / period;
            let score = share * (inside as f32 - chance) / at.len() as f32;
            let clear = hit >= MIN_BEATS
                && share >= MIN_SHARE
                && at_least(inside, chance.into()) <= MAX_CHANCE
                && best.is_none_or(|(_, _, s)| score > s);
            if clear {
                best = Some((period, start, score));
            }
        }
        // Über das ganze Messfenster verschiebt sich der letzte Schlag um `STEP`.
        period *= 1.0 + STEP / seconds;
    }
    best.map(|(period, start, _)| (period, start))
}

/// Wo im Abstand die meisten Zeitpunkte dicht beieinanderliegen: Beginn und Anzahl.
fn densest(at: &[f32], period: f32) -> Option<(f32, usize)> {
    let mut phases: Vec<f32> = at.iter().map(|at| at.rem_euclid(period)).collect();
    phases.sort_unstable_by(f32::total_cmp);
    let (n, width) = (phases.len(), width(period));
    let phase = |i: usize| phases[i % n] + if i < n { 0.0 } else { period };
    let (mut end, mut best) = (0, None);
    for (begin, &first) in phases.iter().enumerate() {
        end = end.max(begin);
        while end < begin + n && phase(end) - first <= width {
            end += 1;
        }
        let inside = end - begin;
        if best.is_none_or(|(_, most)| inside > most) {
            best = Some((first, inside));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEGAN: Began = Began {
        clock: Duration::from_millis(1_800_000_000_250),
        program: Duration::from_millis(7_900),
    };

    /// 60 s zu 8 ms; `extra` nennt je Bild, was es länger dauert, aus Nummer und Beginn.
    fn minute(extra: impl Fn(u32, f32) -> f32) -> Vec<Timed> {
        let (mut at, mut no) = (0.0_f64, 0);
        let mut out = Vec::new();
        while at < 60_000.0 {
            let more = extra(no, at as f32 / 1_000.0);
            let ms = 8.0 + more;
            at += f64::from(ms);
            no += 1;
            out.push(Timed {
                at: at as f32 / 1_000.0,
                ms,
                wait_ms: Some(1.0 + more),
            });
        }
        out
    }

    /// Zusatz `ms` im ersten Bild nach jedem Schlag von `period`, der erste bei `first`.
    fn beat(period: f32, first: f32, ms: f32) -> impl Fn(u32, f32) -> f32 {
        let next = std::cell::Cell::new(first);
        move |_, at| {
            if at < next.get() {
                return 0.0;
            }
            next.set(next.get() + period);
            ms
        }
    }

    /// Ein Ruckler je Sekunde: Abstand, Anzahl, das Warten darin und das 1-%-Tief ohne ihn.
    #[test]
    fn findet_den_sekundentakt() {
        let frames = minute(beat(1.0, 0.4, 24.0));
        let long = study(&frames, BEGAN).unwrap();
        assert_eq!((long.from_ms, long.count), (12.0, 60));
        let beat = long.beat.unwrap();
        assert!((beat.period - 1.0).abs() < 0.003, "{beat:?}");
        assert_eq!((beat.hit, beat.beats, beat.frames), (60, 60, 60));
        assert!((beat.ms - 32.0).abs() < 0.01);
        assert!((beat.wait_ms.unwrap() - 25.0).abs() < 0.01);
        assert!((beat.low1_without - 125.0).abs() < 0.1);
        // Das Bild endet 32 ms nach dem Schlag bei 0,4: 0,25 + 0,43 und 0,90 + 0,43.
        let near = |phase: Option<f32>, want: f32| (phase.unwrap() - want).abs() < 0.02;
        assert!(near(beat.clock_phase, 0.685), "{beat:?}");
        assert!(near(beat.program_phase, 0.335), "{beat:?}");
    }

    /// `ms` mehr in zufälligen Bildern, `per_mille` von tausend, mit festem Startwert.
    fn scattered(seed: u64, per_mille: u64, ms: f32) -> impl Fn(u32, f32) -> f32 {
        move |no, _| {
            let mut x = (seed << 32) + u64::from(no);
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            match (x ^ (x >> 31)) % 1_000 < per_mille {
                true => ms,
                false => 0.0,
            }
        }
    }

    /// Auch andere Abstände, mit anderen langen Bildern dazwischen.
    #[test]
    fn findet_andere_abstaende() {
        for period in [0.5, 1.37, 2.0, 5.0] {
            let (pulse, noise) = (beat(period, 0.2, 20.0), scattered(7, 4, 9.0));
            let frames = minute(|no, at| pulse(no, at) + noise(no, at));
            let beat = study(&frames, BEGAN).unwrap().beat.unwrap();
            let off = (beat.period / period - 1.0).abs();
            assert!(off < 0.01, "{period}: {beat:?}");
            let whole = period >= 1.0 && period.fract() == 0.0;
            assert_eq!(beat.clock_phase.is_some(), whole, "{beat:?}");
        }
    }

    /// Verstreute lange Bilder sind kein Takt, auch viele nicht; ohne lange Bilder gibt es
    /// keinen.
    #[test]
    fn zufall_ist_kein_takt() {
        assert_eq!(study(&[], BEGAN), None);
        let calm = study(&minute(|_, _| 0.0), BEGAN).unwrap();
        assert_eq!((calm.count, calm.beat), (0, None));
        for (seed, per_mille) in (1..60).zip([2, 5, 10, 40, 150].into_iter().cycle()) {
            let long = study(&minute(scattered(seed, per_mille, 20.0)), BEGAN).unwrap();
            assert_eq!(long.beat, None, "{seed}: {long:?}");
        }
    }

    #[test]
    fn seltene_haeufung() {
        assert_eq!((at_least(0, 2.0), at_least(50, 100.0)), (1.0, 1.0));
        // 1 − e⁻² (1 + 2 + 2)
        assert!((at_least(3, 2.0) - 0.323_323_6).abs() < 1e-6);
        assert!((0.4..0.6).contains(&at_least(1_001, 1_000.0)));
        assert!(at_least(60, 7.0) < 1e-20);
    }

    /// Stellen um den Wechsel der Sekunde mitteln sich nicht zur halben.
    #[test]
    fn stelle_ueber_den_wechsel() {
        let phase = mean_phase([0.98, 0.02, 0.99, 0.01].into_iter());
        assert!(!(0.01..=0.99).contains(&phase), "{phase}");
        assert!((mean_phase([0.2, 0.4].into_iter()) - 0.3).abs() < 1e-4);
    }
}
