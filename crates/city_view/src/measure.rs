//! Messung der Bildrate (`--messen`, Issue #124): feste Szenen, je 60 s, mit den
//! Bedingungen des M3-Gates (native Auflösung oder 1080p, MSAA 4, Schatten,
//! 1-%-Tief mindestens 55 FPS).

mod drawn;
mod gpu;
pub mod parent;
mod present;
mod record;
mod rhythm;
pub mod run;
mod slow;
pub mod stroll;
mod table;

use std::path::{Path, PathBuf};

use bevy::math::Vec3;
use city_core::TimeScale;
use serde::{Deserialize, Serialize};

use crate::args::{Args, PLAY_DAY, PlayerChoice, START_DAY};
use crate::daylight::LightMode::{self, Day, Fixed};
use crate::frames::FrameStats;
use drawn::Drawing;
use gpu::GpuTimes;
use rhythm::LongFrames;
use slow::SlowFrame;

/// So lange zählt die Messung je Szene (Sekunden); kürzer ist eine Probe.
pub const FULL_SECONDS: u32 = 60;
/// Dieses 1-%-Tief muss eine Gate-Szene schaffen (FPS).
pub const TARGET_FPS: f32 = 55.0;

/// Eine Szene, im Mini-Viertel mit Seed 1 am Dienstag.
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Das Gate misst mit festem Licht (Peter, 2026-12-22).
    pub light: LightMode,
    /// Mit Lichtfeld, der Messprobe aus Notiz 0101.
    pub field: bool,
    /// Ein Spiel statt eines Viertels ohne Spieler.
    pub game: Option<Game>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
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

/// Aus der Ecke an der Hoftür durch den Flur von Haus A.
const HALLWAY: SceneView = SceneView::FirstPerson {
    foot: Vec3::new(8.6, 0.0, -10.5),
    yaw: -160.0,
};

const OVERVIEW: SceneView = SceneView::Point {
    cam: "uebersicht",
    floor: None,
};

/// Szenen von `--messen`, in dieser Reihenfolge, alle mit festem Licht.
pub const SCENES: [MeasureScene; 5] = [
    // Aus der Ecke an der Hoftür durch den Flur: die Treppe und der Weg an ihr
    // vorbei zur Haustür. Peter Schwarz geht ab 04:51:19 aus dem 2. OG hinunter
    // zur Schicht; zu sehen ist er erst auf dem letzten Lauf und im Flur.
    MeasureScene {
        key: "treppenhaus",
        title: "Treppenhaus Haus A, First-Person",
        at: (4, 49, 0),
        scale: TimeScale::X1,
        view: HALLWAY,
        all_lod0: false,
        gate: true,
        light: Fixed,
        field: false,
        game: None,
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
        light: Fixed,
        field: false,
        game: None,
    },
    MeasureScene {
        key: "uebersicht_5x",
        title: "Übersicht",
        at: (7, 0, 0),
        scale: TimeScale::X5,
        view: OVERVIEW,
        all_lod0: false,
        gate: true,
        light: Fixed,
        field: false,
        game: None,
    },
    MeasureScene {
        key: "uebersicht_max",
        title: "Übersicht",
        at: (7, 0, 0),
        scale: TimeScale::Headless,
        view: OVERVIEW,
        all_lod0: false,
        gate: true,
        light: Fixed,
        field: false,
        game: None,
    },
    MeasureScene {
        key: "alle_lod0",
        title: "Übersicht, alle Bewohner in LOD 0",
        at: (7, 0, 0),
        scale: TimeScale::X1,
        view: OVERVIEW,
        all_lod0: true,
        gate: false,
        light: Fixed,
        field: false,
        game: None,
    },
];

/// Weitere Szenen von `--messen licht`, je einmal mit Tageslicht und mit festem
/// Licht. Sie liegen in den teuren Stunden: Die Sonne wirft Schatten, und um 08:00
/// gehen Lampen an und aus. Nachts ist die Sonne aus und das Bild billiger.
pub const LIGHT_SCENES: [MeasureScene; 6] = [
    light_scene(
        "licht_mittag_tag",
        "Übersicht 12:00, Tageslicht",
        12,
        OVERVIEW,
        Day,
    ),
    light_scene(
        "licht_mittag_fest",
        "Übersicht 12:00, festes Licht",
        12,
        OVERVIEW,
        Fixed,
    ),
    light_scene(
        "licht_morgen_tag",
        "Übersicht 08:00, Tageslicht",
        8,
        OVERVIEW,
        Day,
    ),
    light_scene(
        "licht_morgen_fest",
        "Übersicht 08:00, festes Licht",
        8,
        OVERVIEW,
        Fixed,
    ),
    light_scene(
        "licht_treppe_tag",
        "Treppenhaus 08:00, First-Person, Tageslicht",
        8,
        HALLWAY,
        Day,
    ),
    light_scene(
        "licht_treppe_fest",
        "Treppenhaus 08:00, First-Person, festes Licht",
        8,
        HALLWAY,
        Fixed,
    ),
];

const fn light_scene(
    key: &'static str,
    title: &'static str,
    hour: u64,
    view: SceneView,
    light: LightMode,
) -> MeasureScene {
    MeasureScene {
        key,
        title,
        at: (hour, 0, 0),
        scale: TimeScale::X1,
        view,
        all_lod0: false,
        gate: false,
        light,
        field: false,
        game: None,
    }
}

/// Die Gate-Szenen noch einmal mit Lichtfeld (`--messen feld`), in derselben Reihenfolge.
pub const FIELD_SCENES: [MeasureScene; 4] = [
    with_field(
        &SCENES[0],
        "feld_treppenhaus",
        "Treppenhaus Haus A, First-Person, Lichtfeld",
    ),
    with_field(
        &SCENES[1],
        "feld_baeckerei",
        "Bäckerei zur Öffnung, Lichtfeld",
    ),
    with_field(&SCENES[2], "feld_uebersicht_5x", "Übersicht, Lichtfeld"),
    with_field(&SCENES[3], "feld_uebersicht_max", "Übersicht, Lichtfeld"),
];

const fn with_field(scene: &MeasureScene, key: &'static str, title: &'static str) -> MeasureScene {
    MeasureScene {
        key,
        title,
        gate: false,
        field: true,
        ..*scene
    }
}

/// Ein echtes Spiel (Issue #370): neu begonnen wie aus dem Menü, mit Spieler, Tageslicht,
/// Protokoll und Autosave. Die Stände liegen neben der Ergebnisdatei ([`MeasureScene::saves`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    /// Starttag, 1-basiert.
    pub day: u64,
    /// Er geht den festen Weg ([`stroll`]), statt zu stehen.
    pub walks: bool,
}

/// Weitere Szenen von `--messen spiel`, alle zur Information.
pub const GAME_SCENES: [MeasureScene; 3] = [
    // Dieselbe Stelle wie die Gate-Szene. Nicht um 07:00, dem Beginn des Spiels: Die Sonne
    // geht erst um 07:42 auf, und ohne ihre Schatten ist das Bild billiger.
    game_scene(
        "spiel_treppenhaus",
        "Spiel: Treppenhaus Haus A, 08:00",
        (8, 0),
        TimeScale::X1,
        HALLWAY,
        PLAY_DAY,
        false,
    ),
    // Bei 120× vergeht je Sekunde eine halbe Stunde. 04:00 liegt also zwei Sekunden nach dem
    // Einlaufen und in 60 s noch einmal.
    game_scene(
        "spiel_120x",
        "Spiel: Übersicht über 04:00",
        (0, 30),
        TimeScale::X120,
        OVERVIEW,
        START_DAY,
        false,
    ),
    game_scene(
        "spiel_gang",
        "Spiel: Gang von der Wohnung zur Bäckerei und zurück",
        (8, 0),
        TimeScale::X1,
        SceneView::FirstPerson {
            foot: Vec3::new(stroll::WAY[0].x, 0.0, stroll::WAY[0].y),
            yaw: 90.0,
        },
        PLAY_DAY,
        true,
    ),
];

const fn game_scene(
    key: &'static str,
    title: &'static str,
    (hour, minute): (u64, u64),
    scale: TimeScale,
    view: SceneView,
    day: u64,
    walks: bool,
) -> MeasureScene {
    MeasureScene {
        key,
        title,
        at: (hour, minute, 0),
        scale,
        view,
        all_lod0: false,
        gate: false,
        light: Day,
        field: false,
        game: Some(Game { day, walks }),
    }
}

/// Jede Gate-Szene ohne und gleich danach mit Lichtfeld: So trifft Wärme beide gleich.
pub fn field_scenes() -> Vec<&'static MeasureScene> {
    SCENES
        .iter()
        .zip(&FIELD_SCENES)
        .flat_map(|(a, b)| [a, b])
        .collect()
}

/// Was nach den fünf festen Szenen noch kommt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum More {
    #[default]
    Nothing,
    /// `--messen licht`
    Daylight,
    /// `--messen spiel`
    Game,
}

/// Alle Szenen eines Laufs.
pub fn scenes(more: More) -> Vec<&'static MeasureScene> {
    let more: &[MeasureScene] = match more {
        More::Nothing => &[],
        More::Daylight => &LIGHT_SCENES,
        More::Game => &GAME_SCENES,
    };
    SCENES.iter().chain(more).collect()
}

impl MeasureScene {
    /// Startparameter der Szene. Die Ansicht startet damit wie von der
    /// Kommandozeile.
    pub fn args(&self, base: Args) -> Args {
        let (cam, floor) = match self.view {
            SceneView::FirstPerson { .. } => (None, None),
            SceneView::Point { cam, floor } => (Some(cam.to_owned()), floor),
        };
        let first_person = matches!(self.view, SceneView::FirstPerson { .. });
        Args {
            player: match self.game {
                Some(_) => PlayerChoice::Game,
                None => PlayerChoice::None,
            },
            observe: self.game.is_some() && !first_person,
            scale_given: self.game.is_some(),
            day: Some(self.game.map_or(START_DAY, |g| g.day)),
            at: Some(self.at),
            scale: self.scale,
            first_person,
            cam,
            floor,
            light: Some(self.light),
            field: self.field,
            ..base
        }
    }

    /// Ordner für die Stände der Szene, wenn sie ein Spiel ist: neben ihrer Ergebnisdatei, nie
    /// der des Spielers.
    pub fn saves(&self, out: &Path) -> Option<PathBuf> {
        self.game.map(|_| out.with_extension("staende"))
    }

    /// Verlangtes 1-%-Tief. Für 120× nennt der Plan 30 FPS.
    pub fn target_fps(&self) -> f32 {
        match self.scale {
            TimeScale::X120 => 30.0,
            _ => TARGET_FPS,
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
    /// Möbel als Modelle; `None` mit `--kaesten`.
    pub models: Option<ShownModels>,
    /// Türblätter als Modelle; `None` mit `--kaesten`.
    pub doors: Option<ShownModels>,
    /// Kulisse (Notiz 0075); `None` mit `--kaesten`.
    pub decor: Option<ShownDecor>,
    /// Bewohner als Figuren; `None`, wenn alle Kapseln sind (`--kapseln` oder ohne GLBs).
    pub figures: Option<ShownFigures>,
    /// Die langsamsten Bilder, das langsamste zuerst.
    pub slow: Vec<SlowFrame>,
    /// Ob lange Bilder einem Takt folgen.
    pub long: Option<LongFrames>,
    /// Was die Grafikkarte zu zeichnen hat, beim Einlaufen gezählt.
    pub drawing: Option<Drawing>,
    /// Hauptthread je Bild samt Takt (Millisekunden): Mittel, und was 99 % aller Bilder
    /// schaffen. `None`, wenn sich kein Bild zuordnen ließ.
    pub main_ms: Option<(f32, f32)>,
    /// Wie die Bilder ins Fenster kommen ([`present`]); `None`, wenn es unbekannt ist.
    pub present: Option<String>,
    /// Zeiten der Grafikkarte, nur mit `--messen gpu` und wenn sie welche liefert.
    pub gpu_times: Option<GpuTimes>,
    /// Alle Bilder des Messfensters in ihrer Reihenfolge: Dauer und darin das Warten auf ein
    /// freies Bild, soweit es sich zuordnen ließ (Mikrosekunden).
    pub frames_us: Vec<u32>,
    pub waits_us: Vec<Option<u32>>,
}

/// Welche Figuren im Bild waren und was sie kosteten, außer den Dateien im Mittel über
/// alle Bilder.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShownFigures {
    /// Gelesene Outfits.
    pub loaded: u32,
    pub wanted: u32,
    /// Im Sichtkegel, auch hinter Wänden.
    pub drawn: f32,
    /// Deren Clips Bevy ausgewertet hat. Feste Posen zählen nur einmal.
    pub animated: f32,
    /// Dreiecke der gezeichneten, jede in ihrer Entfernungsstufe.
    pub triangles: f32,
    /// Dreiecke der Schattenformen je Stufe der Schattenkarte, höchstens.
    pub shadow_triangles: f32,
    /// Rechenzeit für Lage und Haltung (Millisekunden): Mittel, und was 99 % aller Bilder
    /// schaffen. Nicht alles, was Figuren kosten, siehe [`crate::figures::cost::PoseSpent`].
    pub pose_ms_mean: f32,
    pub pose_ms_p99: f32,
}

/// Welche Möbelmodelle oder Türblätter im Bild waren.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownModels {
    /// Gelesene Typen.
    pub loaded: u32,
    /// Typen, für die der Content ein Modell nennt, oder Arten von Türen.
    pub wanted: u32,
    /// Dreiecke im ganzen Viertel: Daran sind GLBs aus alten Quellen zu erkennen.
    pub triangles: u32,
}

/// Welche Kulisse im Viertel stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownDecor {
    /// Gelesene Props.
    pub loaded: u32,
    /// Props, die der Content aufstellt.
    pub wanted: u32,
    /// Aufgestellte Stücke im ganzen Viertel und ihre Dreiecke.
    pub pieces: u32,
    pub triangles: u32,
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
