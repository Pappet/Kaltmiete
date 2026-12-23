//! Bildzeiten und ihre Kennzahlen (Issue #124), ohne Bevy.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Bildzeiten in Millisekunden: alle einer Messung ([`Default`]) oder die der
/// letzten Zeit ([`FrameTimes::recent`]).
#[derive(Clone, Debug, Default)]
pub struct FrameTimes {
    ms: VecDeque<f32>,
    /// Länge des gleitenden Fensters; `None` behält alles.
    window: Option<f64>,
    /// Summe von `ms`, nur mit Fenster geführt.
    sum: f64,
}

/// Kennzahlen; größere FPS sind besser.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameStats {
    pub frames: u32,
    /// Bilder je Summe der Bildzeiten. Das Mittel der einzelnen FPS wäre zu
    /// hoch.
    pub mean_fps: f32,
    /// 1-%-Tief: Kehrwert der mittleren Bildzeit der langsamsten 1 % aller
    /// Bilder (aufgerundet, mindestens eines).
    pub low1_fps: f32,
    /// Bildrate, die 99 % aller Bilder schaffen. Übersieht seltene Hänger und
    /// steht nur zur Einordnung daneben.
    pub p99_fps: f32,
    pub worst_ms: f32,
}

impl FrameTimes {
    /// Behält nur die Bilder der letzten `seconds`.
    pub fn recent(seconds: f64) -> Self {
        Self {
            window: Some(1_000.0 * seconds),
            ..Self::default()
        }
    }

    pub fn push(&mut self, ms: f32) {
        self.ms.push_back(ms);
        let Some(window) = self.window else {
            return;
        };
        self.sum += f64::from(ms);
        // Das neueste Bild bleibt, auch wenn es allein länger dauerte.
        while self.sum > window && self.ms.len() > 1 {
            self.sum -= self.ms.pop_front().map_or(0.0, f64::from);
        }
    }

    /// `None` ohne Bilder.
    pub fn stats(&self) -> Option<FrameStats> {
        let mut slowest: Vec<f32> = self.ms.iter().copied().collect();
        let n = slowest.len();
        if n == 0 {
            return None;
        }
        // Nach vorn kommen die langsamsten 1 %, unsortiert; das Wertefeld
        // rechnet das im laufenden Spiel.
        let slow = n / 100;
        slowest.select_nth_unstable_by(slow, |a, b| b.total_cmp(a));
        let worst_ms = slowest[..=slow].iter().copied().fold(0.0, f32::max);
        let fps = |ms: &[f32]| {
            let sum: f64 = ms.iter().copied().map(f64::from).sum();
            (1_000.0 * ms.len() as f64 / sum) as f32
        };
        Some(FrameStats {
            frames: u32::try_from(n).unwrap_or(u32::MAX),
            mean_fps: fps(&slowest),
            low1_fps: fps(&slowest[..n.div_ceil(100)]),
            p99_fps: fps(&slowest[slow..=slow]),
            worst_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(ms: impl IntoIterator<Item = f32>) -> FrameStats {
        let mut times = FrameTimes::default();
        ms.into_iter().for_each(|ms| times.push(ms));
        times.stats().unwrap()
    }

    #[test]
    fn mean_is_frames_over_time() {
        let s = stats([10.0, 30.0]);
        assert_eq!((s.frames, s.mean_fps, s.worst_ms), (2, 50.0, 30.0));
        assert_eq!(FrameTimes::default().stats(), None);
    }

    /// Eine Minute bei 60 FPS mit zehn Hängern von zwei Bildern Länge: Das
    /// 1-%-Tief zeigt sie, P99 nicht. Die Reihenfolge ist egal.
    #[test]
    fn low1_averages_the_slowest_percent() {
        let frame = 1_000.0 / 60.0;
        let s = stats((0..3_600).map(|i| if i % 360 == 7 { 2.0 * frame } else { frame }));
        assert!((s.low1_fps - 47.0).abs() < 0.1, "{s:?}");
        assert!((s.p99_fps - 60.0).abs() < 0.1, "{s:?}");
        // Weniger als 100 Bilder: das langsamste allein.
        let s = stats([10.0, 40.0, 10.0]);
        assert_eq!((s.low1_fps, s.p99_fps), (25.0, 25.0));
        // Ab dem 101. Bild zählen zwei.
        let s = stats((0..101).map(|i| if i == 50 { 30.0 } else { 10.0 }));
        assert_eq!((s.low1_fps, s.p99_fps), (50.0, 100.0));
    }

    /// Nur die letzten zehn Sekunden zählen; ohne Fenster zählt alles.
    #[test]
    fn recent_forgets_old_frames() {
        let (mut recent, mut all) = (FrameTimes::recent(10.0), FrameTimes::default());
        let mut push = |ms: f32, n: usize| {
            for _ in 0..n {
                recent.push(ms);
                all.push(ms);
            }
            (recent.stats().unwrap(), all.stats().unwrap())
        };
        assert_eq!(push(500.0, 1).0.frames, 1);
        // Nach 9,5 s liegt der Hänger noch im Fenster, ein Bild später nicht.
        assert_eq!(push(10.0, 950).0.worst_ms, 500.0);
        let (recent, all) = push(10.0, 1);
        assert_eq!((recent.frames, recent.worst_ms), (951, 10.0));
        assert_eq!((all.frames, all.worst_ms), (952, 500.0));
        let (recent, all) = push(20.0, 2_000);
        assert_eq!((recent.frames, recent.mean_fps), (500, 50.0));
        assert_eq!(all.frames, 2_952);
        // Ein Bild, das länger dauert als das Fenster, steht allein.
        assert_eq!(push(12_000.0, 1).0.frames, 1);
    }
}
