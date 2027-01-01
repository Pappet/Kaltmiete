//! Die langsamsten Bilder einer Szene und was in ihnen geschah (Issue #255).
//!
//! Gezeichnet wird neben dem Hauptthread: Während er ein Bild rechnet, zeichnet der
//! andere noch das davor. Die Bildzeit von Bevy ist der Abstand zwischen dem Ende zweier
//! gezeichneter Bilder und kommt deshalb erst ein bis zwei Bilder später an. [`Trace`]
//! nummeriert die Bilder und findet über den Zeitstempel das, zu dem sie gehört.
//!
//! Im Messfenster kostet das je Bild nur ein paar Zeitstempel. Spawns zählt erst
//! [`SpawnCount`], wenn ein Bild unter die langsamsten kommt.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::ecs::change_detection::Tick;
use bevy::ecs::query::SpawnDetails;
use bevy::ecs::system::{SystemChangeTick, SystemParam};
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::view::prepare_windows;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use serde::{Deserialize, Serialize};

/// So viele Bilder nennt die Tabelle je Szene.
pub const SLOWEST: usize = 5;
/// So viele Bilder merkt sich die Spur. Gebraucht werden zwei bis drei.
const KEPT: usize = 8;

/// Ein langes Bild.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlowFrame {
    /// Sekunden seit Beginn des Messfensters, am Ende des Bilds.
    pub at: f32,
    pub ms: f32,
    /// `None`, wenn sich das Bild nicht zuordnen ließ.
    pub cause: Option<Cause>,
}

/// Was in einem Bild geschah. Zeiten in Millisekunden.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cause {
    /// Uhr der Simulation, z. B. „Di 04:52“.
    pub clock: String,
    /// Hauptthread vom Anfang bis zum Ende des Bilds, samt Takt.
    pub main_ms: f32,
    /// Takt der Simulation.
    pub tick_ms: f32,
    /// Warten auf ein freies Bild: Fenstersystem oder Grafikkarte halten noch alle.
    pub wait_ms: f32,
    /// Zeichnen bis vor dem Übersetzen der Pipelines, ohne das Warten.
    pub prepare_ms: f32,
    /// Pipelines übersetzen, Befehle aufnehmen und abschicken.
    pub draw_ms: f32,
    /// In diesem Bild angelegte Pipelines.
    pub pipelines: u32,
    /// Neue Entities, soweit es sie beim Nachzählen noch gab.
    pub spawns: u32,
    /// Neue oder geänderte Meshes und Texturen; sie gehen an die Grafikkarte.
    pub meshes: u32,
    pub images: u32,
}

/// Die [`SLOWEST`] langsamsten Bilder, das langsamste zuerst.
#[derive(Debug, Default)]
pub struct Slowest(Vec<SlowFrame>);

impl Slowest {
    /// Käme ein Bild mit `ms` in die Liste? Bei Gleichstand bleibt das frühere.
    pub fn wants(&self, ms: f32) -> bool {
        self.0.len() < SLOWEST || self.0.last().is_some_and(|last| ms > last.ms)
    }

    pub fn push(&mut self, frame: SlowFrame) {
        if !self.wants(frame.ms) {
            return;
        }
        let at = self.0.partition_point(|f| f.ms >= frame.ms);
        self.0.insert(at, frame);
        self.0.truncate(SLOWEST);
    }

    pub fn list(&self) -> &[SlowFrame] {
        &self.0
    }
}

/// Ein Bild im Hauptthread.
#[derive(Clone, Debug)]
struct MainFrame {
    no: u64,
    started: Instant,
    /// Ab diesem Stand von Bevys Änderungszähler gehören Spawns zu ihm.
    tick: Tick,
    clock: String,
    main: Duration,
    sim: Duration,
    meshes: u32,
    images: u32,
}

/// Dasselbe Bild beim Zeichnen.
#[derive(Clone, Copy, Debug)]
struct DrawnFrame {
    no: u64,
    wait: Duration,
    prepare: Duration,
    draw: Duration,
    pipelines: u32,
    ended: Instant,
}

/// Gezeichnete Bilder, vom Zeichnen an den Hauptthread.
#[derive(Resource, Clone, Default)]
struct Drawn(Arc<Mutex<VecDeque<DrawnFrame>>>);

/// Spur der letzten Bilder.
#[derive(Resource, Default)]
pub struct Trace {
    no: u64,
    frames: VecDeque<MainFrame>,
    /// Zuletzt zugeordnetes Bild.
    matched: u64,
}

/// Bild, das gerade gezeichnet wird.
#[derive(Resource, Default)]
struct Drawing {
    no: u64,
    started: Option<Instant>,
    /// Beginn des Wartens auf ein freies Bild, danach seine Dauer.
    asked: Option<Instant>,
    waited: Duration,
    prepared: Option<Instant>,
    /// Pipelines bis zum Bild davor.
    pipelines: usize,
}

/// Was ein langes Bild erklärt, dazu die Spanne, in der seine Spawns liegen.
pub struct Found {
    pub cause: Cause,
    spawned: (Tick, Tick),
}

/// Misst mit. Ohne Zeichnen (Tests) bleibt jede Ursache offen.
pub fn plugin(app: &mut App) {
    let drawn = Drawn::default();
    app.init_resource::<Trace>()
        .insert_resource(drawn.clone())
        .add_systems(First, begin);
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .insert_resource(drawn)
        .init_resource::<Drawing>()
        .add_systems(ExtractSchedule, number)
        .add_systems(
            Render,
            (
                draw_begins.before(RenderSystems::ExtractCommands),
                (
                    wait_begins
                        .in_set(RenderSystems::PrepareViews)
                        .before(prepare_windows),
                    wait_ends.after(prepare_windows),
                ),
                draw_prepared
                    .after(RenderSystems::Prepare)
                    .before(RenderSystems::Render),
                draw_ends.after(RenderSystems::PostCleanup),
            ),
        );
}

fn begin(mut trace: ResMut<Trace>, ticks: SystemChangeTick) {
    trace.begin(Instant::now(), ticks.this_run());
}

fn number(trace: Extract<Res<Trace>>, mut drawing: ResMut<Drawing>) {
    drawing.no = trace.no;
}

fn draw_begins(mut drawing: ResMut<Drawing>) {
    drawing.started = Some(Instant::now());
}

/// Bevy holt das Bild, in das gezeichnet wird, in [`prepare_windows`]. Ist keines frei, steht
/// es dort. Dazwischen können andere Systeme laufen: Ein kurzes Warten ist eher zu lang
/// angegeben, ein langes stimmt.
fn wait_begins(mut drawing: ResMut<Drawing>) {
    drawing.asked = Some(Instant::now());
}

fn wait_ends(mut drawing: ResMut<Drawing>) {
    drawing.waited = drawing.asked.take().map_or(Duration::ZERO, |t| t.elapsed());
}

fn draw_prepared(mut drawing: ResMut<Drawing>) {
    drawing.prepared = Some(Instant::now());
}

/// Läuft kurz vor Bevys eigenem Zeitstempel; der nächste Abstand gehört also zu diesem Bild.
fn draw_ends(cache: Res<PipelineCache>, mut drawing: ResMut<Drawing>, drawn: Res<Drawn>) {
    let now = Instant::now();
    let pipelines = cache.pipelines().count();
    let new = pipelines.saturating_sub(drawing.pipelines);
    drawing.pipelines = pipelines;
    let (Some(started), Some(prepared)) = (drawing.started.take(), drawing.prepared.take()) else {
        return;
    };
    let mut drawn = drawn.0.lock().unwrap_or_else(PoisonError::into_inner);
    push(
        &mut drawn,
        DrawnFrame {
            no: drawing.no,
            wait: drawing.waited,
            prepare: (prepared - started).saturating_sub(drawing.waited),
            draw: now - prepared,
            pipelines: new as u32,
            ended: now,
        },
    );
}

fn push<T>(ring: &mut VecDeque<T>, item: T) {
    if ring.len() == KEPT {
        ring.pop_front();
    }
    ring.push_back(item);
}

impl Trace {
    fn begin(&mut self, started: Instant, tick: Tick) {
        self.no += 1;
        let no = self.no;
        push(
            &mut self.frames,
            MainFrame {
                no,
                started,
                tick,
                clock: String::new(),
                main: Duration::ZERO,
                sim: Duration::ZERO,
                meshes: 0,
                images: 0,
            },
        );
    }

    /// Trägt am Ende des laufenden Bilds nach, was es kostete.
    pub fn end(&mut self, clock: &str, sim: Duration, (meshes, images): (u32, u32)) {
        if let Some(frame) = self.frames.back_mut() {
            frame.main = frame.started.elapsed();
            clock.clone_into(&mut frame.clock);
            (frame.sim, frame.meshes, frame.images) = (sim, meshes, images);
        }
    }

    /// Das Bild, dessen Zeichnen zuletzt vor `sent` endete, dem Zeitstempel hinter der
    /// aktuellen Bildzeit. `None`, wenn seither keines fertig wurde.
    fn find(&mut self, drawn: &VecDeque<DrawnFrame>, sent: Instant) -> Option<Found> {
        let drawn = drawn.iter().rev().find(|d| d.ended <= sent)?;
        if drawn.no <= self.matched {
            return None;
        }
        self.matched = drawn.no;
        let at = self.frames.iter().position(|f| f.no == drawn.no)?;
        let (frame, next) = (&self.frames[at], self.frames.get(at + 1)?);
        let ms = |d: Duration| 1_000.0 * d.as_secs_f32();
        Some(Found {
            cause: Cause {
                clock: frame.clock.clone(),
                main_ms: ms(frame.main),
                tick_ms: ms(frame.sim),
                wait_ms: ms(drawn.wait),
                prepare_ms: ms(drawn.prepare),
                draw_ms: ms(drawn.draw),
                pipelines: drawn.pipelines,
                spawns: 0,
                meshes: frame.meshes,
                images: frame.images,
            },
            spawned: (frame.tick, next.tick),
        })
    }
}

/// Schreibt die Spur fort und liest sie.
#[derive(SystemParam)]
pub struct Tracing<'w, 's> {
    trace: ResMut<'w, Trace>,
    drawn: Res<'w, Drawn>,
    time: Res<'w, Time<Real>>,
    meshes: Option<MessageReader<'w, 's, AssetEvent<Mesh>>>,
    images: Option<MessageReader<'w, 's, AssetEvent<Image>>>,
    spawns: SpawnCount<'w, 's>,
}

impl Tracing<'_, '_> {
    /// Einmal je Bild, an seinem Ende. Gibt zurück, was das Bild hinter der aktuellen
    /// Bildzeit erklärt.
    pub fn frame(&mut self, clock: &str, sim: Duration) -> Option<Found> {
        let loads = (loaded(&mut self.meshes), loaded(&mut self.images));
        self.trace.end(clock, sim, loads);
        let drawn = self.drawn.0.lock().unwrap_or_else(PoisonError::into_inner);
        self.trace.find(&drawn, self.time.last_update()?)
    }

    /// Mit den Spawns. Geht alle Entities durch, also nur für ein Bild, das in die Liste
    /// kommt.
    pub fn explain(&self, found: Found) -> Cause {
        Cause {
            spawns: self.spawns.between(found.spawned),
            ..found.cause
        }
    }
}

fn loaded<A: Asset>(events: &mut Option<MessageReader<AssetEvent<A>>>) -> u32 {
    let Some(events) = events else {
        return 0;
    };
    let new =
        |e: &&AssetEvent<A>| matches!(e, AssetEvent::Added { .. } | AssetEvent::Modified { .. });
    events.read().filter(new).count() as u32
}

#[derive(SystemParam)]
struct SpawnCount<'w, 's> {
    all: Query<'w, 's, SpawnDetails>,
    now: SystemChangeTick,
}

impl SpawnCount<'_, '_> {
    /// Entities, die nach `from` und nicht nach `to` entstanden.
    fn between(&self, (from, to): (Tick, Tick)) -> u32 {
        let now = self.now.this_run();
        let new = |tick: Tick| tick.is_newer_than(from, now) && !tick.is_newer_than(to, now);
        self.all.iter().filter(|s| new(s.spawn_tick())).count() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow(ms: f32, at: f32) -> SlowFrame {
        SlowFrame {
            at,
            ms,
            cause: None,
        }
    }

    /// Die fünf längsten, absteigend; bei Gleichstand das frühere zuerst.
    #[test]
    fn die_langsamsten_fuenf() {
        let mut list = Slowest::default();
        for (i, ms) in [9.0, 30.0, 8.0, 12.0, 30.0, 7.0, 11.0, 8.0]
            .into_iter()
            .enumerate()
        {
            list.push(slow(ms, i as f32));
        }
        let got: Vec<_> = list.list().iter().map(|f| (f.ms, f.at)).collect();
        assert_eq!(
            got,
            [
                (30.0, 1.0),
                (30.0, 4.0),
                (12.0, 3.0),
                (11.0, 6.0),
                (9.0, 0.0)
            ]
        );
        assert!(!list.wants(9.0) && list.wants(9.1));
    }

    /// Bild 1 endet, während der Hauptthread schon Bild 3 rechnet: Dessen Bildzeit gehört
    /// zu Bild 1. Was danach fertig wird, zählt erst beim nächsten Mal, und kein Bild
    /// zweimal.
    #[test]
    fn bildzeit_gehoert_zum_gezeichneten_bild() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut trace = Trace::default();
        for no in 1..=3_u32 {
            trace.begin(at(0), Tick::new(10 * no));
            trace.end(
                &format!("Bild {no}"),
                Duration::from_millis(no.into()),
                (no, 0),
            );
        }
        let drawn = |no: u64, ended: u64, pipelines: u32| DrawnFrame {
            no,
            wait: Duration::from_millis(30),
            prepare: Duration::from_millis(2),
            draw: Duration::from_millis(40),
            pipelines,
            ended: at(ended),
        };
        let ring = VecDeque::from([drawn(1, 50, 7), drawn(2, 60, 0)]);
        assert!(trace.find(&ring, at(49)).is_none());
        let found = trace.find(&ring, at(55)).unwrap();
        let c = &found.cause;
        assert_eq!((c.clock.as_str(), c.pipelines, c.meshes), ("Bild 1", 7, 1));
        assert_eq!((c.tick_ms, c.wait_ms), (1.0, 30.0));
        assert_eq!((c.prepare_ms, c.draw_ms), (2.0, 40.0));
        assert_eq!(found.spawned, (Tick::new(10), Tick::new(20)));
        assert!(trace.find(&ring, at(55)).is_none());
        assert_eq!(trace.find(&ring, at(60)).unwrap().cause.clock, "Bild 2");
    }

    /// Gezählt werden genau die Entities eines Bilds, auch im Nachhinein.
    #[test]
    fn spawns_je_bild() {
        #[derive(Resource, Default)]
        struct Begins(Vec<Tick>);
        #[derive(Resource, Default)]
        struct Counts(Vec<u32>);
        let mut app = App::new();
        app.init_resource::<Begins>().init_resource::<Counts>();
        app.add_systems(First, |mut b: ResMut<Begins>, t: SystemChangeTick| {
            b.0.push(t.this_run());
        });
        app.add_systems(Update, |b: Res<Begins>, mut commands: Commands| {
            (0..b.0.len()).for_each(|_| {
                commands.spawn_empty();
            });
        });
        app.add_systems(
            Last,
            |b: Res<Begins>, spawns: SpawnCount, mut counts: ResMut<Counts>| {
                counts.0 =
                    b.0.windows(2)
                        .map(|w| spawns.between((w[0], w[1])))
                        .collect();
            },
        );
        (0..4).for_each(|_| app.update());
        assert_eq!(app.world().resource::<Counts>().0, [1, 2, 3]);
    }
}
