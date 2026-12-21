//! Aufnahme-Modus: `--screenshot PFAD.png`, mit `--headless` ohne Fenster.
//!
//! Nach `render.md` (M3, Machbarkeit im Container):
//!
//! - Headless rendert die Kamera in ein `Image` ([`OffscreenTarget`]); ohne
//!   `--headless` wird das Fenster aufgenommen.
//! - Die Pipelines werden immer synchron kompiliert (`main.rs`), und die
//!   Aufnahme wird erst ausgelöst, wenn 3 Frames lang keine Pipeline mehr
//!   wartet (Bereitschaftsprüfung). Eine feste Frame-Zahl liefert mit
//!   asynchroner Kompilierung stille Schwarz- oder Leerbilder.
//! - Nach [`MAX_FRAMES`] ohne gespeichertes Bild endet das Programm mit
//!   Exit-Code ≠ 0. `main` prüft nach dem Ende zusätzlich, ob die Datei
//!   existiert (ein Render-Fehler beendet Bevy sonst mit Exit 0 ohne Bild).

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

use bevy::{
    diagnostic::FrameCount,
    prelude::*,
    render::{
        Render, RenderApp,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

/// Frames, nach denen ohne Bild abgebrochen wird.
pub const MAX_FRAMES: u32 = 600;

/// So viele Frames hintereinander darf keine Pipeline warten.
const READY_FRAMES: u32 = 3;

/// Ziel-Bild des Headless-Modus.
#[derive(Resource)]
pub struct OffscreenTarget(pub Handle<Image>);

/// Was aufgenommen wird.
#[derive(Resource, Clone, Debug)]
pub struct CaptureRequest {
    pub path: PathBuf,
    /// Mindestzahl Frames vor der Aufnahme (Messung der Frame-Zeit).
    pub min_frames: u32,
    /// Programmstart, für die Zeitangaben im Log.
    pub started: Instant,
}

/// Anzahl wartender Pipelines aus der Render-Welt (`u32::MAX` = noch unbekannt).
#[derive(Resource, Clone)]
struct PendingPipelines(Arc<AtomicU32>);

/// Zustand der Auslösung.
#[derive(Default)]
struct CaptureState {
    ready_since: Option<u32>,
    requested: bool,
}

/// Bindet den Aufnahme-Modus ein.
pub struct CapturePlugin(pub CaptureRequest);

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        let pending = PendingPipelines(Arc::new(AtomicU32::new(u32::MAX)));
        app.insert_resource(self.0.clone())
            .insert_resource(pending.clone())
            .add_systems(Update, take_screenshot);
        app.sub_app_mut(RenderApp)
            .insert_resource(pending)
            .add_systems(Render, count_pending_pipelines);
    }
}

fn count_pending_pipelines(cache: Res<PipelineCache>, pending: Res<PendingPipelines>) {
    let n = cache.waiting_pipelines().count() as u32;
    pending.0.store(n, Ordering::Relaxed);
}

fn take_screenshot(
    mut commands: Commands,
    request: Res<CaptureRequest>,
    frames: Res<FrameCount>,
    target: Option<Res<OffscreenTarget>>,
    pending: Res<PendingPipelines>,
    mut state: Local<CaptureState>,
    mut exit: MessageWriter<AppExit>,
) {
    if frames.0 > MAX_FRAMES {
        error!("Kein Bild nach {MAX_FRAMES} Frames, Abbruch");
        exit.write(AppExit::error());
        return;
    }
    if state.requested || frames.0 < request.min_frames {
        return;
    }
    if pending.0.load(Ordering::Relaxed) != 0 {
        state.ready_since = None;
        return;
    }
    let since = *state.ready_since.get_or_insert(frames.0);
    if frames.0 < since + READY_FRAMES {
        return;
    }
    state.requested = true;
    let shot = match target {
        Some(t) => Screenshot::image(t.0.clone()),
        None => Screenshot::primary_window(),
    };
    info!(
        "Aufnahme angefordert bei Frame {} nach {:?}",
        frames.0,
        request.started.elapsed()
    );
    let t0 = request.started;
    commands
        .spawn(shot)
        .observe(save_to_disk(request.path.clone()))
        .observe(
            move |_: On<ScreenshotCaptured>,
                  frames: Res<FrameCount>,
                  mut exit: MessageWriter<AppExit>| {
                info!(
                    "Aufnahme zurückgelesen bei Frame {} nach {:?}",
                    frames.0,
                    t0.elapsed()
                );
                exit.write(AppExit::Success);
            },
        );
}
