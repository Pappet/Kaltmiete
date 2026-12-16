//! Profil ohne Tracy-GUI (Feature `profile`, Issue #42).
//!
//! [`ProfileLayer`] ist eine `tracing`-Layer, die je Span Anzahl, Summe,
//! Eigenzeit und Maximum misst. Spans von `bevy_ecs` (Feature `trace`) heißen
//! alle `system` und tragen den Systemnamen im Feld `name`; daraus wird der
//! Schlüssel `system decide_actions`. Eigene Spans der Simulation
//! (`city_sim::trace_span!`) erscheinen unter ihrem Namen.
//!
//! Die Wanduhr steht nur hier im Runner, nie in der Simulation. Die Layer
//! beobachtet nur; Entscheidungen und Zustands-Hash bleiben unverändert (Test
//! `profile_keeps_the_simulation` in `tests/profile.rs`).
//!
//! Gemessen wird beim Betreten und Verlassen eines Spans (`on_enter`,
//! `on_exit`), nicht bei Erzeugung und Ende: Die System-Spans von `bevy_ecs`
//! entstehen einmal und werden bei jedem Lauf betreten. Die Eigenzeit zieht
//! die Zeit der auf demselben Thread darin betretenen Spans ab; so zählen auch
//! die System-Spans, die `bevy_ecs` ohne Eltern-Span anlegt, korrekt.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::Subscriber;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

/// Messwerte eines Span-Schlüssels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpanStats {
    /// Wie oft der Span betreten wurde.
    pub count: u64,
    /// Summe der Dauern (einschließlich darin betretener Spans).
    pub total: Duration,
    /// Summe ohne die darin betretenen Spans.
    pub self_time: Duration,
    /// Längste einzelne Dauer.
    pub max: Duration,
}

/// Sammelt [`SpanStats`] je Span-Schlüssel. Klone teilen dieselben Werte.
#[derive(Clone, Debug, Default)]
pub struct ProfileLayer {
    stats: Arc<Mutex<BTreeMap<String, SpanStats>>>,
}

/// Schlüssel eines Spans, beim Erzeugen bestimmt.
struct SpanKey(String);

/// Ein betretener Span auf dem Stapel des Threads.
struct Frame {
    start: Instant,
    children: Duration,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Liest das Feld `name` (Systemname bei `bevy_ecs`).
#[derive(Default)]
struct NameField(Option<String>);

impl Visit for NameField {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "name" {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

/// `city_sim::ai::decide_actions` → `decide_actions`.
fn short_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

impl ProfileLayer {
    /// Aktueller Stand aller Messwerte.
    pub fn snapshot(&self) -> BTreeMap<String, SpanStats> {
        self.stats.lock().expect("Profil-Mutex").clone()
    }

    /// Tabelle, absteigend nach Summe. `wall` ist die Gesamtlaufzeit, auf die
    /// sich die Anteile beziehen.
    pub fn table(&self, wall: Duration) -> String {
        let mut rows: Vec<(String, SpanStats)> = self.snapshot().into_iter().collect();
        rows.sort_by(|a, b| b.1.total.cmp(&a.1.total).then_with(|| a.0.cmp(&b.0)));
        let width = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(4).max(4);
        let wall_ms = wall.as_secs_f64() * 1e3;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "Profil über {:.0} ms Gesamtlaufzeit (Summe einschließlich innerer Spans, \
             Eigenzeit ohne):",
            wall_ms
        );
        let _ = writeln!(
            out,
            "{:<width$} {:>10} {:>11} {:>11} {:>9} {:>10} {:>7}",
            "Span", "Anzahl", "Summe ms", "Eigen ms", "Mittel µs", "Max µs", "Anteil"
        );
        for (key, s) in rows {
            let total_ms = s.total.as_secs_f64() * 1e3;
            let mean_us = s.total.as_secs_f64() * 1e6 / s.count.max(1) as f64;
            let share = if wall_ms > 0.0 {
                100.0 * total_ms / wall_ms
            } else {
                0.0
            };
            let _ = writeln!(
                out,
                "{:<width$} {:>10} {:>11.1} {:>11.1} {:>9.2} {:>10.1} {:>6.1}%",
                key,
                s.count,
                total_ms,
                s.self_time.as_secs_f64() * 1e3,
                mean_us,
                s.max.as_secs_f64() * 1e6,
                share
            );
        }
        out
    }
}

impl<S> Layer<S> for ProfileLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut name = NameField::default();
        attrs.record(&mut name);
        let span_name = attrs.metadata().name();
        let key = match name.0 {
            Some(n) => format!("{span_name} {}", short_name(&n)),
            None => span_name.to_owned(),
        };
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanKey(key));
        }
    }

    fn on_enter(&self, _id: &Id, _ctx: Context<'_, S>) {
        STACK.with_borrow_mut(|stack| {
            stack.push(Frame {
                start: Instant::now(),
                children: Duration::ZERO,
            })
        });
    }

    fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
        let Some(frame) = STACK.with_borrow_mut(Vec::pop) else {
            return;
        };
        let took = frame.start.elapsed();
        STACK.with_borrow_mut(|stack| {
            if let Some(parent) = stack.last_mut() {
                parent.children += took;
            }
        });
        let Some(span) = ctx.span(id) else {
            return;
        };
        let extensions = span.extensions();
        let Some(SpanKey(key)) = extensions.get::<SpanKey>() else {
            return;
        };
        let mut stats = self.stats.lock().expect("Profil-Mutex");
        let entry = match stats.get_mut(key) {
            Some(e) => e,
            None => stats.entry(key.clone()).or_default(),
        };
        entry.count += 1;
        entry.total += took;
        entry.self_time += took.saturating_sub(frame.children);
        entry.max = entry.max.max(took);
    }
}
