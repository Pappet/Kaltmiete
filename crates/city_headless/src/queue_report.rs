//! Warteschlangen und Unterbrechungen (2.2, Issue #48) aus den Task-Ereignissen:
//! Wartezeit von `QueueJoined` bis `QueueLeft` je Schlange, Abbrüche wegen
//! Ungeduld, Unterbrechungen nach Priorität des Ereignisses.

use city_core::{AgentId, ObjectId, SimTime};
use city_sim::{AbortReason, TaskEvent, TaskEventKind};
use serde::Serialize;
use std::collections::BTreeMap;

/// Wartezeiten an einer Warteschlange über einen Spieltag (Issue #48),
/// gemessen vom Einreihen (`QueueJoined`) bis zum Verlassen (`QueueLeft`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QueueWait {
    /// Mittlere Wartezeit in Minuten über alle, die die Schlange verlassen
    /// haben (bedient oder nicht).
    pub mean_minutes: f64,
    /// Längste Wartezeit in Minuten.
    pub max_minutes: f64,
    /// Vorne angekommen und bedient.
    pub served: u32,
    /// Vorher gegangen (Abbruch, z. B. Ungeduld).
    pub left: u32,
}

impl QueueWait {
    /// CSV-Zeilen der Schlange `queue` als (Kennzahl, Schlüssel, Wert).
    pub(crate) fn csv_rows<'a>(&self, queue: &'a str) -> [(&'static str, &'a str, String); 2] {
        let mean = format!("{:.1}", self.mean_minutes);
        let max = format!("{:.1}", self.max_minutes);
        [
            ("warten_mittel_min", queue, mean),
            ("warten_max_min", queue, max),
        ]
    }
}

/// Laufende Messung einer Warteschlange an einem Tag.
#[derive(Clone, Debug, Default)]
pub(crate) struct QueueSamples {
    pub(crate) sum_ticks: u64,
    pub(crate) max_ticks: u64,
    pub(crate) served: u32,
    pub(crate) left: u32,
}

/// Kennzahlen zu Warteschlangen und Unterbrechungen aus den Task-Ereignissen
/// (Issue #48). Getrennt von den Task-Zeilen: `QueueLeft` beendet keinen
/// Task, und nach einem Abbruch kommt es erst nach `Aborted`.
#[derive(Debug, Default)]
pub(crate) struct WaitStats {
    /// Eingereihte: Schlange und Zeitpunkt von `QueueJoined`. Wer ohne
    /// `QueueLeft` verschwindet (Despawn) oder am Laufende noch ansteht,
    /// zählt nicht.
    pub(crate) queued: BTreeMap<AgentId, (ObjectId, SimTime)>,
    /// Je Tag (des Verlassens) und Schlange.
    pub(crate) waits: BTreeMap<u64, BTreeMap<ObjectId, QueueSamples>>,
    /// Abbrüche wegen Ungeduld je Tag.
    pub(crate) impatience: BTreeMap<u64, u32>,
    /// Unterbrechungen je Tag und Priorität.
    pub(crate) interruptions: BTreeMap<u64, BTreeMap<u8, u32>>,
}

impl WaitStats {
    pub(crate) fn observe(&mut self, ev: &TaskEvent) {
        let day = ev.at.day();
        match &ev.kind {
            TaskEventKind::QueueJoined { queue, .. } => {
                self.queued.insert(ev.agent, (*queue, ev.at));
            }
            TaskEventKind::QueueLeft { served, .. } => {
                let Some((queue, joined)) = self.queued.remove(&ev.agent) else {
                    return;
                };
                let wait = ev.at - joined;
                let s = self.waits.entry(day).or_default().entry(queue).or_default();
                s.sum_ticks += wait;
                s.max_ticks = s.max_ticks.max(wait);
                if *served {
                    s.served += 1;
                } else {
                    s.left += 1;
                }
            }
            TaskEventKind::Aborted(AbortReason::Impatience) => {
                *self.impatience.entry(day).or_default() += 1;
            }
            TaskEventKind::InterruptedBy { priority, .. } => {
                *self
                    .interruptions
                    .entry(day)
                    .or_default()
                    .entry(*priority)
                    .or_default() += 1;
            }
            _ => {}
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet.
    pub(crate) fn day_end(&mut self, day: u64, keys: &BTreeMap<ObjectId, String>) -> WaitDay {
        WaitDay {
            queue_wait: self.queue_wait(day, keys),
            impatience: self.impatience.remove(&day).unwrap_or(0),
            interruptions: self.interruptions.remove(&day).unwrap_or_default(),
        }
    }

    /// Wartezeiten des Tages `day` (0-basiert) nach Schlüssel der Schlange;
    /// unbekannte Objekte unter ihrer ID.
    pub(crate) fn queue_wait(
        &mut self,
        day: u64,
        keys: &BTreeMap<ObjectId, String>,
    ) -> BTreeMap<String, QueueWait> {
        let minutes = |ticks: u64| ticks as f64 / SimTime::TICKS_PER_MINUTE as f64;
        self.waits
            .remove(&day)
            .unwrap_or_default()
            .into_iter()
            .map(|(queue, s)| {
                let key = keys
                    .get(&queue)
                    .cloned()
                    .unwrap_or_else(|| queue.to_string());
                let n = u64::from(s.served + s.left).max(1);
                let wait = QueueWait {
                    mean_minutes: minutes(s.sum_ticks) / n as f64,
                    max_minutes: minutes(s.max_ticks),
                    served: s.served,
                    left: s.left,
                };
                (key, wait)
            })
            .collect()
    }
}

/// Warteschlangen und Unterbrechungen eines Spieltags, Felder wie in
/// [`crate::DayMetrics`].
pub(crate) struct WaitDay {
    pub(crate) queue_wait: BTreeMap<String, QueueWait>,
    pub(crate) impatience: u32,
    pub(crate) interruptions: BTreeMap<u8, u32>,
}
