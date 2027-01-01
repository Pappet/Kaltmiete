//! Aufnahmeserien: `--shots DATEI` (Aufgabe 3.3, Entwurf M3 §1.7, §2.5).
//!
//! Je Zeile eine Aufnahme:
//!
//! ```text
//! # Tag Uhrzeit Kamera Stockwerk Datei
//! 2 04:48:30 folge:Peter auto m3_05_treppe.png
//! lod0 Peter_Schwarz
//! licht fest
//! ```
//!
//! - **Tag** ab 1 (2 = Dienstag), **Uhrzeit** `HH:MM` oder `HH:MM:SS`;
//! - **Kamera** wie `--cam` (Name oder `x,y,z,yaw,pitch`) oder
//!   `folge:NAME[@dx,dy,dz]`: folgt einem Bewohner, versetzt um `dx,dy,dz`
//!   Meter (Standard [`crate::camera::FOLLOW_OFFSET`]). `NAME` ist
//!   `Vorname_Nachname`, ein Vorname (der erste nach `AgentId`) oder die
//!   Nummer der `AgentId`. `fp:x,y,z,yaw,pitch` zeigt den Blick eines Spielers
//!   mit dem **Fuß** bei `x,y,z`: Augenhöhe, Sichtfeld und Decken wie in
//!   First-Person ([`crate::player`]);
//! - **Stockwerk** `alle`, eine Zahl oder `auto` (nur mit `folge:`: das
//!   Stockwerk des verfolgten Bewohners);
//! - **Datei** relativ zu `--out` (Standard: aktuelles Verzeichnis).
//!
//! `lod0 NAME` (`NAME` wie bei `folge:`) hebt einen Bewohner für die ganze
//! Serie in LOD 0 (Issue #119): Seine Kapsel geht echte Wege und steht an den
//! Slots. Die Zeile braucht das Feature `lod0-hook` und darf mehrfach und an
//! jeder Stelle vorkommen. Gehoben wird zum Zeitpunkt der ersten Aufnahme;
//! unterwegs darf der Bewohner dann nicht sein.
//!
//! `licht fest` zeigt die ganze Serie im Arbeitslicht, zu jeder Uhrzeit gleich hell
//! (Issue #126); ohne die Zeile und mit `licht tag` gilt das Licht der Uhr. Die
//! Option `--licht` geht vor.
//!
//! **Serie mit Spieler** (Notiz 0050): `spieler` steht vor den Zeilen, die ihn brauchen.
//! Er wohnt dann im Viertel wie im Spiel, und `fp:`-Bilder zeigen Fadenkreuz, Angebot und
//! Stand seiner Tätigkeit. Vor den Bildern kann er handeln:
//!
//! ```text
//! spieler
//! # wahl Tag Uhrzeit x,y,z,yaw,pitch Objekt Interaktion
//! wahl 1 07:05 15.5,0,-8.5,-135,0 a_flat_2_fridge pantry.take
//! abbruch 1 07:05:10
//! # melden Tag Uhrzeit Objekt
//! melden 1 07:06 a_flat_2_radiator
//! postfach 1 07:07 auf
//! postfach 1 07:09 zu
//! rueckblick 2 07:01 auf
//! rueckblick 2 07:03 zu
//! ruhe 1 07:10
//! # warten Tag Uhrzeit Zieltag Zielzeit
//! warten 1 07:11 1 09:00
//! warten 1 09:01 offen
//! ```
//!
//! Der Ort einer `wahl` ist der Fuß, wie bei `fp:`. Pose und Wahl gehen als Intents an die
//! Simulation wie im Spiel; lehnt sie ab, endet die Serie mit dem Grund. `melden` meldet einen
//! Mangel seiner Wohnung. Das Postfach bleibt offen, bis `postfach … zu` kommt; dann gilt alles
//! darin als gelesen. Die Antwort auf `melden` und die Einblendung bei neuer Post stehen im
//! Bild, solange sie bei 1× stünden (eine und anderthalb Minuten Spielzeit
//! danach); andere Meldungen fehlen.
//!
//! `kasse Tag Uhrzeit TASTEN` tippt an seiner Kasse (Szenario mit `till`), sobald dort jemand
//! bezahlt: `e` Eingabe, `<` `>` Sorte, `+` `-` Stück, etwa `ee>+e`.
//!
//! `vermietung Tag Uhrzeit TASTE` öffnet (`auf`) und schließt (`zu`) die Vermietung (Notiz
//! 0098) oder drückt dort `hoch`, `runter`, `eingabe`, `entf` oder `ja`.
//!
//! `warten` beginnt den Zeitraffer, bis zum Ziel oder mit `offen`, bis etwas geschieht; wer
//! schläft, stellt damit den Wecker. Das Bild zeigt, dass er läuft, oder bis anderthalb Minuten
//! Spielzeit nach dem Ende den Grund. Die Serie rechnet über das Ende hinweg, jedes steht im
//! Log. `ruhe` öffnet den Kasten dazu: „Weiterschlafen“ im Schlaf, „Schlafen“, wenn im Bild
//! ein Bett gewählt ist, sonst „Warten“. Er steht bis zur nächsten Handlung.
//!
//! `rueckblick … auf` öffnet den Tagesrückblick (Notiz 0062), sobald es einen gibt; von selbst
//! kommt er in Aufnahmen nicht. Er bleibt offen, bis `rueckblick … zu` kommt.
//!
//! `griff Tag Uhrzeit x,y,z,yaw,pitch WAS` greift zu (Notiz 0089): `aufheben` nimmt das nächste
//! lose Stück an der Stelle, auf die er sieht, `ablegen`, `wegwerfen` und `umlagern` gelten dem,
//! was er in der Hand hat, sonst dem ersten in der Tasche. `tasche … auf` öffnet die Tasche,
//! bis `tasche … zu` kommt.
//!
//! `menue Tag Uhrzeit SEITE` zeigt eine Seite des Menüs (Notiz 0074) mit Beispielen:
//! `start`, `spiel`, `name`, `laden`, `abgelehnt` oder `bericht`, bis `menue … zu` kommt. Es
//! liest und schreibt keinen Spielstand.
//!
//! Weil die Antwort erst mit dem nächsten Tick kommt und die Pose eines `fp:`-Bilds einen
//! Tick vorher, brauchen diese Zeilen mindestens eine Sekunde Abstand. Wer in einem anderen
//! Raum steht als eben noch, bricht ab, was er tat, und nach 900 Ticks ohne neue Pose
//! verfällt sein Platz in der Schlange.
//!
//! Alle Zeilen werden nach Zeit sortiert (bei Gleichstand in Dateireihenfolge).
//! Die Simulation spult headless mit `run_until(…, true)` bis zum Zeitpunkt
//! vor und steht während der Aufnahme; das Bild hängt nur von Seed, Szenario,
//! Zeitpunkt und Kamera ab, nicht von der Wanduhr. Mit `lod0` weichen zwei
//! Läufe trotzdem in einzelnen Pixeln ab (gemessen bis 17 je Bild, Ursache
//! offen): Solche Bilder nur mit Toleranz vergleichen.

use std::path::{Path, PathBuf};

use city_core::SimTime;

use crate::args::parse_clock;
use crate::camera::{CamPoint, CamSpec, parse_cam_spec};
use crate::daylight::LightMode;
use crate::letting;
use crate::till_flow::Press;

/// Stockwerk-Schnitt einer Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorSpec {
    All,
    Level(i8),
    /// Stockwerk des verfolgten Bewohners.
    Auto,
}

/// Eine Zeile der Serie.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotLine {
    /// Zeilennummer (ab 1) für Fehlermeldungen.
    pub line: usize,
    pub at: SimTime,
    pub cam: CamSpec,
    pub floor: FloorSpec,
    pub path: PathBuf,
    /// Was der Spieler seit dem letzten Bild tut, nach Zeit.
    pub acts: Vec<ActLine>,
}

/// Eine Zeile `wahl`, `abbruch`, `melden`, `postfach`, `vermietung`, `rueckblick`, `ruhe`,
/// `warten`, `kasse`, `griff`, `tasche` oder `menue`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActLine {
    pub line: usize,
    pub at: SimTime,
    pub what: ActSpec,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActSpec {
    Choose {
        /// Augen und Blick des Spielers dabei.
        from: CamPoint,
        /// Schlüssel des Objekts im Viertel.
        object: String,
        interaction: String,
    },
    Abort,
    /// Greift nach einem Gegenstand oder tut etwas mit einem getragenen.
    Grip {
        from: CamPoint,
        what: Grip,
    },
    /// Öffnet (`true`) oder schließt die Tasche.
    Bag(bool),
    /// Meldet den Mangel am Objekt mit diesem Schlüssel.
    Report {
        object: String,
    },
    /// Öffnet (`true`) oder schließt das Postfach.
    Post(bool),
    /// Öffnet oder schließt die Vermietung oder drückt dort eine Taste.
    Letting(LettingKey),
    /// Öffnet den Kasten zum Warten und Schlafen.
    Rest,
    /// Öffnet (`true`) oder schließt den Tagesrückblick.
    Recap(bool),
    /// Beginnt den Zeitraffer, mit Ziel oder ohne.
    Lapse(Option<SimTime>),
    /// Tippt an der Kasse.
    Till(Vec<Press>),
    /// Zeigt eine Seite des Menüs mit Beispielen, oder keine mehr.
    Menu(Option<MenuShot>),
}

/// Was eine Zeile `vermietung` tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LettingKey {
    Open,
    Close,
    Press(letting::Press),
}

/// Griff in einer Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    PickUp,
    PutDown,
    Discard,
    Stow,
}

const GRIPS: [(&str, Grip); 4] = [
    ("aufheben", Grip::PickUp),
    ("ablegen", Grip::PutDown),
    ("wegwerfen", Grip::Discard),
    ("umlagern", Grip::Stow),
];

/// Seite des Menüs in einer Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuShot {
    Start,
    Playing,
    Name,
    Load,
    Refused,
    Report,
}

const MENU_SHOTS: [(&str, Option<MenuShot>); 7] = [
    ("start", Some(MenuShot::Start)),
    ("spiel", Some(MenuShot::Playing)),
    ("name", Some(MenuShot::Name)),
    ("laden", Some(MenuShot::Load)),
    ("abgelehnt", Some(MenuShot::Refused)),
    ("bericht", Some(MenuShot::Report)),
    ("zu", None),
];

/// Bild oder Handlung, solange die Zeilen noch in einer Liste stehen.
enum Entry {
    Shot(ShotLine),
    Act(ActLine),
}

impl Entry {
    fn at(&self) -> SimTime {
        match self {
            Self::Shot(s) => s.at,
            Self::Act(a) => a.at,
        }
    }
}

/// Eine gelesene Serie.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// Aufnahmen nach Zeit, mindestens eine.
    pub shots: Vec<ShotLine>,
    /// Bewohner in LOD 0 (Zeilen `lod0`) mit Zeilennummer.
    pub lod0: Vec<(usize, String)>,
    /// Licht der Serie (Zeile `licht`).
    pub light: Option<LightMode>,
    /// Mit Spieler (Zeile `spieler`).
    pub player: bool,
    /// Zeigt das Menü (Zeile `menue`).
    pub menu: bool,
}

/// Tag ab 1 und Uhrzeit.
fn parse_time(day: &str, clock: &str) -> Result<SimTime, String> {
    let day: u64 = day
        .parse()
        .ok()
        .filter(|&d| d >= 1)
        .ok_or_else(|| format!("Tag ab 1 erwartet, nicht `{day}`"))?;
    let (h, m, s) = parse_clock(clock)
        .ok_or_else(|| format!("Uhrzeit HH:MM[:SS] erwartet, nicht `{clock}`"))?;
    Ok(SimTime::at(day - 1, h, m) + s * SimTime::TICKS_PER_SECOND)
}

/// Fuß und Blick des Spielers. Ein Kamerapunkt mit Namen ist kein Ort für einen Fuß.
fn parse_foot(from: &str) -> Result<CamPoint, String> {
    match parse_cam_spec(&format!("fp:{from}"))? {
        CamSpec::FirstPerson(point) if from.contains(',') => Ok(point),
        _ => Err(format!("Ort x,y,z,yaw,pitch erwartet, nicht `{from}`")),
    }
}

fn parse_act(cols: &[&str]) -> Result<(SimTime, ActSpec), String> {
    match cols {
        ["wahl", day, clock, from, object, interaction] => {
            let from = parse_foot(from)?;
            let what = ActSpec::Choose {
                from,
                object: (*object).to_owned(),
                interaction: (*interaction).to_owned(),
            };
            Ok((parse_time(day, clock)?, what))
        }
        ["griff", day, clock, from, what] => {
            let Some((_, what)) = GRIPS.iter().find(|(name, _)| name == what) else {
                let names = GRIPS.map(|(name, _)| name).join("|");
                return Err(format!("Griff {names} erwartet, nicht `{what}`"));
            };
            let (from, what) = (parse_foot(from)?, *what);
            Ok((parse_time(day, clock)?, ActSpec::Grip { from, what }))
        }
        ["griff", ..] => Err("erwartet `griff Tag Uhrzeit x,y,z,yaw,pitch WAS`".into()),
        ["tasche", day, clock, way @ ("auf" | "zu")] => {
            Ok((parse_time(day, clock)?, ActSpec::Bag(*way == "auf")))
        }
        ["tasche", ..] => Err("erwartet `tasche Tag Uhrzeit auf|zu`".into()),
        ["abbruch", day, clock] => Ok((parse_time(day, clock)?, ActSpec::Abort)),
        ["abbruch", ..] => Err("erwartet `abbruch Tag Uhrzeit`".into()),
        ["melden", day, clock, object] => {
            let object = (*object).to_owned();
            Ok((parse_time(day, clock)?, ActSpec::Report { object }))
        }
        ["melden", ..] => Err("erwartet `melden Tag Uhrzeit Objekt`".into()),
        ["postfach", day, clock, way @ ("auf" | "zu")] => {
            Ok((parse_time(day, clock)?, ActSpec::Post(*way == "auf")))
        }
        ["postfach", ..] => Err("erwartet `postfach Tag Uhrzeit auf|zu`".into()),
        ["vermietung", day, clock, key] => {
            let key = match *key {
                "auf" => LettingKey::Open,
                "zu" => LettingKey::Close,
                "hoch" => LettingKey::Press(letting::Press::Up),
                "runter" => LettingKey::Press(letting::Press::Down),
                "eingabe" => LettingKey::Press(letting::Press::Enter),
                "entf" => LettingKey::Press(letting::Press::Refuse),
                "ja" => LettingKey::Press(letting::Press::Yes),
                _ => {
                    return Err(format!(
                        "auf, zu, hoch, runter, eingabe, entf oder ja erwartet, nicht `{key}`"
                    ));
                }
            };
            Ok((parse_time(day, clock)?, ActSpec::Letting(key)))
        }
        ["vermietung", ..] => Err("erwartet `vermietung Tag Uhrzeit TASTE`".into()),
        ["kasse", day, clock, typed] => {
            let press = |key| match key {
                'e' => Ok(Press::Next),
                '<' => Ok(Press::Smaller),
                '>' => Ok(Press::Larger),
                '+' => Ok(Press::Put),
                '-' => Ok(Press::Take),
                _ => Err(format!("Taste e, <, >, + oder - erwartet, nicht `{key}`")),
            };
            let typed = typed.chars().map(press).collect::<Result<_, _>>()?;
            Ok((parse_time(day, clock)?, ActSpec::Till(typed)))
        }
        ["kasse", ..] => Err("erwartet `kasse Tag Uhrzeit TASTEN`".into()),
        ["rueckblick", day, clock, way @ ("auf" | "zu")] => {
            Ok((parse_time(day, clock)?, ActSpec::Recap(*way == "auf")))
        }
        ["rueckblick", ..] => Err("erwartet `rueckblick Tag Uhrzeit auf|zu`".into()),
        ["menue", day, clock, page] => {
            let found = MENU_SHOTS.iter().find(|(name, _)| name == page);
            let Some((_, page)) = found else {
                let names = MENU_SHOTS.map(|(name, _)| name).join("|");
                return Err(format!("Seite {names} erwartet, nicht `{page}`"));
            };
            Ok((parse_time(day, clock)?, ActSpec::Menu(*page)))
        }
        ["menue", ..] => Err("erwartet `menue Tag Uhrzeit SEITE`".into()),
        ["ruhe", day, clock] => Ok((parse_time(day, clock)?, ActSpec::Rest)),
        ["ruhe", ..] => Err("erwartet `ruhe Tag Uhrzeit`".into()),
        ["warten", day, clock, "offen"] => Ok((parse_time(day, clock)?, ActSpec::Lapse(None))),
        ["warten", day, clock, to_day, to_clock] => {
            let (at, until) = (parse_time(day, clock)?, parse_time(to_day, to_clock)?);
            if until <= at {
                return Err("das Ziel liegt nicht nach dem Beginn".into());
            }
            Ok((at, ActSpec::Lapse(Some(until))))
        }
        ["warten", ..] => Err("erwartet `warten Tag Uhrzeit Zieltag Zielzeit|offen`".into()),
        _ => Err("erwartet `wahl Tag Uhrzeit x,y,z,yaw,pitch Objekt Interaktion`".into()),
    }
}

/// Hängt jede Handlung an das nächste Bild. Prüft in Serien mit Spieler, dass keine Zeile
/// vor dem Tick beginnt, bis zu dem die davor gerechnet hat.
fn assign_acts(entries: Vec<Entry>, player: bool) -> Result<Vec<ShotLine>, String> {
    let (mut shots, mut acts) = (Vec::new(), Vec::new());
    let mut reached = SimTime::ZERO;
    for entry in entries {
        // Die Pose eines Blicks geht einen Tick vor dem Bild hinaus, die Antwort auf eine
        // Handlung kommt mit dem Tick danach.
        let (line, lead, ends) = match &entry {
            Entry::Shot(s) => {
                let eyes = matches!(s.cam, CamSpec::FirstPerson(_));
                (s.line, u64::from(eyes), s.at)
            }
            Entry::Act(a) => (a.line, 0, a.at + 1),
        };
        if player && entry.at().ticks() < reached.ticks() + lead {
            return Err(format!(
                "Zeile {line}: braucht mindestens eine Sekunde Abstand zur Zeile davor (bei \
                 `fp:` auch zu 00:00)"
            ));
        }
        reached = ends;
        match entry {
            Entry::Act(act) => acts.push(act),
            Entry::Shot(mut shot) => {
                shot.acts = std::mem::take(&mut acts);
                shots.push(shot);
            }
        }
    }
    match acts.first() {
        Some(act) => Err(format!("Zeile {}: danach kommt kein Bild mehr", act.line)),
        None => Ok(shots),
    }
}

/// Liest eine Serie; `out` ist das Verzeichnis für relative Dateinamen.
pub fn parse(text: &str, out: &Path) -> Result<Series, String> {
    let mut entries = Vec::new();
    let mut player = false;
    let mut lod0 = Vec::new();
    let mut light = None;
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let content = raw.split('#').next().unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        let err = |msg: String| format!("Zeile {line}: {msg}");
        let cols: Vec<&str> = content.split_whitespace().collect();
        if cols[0] == "lod0" {
            let [_, name] = cols[..] else {
                return Err(err(format!("erwartet `lod0 NAME`, nicht `{content}`")));
            };
            lod0.push((line, name.to_owned()));
            continue;
        }
        if cols[0] == "licht" {
            let [_, mode] = cols[..] else {
                return Err(err(format!(
                    "erwartet `licht tag` oder `licht fest`, nicht `{content}`"
                )));
            };
            if light.is_some() {
                return Err(err("`licht` gilt für die ganze Serie, nur einmal".into()));
            }
            light = Some(LightMode::parse(mode).map_err(err)?);
            continue;
        }
        if cols[0] == "spieler" {
            if cols.len() > 1 || player {
                return Err(err("`spieler` steht allein und nur einmal".into()));
            }
            player = true;
            continue;
        }
        if matches!(
            cols[0],
            "wahl"
                | "abbruch"
                | "melden"
                | "postfach"
                | "vermietung"
                | "rueckblick"
                | "ruhe"
                | "warten"
                | "kasse"
                | "menue"
                | "griff"
                | "tasche"
        ) {
            if !player {
                return Err(err(format!("`{}` braucht vorher `spieler`", cols[0])));
            }
            let (at, what) = parse_act(&cols).map_err(err)?;
            entries.push(Entry::Act(ActLine { line, at, what }));
            continue;
        }
        let [day, clock, cam, floor, path] = cols[..] else {
            return Err(err(format!(
                "erwartet `Tag Uhrzeit Kamera Stockwerk Datei`, nicht `{content}`"
            )));
        };
        let at = parse_time(day, clock).map_err(err)?;
        let cam = parse_cam_spec(cam).map_err(err)?;
        let floor = match floor {
            "alle" | "all" => FloorSpec::All,
            "auto" => FloorSpec::Auto,
            n => FloorSpec::Level(n.parse().map_err(|_| {
                err(format!(
                    "Stockwerk `alle`, `auto` oder eine Zahl, nicht `{n}`"
                ))
            })?),
        };
        if floor == FloorSpec::Auto && !matches!(cam, CamSpec::Follow { .. }) {
            return Err(err("Stockwerk `auto` geht nur mit `folge:`".into()));
        }
        if !path.ends_with(".png") {
            return Err(err(format!("Datei muss auf .png enden: `{path}`")));
        }
        entries.push(Entry::Shot(ShotLine {
            line,
            at,
            cam,
            floor,
            path: out.join(path),
            acts: Vec::new(),
        }));
    }
    if !entries.iter().any(|e| matches!(e, Entry::Shot(_))) {
        return Err("Serie ohne Aufnahmen".into());
    }
    if let (true, Some((line, _))) = (player, lod0.first()) {
        // Gehoben wird zur ersten Aufnahme, seine Handlungen lägen davor.
        return Err(format!("Zeile {line}: `lod0` geht nicht mit `spieler`"));
    }
    entries.sort_by_key(Entry::at);
    let shots = assign_acts(entries, player)?;
    let mut paths: Vec<_> = shots.iter().map(|s| &s.path).collect();
    paths.sort();
    if let Some(w) = paths.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("Datei doppelt: {}", w[0].display()));
    }
    let mut acts = shots.iter().flat_map(|s| &s.acts);
    let menu = acts.any(|a| matches!(a.what, ActSpec::Menu(_)));
    Ok(Series {
        shots,
        lod0,
        light,
        player,
        menu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Args, PlayerChoice};
    use crate::camera::FOLLOW_OFFSET;
    use bevy::math::Vec3;

    /// Griffe und Tasche: Ort wie bei `wahl`, und ein unbekannter Griff nennt die bekannten.
    #[test]
    fn griffe_und_tasche() {
        let read = |line: &str| {
            let text = format!("spieler\n{line}\n2 12:10 uebersicht alle a.png");
            parse(&text, Path::new("")).map(|s| s.shots[0].acts[0].what.clone())
        };
        let grip = read("griff 2 12:00 1,0,2,90,-40 ablegen").unwrap();
        let ActSpec::Grip { from, what } = grip else {
            panic!("{grip:?}");
        };
        assert_eq!(
            (what, from.yaw_deg, from.pitch_deg),
            (Grip::PutDown, 90.0, -40.0)
        );
        assert_eq!(read("tasche 2 12:00 auf"), Ok(ActSpec::Bag(true)));
        let bad = read("griff 2 12:00 1,0,2,90,-40 werfen").unwrap_err();
        assert!(bad.contains("aufheben|ablegen|wegwerfen|umlagern"), "{bad}");
        for bad in [
            "griff 2 12:00 uebersicht ablegen",
            "griff 2 12:00",
            "tasche 2 12:00",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    /// Die Zeile `licht` gilt für die ganze Serie. Die älteren Serien haben sie, damit
    /// ihre Bilder vergleichbar bleiben.
    #[test]
    fn licht_der_serie() {
        let shot = "2 02:00 uebersicht alle a.png";
        let light =
            |head: &str| parse(&format!("{head}\n{shot}\n"), Path::new("")).map(|s| s.light);
        assert_eq!(light(""), Ok(None));
        assert_eq!(light("licht tag"), Ok(Some(LightMode::Day)));
        assert_eq!(light("licht fest # immer hell"), Ok(Some(LightMode::Fixed)));
        for bad in [
            "licht",
            "licht aus",
            "licht fest fest",
            "licht fest\nlicht tag",
        ] {
            assert!(light(bad).unwrap_err().starts_with("Zeile "), "{bad}");
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("shots");
        for name in ["m3", "m3-lod0", "moebel"] {
            let text = std::fs::read_to_string(dir.join(format!("{name}.txt"))).unwrap();
            let series = parse(&text, Path::new("")).unwrap();
            assert_eq!(series.light, Some(LightMode::Fixed), "{name}");
        }
    }

    #[test]
    fn parses_lines_and_sorts_by_time() {
        let text = "\
# Kommentar
2 04:48:30 folge:Peter auto b.png   # Treppe
2 02:00 uebersicht alle a.png

2 04:50 folge:Peter@1,8,-4 0 c.png
";
        let Series { shots, lod0, .. } = parse(text, Path::new("out")).unwrap();
        assert!(lod0.is_empty());
        assert_eq!(shots.len(), 3);
        assert_eq!(shots[0].at, SimTime::at(1, 2, 0));
        assert_eq!(shots[0].floor, FloorSpec::All);
        assert_eq!(shots[0].path, PathBuf::from("out/a.png"));
        assert_eq!(shots[1].at, SimTime::at(1, 4, 48) + 60);
        assert_eq!(shots[1].line, 2);
        assert_eq!(
            shots[1].cam,
            CamSpec::Follow {
                name: "Peter".into(),
                offset: FOLLOW_OFFSET
            }
        );
        assert_eq!(shots[1].floor, FloorSpec::Auto);
        assert_eq!(
            shots[2].cam,
            CamSpec::Follow {
                name: "Peter".into(),
                offset: Vec3::new(1.0, 8.0, -4.0)
            }
        );
        assert_eq!(shots[2].floor, FloorSpec::Level(0));
    }

    #[test]
    fn parses_lod0_lines_anywhere() {
        let text = "\
lod0 Peter_Schwarz # Bäcker
2 04:48 uebersicht alle a.png
  lod0  7
";
        let series = parse(text, Path::new(".")).unwrap();
        assert_eq!(series.shots.len(), 1);
        let names = [(1, "Peter_Schwarz".to_owned()), (3, "7".to_owned())];
        assert_eq!(series.lod0, names);
    }

    /// Bilder und Handlungen stehen in einer Folge nach Zeit, jede Handlung vor dem
    /// nächsten Bild.
    #[test]
    fn handlungen_vor_ihrem_bild() {
        let text = "\
spieler
1 07:05:30 fp:1,0,2,90,-5 alle b.png
abbruch 1 07:05:20
1 07:05 fp:1,0,2,90,-5 alle a.png
wahl 1 07:05 1,0,2,90,-5 a_flat_2_fridge pantry.take # gleich nach dem Bild
";
        let series = parse(text, Path::new("")).unwrap();
        assert!(series.player);
        let lines: Vec<_> = (series.shots.iter())
            .map(|s| (s.line, s.acts.iter().map(|a| a.line).collect::<Vec<_>>()))
            .collect();
        assert_eq!(lines, [(4, vec![]), (2, vec![5, 3])]);
        let [choice, abort] = &series.shots[1].acts[..] else {
            unreachable!()
        };
        assert_eq!(choice.at, SimTime::at(0, 7, 5));
        let CamSpec::FirstPerson(from) = series.shots[0].cam else {
            unreachable!()
        };
        let what = ActSpec::Choose {
            from,
            object: "a_flat_2_fridge".into(),
            interaction: "pantry.take".into(),
        };
        assert_eq!(choice.what, what);
        assert_eq!((abort.at, &abort.what), (choice.at + 40, &ActSpec::Abort));
    }

    #[test]
    fn melden_und_postfach() {
        let text = "\
spieler
postfach 1 07:02 auf
melden 1 07:03 a_flat_2_radiator
postfach 1 07:04 zu
1 07:05 uebersicht alle a.png
";
        let series = parse(text, Path::new("")).unwrap();
        let acts = series.shots[0].acts.iter();
        let acts: Vec<_> = acts.map(|a| (a.line, a.at, a.what.clone())).collect();
        let object = "a_flat_2_radiator".to_owned();
        assert_eq!(
            acts,
            [
                (2, SimTime::at(0, 7, 2), ActSpec::Post(true)),
                (3, SimTime::at(0, 7, 3), ActSpec::Report { object }),
                (4, SimTime::at(0, 7, 4), ActSpec::Post(false)),
            ]
        );
    }

    #[test]
    fn tasten_der_vermietung() {
        let text = "\
spieler
vermietung 6 12:00 auf
vermietung 6 12:01 runter
vermietung 6 12:02 eingabe
vermietung 6 12:03 ja
vermietung 6 12:04 zu
6 12:05 uebersicht alle a.png
";
        let series = parse(text, Path::new("")).unwrap();
        let keys = series.shots[0].acts.iter().map(|a| a.what.clone());
        let press = |p| ActSpec::Letting(LettingKey::Press(p));
        assert_eq!(
            keys.collect::<Vec<_>>(),
            [
                ActSpec::Letting(LettingKey::Open),
                press(letting::Press::Down),
                press(letting::Press::Enter),
                press(letting::Press::Yes),
                ActSpec::Letting(LettingKey::Close),
            ]
        );
    }

    #[test]
    fn ruhe_und_warten() {
        let text = "\
spieler
ruhe 1 22:59
warten 1 23:00 2 07:00
rueckblick 2 07:00:30 auf
rueckblick 2 07:00:40 zu
warten 2 07:01 offen
2 07:05 uebersicht alle a.png
";
        let series = parse(text, Path::new("")).unwrap();
        let acts = series.shots[0].acts.iter();
        let acts: Vec<_> = acts.map(|a| (a.at, a.what.clone())).collect();
        let until = SimTime::at(1, 7, 0);
        assert_eq!(
            acts,
            [
                (SimTime::at(0, 22, 59), ActSpec::Rest),
                (SimTime::at(0, 23, 0), ActSpec::Lapse(Some(until))),
                (until + 60, ActSpec::Recap(true)),
                (until + 80, ActSpec::Recap(false)),
                (SimTime::at(1, 7, 1), ActSpec::Lapse(None)),
            ]
        );
    }

    #[test]
    fn tippen_an_der_kasse() {
        let text = "spieler\nkasse 1 08:00 e<>+-\n1 08:05 uebersicht alle a.png\n";
        let series = parse(text, Path::new("")).unwrap();
        let typed = vec![
            Press::Next,
            Press::Smaller,
            Press::Larger,
            Press::Put,
            Press::Take,
        ];
        let act = &series.shots[0].acts[0];
        assert_eq!(
            (act.at, &act.what),
            (SimTime::at(0, 8, 0), &ActSpec::Till(typed))
        );
    }

    #[test]
    fn handlungen_mit_fehlern() {
        let shot = "1 08:00 uebersicht alle z.png";
        let bad = [
            (
                "abbruch 1 07:00",
                "Zeile 1: `abbruch` braucht vorher `spieler`",
            ),
            (
                "abbruch 1 07:00\nspieler",
                "Zeile 1: `abbruch` braucht vorher",
            ),
            ("spieler\nspieler", "Zeile 2: `spieler` steht allein"),
            ("spieler 1", "Zeile 1: `spieler` steht allein"),
            ("spieler\nabbruch 1", "Zeile 2: erwartet `abbruch"),
            (
                "spieler\nwahl 1 07:00 0,0,0,0,0 herd",
                "Zeile 2: erwartet `wahl",
            ),
            ("spieler\nwahl 1 07:00 0,0 herd stove.cook", "Zeile 2: "),
            (
                "spieler\nwahl 1 07:00 uebersicht herd stove.cook",
                "Zeile 2: ",
            ),
            ("spieler\nabbruch 0 07:00", "Zeile 2: Tag ab 1"),
            (
                "melden 1 07:00 a_flat_2_radiator",
                "Zeile 1: `melden` braucht vorher `spieler`",
            ),
            (
                "postfach 1 07:00 auf",
                "Zeile 1: `postfach` braucht vorher `spieler`",
            ),
            (
                "vermietung 1 07:00 auf",
                "Zeile 1: `vermietung` braucht vorher `spieler`",
            ),
            (
                "spieler\nvermietung 1 07:00",
                "Zeile 2: erwartet `vermietung",
            ),
            ("spieler\nvermietung 1 07:00 m", "Zeile 2: auf, zu, hoch"),
            ("spieler\nmelden 1 07:00", "Zeile 2: erwartet `melden"),
            ("spieler\npostfach 1 07:00", "Zeile 2: erwartet `postfach"),
            (
                "spieler\npostfach 1 07:00 offen",
                "Zeile 2: erwartet `postfach",
            ),
            (
                "rueckblick 1 07:00 auf",
                "Zeile 1: `rueckblick` braucht vorher `spieler`",
            ),
            (
                "spieler\nrueckblick 1 07:00",
                "Zeile 2: erwartet `rueckblick",
            ),
            ("ruhe 1 07:00", "Zeile 1: `ruhe` braucht vorher `spieler`"),
            (
                "warten 1 07:00 offen",
                "Zeile 1: `warten` braucht vorher `spieler`",
            ),
            (
                "kasse 1 07:00 e",
                "Zeile 1: `kasse` braucht vorher `spieler`",
            ),
            ("spieler\nkasse 1 07:00", "Zeile 2: erwartet `kasse"),
            ("spieler\nkasse 1 07:00 ex", "Zeile 2: Taste e, <, >"),
            ("spieler\nruhe 1 07:00 auf", "Zeile 2: erwartet `ruhe"),
            ("spieler\nwarten 1 07:00", "Zeile 2: erwartet `warten"),
            ("spieler\nwarten 1 07:00 08:00", "Zeile 2: erwartet `warten"),
            (
                "spieler\nwarten 1 07:00 1 07:00",
                "Zeile 2: das Ziel liegt nicht nach dem Beginn",
            ),
            (
                "spieler\nabbruch 1 09:00",
                "Zeile 2: danach kommt kein Bild",
            ),
            ("spieler\nlod0 Peter", "Zeile 2: `lod0` geht nicht"),
            // Zu dicht: Die Antwort braucht einen Tick, die Pose einen davor.
            (
                "spieler\nabbruch 1 07:00\nabbruch 1 07:00",
                "Zeile 3: braucht mindestens",
            ),
            ("spieler\nabbruch 1 08:00", "Zeile 3: braucht mindestens"),
            (
                "spieler\n1 00:00 fp:0,0,0,0,0 alle a.png",
                "Zeile 2: braucht mindestens",
            ),
            (
                "spieler\n1 07:00 fp:0,0,0,0,0 alle a.png\n1 07:00 fp:0,0,0,9,0 alle b.png",
                "Zeile 3: braucht mindestens",
            ),
        ];
        for (head, want) in bad {
            let e = parse(&format!("{head}\n{shot}\n"), Path::new("")).unwrap_err();
            assert!(e.starts_with(want), "{head}: {e}");
        }
        let near = "spieler\nabbruch 1 07:00\n1 07:00:01 fp:0,0,0,0,0 alle a.png";
        parse(near, Path::new("")).unwrap();
        // Ohne Spieler sind Bilder zur selben Zeit erlaubt wie bisher.
        let two = "1 00:00 fp:0,0,0,0,0 alle a.png\n1 00:00 fp:0,0,0,9,0 alle b.png";
        assert!(!parse(two, Path::new("")).unwrap().player);
    }

    /// Jede mitgelieferte Serie ist lesbar, und nur diese haben einen Spieler, nur eine zeigt das Menü. Die
    /// Szenarien daneben sind gültig und beginnen mit ihm, eines mit einem Defekt.
    #[test]
    fn mitgelieferte_serien() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("shots");
        let (mut players, mut menus) = (Vec::new(), Vec::new());
        let files = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path());
        for path in files.filter(|p| p.extension().is_some_and(|e| e == "txt")) {
            let text = std::fs::read_to_string(&path).unwrap();
            let series = parse(&text, Path::new("")).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            if series.menu {
                menus.push(path.file_stem().unwrap().to_owned());
            }
            if series.player {
                players.push(path.file_stem().unwrap().to_owned());
            }
        }
        players.sort();
        assert_eq!(menus, ["menue"]);
        assert_eq!(
            players,
            [
                "anzeige",
                "autopilot",
                "jobs",
                "kasse",
                "menue",
                "rueckblick",
                "spieler",
                "stelle",
                "tragen",
                "vermietung",
                "zeitraffer"
            ]
        );
        for (name, broken) in [("anzeige", vec!["radiator"]), ("zeitraffer", vec![])] {
            let args = Args {
                scenario: Some(dir.join(format!("{name}.ron"))),
                player: PlayerChoice::Game,
                ..Args::default()
            };
            let (_, sim, _) = crate::load(&args, SimTime::ZERO).unwrap();
            assert!(sim.player().is_some(), "{name}");
            let defects = sim.player_defects();
            let types: Vec<_> = defects.iter().map(|d| d.type_id.as_str()).collect();
            assert_eq!(types, broken, "{name}");
        }
    }

    #[test]
    fn rejects_bad_lines() {
        let out = Path::new(".");
        for bad in [
            "2 04:48 uebersicht alle",
            "0 04:48 uebersicht alle a.png",
            "2 4:61 uebersicht alle a.png",
            "2 04:48 nirgendwo alle a.png",
            "2 04:48 uebersicht auto a.png",
            "2 04:48 uebersicht x a.png",
            "2 04:48 uebersicht alle a.jpg",
            "2 04:48 uebersicht alle a.png\n2 05:00 haus_a alle a.png",
            "# nur Kommentar",
            "lod0 Peter",
            "lod0\n2 04:48 uebersicht alle a.png",
            "menue 1 07:00 start\n1 07:01 uebersicht alle a.png",
            "spieler\nmenue 1 07:00 sonstwas\n1 07:01 uebersicht alle a.png",
            "spieler\nmenue 1 07:00\n1 07:01 uebersicht alle a.png",
            "lod0 Peter Schwarz\n2 04:48 uebersicht alle a.png",
        ] {
            assert!(parse(bad, out).is_err(), "{bad}");
        }
    }
}
