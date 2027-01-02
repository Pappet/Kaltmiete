//! Kommandozeile von `city_view`.
//!
//! ```text
//! city_view [--content DIR] [--scenario DATEI.ron] [--balance NAME] [--beobachter]
//!           [--day TAG] [--at HH:MM[:SS]] [--tick N] [--scale 1|5|20|120|max]
//!           [--floor N|alle] [--decken] [--cam NAME|x,y,z,yaw,pitch]
//!           [--headless] [--screenshot PFAD.png | --shots DATEI [--out DIR]]
//!           [--size BxH] [--dichte 1|2] [--msaa 1|4] [--no-shadows] [--frames N]
//!           [--keine-moebel] [--slots] [--kollider] [--info] [--fp]
//!           [--record DATEI] [--x1 20|24|30] [--licht tag|fest] [--lichtfeld]
//!           [--kaesten] [--graubox] [--kapseln] [--figuren] [--assets DIR]
//!           [--spielstaende DIR]
//! city_view --messen [SEKUNDEN] [licht|spiel|feld] [gpu] [--laeufe N] [--gegen DATEI] [--size BxH] [--msaa 1|4] [--no-shadows]
//!           [--kaesten] [--graubox] [--kapseln] [--figuren] [--assets DIR]
//! ```
//!
//! Ohne Optionen beginnt das Startmenü (`menu`). Ein neues Spiel, wie auch `--fp` ohne
//! Menü und ohne Spielstände: Montag 07:00 bei 1×, zu Fuß in der Wohnung des
//! Spielers. `--beobachter` und Szenarien ohne Spieler beginnen am Dienstag um 03:30
//! bei 5×, kurz bevor die Bäcker aufstehen (Seed 1: Tobias 03:40, Peter aus `a_flat_5`
//! 03:46). Messungen und Aufnahmen haben keinen Spieler: Er änderte, wer wann wo ist,
//! und die Werte und Bilder wären nicht mehr mit den alten vergleichbar. Nur eine Serie
//! mit der Zeile `spieler` (`shots`) hat einen. Alle Regeln stehen in [`start_of`].
//!
//! Bewohner sind Figuren, soweit es ihre GLBs gibt; `--kapseln` zeigt alle als Kapseln.
//! `--figuren` stammt aus der Zeit davor, gilt weiter und bewirkt nichts.
//!
//! `--day` zählt ab 1 wie im Monitor; `--tick` setzt den Tick direkt. Mit Spieler
//! verschieben sie seinen Einzug (`entry`).

use std::path::PathBuf;

use city_core::{SimTime, TimeScale};

use crate::daylight::LightMode;
use crate::measure::{
    FIELD_SCENES, FULL_SECONDS, GAME_SCENES, LIGHT_SCENES, MeasureScene, More, SCENES,
};

/// Standard-Starttag (1-basiert, Dienstag).
pub const START_DAY: u64 = 2;
/// Standard-Startzeit (Stunde, Minute, Sekunde).
pub const START_AT: (u64, u64, u64) = (3, 30, 0);

/// Beginn des Spiels: Starttag (1-basiert, Montag) und Uhrzeit.
pub const PLAY_DAY: u64 = 1;
pub const PLAY_AT: (u64, u64, u64) = (7, 0, 0);

/// Vergleichsstufen für `--x1` in Ticks je Echtsekunde: 1:10, 1:12 und 1:15.
/// Peter hat vorerst 1:15 gewählt; die anderen bleiben für den Vergleich mit
/// Animationen (Notiz 0038).
pub const X1_STEPS: [u32; 3] = [20, 24, 30];

/// Woher der Spieler kommt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerChoice {
    /// Kein Spieler, auch wenn das Szenario einen hat.
    #[default]
    None,
    /// Das Spiel ohne Szenario: immer einer.
    Game,
    /// `--scenario`: nur mit dem Feld `player`.
    Scenario,
}

/// Aufrufparameter. [`Args::default`] ist der Beobachter ohne Spieler; nur [`parse`]
/// wählt das Spiel.
#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    pub player: PlayerChoice,
    /// `--cam`, `--floor` oder ein `--scale` außer 1: Auch das Spiel beginnt dann im
    /// Beobachter.
    pub observe: bool,
    /// Mit `--scale` gewählt, sonst gilt der Standard der Ansicht.
    pub scale_given: bool,
    /// Stockwerk-Schnitt: alle Stockwerke bis einschließlich N; `None` = alle.
    pub floor: Option<i8>,
    /// Decken und Dächer von Anfang an zeigen (sonst Taste `C`).
    pub covers: bool,
    /// Kamerapunkt: Name oder `x,y,z,yaw,pitch` (Meter, Grad).
    pub cam: Option<String>,
    /// Ohne Fenster in ein `Image` rendern (kein X-Server nötig).
    pub headless: bool,
    /// Bild speichern und beenden.
    pub screenshot: Option<PathBuf>,
    /// Aufnahmeserie (`shots`), Bilder relativ zu `out`.
    pub shots: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// Pixel je logischem Pixel ohne Fenster (`--dichte`): Mit 2 ist das Bild doppelt so
    /// breit und hoch wie `--size`, zeigt aber denselben Ausschnitt und gleich große Schrift.
    pub density: u32,
    /// 1 oder 4 (Lavapipe kann kein MSAA 8).
    pub msaa: u32,
    pub shadows: bool,
    /// Mindestzahl Frames vor der Aufnahme (nur für Messungen).
    pub frames: u32,
    /// Content-Verzeichnis; sonst `content` neben dem Workspace.
    pub content: Option<PathBuf>,
    /// Verzeichnis der Modelle; sonst `assets` neben dem Workspace.
    pub assets: Option<PathBuf>,
    /// Flächen draußen einfarbig statt mit Schichtmaterial (`--graubox`).
    pub plain: bool,
    /// Alle Möbel als Kästen (`--kaesten`), auch wenn ihre Modelle da sind.
    pub boxes: bool,
    /// Alle Bewohner als Kapseln (`--kapseln`), auch wenn ihre Figuren da sind.
    pub capsules: bool,
    /// Szenario (RON); sonst `mini` mit Seed 1.
    pub scenario: Option<PathBuf>,
    /// Balance-Profil eines neuen Spiels (`--balance mvp`, Notiz 0099). Ein Spielstand behält
    /// seines.
    pub balance: Option<String>,
    /// Starttag, 1-basiert.
    pub day: Option<u64>,
    /// Startzeit (Stunde, Minute, Sekunde).
    pub at: Option<(u64, u64, u64)>,
    /// Starttick (statt `--day`/`--at`).
    pub tick: Option<u64>,
    /// Zeitfaktor beim Start.
    pub scale: TimeScale,
    /// Möbel zeigen (sonst `--keine-moebel`; Taste `M`).
    pub furniture: bool,
    /// Slot-Marker zeigen (`--slots`; Taste `N`).
    pub slots: bool,
    /// Kollider als Drahtgitter zeigen (`--kollider`; Taste `G`).
    pub colliders: bool,
    /// Auch in Aufnahmen das Feld zum Verfolgten oder zum Bewohner in der
    /// Bildmitte zeigen (`--info`).
    pub info: bool,
    /// In First-Person beginnen, bei 1× (`--fp`; Taste `Tab`).
    pub first_person: bool,
    /// Fahrt für ein Replay in diese neue Datei schreiben (`--record`).
    pub record: Option<PathBuf>,
    /// Ticks je Echtsekunde bei 1× (`--x1`, Vergleich der Stufen); schaltet auch
    /// die Taste `X` ein. `None` = Wert des Spiels.
    pub x1: Option<u32>,
    /// Licht beim Start (`--licht`; Taste `T`). `None` = was die Serie verlangt,
    /// sonst Tageslicht.
    pub light: Option<LightMode>,
    /// Licht je Ort statt je Raum (`--lichtfeld`), nur als Messprobe (Notiz 0101).
    pub field: bool,
    /// Tagesrückblick beim Aufwachen zeigen (sonst `--ohne-rueckblick`).
    pub recap: bool,
    /// Mit dem Startmenü beginnen; nur dieses Spiel hat Spielstände (Notiz 0074). Nicht,
    /// sobald eine Option sagt, wann, wo oder wie es beginnt.
    pub menu: bool,
    /// Ordner der Spielstände (`--spielstaende`), sonst der des Systems (`saves`).
    pub saves: Option<PathBuf>,
    /// Bildrate messen (`--messen`).
    pub measure: Option<Measure>,
}

/// Messung der Bildrate (`measure`).
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    /// Länge des Messfensters je Szene.
    pub seconds: u32,
    /// Danach auch die Szenen mit Tageslicht oder mit Spiel (`--messen licht|spiel`).
    pub more: More,
    /// Stattdessen die Gate-Szenen je ohne und mit Lichtfeld (`--messen feld`).
    pub field: bool,
    /// Dazu die Zeiten der Grafikkarte je Durchgang (`--messen gpu`); zählt nicht fürs Gate.
    pub gpu: bool,
    /// So oft läuft alles hintereinander (`--laeufe`).
    pub runs: u32,
    /// Mit dieser früheren Messung vergleichen (`--gegen`).
    pub against: Option<PathBuf>,
    /// Fenster mit so vielen echten Pixeln (`--size`), sonst Vollbild.
    pub size: Option<(u32, u32)>,
    /// Nur diese Szene, Ergebnis in die Datei (`--messszene`, `--messdatei`). So
    /// ruft sich `--messen` je Szene selbst auf.
    pub scene: Option<(&'static MeasureScene, PathBuf)>,
}

/// Mehr Läufe auf einmal nimmt `--laeufe` nicht: Neun dauern schon eine Stunde.
pub const MAX_RUNS: u32 = 9;

/// Was neben `--messen` gilt; den Rest legen die Szenen fest.
const MEASURE_OPTIONS: [&str; 13] = [
    "--messen",
    "--laeufe",
    "--gegen",
    "--messszene",
    "--messdatei",
    "--size",
    "--msaa",
    "--no-shadows",
    "--kaesten",
    "--graubox",
    "--kapseln",
    "--figuren",
    "--assets",
];

impl Args {
    /// Aufnahme-Modus (Bild oder Serie)?
    pub fn captures(&self) -> bool {
        self.screenshot.is_some() || self.shots.is_some()
    }

    /// Startzeitpunkt der Simulation.
    pub fn start_time(&self) -> SimTime {
        if let Some(t) = self.tick {
            return SimTime::from_ticks(t);
        }
        let day = self.day.unwrap_or(START_DAY);
        let (h, m, s) = self.at.unwrap_or(START_AT);
        SimTime::at(day - 1, h, m) + s * SimTime::TICKS_PER_SECOND
    }
}

/// Sagt die Serie `spieler`, gibt es ihn auch neben `--beobachter`: Ohne ihn könnte sie
/// nicht laufen.
pub fn for_series(mut args: Args, series_player: bool) -> Args {
    if series_player {
        args.player = PlayerChoice::Game;
    }
    args
}

/// Startregeln: Zeit, Tempo und Ansicht nach Aufruf und Szenario.
///
/// | Aufruf | Beginn |
/// | --- | --- |
/// | Spiel, Szenario mit Spieler | Mo 07:00, 1×, zu Fuß; ohne Optionen erst das Menü |
/// | dazu `--day`, `--at`, `--tick` | dort, sonst ebenso |
/// | dazu `--cam`, `--floor`, `--scale` ≠ 1 | im Beobachter, `Tab` führt zum Spieler |
/// | `--beobachter`, Szenario ohne Spieler | Di 03:30, 5×, Beobachter |
/// | Messung, Aufnahme | wie dort festgelegt, eine Serie mit `spieler` bei 1× |
///
/// `scenario_player`: Das Szenario hat das Feld `player`. Ohne Spieler kommt
/// [`PlayerChoice::None`] zurück.
pub fn start_of(args: &Args, scenario_player: bool) -> Args {
    let mut out = args.clone();
    let plays = match args.player {
        PlayerChoice::None => false,
        PlayerChoice::Game => true,
        PlayerChoice::Scenario => scenario_player,
    };
    if !plays {
        out.player = PlayerChoice::None;
        return out;
    }
    if out.tick.is_none() {
        out.day.get_or_insert(PLAY_DAY);
        out.at.get_or_insert(PLAY_AT);
    }
    if !out.scale_given {
        out.scale = TimeScale::X1;
    }
    // Eine Serie stellt den Spieler je Bild selbst hin.
    out.first_person = !out.observe && !out.captures();
    out
}

/// `HH:MM` oder `HH:MM:SS`.
pub fn parse_clock(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split(':');
    let h: u64 = parts.next()?.parse().ok()?;
    let m: u64 = parts.next()?.parse().ok()?;
    let s: u64 = match parts.next() {
        Some(p) => p.parse().ok()?,
        None => 0,
    };
    (parts.next().is_none() && h < 24 && m < 60 && s < 60).then_some((h, m, s))
}

/// `1`, `5`, `20`, `120` oder `max`.
pub fn parse_scale(text: &str) -> Option<TimeScale> {
    Some(match text {
        "1" => TimeScale::X1,
        "5" => TimeScale::X5,
        "20" => TimeScale::X20,
        "120" => TimeScale::X120,
        "max" | "Max" => TimeScale::Headless,
        _ => return None,
    })
}

impl Default for Args {
    fn default() -> Self {
        Self {
            player: PlayerChoice::None,
            observe: false,
            scale_given: false,
            floor: None,
            covers: false,
            cam: None,
            headless: false,
            screenshot: None,
            shots: None,
            out: None,
            width: 1280,
            height: 720,
            density: 1,
            msaa: 4,
            shadows: true,
            frames: 3,
            content: None,
            assets: None,
            boxes: false,
            plain: false,
            capsules: false,
            scenario: None,
            balance: None,
            day: None,
            at: None,
            tick: None,
            scale: TimeScale::X5,
            furniture: true,
            slots: false,
            colliders: false,
            info: false,
            first_person: false,
            record: None,
            x1: None,
            light: None,
            field: false,
            recap: true,
            menu: false,
            saves: None,
            measure: None,
        }
    }
}

/// Größte Mindestzahl Frames vor der Aufnahme (`--frames`).
pub const MAX_MIN_FRAMES: u32 = 10_000;

pub const USAGE: &str = "city_view [--content DIR] [--scenario DATEI.ron] [--balance NAME] [--beobachter] [--ohne-rueckblick] \
[--spielstaende DIR] [--day TAG] \
[--at HH:MM[:SS]] [--tick N] [--scale 1|5|20|120|max] [--floor N|alle] [--decken] \
[--cam NAME|x,y,z,yaw,pitch|folge:VORNAME] [--headless] \
[--screenshot PFAD.png | --shots DATEI [--out DIR]] [--size BxH] [--dichte 1|2] [--msaa 1|4] \
[--no-shadows] [--frames N] [--keine-moebel] [--slots] [--kollider] [--info] [--fp] [--record DATEI] \
[--x1 20|24|30] [--licht tag|fest] [--lichtfeld] [--kaesten] [--graubox] [--kapseln] [--figuren] \
[--assets DIR]\n\
city_view --messen [SEKUNDEN] [licht|feld] [gpu] [--laeufe N] [--gegen DATEI] [--size BxH] [--msaa 1|4] [--no-shadows] [--kaesten] [--graubox] \
[--kapseln] [--figuren] [--assets DIR]\n\
--kapseln: Bewohner als Kapseln statt Figuren; --figuren: ohne Wirkung, Figuren sind der Standard";

/// Liest die Parameter (ohne Programmnamen).
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut observer = false;
    let mut floor_given = false;
    let mut seen: Vec<String> = Vec::new();
    let (mut seconds, mut more, mut field, mut gpu) = (None, More::Nothing, false, false);
    let (mut runs, mut against) = (None, None);
    let (mut scene, mut scene_out) = (None, None);
    let mut it = args.into_iter().peekable();
    while let Some(arg) = it.next() {
        seen.push(arg.clone());
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} erwartet einen Wert"))
        };
        match arg.as_str() {
            "--floor" => {
                let v = value("--floor")?;
                floor_given = true;
                out.floor = match v.as_str() {
                    "alle" | "all" => None,
                    _ => Some(v.parse().map_err(|_| {
                        format!("--floor erwartet eine Zahl oder `alle`, nicht `{v}`")
                    })?),
                };
            }
            "--decken" => out.covers = true,
            "--cam" => out.cam = Some(value("--cam")?),
            "--headless" => out.headless = true,
            "--screenshot" => out.screenshot = Some(PathBuf::from(value("--screenshot")?)),
            "--shots" => out.shots = Some(PathBuf::from(value("--shots")?)),
            "--out" => out.out = Some(PathBuf::from(value("--out")?)),
            "--size" => {
                let v = value("--size")?;
                let (w, h) = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .filter(|&(w, h): &(u32, u32)| w > 0 && h > 0)
                    .ok_or_else(|| format!("--size erwartet BxH, nicht `{v}`"))?;
                out.width = w;
                out.height = h;
            }
            "--msaa" => {
                let v = value("--msaa")?;
                out.msaa = match v.as_str() {
                    "1" => 1,
                    "4" => 4,
                    _ => {
                        return Err(format!(
                            "--msaa erwartet 1 oder 4, nicht `{v}` (MSAA 8 kann Lavapipe nicht)"
                        ));
                    }
                };
            }
            "--dichte" => {
                let v = value("--dichte")?;
                out.density = match v.as_str() {
                    "1" => 1,
                    "2" => 2,
                    _ => return Err(format!("--dichte erwartet 1 oder 2, nicht `{v}`")),
                };
            }
            "--no-shadows" => out.shadows = false,
            "--keine-moebel" => out.furniture = false,
            "--slots" => out.slots = true,
            "--kollider" => out.colliders = true,
            "--info" => out.info = true,
            "--fp" => out.first_person = true,
            "--record" => out.record = Some(PathBuf::from(value("--record")?)),
            "--x1" => {
                let v = value("--x1")?;
                out.x1 = Some(
                    v.parse()
                        .ok()
                        .filter(|n| X1_STEPS.contains(n))
                        .ok_or_else(|| format!("--x1 erwartet 20, 24 oder 30, nicht `{v}`"))?,
                );
            }
            "--beobachter" => observer = true,
            "--ohne-rueckblick" => out.recap = false,
            "--spielstaende" => out.saves = Some(PathBuf::from(value("--spielstaende")?)),
            "--locks" => {
                return Err(
                    "--locks gibt es nicht mehr: Mit Spieler sind die Sperren immer an".into(),
                );
            }
            "--licht" => {
                let v = value("--licht")?;
                out.light = Some(LightMode::parse(&v).map_err(|e| format!("--licht: {e}"))?);
            }
            "--lichtfeld" => out.field = true,
            "--frames" => {
                let v = value("--frames")?;
                out.frames = v
                    .parse()
                    .ok()
                    .filter(|&n| n <= MAX_MIN_FRAMES)
                    .ok_or_else(|| {
                        format!("--frames erwartet eine Zahl bis {MAX_MIN_FRAMES}, nicht `{v}`")
                    })?;
            }
            "--content" => out.content = Some(PathBuf::from(value("--content")?)),
            "--assets" => out.assets = Some(PathBuf::from(value("--assets")?)),
            "--kaesten" => out.boxes = true,
            "--graubox" => out.plain = true,
            "--kapseln" => out.capsules = true,
            // Ohne Wirkung: Figuren sind der Standard.
            "--figuren" => {}
            "--balance" => out.balance = Some(value("--balance")?),
            "--scenario" => out.scenario = Some(PathBuf::from(value("--scenario")?)),
            "--day" => {
                let v = value("--day")?;
                out.day = Some(
                    v.parse()
                        .ok()
                        .filter(|&d| d >= 1)
                        .ok_or_else(|| format!("--day erwartet einen Tag ab 1, nicht `{v}`"))?,
                );
            }
            "--at" => {
                let v = value("--at")?;
                out.at =
                    Some(parse_clock(&v).ok_or_else(|| {
                        format!("--at erwartet HH:MM oder HH:MM:SS, nicht `{v}`")
                    })?);
            }
            "--tick" => {
                let v = value("--tick")?;
                out.tick = Some(
                    v.parse()
                        .map_err(|_| format!("--tick erwartet eine Zahl, nicht `{v}`"))?,
                );
            }
            "--scale" => {
                let v = value("--scale")?;
                out.scale = parse_scale(&v).ok_or_else(|| {
                    format!("--scale erwartet 1, 5, 20, 120 oder max, nicht `{v}`")
                })?;
                out.scale_given = true;
            }
            "--messen" => {
                let word = |v: &String| ["licht", "spiel", "feld", "gpu"].contains(&v.as_str());
                let given = it.next_if(|v| !v.starts_with("--") && !word(v));
                let what = it.next_if(|v| word(v) && v != "gpu");
                more = match what.as_deref() {
                    Some("licht") => More::Daylight,
                    Some("spiel") => More::Game,
                    _ => More::Nothing,
                };
                field = what.as_deref() == Some("feld");
                gpu = it.next_if(|v| v == "gpu").is_some();
                let valid = 1..=FULL_SECONDS;
                seconds = Some(match given {
                    None => FULL_SECONDS,
                    Some(v) => v
                        .parse()
                        .ok()
                        .filter(|n| valid.contains(n))
                        .ok_or_else(|| {
                            format!(
                                "--messen erwartet Sekunden je Szene von 1 bis \
                                     {FULL_SECONDS}, danach `licht`, `spiel` oder `feld` und `gpu`, nicht `{v}`"
                            )
                        })?,
                });
            }
            "--laeufe" => {
                let v = value("--laeufe")?;
                let n = v.parse().ok().filter(|n| (1..=MAX_RUNS).contains(n));
                runs = Some(n.ok_or_else(|| {
                    format!("--laeufe erwartet eine Zahl von 1 bis {MAX_RUNS}, nicht `{v}`")
                })?);
            }
            "--gegen" => against = Some(PathBuf::from(value("--gegen")?)),
            "--messszene" => {
                let v = value("--messszene")?;
                let found = SCENES.iter().chain(&LIGHT_SCENES);
                let found = found.chain(&GAME_SCENES).chain(&FIELD_SCENES);
                let found = found.into_iter().find(|s| s.key == v);
                scene = Some(found.ok_or_else(|| format!("--messszene: `{v}` gibt es nicht"))?);
            }
            "--messdatei" => scene_out = Some(PathBuf::from(value("--messdatei")?)),
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    let scene = match (scene, scene_out, seconds) {
        (None, None, _) => None,
        (Some(scene), Some(out), Some(_)) => Some((scene, out)),
        _ => return Err("--messszene und --messdatei gelten nur zusammen mit --messen".into()),
    };
    if seconds.is_none() && (runs.is_some() || against.is_some()) {
        return Err("--laeufe und --gegen gelten nur zusammen mit --messen".into());
    }
    if let Some(seconds) = seconds {
        if let Some(other) = seen.iter().find(|o| !MEASURE_OPTIONS.contains(&o.as_str())) {
            return Err(format!(
                "--messen legt Zeit, Tempo, Kamera und Licht selbst fest; {other} gilt dort nicht \
                 (nur --laeufe, --gegen, --size, --msaa, --no-shadows, --kaesten, --kapseln, --figuren und \
                 --assets)"
            ));
        }
        let size = seen.iter().any(|o| o == "--size");
        if let Some((scene, file)) = &scene {
            out = scene.args(out);
            out.saves = scene.saves(file);
            out.menu = out.saves.is_some();
        }
        out.measure = Some(Measure {
            seconds,
            more,
            field,
            gpu,
            runs: runs.unwrap_or(1),
            against,
            size: size.then_some((out.width, out.height)),
            scene,
        });
        return Ok(out);
    }
    if out.tick.is_some() && (out.day.is_some() || out.at.is_some()) {
        return Err("--tick oder --day/--at, nicht beides".into());
    }
    if out.shots.is_some()
        && (out.day.is_some() || out.at.is_some() || out.tick.is_some() || out.scale_given)
    {
        return Err(
            "--shots legt Tag und Uhrzeit je Zeile fest; --day, --at, --tick und --scale \
             gelten dort nicht"
                .into(),
        );
    }
    if out.screenshot.is_some() && out.shots.is_some() {
        return Err("--screenshot oder --shots, nicht beides".into());
    }
    if out.out.is_some() && out.shots.is_none() {
        return Err("--out gilt nur mit --shots".into());
    }
    if out.first_person {
        if observer {
            return Err("--fp beginnt zu Fuß, --beobachter gilt dort nicht".into());
        }
        if out.headless || out.captures() || out.cam.is_some() || floor_given {
            return Err(
                "--fp beginnt im Fenster beim Spieler; --headless, --screenshot, --shots, \
                 --cam und --floor gelten dort nicht"
                    .into(),
            );
        }
        if out.scale_given && out.scale != TimeScale::X1 {
            return Err("--fp läuft bei 1×, ein anderes --scale gilt dort nicht".into());
        }
        out.scale = TimeScale::X1;
    }
    if out.field && out.plain {
        return Err("--lichtfeld braucht das Schichtmaterial, --graubox gilt dort nicht".into());
    }
    if out.record.is_some() && (out.headless || out.captures()) {
        return Err(
            "--record nimmt eine Fahrt im Fenster auf; --headless, --screenshot und --shots \
             gelten dort nicht"
                .into(),
        );
    }
    if out.x1.is_some() && (out.headless || out.captures()) {
        return Err(
            "--x1 vergleicht Tempi im Fenster; --headless, --screenshot und --shots gelten \
             dort nicht, denn in Aufnahmen steht der Takt"
                .into(),
        );
    }
    if out.info && !out.captures() {
        return Err("--info gilt nur mit --screenshot oder --shots; im Fenster ist es an".into());
    }
    if out.headless && !out.captures() {
        return Err("--headless braucht --screenshot oder --shots".into());
    }
    if !out.headless && seen.iter().any(|o| o == "--dichte") {
        return Err(
            "--dichte gilt nur mit --headless; im Fenster bestimmt sie der Bildschirm".into(),
        );
    }
    out.observe =
        out.cam.is_some() || floor_given || (out.scale_given && out.scale != TimeScale::X1);
    out.player = if observer || out.captures() {
        PlayerChoice::None
    } else if out.scenario.is_some() {
        PlayerChoice::Scenario
    } else {
        PlayerChoice::Game
    };
    let timed = out.day.is_some() || out.at.is_some() || out.tick.is_some();
    let directed = out.observe || out.scale_given || out.first_person;
    out.menu = out.player == PlayerChoice::Game && !timed && !directed && out.record.is_none();
    if out.saves.is_some() && !out.menu {
        return Err(
            "--spielstaende gilt nur für das Spiel mit Menü, also ohne Szenario, Beobachter, \
             Aufnahme und Optionen zum Beginn"
                .into(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    /// Wie die Ansicht damit beginnt; `has` = das Szenario hat einen Spieler.
    fn start(args: &[&str], has: bool) -> Args {
        start_of(&p(args).unwrap(), has)
    }

    /// Mit dem Menü, und damit mit Spielständen, beginnt nur das Spiel ohne Angaben zum Beginn.
    /// Wie es aussieht, darf man wählen.
    #[test]
    fn menue_nur_ohne_angaben() {
        for looks in [
            &[][..],
            &["--spielstaende", "x"],
            &["--balance", "mvp"],
            &["--ohne-rueckblick", "--licht", "fest", "--size", "800x600"],
            &["--x1", "20", "--kapseln", "--content", "content"],
        ] {
            assert!(p(looks).unwrap().menu, "{looks:?}");
        }
        for direct in [
            &["--fp"][..],
            &["--beobachter"],
            &["--scenario", "x.ron"],
            &["--day", "2"],
            &["--at", "07:30"],
            &["--tick", "5"],
            &["--cam", "haus_a"],
            &["--floor", "0"],
            &["--scale", "1"],
            &["--record", "x.jsonl"],
            &["--messen"],
            &["--screenshot", "x.png"],
            &["--headless", "--shots", "x.txt"],
        ] {
            assert!(!p(direct).unwrap().menu, "{direct:?}");
            let with = [direct, &["--spielstaende", "x"]].concat();
            assert!(p(&with).unwrap_err().contains("--spielstaende"), "{with:?}");
        }
        assert_eq!(p(&["--spielstaende", "x"]).unwrap().saves, Some("x".into()));
        assert!(p(&["--spielstaende"]).is_err());
    }

    /// `--dichte` gibt es nur ohne Fenster, ohne die Option ist sie 1.
    #[test]
    fn dichte() {
        let shot = ["--headless", "--screenshot", "a.png"];
        let with = |more: &[&str]| p(&[&shot[..], more].concat()).map(|a| a.density);
        assert_eq!(with(&[]), Ok(1));
        assert_eq!(with(&["--dichte", "1"]), Ok(1));
        assert_eq!(with(&["--dichte", "2"]), Ok(2));
        for bad in ["0", "3", "1.5", "x"] {
            assert!(with(&["--dichte", bad]).is_err(), "{bad}");
        }
        for bad in [
            &["--dichte", "1"][..],
            &["--screenshot", "a.png", "--dichte", "2"],
            &["--messen", "--dichte", "2"],
        ] {
            assert!(p(bad).unwrap_err().contains("--dichte"), "{bad:?}");
        }
    }

    /// Eine Serie mit Spieler läuft bei 1×; wo er steht, sagt jedes Bild.
    #[test]
    fn serie_mit_spieler() {
        let series = ["--headless", "--shots", "a.txt"];
        for more in [&[][..], &["--beobachter"], &["--scenario", "x.ron"]] {
            let args = p(&[&series[..], more].concat()).unwrap();
            assert_eq!(args.player, PlayerChoice::None);
            assert_eq!(for_series(args.clone(), false), args);
            let args = start_of(&for_series(args, true), true);
            assert_eq!(args.player, PlayerChoice::Game, "{more:?}");
            assert_eq!((args.scale, args.first_person), (TimeScale::X1, false));
        }
    }

    /// `--beobachter` ist der alte Standard, mit und ohne Spieler im Szenario.
    #[test]
    fn defaults() {
        assert_eq!(p(&["--beobachter"]).unwrap(), Args::default());
        for has in [false, true] {
            let a = start(&["--beobachter"], has);
            assert_eq!(a, Args::default());
            assert_eq!(
                (a.start_time(), a.scale),
                (SimTime::at(1, 3, 30), TimeScale::X5)
            );
            assert!(!a.first_person);
            let a = start(&["--beobachter", "--scenario", "x.ron"], has);
            assert_eq!(a.player, PlayerChoice::None);
            assert_eq!(a.start_time(), SimTime::at(1, 3, 30));
        }
    }

    /// Der Rückblick kommt von selbst, außer mit `--ohne-rueckblick`; sonst ändert das nichts.
    #[test]
    fn ohne_rueckblick() {
        let (with, without) = (p(&[]).unwrap(), p(&["--ohne-rueckblick"]).unwrap());
        assert!(with.recap && !without.recap);
        assert_eq!(
            without,
            Args {
                recap: false,
                ..with
            }
        );
    }

    /// Ohne Optionen beginnt das Spiel; Zeitangaben ändern nur die Zeit.
    #[test]
    fn spiel_beginnt_zu_fuss() {
        for (args, at) in [
            (&[][..], SimTime::at(0, 7, 0)),
            (&["--fp"], SimTime::at(0, 7, 0)),
            (&["--scale", "1"], SimTime::at(0, 7, 0)),
            (&["--day", "3"], SimTime::at(2, 7, 0)),
            (&["--at", "12:30"], SimTime::at(0, 12, 30)),
            (&["--day", "2", "--at", "07:30"], SimTime::at(1, 7, 30)),
            (&["--tick", "1234"], SimTime::from_ticks(1234)),
        ] {
            let a = start(args, false);
            assert_eq!(
                (a.player, a.start_time()),
                (PlayerChoice::Game, at),
                "{args:?}"
            );
            assert!(a.first_person && a.scale == TimeScale::X1, "{args:?}");
        }
    }

    /// Kamera, Schnitt und Tempo führen in den Beobachter, der Spieler bleibt.
    #[test]
    fn spiel_im_beobachter() {
        for (args, scale) in [
            (&["--cam", "haus_a"][..], TimeScale::X1),
            (&["--floor", "0"], TimeScale::X1),
            (&["--floor", "alle"], TimeScale::X1),
            (&["--scale", "20"], TimeScale::X20),
            (&["--cam", "haus_a", "--scale", "1"], TimeScale::X1),
        ] {
            let a = start(args, false);
            assert_eq!(a.player, PlayerChoice::Game, "{args:?}");
            assert_eq!((a.start_time(), a.scale), (SimTime::at(0, 7, 0), scale));
            assert!(!a.first_person, "{args:?}");
        }
    }

    /// Ein Szenario entscheidet über das Feld `player`: mit ihm wie das Spiel, ohne wie
    /// der Beobachter. `--fp` ohne Spieler beginnt wie früher.
    #[test]
    fn szenario_mit_und_ohne_spieler() {
        let given = ["--scenario", "x.ron"];
        let a = start(&given, true);
        assert_eq!(a.player, PlayerChoice::Scenario);
        assert_eq!(
            (a.start_time(), a.scale),
            (SimTime::at(0, 7, 0), TimeScale::X1)
        );
        assert!(a.first_person);
        let a = start(&given, false);
        assert_eq!(a.player, PlayerChoice::None);
        assert_eq!(
            (a.start_time(), a.scale),
            (SimTime::at(1, 3, 30), TimeScale::X5)
        );
        assert!(!a.first_person);
        let a = start(&["--scenario", "x.ron", "--fp"], false);
        assert_eq!(
            (a.start_time(), a.scale),
            (SimTime::at(1, 3, 30), TimeScale::X1)
        );
        assert!(a.first_person && a.player == PlayerChoice::None);
    }

    /// Messung und Aufnahmen laufen ohne Spieler und beginnen wie bisher, gleich was im
    /// Szenario steht.
    #[test]
    fn messung_und_aufnahmen_ohne_spieler() {
        for args in [
            &["--screenshot", "x.png"][..],
            &["--headless", "--screenshot", "x.png"],
            &["--headless", "--shots", "a.txt"],
            &["--headless", "--shots", "a.txt", "--scenario", "x.ron"],
            &["--messen"],
            &["--messen", "5", "licht"],
        ] {
            for has in [false, true] {
                let a = start(args, has);
                assert_eq!(a, p(args).unwrap(), "{args:?}");
                assert_eq!(a.player, PlayerChoice::None, "{args:?}");
                assert_eq!(
                    (a.start_time(), a.scale),
                    (SimTime::at(1, 3, 30), TimeScale::X5)
                );
                assert!(!a.first_person);
            }
        }
        for scene in SCENES.iter().chain(&LIGHT_SCENES) {
            let one = [
                "--messen",
                "5",
                "--messszene",
                scene.key,
                "--messdatei",
                "a",
            ];
            let a = start(&one, false);
            assert_eq!(a.player, PlayerChoice::None, "{}", scene.key);
            assert_eq!(a, p(&one).unwrap());
        }
    }

    #[test]
    fn screenshot_options() {
        let a = p(&[
            "--headless",
            "--screenshot",
            "x.png",
            "--size",
            "640x360",
            "--floor",
            "-1",
            "--cam",
            "haus_a",
            "--msaa",
            "1",
            "--no-shadows",
            "--decken",
            "--frames",
            "700",
        ])
        .unwrap();
        assert!(a.covers);
        assert_eq!(a.frames, 700);
        assert!(a.headless);
        assert_eq!(a.screenshot, Some(PathBuf::from("x.png")));
        assert_eq!((a.width, a.height), (640, 360));
        assert_eq!(a.floor, Some(-1));
        assert_eq!(a.cam.as_deref(), Some("haus_a"));
        assert_eq!(a.msaa, 1);
        assert!(!a.shadows);
        assert_eq!(p(&["--floor", "alle"]).unwrap().floor, None);
    }

    #[test]
    fn furniture_switches() {
        let a = p(&[]).unwrap();
        assert!(a.furniture && !a.slots && !a.colliders);
        let a = p(&["--keine-moebel", "--slots", "--kollider"]).unwrap();
        assert!(!a.furniture && a.slots && a.colliders);
        // Gelten auch mit einer Serie.
        let a = p(&["--headless", "--shots", "a.txt", "--slots"]).unwrap();
        assert!(a.slots);
    }

    /// Kästen statt Modelle gibt es im Fenster, in Aufnahmen und in der Messung.
    #[test]
    fn kaesten_und_assets() {
        let a = p(&[]).unwrap();
        assert!(!a.boxes && !a.plain && a.assets.is_none());
        assert!(p(&["--graubox"]).unwrap().plain);
        for more in [
            &[][..],
            &["--fp"],
            &["--headless", "--shots", "a.txt"],
            &["--messen", "5"],
        ] {
            let a = p(&[more, &["--kaesten", "--assets", "x"]].concat()).unwrap();
            assert!(a.boxes);
            assert_eq!(a.assets, Some(PathBuf::from("x")));
        }
        assert!(p(&["--assets"]).is_err());
    }

    /// Im Fenster, in Aufnahmen und in der Messung: `--figuren` bewirkt nichts, `--kapseln`
    /// gilt auch daneben, egal in welcher Reihenfolge.
    #[test]
    fn figuren_sind_der_standard() {
        for more in [
            &[][..],
            &["--fp"],
            &["--headless", "--shots", "a.txt"],
            &["--messen", "5"],
        ] {
            let with = |extra: &[&str]| p(&[more, extra].concat()).unwrap();
            assert!(!with(&[]).capsules);
            assert_eq!(with(&["--figuren"]), with(&[]));
            let capsules = with(&["--kapseln"]);
            assert!(capsules.capsules);
            assert_eq!(with(&["--figuren", "--kapseln"]), capsules);
            assert_eq!(with(&["--kapseln", "--figuren"]), capsules);
        }
    }

    /// `--info` ist ein Schalter der Aufnahmen; sonst hieße es, das Feld sei ohne
    /// ihn aus.
    #[test]
    fn info_only_in_captures() {
        assert!(p(&["--screenshot", "x.png", "--info"]).unwrap().info);
        assert!(
            p(&["--headless", "--shots", "a.txt", "--info"])
                .unwrap()
                .info
        );
        assert!(!p(&["--shots", "a.txt"]).unwrap().info);
        assert!(p(&["--info"]).unwrap_err().contains("--screenshot"));
        assert!(p(&["--messen", "--info"]).is_err());
    }

    #[test]
    fn first_person_starts_at_normal_speed() {
        let a = p(&["--fp"]).unwrap();
        assert!(a.first_person);
        assert_eq!(a.scale, TimeScale::X1);
        let same = p(&["--fp", "--scale", "1"]).unwrap();
        let given = Args {
            scale_given: true,
            ..a
        };
        assert_eq!(same, given);
        assert!(p(&["--at", "07:05", "--fp"]).unwrap().first_person);
        for extra in [
            &["--headless", "--screenshot", "x.png"][..],
            &["--headless"],
            &["--screenshot", "x.png"],
            &["--shots", "a.txt"],
            &["--cam", "haus_a"],
            &["--floor", "0"],
            &["--floor", "alle"],
            &["--scale", "5"],
            &["--beobachter"],
        ] {
            let args = [&["--fp"], extra].concat();
            assert!(p(&args).unwrap_err().starts_with("--fp"), "{extra:?}");
        }
    }

    #[test]
    fn record_optionen() {
        let a = p(&["--record", "a.jsonl"]).unwrap();
        assert_eq!(a.record, Some(PathBuf::from("a.jsonl")));
        let a = p(&["--fp", "--at", "04:40", "--record", "a.jsonl"]).unwrap();
        assert!(a.first_person && a.record.is_some());
        assert!(p(&["--record"]).is_err());
        for extra in [
            &["--headless"][..],
            &["--headless", "--screenshot", "x.png"],
            &["--screenshot", "x.png"],
            &["--shots", "a.txt"],
        ] {
            let args = [&["--record", "a.jsonl"], extra].concat();
            assert!(p(&args).unwrap_err().starts_with("--record"), "{extra:?}");
        }
    }

    #[test]
    fn x1_werte() {
        for n in X1_STEPS {
            let a = p(&["--fp", "--x1", &n.to_string()]).unwrap();
            assert_eq!((a.x1, a.scale), (Some(n), TimeScale::X1));
        }
        // Wirkt, sobald 1× läuft, deshalb mit jedem Zeitfaktor.
        let a = p(&["--scale", "20", "--x1", "30", "--record", "a.jsonl"]).unwrap();
        assert_eq!((a.x1, a.scale), (Some(30), TimeScale::X20));
        for bad in ["25", "0", "x", "-20", ""] {
            assert!(
                p(&["--x1", bad]).unwrap_err().starts_with("--x1"),
                "{bad:?}"
            );
        }
        assert!(p(&["--x1"]).is_err());
        for extra in [
            &["--headless"][..],
            &["--headless", "--screenshot", "x.png"],
            &["--screenshot", "x.png"],
            &["--shots", "a.txt"],
        ] {
            let args = [&["--x1", "20"], extra].concat();
            assert!(p(&args).unwrap_err().starts_with("--x1"), "{extra:?}");
        }
    }

    /// Die Sperren hängen am Spieler, die Option gibt es nicht mehr.
    #[test]
    fn locks_entfaellt() {
        for extra in [
            &[][..],
            &["--fp"],
            &["--beobachter"],
            &["--headless", "--shots", "a.txt"],
            &["--messen"],
        ] {
            let e = p(&[&["--locks"], extra].concat()).unwrap_err();
            assert!(e.starts_with("--locks") && e.contains("immer an"), "{e}");
        }
    }

    /// `--licht` gilt überall, auch in Aufnahmen; ohne die Option bleibt es offen.
    #[test]
    fn licht_option() {
        assert_eq!(p(&[]).unwrap().light, None);
        for (text, mode) in [("tag", LightMode::Day), ("fest", LightMode::Fixed)] {
            for more in [&[][..], &["--fp"], &["--headless", "--shots", "a.txt"]] {
                let args = p(&[&["--licht", text], more].concat()).unwrap();
                assert_eq!(args.light, Some(mode));
            }
        }
        assert!(!p(&[]).unwrap().field && p(&["--lichtfeld"]).unwrap().field);
        assert!(p(&["--lichtfeld", "--graubox"]).is_err());
        assert!(p(&["--licht"]).is_err());
        assert!(p(&["--licht", "nacht"]).unwrap_err().contains("`nacht`"));
    }

    #[test]
    fn messen_optionen() {
        let measure = |args: &[&str]| p(args).unwrap().measure.unwrap();
        assert_eq!(p(&[]).unwrap().measure, None);
        let m = measure(&["--messen"]);
        assert_eq!((m.seconds, m.size, m.scene), (60, None, None));
        // Die Sekunden dürfen fehlen, auch vor einer Option.
        let m = measure(&["--messen", "--size", "1280x720"]);
        assert_eq!((m.seconds, m.size), (60, Some((1280, 720))));
        assert_eq!(measure(&["--msaa", "1", "--messen", "5"]).seconds, 5);
        for bad in ["0", "61", "x", "-5", ""] {
            let e = p(&["--messen", bad]).unwrap_err();
            assert!(e.starts_with("--messen erwartet"), "{e}");
        }
        // `licht` steht hinter den Sekunden, die auch hier fehlen dürfen.
        for (args, seconds) in [
            (&["--messen", "licht"][..], 60),
            (&["--messen", "5", "licht", "--msaa", "1"], 5),
        ] {
            let m = measure(args);
            assert_eq!((m.seconds, m.more), (seconds, More::Daylight));
        }
        assert_eq!(measure(&["--messen", "5"]).more, More::Nothing);
        let m = measure(&["--messen", "5", "spiel", "gpu"]);
        assert_eq!((m.seconds, m.more, m.gpu), (5, More::Game, true));
        assert!(p(&["--messen", "licht", "spiel"]).is_err());
        // `feld` misst stattdessen die Messprobe zu Notiz 0101.
        for (args, seconds) in [
            (&["--messen", "feld"][..], 60),
            (&["--messen", "5", "feld", "--size", "1280x720"], 5),
        ] {
            let m = measure(args);
            assert_eq!((m.seconds, m.more, m.field), (seconds, More::Nothing, true));
        }
        // `gpu` steht ganz hinten und geht mit allem zusammen.
        for (args, field) in [
            (&["--messen", "gpu"][..], false),
            (&["--messen", "5", "gpu", "--msaa", "1"], false),
            (&["--messen", "feld", "gpu"], true),
        ] {
            let m = measure(args);
            assert_eq!((m.gpu, m.field, m.runs), (true, field, 1));
        }
        assert!(!measure(&["--messen", "licht"]).gpu);
        let m = measure(&["--messen", "--laeufe", "3", "--gegen", "alt.json"]);
        assert_eq!((m.runs, m.against), (3, Some("alt.json".into())));
        for bad in ["0", "10", "x"] {
            let e = p(&["--messen", "--laeufe", bad]).unwrap_err();
            assert!(e.starts_with("--laeufe erwartet"), "{e}");
        }
        for alone in [["--laeufe", "3"], ["--gegen", "a"]] {
            assert!(p(&alone).unwrap_err().contains("nur zusammen mit --messen"));
        }
        // Auch ein Wert, der dem Standard gleicht, gilt nicht.
        for extra in [
            &["--scale", "5"][..],
            &["--floor", "alle"],
            &["--fp"],
            &["--headless", "--screenshot", "x.png"],
            &["--record", "a.jsonl"],
            &["--x1", "24"],
            &["--at", "07:00"],
            &["--beobachter"],
            &["--licht", "fest"],
            &["--lichtfeld"],
        ] {
            let e = p(&[&["--messen"], extra].concat()).unwrap_err();
            assert!(e.contains(&format!("{} gilt dort nicht", extra[0])), "{e}");
        }
    }

    /// Aufruf einer einzelnen Szene: Sie startet mit den Parametern der Szene.
    #[test]
    fn messszene_setzt_den_start() {
        let one = [
            "--messen",
            "5",
            "--messszene",
            "treppenhaus",
            "--messdatei",
            "a",
        ];
        let a = p(&one).unwrap();
        assert!(a.first_person);
        assert_eq!(
            (a.start_time(), a.scale),
            (SimTime::at(1, 4, 49), TimeScale::X1)
        );
        let (scene, out) = a.measure.unwrap().scene.unwrap();
        assert_eq!((scene.key, out), ("treppenhaus", PathBuf::from("a")));
        // Ein Spiel beginnt wie aus dem Menü, aber mit Ständen neben der Ergebnisdatei.
        for scene in &GAME_SCENES {
            let out = std::env::temp_dir().join("a.json");
            let file = out.to_str().unwrap();
            let a = p(&["--messen", "--messszene", scene.key, "--messdatei", file]).unwrap();
            assert!(a.menu && a.player == PlayerChoice::Game);
            assert_eq!(a.saves, Some(out.with_extension("staende")));
            let start = start_of(&a, true);
            assert_eq!(start.first_person, start.cam.is_none());
            assert_eq!(start.scale, scene.scale);
        }
        assert!(SCENES.iter().all(|s| s.saves(Path::new("a")).is_none()));
        for bad in [&one[..4], &one[2..], &["--messen", "--messdatei", "a"]] {
            assert!(p(bad).unwrap_err().starts_with("--messszene"), "{bad:?}");
        }
        assert!(p(&["--messen", "--messszene", "x", "--messdatei", "a"]).is_err());
    }

    #[test]
    fn rejects_bad_values() {
        assert!(p(&["--msaa", "8"]).is_err());
        assert!(p(&["--size", "0x10"]).is_err());
        assert!(p(&["--floor", "x"]).is_err());
        assert!(p(&["--headless"]).is_err());
        assert!(p(&["--bla"]).is_err());
        assert!(p(&["--cam"]).is_err());
        assert!(p(&["--frames", "10001"]).is_err());
        assert!(p(&["--frames", "-1"]).is_err());
        assert!(p(&["--day", "0"]).is_err());
        assert!(p(&["--at", "24:00"]).is_err());
        assert!(p(&["--at", "4:5:6:7"]).is_err());
        assert!(p(&["--scale", "2"]).is_err());
        assert!(p(&["--tick", "5", "--day", "2"]).is_err());
        assert!(p(&["--shots", "a.txt", "--screenshot", "b.png"]).is_err());
        assert!(p(&["--out", "x"]).is_err());
        for extra in [
            ["--day", "2"],
            ["--at", "04:30"],
            ["--tick", "9"],
            ["--scale", "5"],
        ] {
            let mut args = vec!["--shots", "a.txt"];
            args.extend(extra);
            assert!(p(&args).is_err(), "{extra:?}");
        }
        let a = p(&["--headless", "--shots", "a.txt", "--out", "x"]).unwrap();
        assert!(a.captures());
    }

    #[test]
    fn start_time() {
        // Beobachter: Dienstag (Tag-Index 1) 03:30.
        assert_eq!(
            p(&["--beobachter"]).unwrap().start_time(),
            SimTime::at(1, 3, 30)
        );
        let a = p(&["--day", "3", "--at", "06:45:30", "--scale", "max"]).unwrap();
        assert_eq!(a.start_time(), SimTime::at(2, 6, 45) + 60);
        assert_eq!(a.scale, TimeScale::Headless);
        assert_eq!(
            p(&["--tick", "1234"]).unwrap().start_time(),
            SimTime::from_ticks(1234)
        );
        assert_eq!(
            p(&["--at", "07:05"]).unwrap().start_time(),
            SimTime::at(1, 7, 5)
        );
    }
}
