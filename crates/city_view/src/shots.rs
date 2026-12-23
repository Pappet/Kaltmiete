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
//! Die Aufnahmen werden nach Zeit sortiert (bei Gleichstand in Dateireihenfolge).
//! Die Simulation spult headless mit `run_until(…, true)` bis zum Zeitpunkt
//! vor und steht während der Aufnahme; das Bild hängt nur von Seed, Szenario,
//! Zeitpunkt und Kamera ab, nicht von der Wanduhr. Mit `lod0` weichen zwei
//! Läufe trotzdem in einzelnen Pixeln ab (gemessen bis 17 je Bild, Ursache
//! offen): Solche Bilder nur mit Toleranz vergleichen.

use std::path::{Path, PathBuf};

use city_core::SimTime;

use crate::args::parse_clock;
use crate::camera::{CamSpec, parse_cam_spec};
use crate::daylight::LightMode;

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
}

/// Liest eine Serie; `out` ist das Verzeichnis für relative Dateinamen.
pub fn parse(text: &str, out: &Path) -> Result<Series, String> {
    let mut shots = Vec::new();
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
        let [day, clock, cam, floor, path] = cols[..] else {
            return Err(err(format!(
                "erwartet `Tag Uhrzeit Kamera Stockwerk Datei`, nicht `{content}`"
            )));
        };
        let day: u64 = day
            .parse()
            .ok()
            .filter(|&d| d >= 1)
            .ok_or_else(|| err(format!("Tag ab 1 erwartet, nicht `{day}`")))?;
        let (h, m, s) = parse_clock(clock)
            .ok_or_else(|| err(format!("Uhrzeit HH:MM[:SS] erwartet, nicht `{clock}`")))?;
        let at = SimTime::at(day - 1, h, m) + s * SimTime::TICKS_PER_SECOND;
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
        shots.push(ShotLine {
            line,
            at,
            cam,
            floor,
            path: out.join(path),
        });
    }
    if shots.is_empty() {
        return Err("Serie ohne Aufnahmen".into());
    }
    shots.sort_by_key(|s| s.at);
    let mut paths: Vec<_> = shots.iter().map(|s| &s.path).collect();
    paths.sort();
    if let Some(w) = paths.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("Datei doppelt: {}", w[0].display()));
    }
    Ok(Series { shots, lod0, light })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::FOLLOW_OFFSET;
    use bevy::math::Vec3;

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
            "lod0 Peter Schwarz\n2 04:48 uebersicht alle a.png",
        ] {
            assert!(parse(bad, out).is_err(), "{bad}");
        }
    }
}
