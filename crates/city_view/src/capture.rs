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
//! - Nach [`MAX_FRAMES`] Frames über `--frames` hinaus ohne gespeichertes
//!   Bild endet das Programm mit Exit-Code ≠ 0. `main` prüft nach dem Ende
//!   zusätzlich, ob die Datei existiert (ein Render-Fehler beendet Bevy sonst
//!   mit Exit 0 ohne Bild).
//! - Grobprüfung (Entwurf §2.5): Zeigen weniger als [`MIN_CONTENT_SHARE`]
//!   der Pixel etwas anderes als den Himmel, endet das Programm mit
//!   Exit-Code ≠ 0. Eine falsche Kamera liefert so kein stilles Leerbild.
//!   Das Bild bleibt zur Ansicht liegen.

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

/// Frames nach `min_frames`, nach denen ohne Bild abgebrochen wird.
pub const MAX_FRAMES: u32 = 600;

/// Mindestanteil der Pixel, die nicht Himmel sind.
pub const MIN_CONTENT_SHARE: f32 = 0.10;

/// Abweichung je Kanal (0–255), bis zu der ein Pixel als Himmel gilt.
const SKY_TOLERANCE: u8 = 2;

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
    /// Hintergrundfarbe (`ClearColor`) für die Grobprüfung.
    pub sky: Color,
}

/// Anteil der Pixel, die nicht die Farbe `sky` haben (±[`SKY_TOLERANCE`] je
/// Kanal, sRGB). `None`, wenn das Bildformat nicht lesbar ist.
pub fn content_share(image: &Image, sky: Color) -> Option<f32> {
    let rgba = image.clone().try_into_dynamic().ok()?.to_rgba8();
    let [r, g, b, _] = sky.to_srgba().to_u8_array();
    let total = rgba.pixels().len();
    if total == 0 {
        return None;
    }
    let near = |a: u8, b: u8| a.abs_diff(b) <= SKY_TOLERANCE;
    let content = rgba
        .pixels()
        .filter(|p| !(near(p[0], r) && near(p[1], g) && near(p[2], b)))
        .count();
    Some(content as f32 / total as f32)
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
    let limit = request.min_frames.saturating_add(MAX_FRAMES);
    if frames.0 > limit {
        error!("Kein Bild nach {limit} Frames, Abbruch");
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
    let (t0, sky) = (request.started, request.sky);
    commands
        .spawn(shot)
        .observe(save_to_disk(request.path.clone()))
        .observe(
            move |captured: On<ScreenshotCaptured>,
                  frames: Res<FrameCount>,
                  mut exit: MessageWriter<AppExit>| {
                info!(
                    "Aufnahme zurückgelesen bei Frame {} nach {:?}",
                    frames.0,
                    t0.elapsed()
                );
                match content_share(&captured.image, sky) {
                    Some(share) if share >= MIN_CONTENT_SHARE => {
                        info!("Bildinhalt: {:.1} % der Pixel nicht Himmel", share * 100.0);
                        exit.write(AppExit::Success);
                    }
                    Some(share) => {
                        error!(
                            "Bild fast nur Himmel: {:.1} % Inhalt, mindestens {:.0} % verlangt \
                             (Kamera oder Schnitt prüfen)",
                            share * 100.0,
                            MIN_CONTENT_SHARE * 100.0
                        );
                        exit.write(AppExit::error());
                    }
                    None => {
                        error!("Bildformat für die Grobprüfung nicht lesbar");
                        exit.write(AppExit::error());
                    }
                }
            },
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, render::render_resource::TextureFormat};

    fn image(pixels: &[[u8; 4]]) -> Image {
        Image::new(
            bevy::render::render_resource::Extent3d {
                width: pixels.len() as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            pixels.concat(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }

    #[test]
    fn content_share_counts_non_sky_pixels() {
        let sky = Color::srgb(0.70, 0.80, 0.90);
        let [r, g, b, a] = sky.to_srgba().to_u8_array();
        let s = [r, g, b, a];
        // Leichte Abweichung gilt noch als Himmel.
        let near = [r + 1, g - 1, b, a];
        let wall = [229, 229, 234, 255];
        assert_eq!(content_share(&image(&[s, s, near, s]), sky), Some(0.0));
        assert_eq!(content_share(&image(&[s, wall, wall, s]), sky), Some(0.5));
        let share = content_share(
            &image(&[s; 9].iter().copied().chain([wall]).collect::<Vec<_>>()),
            sky,
        );
        assert_eq!(share, Some(0.1));
    }
}
