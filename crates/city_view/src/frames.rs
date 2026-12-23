//! Bildzeiten und ihre Kennzahlen (Issue #124), ohne Bevy.

use serde::{Deserialize, Serialize};

/// Bildzeiten einer Messung in Millisekunden.
#[derive(Clone, Debug, Default)]
pub struct FrameTimes {
    ms: Vec<f32>,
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
    pub fn push(&mut self, ms: f32) {
        self.ms.push(ms);
    }

    /// `None` ohne Bilder.
    pub fn stats(&self) -> Option<FrameStats> {
        let mut slowest = self.ms.clone();
        slowest.sort_by(|a, b| b.total_cmp(a));
        let &worst_ms = slowest.first()?;
        let fps = |ms: &[f32]| {
            let sum: f64 = ms.iter().copied().map(f64::from).sum();
            (1_000.0 * ms.len() as f64 / sum) as f32
        };
        let n = slowest.len();
        Some(FrameStats {
            frames: u32::try_from(n).unwrap_or(u32::MAX),
            mean_fps: fps(&slowest),
            low1_fps: fps(&slowest[..n.div_ceil(100)]),
            p99_fps: fps(&slowest[n / 100..=n / 100]),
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
}
