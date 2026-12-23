//! Messung der Bildrate (`--messen`, Issue #124): feste Szenen, je 60 s, mit den
//! Bedingungen des M3-Gates (native Auflösung oder 1080p, MSAA 4, Schatten,
//! 1-%-Tief mindestens 55 FPS).

pub mod parent;
pub mod run;
mod table;

use bevy::math::Vec3;
use city_core::TimeScale;
use serde::{Deserialize, Serialize};

use crate::args::{Args, START_DAY};
use crate::frames::FrameStats;

/// So lange zählt die Messung je Szene (Sekunden); kürzer ist eine Probe.
pub const FULL_SECONDS: u32 = 60;
/// Dieses 1-%-Tief muss eine Gate-Szene schaffen (FPS).
pub const TARGET_FPS: f32 = 55.0;

/// Eine Szene, im Mini-Viertel mit Seed 1 am Dienstag.
#[derive(Debug, PartialEq)]
pub struct MeasureScene {
    pub key: &'static str,
    pub title: &'static str,
    /// Startzeit (Stunde, Minute, Sekunde).
    pub at: (u64, u64, u64),
    pub scale: TimeScale,
    pub view: SceneView,
    /// Alle Bewohner in LOD 0; braucht das Feature `lod0-hook`.
    pub all_lod0: bool,
    /// Zählt für das Gate, sonst nur zur Information.
    pub gate: bool,
}

#[derive(Debug, PartialEq)]
pub enum SceneView {
    /// Der Spieler steht unbewegt bei `foot`, nicht an seinem Startpunkt: Dort
    /// verdecken die Wände der Treppe fast alles. `yaw` wie in
    /// `Intent::PlayerPose`.
    FirstPerson { foot: Vec3, yaw: f32 },
    /// Benannter Kamerapunkt mit Stockwerk-Schnitt.
    Point {
        cam: &'static str,
        floor: Option<i8>,
    },
}

const OVERVIEW: SceneView = SceneView::Point {
    cam: "uebersicht",
    floor: None,
};

/// Alle Szenen in der Reihenfolge der Messung.
pub const SCENES: [MeasureScene; 5] = [
    // Aus der Ecke an der Hoftür durch den Flur: die Treppe und der Weg an ihr
    // vorbei zur Haustür. Peter Schwarz geht ab 04:51:19 aus dem 2. OG hinunter
    // zur Schicht; zu sehen ist er erst auf dem letzten Lauf und im Flur.
    MeasureScene {
        key: "treppenhaus",
        title: "Treppenhaus Haus A, First-Person",
        at: (4, 49, 0),
        scale: TimeScale::X1,
        view: SceneView::FirstPerson {
            foot: Vec3::new(8.6, 0.0, -10.5),
            yaw: -160.0,
        },
        all_lod0: false,
        gate: true,
    },
    // Bei 1×, denn nur dort gehen Bewohner echte Wege.
    MeasureScene {
        key: "baeckerei",
        title: "Bäckerei zur Öffnung",
        at: (6, 58, 0),
        scale: TimeScale::X1,
        view: SceneView::Point {
            cam: "baeckerei",
            floor: Some(0),
        },
        all_lod0: false,
        gate: true,
    },
    MeasureScene {
        key: "uebersicht_5x",
        title: "Übersicht",
        at: (7, 0, 0),
        scale: TimeScale::X5,
        view: OVERVIEW,
        all_lod0: false,
        gate: true,
    },
    MeasureScene {
        key: "uebersicht_max",
        title: "Übersicht",
        at: (7, 0, 0),
        scale: TimeScale::Headless,
        view: OVERVIEW,
        all_lod0: false,
        gate: true,
    },
    MeasureScene {
        key: "alle_lod0",
        title: "Übersicht, alle Bewohner in LOD 0",
        at: (7, 0, 0),
        scale: TimeScale::X1,
        view: OVERVIEW,
        all_lod0: true,
        gate: false,
    },
];

impl MeasureScene {
    /// Startparameter der Szene. Die Ansicht startet damit wie von der
    /// Kommandozeile.
    pub fn args(&self, base: Args) -> Args {
        let (cam, floor) = match self.view {
            SceneView::FirstPerson { .. } => (None, None),
            SceneView::Point { cam, floor } => (Some(cam.to_owned()), floor),
        };
        Args {
            day: Some(START_DAY),
            at: Some(self.at),
            scale: self.scale,
            first_person: matches!(self.view, SceneView::FirstPerson { .. }),
            cam,
            floor,
            ..base
        }
    }
}

/// Ergebnis einer Szene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneResult {
    pub stats: FrameStats,
    /// Rechenzeit der Simulation je Bild (Millisekunden).
    pub sim_ms_mean: f32,
    pub sim_ms_max: f32,
    /// Sichtbare Bewohner in LOD 0, im Mittel.
    pub lod0_mean: f32,
    /// Nach Hängern verworfene Ticks im Messfenster.
    pub dropped: u64,
    /// Bewohner, die sich nicht in LOD 0 heben ließen (`all_lod0`).
    pub refused: u32,
    /// Fenster in echten Pixeln.
    pub width: u32,
    pub height: u32,
    pub gpu: String,
    pub driver: String,
    pub backend: String,
    /// Bildwiederholrate des Bildschirms, soweit bekannt.
    pub refresh_hz: Option<f32>,
    /// Das Fenster bekam nie den Fokus.
    pub unfocused: bool,
    pub invalid: Option<Invalid>,
}

/// Warum eine Messung nicht gilt. Feste Gründe statt freiem Text: So gelangt kein
/// Pfad und kein Name in die Tabelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Invalid {
    FocusLost,
    Covered,
    /// Die Größe änderte sich während der Messung.
    Resized,
    /// Das Fenster hat eine andere Größe als mit `--size` verlangt.
    WrongSize {
        want: (u32, u32),
    },
    /// Das Vollbild ist kleiner als der Bildschirm.
    NotFullscreen {
        screen: (u32, u32),
    },
}

/// Warum ein Ergebnis fehlt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// Mit `Esc` oder durch Schließen des Fensters, auch in einer Szene davor.
    Aborted,
    /// Programmende mit diesem Exit-Code; `None` nach einem Signal.
    Failed(Option<i32>),
    /// Programm zu Ende, aber ohne lesbares Ergebnis.
    NoResult,
    TimedOut,
    /// Build ohne `lod0-hook`.
    NoHook,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    /// Vier Gate-Szenen mit den Tempi der Gate-Bedingungen, dazu eine zur
    /// Information. Die Kamerapunkte gibt es.
    #[test]
    fn scenes_match_the_gate() {
        let gate: Vec<_> = SCENES.iter().filter(|s| s.gate).map(|s| s.scale).collect();
        let (x1, x5, max) = (TimeScale::X1, TimeScale::X5, TimeScale::Headless);
        assert_eq!(gate, [x1, x1, x5, max]);
        assert!(SCENES.iter().all(|s| s.gate != s.all_lod0));
        for scene in &SCENES {
            let args = scene.args(Args::default());
            assert_eq!(args.scale, scene.scale);
            assert_eq!(args.first_person, args.cam.is_none(), "{}", scene.key);
            if let Some(cam) = &args.cam {
                crate::camera::parse_cam_spec(cam).unwrap();
            }
        }
        let stairs = SCENES[0].args(Args {
            msaa: 1,
            ..Args::default()
        });
        assert_eq!(stairs.msaa, 1);
        assert_eq!(stairs.start_time(), city_core::SimTime::at(1, 4, 49));
        assert_eq!(args::START_DAY, 2, "Dienstag");
    }
}
