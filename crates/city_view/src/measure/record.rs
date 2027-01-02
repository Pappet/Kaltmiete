//! Die Messung als JSON, mit jeder Bildzeit (Issue #369), und ihr Vergleich: mehrere Läufe
//! untereinander (`--laeufe N`) und mit einer früheren Datei (`--gegen DATEI`).
//!
//! Verglichen werden Millisekunden je Bild, nicht Bilder je Sekunde: Nur sie lassen sich
//! abziehen. Eine ältere Datei liest [`Series::read`] mit dem Nötigsten, neue Felder stören
//! dabei nicht.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::present;
use super::table::{Header, Row};
use super::{Gap, MeasureScene, SceneResult, TARGET_FPS};
use crate::bridge::scale_text;
use crate::frames::FrameTimes;

/// Steigt, wenn eine ältere Datei nicht mehr lesbar wäre.
const FORMAT: u32 = 1;

/// Inhalt der Datei.
#[derive(Serialize)]
struct Record<'a> {
    format: u32,
    #[serde(flatten)]
    head: &'a Header,
    scenes: Vec<SceneRecord<'a>>,
}

#[derive(Serialize)]
struct SceneRecord<'a> {
    key: &'a str,
    title: &'a str,
    speed: &'a str,
    /// Lauf, ab 1.
    run: usize,
    /// Warum nichts gemessen ist.
    missing: Option<String>,
    result: Option<&'a SceneResult>,
}

/// Alle Läufe als JSON. Nennt weder Rechner noch Nutzer noch Pfade.
pub fn json(head: &Header, runs: &[Vec<Row>]) -> serde_json::Result<String> {
    let scenes = runs.iter().zip(1..).flat_map(|(rows, run)| {
        rows.iter().map(move |(scene, row)| SceneRecord {
            key: scene.key,
            title: scene.title,
            speed: scale_text(scene.scale),
            run,
            missing: row.as_ref().err().copied().map(Gap::text),
            result: row.as_ref().ok(),
        })
    });
    serde_json::to_string(&Record {
        format: FORMAT,
        head,
        scenes: scenes.collect(),
    })
}

/// Bildzeit in ganzen Mikrosekunden: genau genug, und die Datei bleibt klein.
pub fn micros(ms: f32) -> u32 {
    (1_000.0 * ms).round() as u32
}

/// Kennzahlen eines Laufs in Millisekunden je Bild: Mittel, Median und das Mittel der
/// langsamsten 1 %.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Times([f32; 3]);

impl Times {
    fn of(frames_us: &[u32]) -> Option<Self> {
        let mut times = FrameTimes::default();
        let ms = frames_us.iter().map(|&us| us as f32 / 1_000.0);
        ms.for_each(|ms| times.push(ms));
        let stats = times.stats()?;
        let mut sorted = frames_us.to_vec();
        let middle = sorted.len() / 2;
        let (_, median, _) = sorted.select_nth_unstable(middle);
        Some(Self([
            1_000.0 / stats.mean_fps,
            *median as f32 / 1_000.0,
            1_000.0 / stats.low1_fps,
        ]))
    }
}

/// Median über Läufe und wie weit sie auseinanderliegen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spread {
    middle: f32,
    low: f32,
    high: f32,
}

impl Spread {
    fn of(runs: &[Times], k: usize) -> Option<Self> {
        let mut all: Vec<f32> = runs.iter().map(|t| t.0[k]).collect();
        all.sort_unstable_by(f32::total_cmp);
        let n = all.len();
        Some(Self {
            // Bei gerader Zahl die Mitte zwischen den beiden mittleren.
            middle: f32::midpoint(*all.get(n / 2)?, *all.get(n.checked_sub(1)? / 2)?),
            low: all[0],
            high: all[n - 1],
        })
    }

    fn width(self) -> f32 {
        self.high - self.low
    }
}

/// Was von einer Messung für den Vergleich zählt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    date: String,
    commit: String,
    /// Bedingungen, unter denen gemessen wurde, als Name und Wert.
    conditions: BTreeMap<&'static str, String>,
    /// Gültige Läufe je Szene.
    scenes: BTreeMap<String, Vec<Times>>,
}

/// Eine Datei, nur so weit, wie der Vergleich sie braucht.
#[derive(Deserialize)]
struct Stored {
    format: u32,
    date: String,
    commit: String,
    dirty: bool,
    release: bool,
    seconds: u32,
    msaa: u32,
    shadows: bool,
    capsules: bool,
    layered: bool,
    gpu_times: bool,
    scenes: Vec<StoredScene>,
}

#[derive(Deserialize)]
struct StoredScene {
    key: String,
    result: Option<StoredResult>,
}

#[derive(Deserialize)]
struct StoredResult {
    frames_us: Vec<u32>,
    width: u32,
    height: u32,
    gpu: String,
    driver: String,
    present: Option<String>,
    invalid: Option<serde::de::IgnoredAny>,
}

impl Series {
    /// Liest eine Datei von [`json`]. Der Fehler sagt, was daran nicht stimmt.
    pub fn read(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let no_record = |e: serde_json::Error| format!("keine Messung von `--messen`: {e}");
        let Format { format } = serde_json::from_str(text).map_err(no_record)?;
        if format != FORMAT {
            return Err(format!(
                "Format {format}, dieses Programm kennt nur {FORMAT}"
            ));
        }
        let stored: Stored = serde_json::from_str(text).map_err(no_record)?;
        Ok(Self::of(&stored))
    }

    fn of(s: &Stored) -> Self {
        debug_assert_eq!(s.format, FORMAT);
        let yes = |b: bool| if b { "ja" } else { "nein" }.to_owned();
        let mut conditions: BTreeMap<&'static str, String> = [
            ("Release", yes(s.release)),
            ("Sekunden je Szene", s.seconds.to_string()),
            ("MSAA", s.msaa.to_string()),
            ("Schatten", yes(s.shadows)),
            ("Kapseln", yes(s.capsules)),
            ("Schichtmaterial", yes(s.layered)),
            ("GPU-Zeiten", yes(s.gpu_times)),
        ]
        .into();
        let mut scenes: BTreeMap<String, Vec<Times>> = BTreeMap::new();
        for scene in &s.scenes {
            let Some(r) = &scene.result else { continue };
            conditions.extend([
                ("Auflösung", format!("{}×{}", r.width, r.height)),
                ("Grafikkarte", r.gpu.clone()),
                ("Treiber", r.driver.clone()),
                ("Bildausgabe", present::text(r.present.as_deref())),
            ]);
            if r.invalid.is_none()
                && let Some(times) = Times::of(&r.frames_us)
            {
                scenes.entry(scene.key.clone()).or_default().push(times);
            }
        }
        let changed = if s.dirty { " (geändert)" } else { "" };
        Self {
            date: s.date.clone(),
            commit: format!("{}{changed}", s.commit),
            conditions,
            scenes,
        }
    }

    fn spread(&self, scene: &MeasureScene, k: usize) -> Option<Spread> {
        Spread::of(self.scenes.get(scene.key)?, k)
    }

    fn runs(&self, scene: &MeasureScene) -> usize {
        self.scenes.get(scene.key).map_or(0, Vec::len)
    }
}

fn two(x: f32) -> String {
    format!("{x:.2}").replace('.', ",")
}

/// Median und Spannweite aller Läufe je Szene. Leer bei einem Lauf.
pub fn runs_table(scenes: &[&MeasureScene], runs: usize, now: &Series) -> String {
    if runs < 2 {
        return String::new();
    }
    let mut out = String::new();
    for scene in scenes {
        let cell = |k| match now.spread(scene, k) {
            Some(s) => format!("{} ({} bis {})", two(s.middle), two(s.low), two(s.high)),
            None => "–".into(),
        };
        let low1 = now.spread(scene, 2);
        let fps = |ms: f32| format!("{:.1}", (10_000.0 / ms).floor() / 10.0).replace('.', ",");
        let low1 = low1.map_or("–".into(), |s| {
            format!("{} ({} bis {})", fps(s.middle), fps(s.high), fps(s.low))
        });
        out.push_str(&format!(
            "| {} | {} | {} von {runs} | {} | {} | {} | {low1} |\n",
            scene.title,
            scale_text(scene.scale),
            now.runs(scene),
            cell(0),
            cell(1),
            cell(2),
        ));
    }
    format!(
        "\n## Alle {runs} Läufe\n\n\
         | Szene | Tempo | gültig | Mittel | Median | 1-%-Tief | 1-%-Tief in FPS |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: |\n{out}\n\
         Millisekunden je Bild, kleiner ist besser. Je Zelle der mittlere Lauf, in Klammern der \
         beste bis schlechteste. 1-%-Tief: Mittel der langsamsten 1 % aller Bilder. Fürs Gate muss \
         jeder Lauf mindestens {TARGET_FPS:.0} FPS schaffen.\n"
    )
}

/// Unterschied zu `before` je Szene.
pub fn compare(scenes: &[&MeasureScene], before: &Series, now: &Series) -> String {
    let mut out = String::new();
    let mut single = false;
    for scene in scenes {
        let start = format!("| {} | {} |", scene.title, scale_text(scene.scale));
        let (old, new) = (before.runs(scene), now.runs(scene));
        if old == 0 || new == 0 {
            let which = match (old, new) {
                (0, 0) => "in keiner der beiden",
                (0, _) => "nicht in der älteren",
                _ => "nicht in der neuen",
            };
            out.push_str(&format!(
                "{start} – | – | – | – | {which} gültig gemessen |\n"
            ));
            continue;
        }
        single |= old.min(new) == 1;
        let pair = |k| Some((before.spread(scene, k)?, now.spread(scene, k)?));
        let cell = |k| {
            pair(k).map_or("–".into(), |(a, b)| {
                let off = b.middle - a.middle;
                let sign = if off < 0.0 { "−" } else { "+" };
                let off = two(off.abs());
                format!("{sign}{off} ({} → {})", two(a.middle), two(b.middle))
            })
        };
        // Nur wer mehrmals misst, kennt die Streuung.
        let noise = |k| {
            let (a, b) = pair(k)?;
            (old.max(new) > 1).then(|| a.width().max(b.width()))
        };
        let clear = match (pair(0), noise(0)) {
            (Some((a, b)), Some(noise)) => match (b.middle - a.middle).abs() > noise {
                true => "Mittel: größer als die Streuung",
                false => "Mittel: in der Streuung",
            },
            _ => "Streuung unbekannt",
        };
        let noise = noise(0).map_or("–".into(), two);
        out.push_str(&format!(
            "{start} {} | {} | {} | {noise} | {clear} |\n",
            cell(0),
            cell(1),
            cell(2),
        ));
    }
    let names = before.conditions.keys().chain(now.conditions.keys());
    let names: std::collections::BTreeSet<_> = names.copied().collect();
    let other: Vec<String> = names
        .iter()
        .filter(|&name| before.conditions.get(name) != now.conditions.get(name))
        .map(|name| {
            let of = |s: &Series| s.conditions.get(name).cloned().unwrap_or("–".into());
            format!("{name} {} statt {}", of(now), of(before))
        })
        .collect();
    let warning = match other.is_empty() {
        true => String::new(),
        false => format!(
            "**Die Bedingungen sind verschieden, die Unterschiede sagen deshalb wenig:** {}.\n\n",
            other.join("; ")
        ),
    };
    let hint = match single {
        true => " Mindestens eine Seite hat nur einen Lauf; verlässlicher ist `--laeufe 3`.",
        false => "",
    };
    format!(
        "\n## Vergleich mit Commit {} vom {}\n\n{warning}\
         | Szene | Tempo | Mittel | Median | 1-%-Tief | Streuung | Hinweis |\n\
         | --- | --- | ---: | ---: | ---: | ---: | --- |\n{out}\n\
         Millisekunden je Bild, + heißt langsamer als damals. Bei mehreren Läufen zählt der \
         mittlere. Streuung: der größere Abstand zwischen bestem und schlechtestem Mittel einer \
         Seite.{hint}\n",
        before.commit, before.date
    )
}

#[cfg(test)]
mod tests {
    use super::super::SCENES;
    use super::super::table::tests::{head, result};
    use super::*;

    /// Ein Lauf der beiden ersten Szenen, alle Bilder gleich lang, `slow` einmal unter
    /// hundert.
    fn run(ms: f32, slow: f32) -> Vec<Row<'static>> {
        let frames = (0..1_000).map(|i| micros(if i % 100 == 7 { slow } else { ms }));
        let frames: Vec<u32> = frames.collect();
        let one = || SceneResult {
            frames_us: frames.clone(),
            present: Some("Mailbox".into()),
            ..result(60.0)
        };
        SCENES[..2].iter().map(|s| (s, Ok(one()))).collect()
    }

    fn series(head: &Header, runs: &[Vec<Row>]) -> Series {
        Series::read(&json(head, runs).unwrap()).unwrap()
    }

    fn scenes() -> Vec<&'static MeasureScene> {
        SCENES[..2].iter().collect()
    }

    /// Jede Bildzeit kommt in der Datei an, und aus ihr dieselben Kennzahlen.
    #[test]
    fn datei_und_zurueck() {
        let mut rows = run(8.0, 20.0);
        rows[1].1 = Err(Gap::TimedOut);
        let text = json(&head(), &[rows]).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["commit"], "982d862");
        assert_eq!(value["scenes"][0]["run"], 1);
        assert_eq!(value["scenes"][0]["result"]["frames_us"][7], 20_000);
        assert_eq!(value["scenes"][0]["result"]["present"], "Mailbox");
        assert_eq!(
            value["scenes"][1]["missing"],
            "Programm reagierte nicht mehr"
        );
        let s = Series::read(&text).unwrap();
        let [mean, median, low1] = s.scenes["treppenhaus"][0].0;
        assert!((mean - 8.12).abs() < 1e-3 && (low1 - 20.0).abs() < 1e-3);
        assert_eq!((median, s.scenes.len()), (8.0, 1));
    }

    /// Fremde und spätere Dateien fallen auf, unbekannte Felder nicht.
    #[test]
    fn nur_eigene_dateien() {
        for (text, part) in [
            ("", "keine Messung"),
            ("{}", "keine Messung"),
            (r#"{"format": 1}"#, "keine Messung"),
            (r#"{"format": 2}"#, "Format 2"),
        ] {
            let e = Series::read(text).unwrap_err();
            assert!(e.contains(part), "{e}");
        }
        let text = json(&head(), &[run(8.0, 8.0)]).unwrap();
        let more = text.replacen('{', r#"{"spaeter": [1, 2], "#, 1);
        assert_eq!(Series::read(&more), Series::read(&text));
    }

    /// Median und Spannweite; ungültige Läufe zählen nicht mit.
    #[test]
    fn mehrere_laeufe() {
        let mut runs = vec![run(8.0, 16.0), run(9.0, 20.0), run(8.4, 17.0)];
        let one = series(&head(), &runs[..1]);
        assert_eq!(runs_table(&scenes(), 1, &one), "");
        runs[1][1].1.as_mut().unwrap().invalid = Some(super::super::Invalid::FocusLost);
        let text = runs_table(&scenes(), 3, &series(&head(), &runs));
        let line = "| Treppenhaus Haus A, First-Person | 1× | 3 von 3 | 8,49 (8,08 bis 9,11) | \
                    8,40 (8,00 bis 9,00) | 17,00 (16,00 bis 20,00) | 58,8 (50,0 bis 62,5) |\n";
        assert!(text.contains(line), "{text}");
        let line = "| Bäckerei zur Öffnung | 1× | 2 von 3 | 8,28 (8,08 bis 8,49) |";
        assert!(text.contains(line), "{text}");
    }

    /// Der Unterschied in Millisekunden, gemessen an der Streuung der Läufe.
    #[test]
    fn vergleich_zweier_commits() {
        let old = Header {
            commit: "aaaaaaa".into(),
            ..head()
        };
        let three = |a: f32| vec![run(a, a), run(a + 0.2, a + 0.2), run(a + 0.1, a + 0.1)];
        let before = series(&old, &three(8.0));
        let slower = compare(&scenes(), &before, &series(&head(), &three(9.0)));
        let line = "| Treppenhaus Haus A, First-Person | 1× | +1,00 (8,10 → 9,10) | \
                    +1,00 (8,10 → 9,10) | +1,00 (8,10 → 9,10) | 0,20 | Mittel: größer als die \
                    Streuung |\n";
        assert!(slower.contains(line), "{slower}");
        assert!(slower.contains("Vergleich mit Commit aaaaaaa"));
        assert!(!slower.contains("Bedingungen") && !slower.contains("--laeufe"));
        let same = compare(&scenes(), &before, &series(&head(), &three(7.9)));
        assert!(same.contains("| −0,10 (8,10 → 8,00) |"), "{same}");
        assert!(same.contains("Mittel: in der Streuung"));
        // Mit je einem Lauf ist die Streuung unbekannt.
        let one = |ms| series(&head(), &[run(ms, ms)]);
        let text = compare(&scenes(), &one(8.0), &one(9.0));
        assert!(text.contains("| – | Streuung unbekannt |"), "{text}");
        assert!(text.contains("verlässlicher ist `--laeufe 3`"));
    }

    /// Andere Bedingungen und fehlende Szenen stehen dabei.
    #[test]
    fn vergleich_nennt_andere_bedingungen() {
        let gray = Header {
            layered: false,
            ..head()
        };
        let mut small = run(8.0, 8.0);
        small[0].1.as_mut().unwrap().width = 1_920;
        small[1].1 = Err(Gap::NoHook);
        let before = series(&gray, &[small]);
        let text = compare(&scenes(), &before, &series(&head(), &[run(8.0, 8.0)]));
        assert!(
            text.contains("Auflösung 2880×1800 statt 1920×1800"),
            "{text}"
        );
        assert!(text.contains("Schichtmaterial ja statt nein"));
        assert!(text.contains("nicht in der älteren gültig gemessen"));
    }
}
