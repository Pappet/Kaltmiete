//! Kommandozeile von `city_view`.
//!
//! ```text
//! city_view [--floor N|alle] [--decken] [--cam NAME|x,y,z,yaw,pitch]
//!           [--headless] [--screenshot PFAD.png] [--size BxH]
//!           [--msaa 1|4] [--no-shadows] [--frames N]
//! ```

use std::path::PathBuf;

/// Aufrufparameter.
#[derive(Clone, Debug, PartialEq)]
pub struct Args {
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
    pub width: u32,
    pub height: u32,
    /// 1 oder 4 (Lavapipe kann kein MSAA 8).
    pub msaa: u32,
    pub shadows: bool,
    /// Mindestzahl Frames vor der Aufnahme (nur für Messungen).
    pub frames: u32,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            floor: None,
            covers: false,
            cam: None,
            headless: false,
            screenshot: None,
            width: 1280,
            height: 720,
            msaa: 4,
            shadows: true,
            frames: 3,
        }
    }
}

/// Größte Mindestzahl Frames vor der Aufnahme (`--frames`).
pub const MAX_MIN_FRAMES: u32 = 10_000;

pub const USAGE: &str = "city_view [--floor N|alle] [--decken] [--cam NAME|x,y,z,yaw,pitch] \
[--headless] [--screenshot PFAD.png] [--size BxH] [--msaa 1|4] [--no-shadows] [--frames N]";

/// Liest die Parameter (ohne Programmnamen).
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} erwartet einen Wert"))
        };
        match arg.as_str() {
            "--floor" => {
                let v = value("--floor")?;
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
            "--no-shadows" => out.shadows = false,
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
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    if out.headless && out.screenshot.is_none() {
        return Err("--headless braucht --screenshot".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        assert_eq!(p(&[]).unwrap(), Args::default());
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
    fn rejects_bad_values() {
        assert!(p(&["--msaa", "8"]).is_err());
        assert!(p(&["--size", "0x10"]).is_err());
        assert!(p(&["--floor", "x"]).is_err());
        assert!(p(&["--headless"]).is_err());
        assert!(p(&["--bla"]).is_err());
        assert!(p(&["--cam"]).is_err());
        assert!(p(&["--frames", "10001"]).is_err());
        assert!(p(&["--frames", "-1"]).is_err());
    }
}
