//! Zeit der Grafikkarte je Durchgang (`--messen gpu`, Issue #368).
//!
//! Bevys [`RenderDiagnosticsPlugin`] setzt Zeitstempel um seine Durchgänge und liefert sie
//! einige Bilder später. Das kostet selbst Zeit, deshalb zählt so eine Messung nicht fürs
//! Gate. Kann die Grafikkarte keine Zeitstempel, bleibt das Ergebnis leer.

use std::collections::BTreeMap;
use std::time::Instant;

use bevy::diagnostic::{DiagnosticPath, DiagnosticsStore};
use bevy::prelude::*;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use serde::{Deserialize, Serialize};

use crate::frames::FrameTimes;

const PREFIX: &str = "render/";
const SUFFIX: &str = "/elapsed_gpu";

/// Zeiten der Grafikkarte in einer Szene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuTimes {
    /// So viele Bilder kamen mit Zeiten zurück. Bevy lässt dabei welche aus.
    pub frames: u32,
    /// Nach Namen; was in einem anderen Durchgang steckt, steht gleich dahinter.
    pub passes: Vec<GpuPass>,
    /// Summe der äußeren Durchgänge je Bild (Millisekunden): Mittel, und was 99 % aller
    /// Bilder schaffen.
    pub sum_ms: (f32, f32),
}

/// Ein Durchgang.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuPass {
    /// Bevys Name, bei einem inneren mit dem äußeren davor, durch `/` getrennt.
    pub name: String,
    /// In so vielen anderen steckt er.
    pub depth: u32,
    /// Bilder, in denen er vorkam, und seine Zeit darin: Mittel und 99 %.
    pub frames: u32,
    pub ms: (f32, f32),
}

pub fn plugin(app: &mut App) {
    app.add_plugins(RenderDiagnosticsPlugin);
}

/// Sammelt die Zeiten über das Messfenster.
#[derive(Debug, Default)]
pub struct GpuSums {
    passes: BTreeMap<String, FrameTimes>,
    counts: BTreeMap<String, u32>,
    sum: FrameTimes,
    frames: u32,
    last: Option<Instant>,
}

/// Name des Durchgangs, wenn der Pfad eine Zeit der Grafikkarte nennt.
fn pass_of(path: &DiagnosticPath) -> Option<&str> {
    path.as_str().strip_prefix(PREFIX)?.strip_suffix(SUFFIX)
}

/// In wie vielen anderen dieser Durchgänge steckt `name`?
fn depth<'a>(name: &str, all: impl Iterator<Item = &'a String>) -> u32 {
    let inside = |outer: &&String| {
        let rest = name.strip_prefix(outer.as_str());
        rest.is_some_and(|rest| rest.starts_with('/'))
    };
    all.filter(inside).count() as u32
}

impl GpuSums {
    /// Übernimmt das jüngste Bild, für das Zeiten da sind. Mit `counts` zählt es, sonst merkt
    /// es sich nur, dass es schon da war.
    pub fn take(&mut self, store: &DiagnosticsStore, counts: bool) {
        let all = || store.iter().filter(|d| pass_of(d.path()).is_some());
        let newest = all().filter_map(|d| Some(d.measurement()?.time));
        let Some(newest) = newest.max().filter(|&t| Some(t) != self.last) else {
            return;
        };
        self.last = Some(newest);
        if !counts {
            return;
        }
        let mut frame: BTreeMap<String, f32> = BTreeMap::new();
        for d in all() {
            // Derselbe Durchgang kann im Bild mehrmals vorkommen.
            let now = d.measurements().filter(|m| m.time == newest);
            let (n, ms) = now.fold((0, 0.0), |(n, sum), m| (n + 1, sum + m.value));
            if let Some(name) = pass_of(d.path()).filter(|_| n > 0 && ms.is_finite()) {
                frame.insert(name.to_owned(), ms as f32);
            }
        }
        self.count(&frame);
    }

    fn count(&mut self, frame: &BTreeMap<String, f32>) {
        let outer = frame
            .iter()
            .filter(|(name, _)| depth(name, frame.keys()) == 0);
        self.sum.push(outer.map(|(_, ms)| ms).sum());
        self.frames += 1;
        for (name, &ms) in frame {
            self.passes.entry(name.clone()).or_default().push(ms);
            *self.counts.entry(name.clone()).or_default() += 1;
        }
    }

    /// `None`, wenn nie eine Zeit kam.
    pub fn result(&self) -> Option<GpuTimes> {
        let passes = self.passes.iter().filter_map(|(name, times)| {
            Some(GpuPass {
                name: name.clone(),
                depth: depth(name, self.passes.keys()),
                frames: self.counts[name],
                ms: times.mean_and_p99()?,
            })
        });
        let mut passes: Vec<GpuPass> = passes.collect();
        // `a/b` gehört hinter `a`, auch wenn es `a b` oder `a-b` gibt.
        passes.sort_by(|a, b| a.name.split('/').cmp(b.name.split('/')));
        Some(GpuTimes {
            frames: self.frames,
            sum_ms: self.sum.mean_and_p99()?,
            passes,
        })
    }
}

/// Deutscher Name eines Durchgangs, soweit bekannt; für den Rest gilt Bevys Name.
pub fn title(name: &str) -> Option<&'static str> {
    Some(match name.rsplit('/').next().unwrap_or(name) {
        "main_opaque_pass_3d" => "Deckendes",
        "main_transparent_pass_3d" => "Durchsichtiges",
        "clustering" => "Lampen zuordnen",
        "bin_unpacking" | "uniform_allocation" | "sparse buffer updates" => "Daten ablegen",
        "per_view_shadow_pass" | "shared_shadow_pass" => "Schatten",
        "early_mesh_preprocessing" => "Meshes auswählen",
        "tonemapping" => "Farben umrechnen",
        "upscaling" => "Ausgabe ins Fenster",
        "ui" => "Anzeigen",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement};
    use std::time::Duration;

    use super::*;

    fn store(frames: &[(Instant, &[(&'static str, f64)])]) -> DiagnosticsStore {
        let mut store = DiagnosticsStore::default();
        for (time, values) in frames {
            for &(path, value) in *values {
                let path = DiagnosticPath::new(path);
                if store.get(&path).is_none() {
                    store.add(Diagnostic::new(path.clone()));
                }
                let time = *time;
                let measurement = DiagnosticMeasurement { time, value };
                store.get_mut(&path).unwrap().add_measurement(measurement);
            }
        }
        store
    }

    /// Nur Zeiten der Grafikkarte, jedes Bild einmal und erst im Messfenster. Was in einem
    /// anderen Durchgang steckt, zählt in der Summe nicht doppelt; Wiederholtes zählt zusammen.
    #[test]
    fn zeiten_je_durchgang() {
        let start = Instant::now();
        let later = start + Duration::from_millis(10);
        let first: &[_] = &[("render/ui/elapsed_gpu", 9.0)];
        let second: &[_] = &[
            ("render/schatten/elapsed_gpu", 3.0),
            ("render/schatten/stufe/elapsed_gpu", 1.0),
            ("render/schatten/stufe/elapsed_gpu", 1.5),
            ("render/schatten/elapsed_cpu", 50.0),
            ("render/ui/elapsed_gpu", 0.5),
            ("fps", 60.0),
        ];
        let mut sums = GpuSums::default();
        sums.take(&store(&[(start, first)]), false);
        assert_eq!(sums.result(), None);
        let store = store(&[(start, first), (later, second)]);
        sums.take(&store, true);
        sums.take(&store, true);
        let times = sums.result().unwrap();
        assert_eq!((times.frames, times.sum_ms), (1, (3.5, 3.5)));
        let passes = times.passes.iter();
        let passes: Vec<_> = passes.map(|p| (p.name.as_str(), p.depth, p.ms.0)).collect();
        assert_eq!(
            passes,
            [
                ("schatten", 0, 3.0),
                ("schatten/stufe", 1, 2.5),
                ("ui", 0, 0.5)
            ]
        );
    }

    /// Ohne Zeitstempel im Treiber kommt nichts, und es ist kein Fehler.
    #[test]
    fn ohne_zeitstempel_leer() {
        let mut sums = GpuSums::default();
        sums.take(&DiagnosticsStore::default(), true);
        let cpu: &[_] = &[("render/ui/elapsed_cpu", 1.0)];
        sums.take(&store(&[(Instant::now(), cpu)]), true);
        assert_eq!(sums.result(), None);
    }
}
