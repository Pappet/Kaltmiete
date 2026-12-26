//! Tabelle der Messung als Markdown.

use city_core::TimeScale;

use super::run::ROUNDING;
use super::{
    FULL_SECONDS, Gap, Invalid, MeasureScene, SceneResult, ShownFigures, ShownModels, TARGET_FPS,
};
use crate::bridge::scale_text;

/// Ergebnis oder Grund, warum es fehlt.
pub type Row<'a> = (&'a MeasureScene, Result<SceneResult, Gap>);

/// Was für alle Szenen gilt.
#[derive(Clone, Debug)]
pub struct Header {
    /// `JJJJ-MM-TT`.
    pub date: String,
    pub commit: String,
    /// Der Arbeitsbaum weicht vom Commit ab.
    pub dirty: bool,
    pub release: bool,
    pub seconds: u32,
    pub msaa: u32,
    pub shadows: bool,
    /// Nach den Szenen mit festem Licht kommen welche mit Tageslicht.
    pub daylight: bool,
}

impl Header {
    /// Warum die ganze Messung nicht für das Gate zählt. Hochkant sind Breite und
    /// Höhe vertauscht.
    fn void(&self, rows: &[Row]) -> Vec<&'static str> {
        let small = |(s, r): &Row| {
            let r = r.as_ref().ok().filter(|_| s.gate);
            r.is_some_and(|r| {
                let (short, long) = (r.width.min(r.height), r.width.max(r.height));
                long + ROUNDING < 1_920 || short + ROUNDING < 1_080
            })
        };
        let mut why = Vec::new();
        if self.seconds < FULL_SECONDS {
            why.push("Probe");
        }
        if !self.release {
            why.push("kein Release-Build");
        }
        if self.msaa != 4 {
            why.push("ohne MSAA 4");
        }
        if !self.shadows {
            why.push("ohne Schatten");
        }
        // Kästen sind billiger als Modelle.
        let boxes = |of: fn(&SceneResult) -> Option<ShownModels>| {
            let gate = rows.iter().filter(|(s, _)| s.gate);
            let mut shown = gate.filter_map(|(_, r)| r.as_ref().ok()).map(of);
            shown.any(|m| m.is_none_or(|m| m.loaded < m.wanted))
        };
        if boxes(|r| r.models) {
            why.push("Möbel als Kästen");
        }
        if boxes(|r| r.doors) {
            why.push("Türen als Quader");
        }
        if rows.iter().any(small) {
            why.push("kleiner als 1920×1080");
        }
        why
    }
}

impl Invalid {
    pub fn text(self) -> String {
        match self {
            Self::FocusLost => "Fokus verloren".into(),
            Self::Covered => "Fenster verdeckt".into(),
            Self::Resized => "Fenstergröße geändert".into(),
            Self::WrongSize { want: (w, h) } => format!("Fenster nicht {w}×{h} groß"),
            Self::NotFullscreen { screen: (w, h) } => {
                format!("Fenster füllt den Bildschirm ({w}×{h}) nicht")
            }
        }
    }
}

impl Gap {
    pub fn text(self) -> String {
        match self {
            Self::Aborted => "abgebrochen".into(),
            Self::Failed(Some(code)) => format!("Programm endete mit Exit-Code {code}"),
            Self::Failed(None) => "Programm abgestürzt".into(),
            Self::NoResult => "Programm lieferte kein Ergebnis".into(),
            Self::TimedOut => "Programm reagierte nicht mehr".into(),
            Self::NoHook => "übersprungen, Feature `lod0-hook` fehlt".into(),
        }
    }
}

/// Eine Nachkommastelle, abgerundet: 54,96 darf nicht als 55,0 dastehen.
fn floor1(x: f32) -> String {
    format!("{:.1}", (x * 10.0).floor() / 10.0).replace('.', ",")
}

fn ms(x: f32) -> String {
    format!("{x:.1}").replace('.', ",")
}

/// Fremder Text (Grafikkarte, Treiber) in einer Zeile ohne Tabellenzeichen.
fn plain(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").replace('|', "/")
}

/// Verschiedene Werte über alle Ergebnisse, in Reihenfolge.
fn distinct(rows: &[Row], value: impl Fn(&SceneResult) -> String) -> String {
    let mut out: Vec<String> = Vec::new();
    for r in rows.iter().filter_map(|(_, r)| r.as_ref().ok()) {
        let v = value(r);
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out.join(" / ")
}

/// Liegt das Mittel am Bildtakt des Bildschirms, bremst die Bildsperre.
fn capped(r: &SceneResult) -> bool {
    r.refresh_hz
        .is_some_and(|hz| (r.stats.mean_fps - hz).abs() <= 0.01 * hz)
}

fn verdict(scene: &MeasureScene, r: &SceneResult, void: bool) -> &'static str {
    match r {
        _ if !scene.gate => "nur Info",
        _ if void => "zählt nicht",
        r if r.invalid.is_some() => "ungültig",
        r if r.stats.low1_fps >= TARGET_FPS => "ja",
        _ => "nein",
    }
}

fn hints(r: &SceneResult) -> String {
    let mut out: Vec<String> = r.invalid.map(Invalid::text).into_iter().collect();
    if capped(r) {
        out.push("am Bildtakt begrenzt".into());
    }
    if r.unfocused {
        out.push("ohne Fokus gemessen".into());
    }
    if r.refused > 0 {
        out.push(format!("{} Bewohner nicht in LOD 0", r.refused));
    }
    out.join(", ")
}

fn line(scene: &MeasureScene, row: &Result<SceneResult, Gap>, void: bool) -> String {
    let start = format!("| {} | {} |", scene.title, scale_text(scene.scale));
    match row {
        Err(gap) => format!(
            "{start} – | – | – | – | – | – | – | nicht gemessen | {} |",
            gap.text()
        ),
        Ok(r) => format!(
            "{start} {} | {} | {} | {} ms | {} / {} ms | {} | {} | {} | {} |",
            floor1(r.stats.mean_fps),
            floor1(r.stats.low1_fps),
            floor1(r.stats.p99_fps),
            ms(r.stats.worst_ms),
            ms(r.sim_ms_mean),
            ms(r.sim_ms_max),
            ms(r.lod0_mean),
            r.dropped,
            verdict(scene, r, void),
            hints(r)
        ),
    }
}

/// Ergebnis über alle Gate-Szenen in einem Satz.
fn summary(rows: &[Row], void: &[&str]) -> String {
    if !void.is_empty() {
        return format!("zählt nicht für das Gate ({})", void.join(", "));
    }
    let gate = || rows.iter().filter(|(s, _)| s.gate);
    let valid = gate().all(|(_, r)| r.as_ref().is_ok_and(|r| r.invalid.is_none()));
    let missed = |(s, r): &Row| r.as_ref().is_ok_and(|r| verdict(s, r, false) == "nein");
    let met = if gate().any(missed) {
        "nicht erfüllt"
    } else if valid {
        "erfüllt"
    } else {
        "offen, nicht jede Gate-Szene ist gültig gemessen"
    };
    let unfocused = |(_, r): &&Row| r.as_ref().is_ok_and(|r| r.unfocused);
    match gate().filter(unfocused).count() {
        0 => met.into(),
        n => format!("{met} (Gate-Szenen ohne Fokus gemessen: {n})"),
    }
}

fn shown_text(models: Option<ShownModels>, unit: &str, without: &str) -> String {
    let Some(m) = models else {
        return without.into();
    };
    let (loaded, wanted, triangles) = (m.loaded, m.wanted, m.triangles);
    format!("Modelle ({loaded} von {wanted} {unit}, {triangles} Dreiecke)")
}

/// Kapseln sind noch der Standard: Sie machen keine Messung ungültig, auch einzelne
/// fehlende Figuren nicht.
fn figures_text(figures: Option<ShownFigures>) -> String {
    match figures {
        None => "Kapseln".into(),
        Some(f) if f.loaded == 0 => format!("Kapseln (0 von {} Modellen)", f.wanted),
        Some(f) => format!("{} von {} Modellen", f.loaded, f.wanted),
    }
}

/// Eigene Tabelle, denn die Werte sind in jeder Szene andere. Leer, wenn keine Figur
/// gelesen ist.
fn figures_table(rows: &[Row]) -> String {
    let mut out = String::new();
    for (scene, row) in rows {
        let shown = row.as_ref().ok().and_then(|r| r.figures);
        let Some(f) = shown.filter(|f| f.loaded > 0) else {
            continue;
        };
        let part = |ms: f32| format!("{ms:.2}").replace('.', ",");
        out.push_str(&format!(
            "| {} | {} | {} | {} | {:.0} | {:.0} | {} / {} ms |\n",
            scene.title,
            scale_text(scene.scale),
            ms(f.drawn),
            ms(f.animated),
            f.triangles,
            f.shadow_triangles,
            part(f.pose_ms_mean),
            part(f.pose_ms_p99),
        ));
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n| Figuren | Tempo | im Bild | animiert | Dreiecke | dazu Schatten | Posen |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: |\n{out}\n\
         Figuren, Dreiecke und Posen je Bild, im Mittel. Im Bild: was im Sichtkegel liegt, auch \
         hinter Wänden. Dreiecke: die der Entfernungsstufen, die gezeichnet wurden. Animiert: Figuren, deren Clips ausgewertet wurden; feste \
         Posen zählen nur einmal. Schatten: Dreiecke der groben Formen, je Stufe der \
         Schattenkarte höchstens so viele. Posen: Rechenzeit für Lage und Haltung samt Bevys \
         Animation, Mittel / 99 % aller Bilder. Darin fehlt, was Bevy danach mit den Knochen tut: \
         Lagen weitergeben, \
         Begrenzungen nachführen, Übergabe an die Grafikkarte. Was Figuren insgesamt kosten, \
         zeigt nur der Vergleich mit einer Messung ohne `--figuren`. Wessen Figur fehlt, der \
         ist eine Kapsel und zählt nicht mit.\n"
    )
}

/// Ganze Tabelle. Nennt weder Rechner noch Nutzer noch Pfade.
pub fn table(head: &Header, rows: &[Row]) -> String {
    let void = head.void(rows);
    let yes = |b: bool| if b { "an" } else { "aus" };
    let refresh = distinct(rows, |r| match r.refresh_hz {
        Some(hz) => format!("{} Hz", ms(hz)),
        None => "unbekannt".into(),
    });
    let x1 = TimeScale::X1.ticks_per_real_second().unwrap_or(0);
    let mut out = format!(
        "# Messung der Bildrate\n\n\
         **1-%-Tief mindestens {TARGET_FPS:.0} FPS in allen Gate-Szenen: {}.**\n\n\
         - Datum: {} (UTC), Commit {}{}, {}-Build\n\
         - Grafik: {}, {}, {}\n\
         - Auflösung: {} echte Pixel, Bildschirm {refresh}\n\
         - Licht {}\n\
         - Möbel: {}\n\
         - Türen: {}\n\
         - Figuren: {}\n\
         - MSAA {}, Schatten {}, VSync aus (angefordert), {} s je Szene, 1× mit {x1} Ticks je Sekunde\n\n",
        summary(rows, &void),
        head.date,
        head.commit,
        if head.dirty { " (geändert)" } else { "" },
        if head.release { "Release" } else { "Debug" },
        distinct(rows, |r| plain(&r.gpu)),
        distinct(rows, |r| plain(&r.driver)),
        distinct(rows, |r| plain(&r.backend)),
        distinct(rows, |r| format!("{}×{}", r.width, r.height)),
        if head.daylight {
            "fest, in den Szenen „Tageslicht“ nach der Uhr"
        } else {
            "fest"
        },
        distinct(rows, |r| shown_text(r.models, "Typen", "Kästen")),
        distinct(rows, |r| shown_text(r.doors, "Arten", "Quader")),
        distinct(rows, |r| figures_text(r.figures)),
        if head.msaa == 1 {
            "aus".into()
        } else {
            head.msaa.to_string()
        },
        yes(head.shadows),
        head.seconds,
    );
    out.push_str(
        "| Szene | Tempo | Mittel | 1-%-Tief | P99 | längstes Bild | Takt je Bild | LOD 0 | \
         verworfen | ≥ 55 | Hinweis |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |\n",
    );
    for (scene, row) in rows {
        out.push_str(&line(scene, row, !void.is_empty()));
        out.push('\n');
    }
    out.push_str(
        "\nMittel, 1-%-Tief und P99 in Bildern je Sekunde. 1-%-Tief: Mittel der langsamsten \
         1 % aller Bilder. P99: schaffen 99 % aller Bilder. Takt je Bild: Rechenzeit der \
         Simulation, Mittel / höchster Wert. LOD 0: Bewohner auf echten Wegen, im Mittel. \
         Verworfen: nach Hängern ausgelassene Ticks.\n",
    );
    out.push_str(&figures_table(rows));
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::SCENES;
    use super::*;
    use crate::frames::FrameStats;

    pub fn result(low1_fps: f32) -> SceneResult {
        SceneResult {
            stats: FrameStats {
                frames: 6_000,
                mean_fps: 100.0,
                low1_fps,
                p99_fps: 80.0,
                worst_ms: 21.04,
            },
            sim_ms_mean: 0.4,
            sim_ms_max: 3.0,
            lod0_mean: 6.5,
            dropped: 0,
            refused: 0,
            width: 2_880,
            height: 1_800,
            gpu: "AMD Radeon 890M".into(),
            driver: "radv Mesa 25.3.6".into(),
            backend: "vulkan".into(),
            refresh_hz: Some(120.0),
            unfocused: false,
            invalid: None,
            models: Some(ShownModels {
                loaded: 18,
                wanted: 18,
                triangles: 193_090,
            }),
            doors: Some(ShownModels {
                loaded: 3,
                wanted: 3,
                triangles: 20_000,
            }),
            figures: None,
        }
    }

    pub fn head() -> Header {
        Header {
            date: "2026-12-23".into(),
            commit: "982d862".into(),
            dirty: false,
            release: true,
            seconds: 60,
            msaa: 4,
            shadows: true,
            daylight: false,
        }
    }

    fn rows(low1: [f32; 5]) -> Vec<Row<'static>> {
        SCENES.iter().zip(low1.map(|x| Ok(result(x)))).collect()
    }

    /// Zeile der Szene `i`.
    fn row(text: &str, i: usize) -> &str {
        let lines: Vec<_> = text.lines().filter(|l| l.starts_with("| ")).collect();
        assert_eq!(lines.len(), 2 + SCENES.len(), "{text}");
        lines[2 + i]
    }

    #[test]
    fn table_lists_all_scenes() {
        let text = table(&head(), &rows([60.0; 5]));
        assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        assert!(text.contains("2880×1800 echte Pixel, Bildschirm 120,0 Hz"));
        assert!(text.contains("MSAA 4, Schatten an, VSync aus (angefordert), 60 s je Szene"));
        assert_eq!(
            row(&text, 1),
            "| Bäckerei zur Öffnung | 1× | 100,0 | 60,0 | 80,0 | 21,0 ms | 0,4 / 3,0 ms | 6,5 | \
             0 | ja |  |"
        );
        assert!(row(&text, 4).contains("| nur Info |"));
    }

    #[test]
    fn table_marks_misses_and_gaps() {
        // Knapp daneben ist „nein“ und steht auch nicht als 55,0 da. Die Szene
        // zur Information zählt nicht mit.
        let mut all = rows([54.96, 55.0, 90.0, 90.0, 20.0]);
        let text = table(&head(), &all);
        assert!(text.contains("nicht erfüllt.**"), "{text}");
        assert!(row(&text, 0).contains("| 54,9 |") && row(&text, 0).contains("| nein |"));
        assert!(row(&text, 1).contains("| ja |"));

        // Eine fehlende oder ungültige Szene steht da und lässt das Gate offen.
        for gap in [Gap::Failed(None), Gap::NoResult, Gap::Aborted] {
            all[0].1 = Err(gap);
            let text = table(&head(), &all);
            assert!(row(&text, 0).contains("| nicht gemessen |"), "{text}");
            assert!(row(&text, 0).contains(&gap.text()));
            assert!(text.contains("offen, "), "{text}");
        }
        all[0].1 = Ok(SceneResult {
            invalid: Some(Invalid::FocusLost),
            ..result(90.0)
        });
        let text = table(&head(), &all);
        assert!(row(&text, 0).contains("| ungültig | Fokus verloren |"));
        assert!(text.contains("offen, "), "{text}");
        // Eine verfehlte Szene entscheidet, auch wenn eine andere fehlt.
        all[2].1 = Ok(result(30.0));
        assert!(table(&head(), &all).contains("nicht erfüllt.**"));
    }

    #[test]
    fn other_conditions_do_not_count() {
        for (head, small, why) in [
            (
                Header {
                    seconds: 5,
                    ..head()
                },
                false,
                "(Probe)",
            ),
            (Header { msaa: 1, ..head() }, false, "(ohne MSAA 4)"),
            (
                Header {
                    shadows: false,
                    ..head()
                },
                false,
                "(ohne Schatten)",
            ),
            (
                Header {
                    release: false,
                    ..head()
                },
                false,
                "(kein Release-Build)",
            ),
            (head(), true, "(kleiner als 1920×1080)"),
        ] {
            let mut all = rows([90.0; 5]);
            if small {
                all[3].1.as_mut().unwrap().height = 720;
            }
            let text = table(&head, &all);
            let summary = format!("zählt nicht für das Gate {why}.**");
            assert!(text.contains(&summary), "{text}");
            assert!((0..4).all(|i| row(&text, i).contains("| zählt nicht |")));
        }
    }

    /// Kästen sind billiger: Auch ein einziges fehlendes Modell zählt nicht. Die Tabelle
    /// sagt immer, was gemessen ist.
    #[test]
    fn kaesten_zaehlen_nicht() {
        let text = table(&head(), &rows([90.0; 5]));
        assert!(
            text.contains("- Möbel: Modelle (18 von 18 Typen, 193090 Dreiecke)\n"),
            "{text}"
        );
        assert!(text.contains("- Türen: Modelle (3 von 3 Arten, 20000 Dreiecke)\n"));
        for (models, what) in [
            (None, "- Möbel: Kästen\n"),
            (
                Some(ShownModels {
                    loaded: 17,
                    wanted: 18,
                    triangles: 9,
                }),
                "- Möbel: Modelle (17 von 18 Typen, 9 Dreiecke)\n",
            ),
        ] {
            let mut all = rows([90.0; 5]);
            for (_, row) in &mut all {
                row.as_mut().unwrap().models = models;
            }
            let text = table(&head(), &all);
            assert!(text.contains(what), "{text}");
            let summary = "zählt nicht für das Gate (Möbel als Kästen).**";
            assert!(text.contains(summary), "{text}");
        }
        for (doors, what) in [
            (None, "- Türen: Quader\n"),
            (
                Some(ShownModels {
                    loaded: 2,
                    wanted: 3,
                    triangles: 9,
                }),
                "- Türen: Modelle (2 von 3 Arten, 9 Dreiecke)\n",
            ),
        ] {
            let mut all = rows([90.0; 5]);
            for (_, row) in &mut all {
                row.as_mut().unwrap().doors = doors;
            }
            let text = table(&head(), &all);
            assert!(text.contains(what), "{text}");
            let summary = "zählt nicht für das Gate (Türen als Quader).**";
            assert!(text.contains(summary), "{text}");
        }
    }

    /// Kapseln sind der Standard und zählen, ebenso Figuren, auch wenn welche fehlen. Der
    /// Kopf sagt, was im Bild war, die Werte stehen je Szene in einer eigenen Tabelle.
    #[test]
    fn figuren_und_kapseln_zaehlen() {
        let text = table(&head(), &rows([90.0; 5]));
        assert!(text.contains("- Figuren: Kapseln\n"), "{text}");
        assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        assert!(!text.contains("| Figuren |"), "{text}");

        for (loaded, what) in [
            (11, "- Figuren: 11 von 11 Modellen\n"),
            (10, "- Figuren: 10 von 11 Modellen\n"),
            (0, "- Figuren: Kapseln (0 von 11 Modellen)\n"),
        ] {
            let mut all = rows([90.0; 5]);
            for (i, (_, row)) in all.iter_mut().enumerate() {
                row.as_mut().unwrap().figures = Some(ShownFigures {
                    loaded,
                    wanted: 11,
                    drawn: 6.04 + i as f32,
                    animated: 4.0,
                    triangles: 21_000.4,
                    shadow_triangles: 3_600.0,
                    pose_ms_mean: 0.123,
                    pose_ms_p99: 0.456,
                });
            }
            let text = table(&head(), &all);
            assert!(text.contains(what), "{text}");
            assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
            // Eine Szene ohne Ergebnis hat auch hier keine Werte.
            all[1].1 = Err(Gap::NoResult);
            let text = table(&head(), &all);
            let lines: Vec<_> = text.lines().filter(|l| l.ends_with(" ms |")).collect();
            if loaded == 0 {
                assert!(lines.is_empty() && !text.contains("| Figuren |"), "{text}");
                continue;
            }
            let want = [
                "| Treppenhaus Haus A, First-Person | 1× | 6,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
                "| Übersicht | 5× | 8,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
                "| Übersicht | Max | 9,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
                "| Übersicht, alle Bewohner in LOD 0 | 1× | 10,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
            ];
            assert_eq!(lines, want, "{text}");
            // Die Posenzeit darf nicht als alles gelten, was Figuren kosten.
            assert!(text.contains("Vergleich mit einer Messung ohne `--figuren`"));
        }
    }

    /// 1080p zählt auch gerundet und hochkant. Die Szene zur Information darf
    /// kleiner sein.
    #[test]
    fn small_enough_counts() {
        for size in [(1_919, 1_079), (1_080, 1_920)] {
            let mut all = rows([90.0; 5]);
            for (i, (_, row)) in all.iter_mut().enumerate() {
                let r = row.as_mut().unwrap();
                (r.width, r.height) = if i == 4 { (640, 360) } else { size };
            }
            let text = table(&head(), &all);
            assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        }
    }

    #[test]
    fn hints_and_foreign_text() {
        let mut all = rows([90.0; 5]);
        all[0].1 = Ok(SceneResult {
            refresh_hz: Some(100.4),
            unfocused: true,
            ..result(90.0)
        });
        all[4].1 = Ok(SceneResult {
            refused: 2,
            gpu: "Karte | mit\nUmbruch".into(),
            ..result(90.0)
        });
        let text = table(&head(), &all);
        assert!(row(&text, 0).ends_with("| ja | am Bildtakt begrenzt, ohne Fokus gemessen |"));
        assert!(text.contains("Gate-Szenen: erfüllt (Gate-Szenen ohne Fokus gemessen: 1).**"));
        assert!(row(&text, 4).ends_with("| nur Info | 2 Bewohner nicht in LOD 0 |"));
        assert!(text.contains("- Grafik: AMD Radeon 890M / Karte / mit Umbruch, radv"));
    }
}
