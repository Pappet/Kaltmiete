//! `--messen`: alle Szenen nacheinander, je Szene ein eigenes Programm.
//!
//! Die Simulation läuft nur vorwärts, und Spieler, Schnitt und Takt haben keinen
//! Rückweg zum Start. So beginnt jede Szene im selben Zustand, und eine
//! abgestürzte nimmt die anderen nicht mit. Fortschritt steht auf stderr, die
//! Tabelle auf stdout.
//!
//! Mit `--laeufe N` kommen alle Szenen N-mal an die Reihe, nicht jede N-mal hintereinander: So
//! trifft Wärme alle gleich.

use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant, SystemTime};

use bevy::log::DEFAULT_FILTER;

use super::record::{self, Series};
use super::run::ABORTED;
use super::table::{Header, Row, table};
use super::{FULL_SECONDS, Gap, MeasureScene, More, SceneResult, TARGET_FPS, field_scenes, scenes};
use crate::args::{Args, Measure};

/// So lange darf eine Szene über ihr Messfenster hinaus brauchen: Laden, Warten
/// auf den Fokus und Einlaufen. Danach gilt sie als hängend.
const PATIENCE: Duration = Duration::from_secs(300);

/// Exit-Code, wenn alles gültig gemessen ist, aber eine Gate-Szene das Ziel verfehlt.
const MISSED: u8 = 4;

/// Liest die Datei von `--gegen`. Der Fehler nennt sie, denn der Nutzer hat sie angegeben.
fn read_series(path: &Path) -> Result<Series, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string());
    let series = text.and_then(|text| Series::read(&text));
    series.map_err(|e| format!("--gegen {}: {e}", path.display()))
}

/// Misst alle Szenen und druckt die Tabelle. Exit-Code 0, wenn jede Gate-Szene
/// gültig gemessen ist, [`MISSED`], wenn dabei das Ziel verfehlt ist, sonst 1.
pub fn run_all(args: &Args, measure: &Measure) -> ExitCode {
    // Vor der Messung: Eine falsche Datei soll nicht erst nach Minuten auffallen.
    let before = match measure.against.as_deref().map(read_series).transpose() {
        Ok(before) => before,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let scenes = match measure.field {
        true => field_scenes(),
        false => scenes(measure.more),
    };
    let count = scenes.len();
    let minutes = (measure.runs * count as u32 * (measure.seconds + 12)).div_ceil(60);
    let times = match measure.runs {
        1 => String::new(),
        n => format!(", {n}-mal"),
    };
    eprintln!(
        "Messung der Bildrate: {} Szenen zu {} s{times}, etwa {minutes} Minuten.\n\
         Es ist nichts zu tun. Bitte nichts anderes starten und das Fenster im Vordergrund \
         lassen.\n\
         Der Bildschirm darf in dieser Zeit nicht ausgehen (Energieeinstellungen).\n\
         Esc bricht ab.",
        count, measure.seconds,
    );
    let scratch = std::env::temp_dir().join(format!("kaltmiete-messen-{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&scratch) {
        eprintln!("Zwischenordner nicht anlegbar: {e}");
        return ExitCode::FAILURE;
    }
    // Vor der Messung: Danach kann schon ein anderer Commit ausgecheckt sein.
    let head = header(args, measure, &root());
    // Nur für die Meldung, was fehlt: Die Szenen lesen die Figuren selbst und still.
    crate::read_figures(args);
    let runs = repeat(measure.runs, &scenes, |run, i, scene| {
        let of = match measure.runs {
            1 => String::new(),
            n => format!("Lauf {run} von {n}, "),
        };
        eprintln!("\n{of}Szene {} von {count}: {}", i + 1, scene.title);
        let out = scratch.join(format!("{}-{run}.json", scene.key));
        let row = measure_scene(args, measure, scene, &out);
        match &row {
            Ok(SceneResult {
                invalid: Some(why), ..
            }) => eprintln!("Ungültig: {}.", why.text()),
            Ok(_) => eprintln!("Fertig."),
            Err(gap) => eprintln!("Nicht gemessen: {}.", gap.text()),
        }
        row
    });
    // Nur der eigene Ordner im Temp-Verzeichnis; ein Rest stört nicht.
    let _ = fs::remove_dir_all(&scratch);
    if runs.iter().flatten().all(|(_, row)| row.is_err()) {
        eprintln!("\nKeine Szene gemessen, deshalb keine Tabelle.");
        return ExitCode::FAILURE;
    }
    let (text, json) = match report(&head, &scenes, &runs, before.as_ref()) {
        Ok(both) => both,
        Err(e) => {
            eprintln!("Bericht nicht zu schreiben: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Erst ablegen: Ist die Ausgabe schon zu, bliebe von der Messung sonst nichts.
    let saved = save(&root().join("reports"), &head, &text, &json);
    let _ = writeln!(std::io::stdout(), "\n{text}");
    match saved {
        Ok(name) => eprintln!(
            "Die Tabelle liegt auch in reports/{name}.md, alle Bildzeiten in reports/{name}.json."
        ),
        Err(e) => eprintln!("Der Bericht ließ sich nicht in reports/ ablegen: {e}"),
    }
    ExitCode::from(exit_code(&head, &runs))
}

/// 1, wenn eine Gate-Szene in irgendeinem Lauf fehlt oder ungültig ist, [`MISSED`], wenn eine
/// das Ziel verfehlt, sonst 0. Zählt die Messung ohnehin nicht fürs Gate (Probe, Graubox),
/// gibt es auch nichts zu verfehlen.
fn exit_code(head: &Header, runs: &[Vec<Row>]) -> u8 {
    let missed = |(scene, row): &Row| {
        scene.gate && row.as_ref().is_ok_and(|r| r.stats.low1_fps < TARGET_FPS)
    };
    let counts = runs.iter().all(|rows| head.void(rows).is_empty());
    if !runs.iter().all(|rows| complete(rows)) {
        1
    } else if counts && runs.iter().flatten().any(missed) {
        MISSED
    } else {
        0
    }
}

/// Alle Szenen `times`-mal. Nach einem Abbruch beginnt kein Lauf mehr.
fn repeat(
    times: u32,
    scenes: &[&'static MeasureScene],
    mut one: impl FnMut(u32, usize, &'static MeasureScene) -> Result<SceneResult, Gap>,
) -> Vec<Vec<Row<'static>>> {
    let mut runs: Vec<Vec<Row>> = Vec::new();
    for run in 1..=times {
        let aborted = |(_, row): &Row| *row == Err(Gap::Aborted);
        if runs.iter().flatten().any(aborted) {
            break;
        }
        runs.push(measure_all(scenes, |i, scene| one(run, i, scene)));
    }
    runs
}

/// Bericht und JSON. Übersicht über die Läufe und Vergleich stehen am Ende: Dort sieht sie im
/// Terminal, wer gemessen hat.
fn report(
    head: &Header,
    scenes: &[&MeasureScene],
    runs: &[Vec<Row>],
    before: Option<&Series>,
) -> Result<(String, String), String> {
    let mut text = String::new();
    for (rows, run) in runs.iter().zip(1..) {
        let one = table(head, rows);
        match runs.len() {
            1 => text.push_str(&one),
            n => {
                let title = format!("# Messung der Bildrate, Lauf {run} von {n}");
                let body = one.split_once('\n').map_or("", |(_, body)| body);
                let gap = if run == 1 { "" } else { "\n" };
                text.push_str(&format!("{gap}{title}\n{body}"));
            }
        }
    }
    let json = record::json(head, runs).map_err(|e| e.to_string())?;
    let now = Series::read(&json)?;
    text.push_str(&record::runs_table(scenes, runs.len(), &now));
    if let Some(before) = before {
        text.push_str(&record::compare(scenes, before, &now));
    }
    Ok((text, json))
}

/// Jede Gate-Szene gültig gemessen?
fn complete(rows: &[Row]) -> bool {
    let valid = |r: &Result<SceneResult, Gap>| r.as_ref().is_ok_and(|r| r.invalid.is_none());
    rows.iter().all(|(scene, row)| !scene.gate || valid(row))
}

/// Alle Szenen der Reihe nach. Nach einem Abbruch startet keine mehr, nach einem
/// Absturz schon. Jede bekommt eine Zeile.
fn measure_all(
    scenes: &[&'static MeasureScene],
    mut one: impl FnMut(usize, &'static MeasureScene) -> Result<SceneResult, Gap>,
) -> Vec<Row<'static>> {
    let mut aborted = false;
    let row = |(i, &scene): (usize, &&'static MeasureScene)| {
        let row = if aborted {
            Err(Gap::Aborted)
        } else {
            one(i, scene)
        };
        aborted |= row == Err(Gap::Aborted);
        (scene, row)
    };
    scenes.iter().enumerate().map(row).collect()
}

fn measure_scene(
    args: &Args,
    measure: &Measure,
    scene: &MeasureScene,
    out: &Path,
) -> Result<SceneResult, Gap> {
    if scene.all_lod0 && !cfg!(feature = "lod0-hook") {
        return Err(Gap::NoHook);
    }
    let failed = |e: std::io::Error| {
        eprintln!("Programm nicht gestartet: {e}");
        Gap::Failed(None)
    };
    let mut command = Command::new(std::env::current_exe().map_err(failed)?);
    command.args(child_args(args, measure, scene, out));
    if std::env::var_os("RUST_LOG").is_none() {
        // Bevy meldet sonst je Szene Dutzende Zeilen auf Englisch. Beim Vollbild
        // warnt es immer, dass erst das System den Bildschirm wählt.
        let quiet = "bevy_winit::winit_windows=error";
        command.env("RUST_LOG", format!("warn,{DEFAULT_FILTER},{quiet}"));
    }
    let limit = Duration::from_secs(measure.seconds.into()) + PATIENCE;
    let code = wait(&mut command.spawn().map_err(failed)?, limit)?;
    outcome(code, fs::read(out).ok().as_deref())
}

fn child_args(args: &Args, measure: &Measure, scene: &MeasureScene, out: &Path) -> Vec<OsString> {
    let mut list: Vec<OsString> = vec!["--messen".into(), measure.seconds.to_string().into()];
    if measure.gpu {
        list.push("gpu".into());
    }
    list.extend([
        "--messszene".into(),
        scene.key.into(),
        "--messdatei".into(),
        out.into(),
        "--msaa".into(),
        args.msaa.to_string().into(),
    ]);
    if let Some((w, h)) = measure.size {
        list.extend(["--size".into(), format!("{w}x{h}").into()]);
    }
    if !args.shadows {
        list.push("--no-shadows".into());
    }
    if args.boxes {
        list.push("--kaesten".into());
    }
    if args.plain {
        list.push("--graubox".into());
    }
    if args.capsules {
        list.push("--kapseln".into());
    }
    if let Some(dir) = &args.assets {
        list.extend(["--assets".into(), dir.into()]);
    }
    list
}

/// Exit-Code des Kindes; `None` nach einem Signal. Ein Kind, das länger als
/// `limit` braucht, wird beendet.
fn wait(child: &mut Child, limit: Duration) -> Result<Option<i32>, Gap> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) if start.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Gap::TimedOut);
            }
        }
    }
}

/// Ergebnis aus Exit-Code und Ergebnisdatei.
fn outcome(code: Option<i32>, json: Option<&[u8]>) -> Result<SceneResult, Gap> {
    match code {
        Some(0) => json
            .and_then(|json| serde_json::from_slice(json).ok())
            .ok_or(Gap::NoResult),
        Some(code) if code == i32::from(ABORTED) => Err(Gap::Aborted),
        code => Err(Gap::Failed(code)),
    }
}

/// Wurzel des Repositorys; ohne sie das aktuelle Verzeichnis.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if root.is_dir() { root } else { ".".into() }
}

/// Kopf der Tabelle; `repo` ist der Ordner, dessen Commit er nennt.
fn header(args: &Args, measure: &Measure, repo: &Path) -> Header {
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(repo).args(args).output();
        let out = out.ok().filter(|out| out.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    Header {
        date: date(since.unwrap_or_default().as_secs() / 86_400),
        commit: git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unbekannt".into()),
        dirty: git(&["status", "--porcelain", "--untracked-files=no"])
            .is_some_and(|changes| !changes.is_empty()),
        release: !cfg!(debug_assertions),
        seconds: measure.seconds,
        msaa: args.msaa,
        shadows: args.shadows,
        daylight: measure.more == More::Daylight,
        game: measure.more == More::Game,
        capsules: args.capsules,
        layered: crate::read_materials(args).is_some(),
        gpu_times: measure.gpu,
    }
}

/// Datum `days` Tage nach dem 1970-01-01.
fn date(mut days: u64) -> String {
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year}-{month:02}-{:02}", days + 1)
}

/// Legt Bericht und JSON ab und gibt ihren gemeinsamen Namen ohne Endung zurück. Eine ältere
/// Messung desselben Commits bleibt: Ein zweiter Lauf in 1080p gehört daneben.
fn save(dir: &Path, head: &Header, text: &str, json: &str) -> std::io::Result<String> {
    fs::create_dir_all(dir)?;
    let probe = if head.seconds < FULL_SECONDS {
        "-probe"
    } else {
        ""
    };
    let look = if head.layered { "" } else { "-graubox" };
    let gpu = if head.gpu_times { "-gpu" } else { "" };
    let mut n = 1;
    loop {
        let again = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let name = format!("m3-{}{look}{gpu}{probe}{again}", head.commit);
        let data = dir.join(format!("{name}.json"));
        // Beide unter demselben Namen, auch wenn nur eine der beiden schon da ist.
        if data.exists() {
            n += 1;
            continue;
        }
        match fs::File::create_new(dir.join(format!("{name}.md"))) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                fs::write(data, json)?;
                return Ok(name);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::table::tests::{head, result};
    use super::super::{FIELD_SCENES, GAME_SCENES};
    use super::*;
    use crate::args;
    use crate::daylight::LightMode;

    #[test]
    fn outcomes_of_a_child() {
        let json = serde_json::to_vec(&result(60.0)).unwrap();
        assert_eq!(outcome(Some(0), Some(&json)), Ok(result(60.0)));
        // Bei jedem anderen Ende zählt auch eine geschriebene Datei nicht.
        for (code, json, gap) in [
            (Some(0), None, Gap::NoResult),
            (Some(0), Some(&json[..9]), Gap::NoResult),
            (Some(10), Some(&json[..]), Gap::Aborted),
            (Some(101), Some(&json[..]), Gap::Failed(Some(101))),
            (None, Some(&json[..]), Gap::Failed(None)),
        ] {
            assert_eq!(outcome(code, json), Err(gap));
        }
    }

    /// Ein Absturz hält die anderen Szenen nicht auf, ein Abbruch schon. In der
    /// Tabelle stehen immer alle.
    #[test]
    fn crash_goes_on_and_abort_stops() {
        for (gap, want) in [(Gap::Failed(None), 5), (Gap::Aborted, 2)] {
            let mut started = 0;
            let rows = measure_all(&scenes(More::Nothing), |i, _| {
                started += 1;
                if i == 1 { Err(gap) } else { Ok(result(60.0)) }
            });
            assert_eq!((started, rows.len()), (want, 5));
            assert!(!complete(&rows));
            assert!(table(&head(), &rows).contains(&gap.text()));
        }
        // Verfehlt, aber gültig; die Szene zur Information darf fehlen.
        let rows = measure_all(&scenes(More::Nothing), |i, _| {
            if i == 4 {
                Err(Gap::NoHook)
            } else {
                Ok(result(20.0))
            }
        });
        assert!(complete(&rows));
    }

    /// Nach jedem Lauf beginnt die Liste von vorn; ein Abbruch beendet auch die folgenden.
    #[test]
    fn laeufe_hintereinander() {
        let list = scenes(More::Nothing);
        let mut order = Vec::new();
        let runs = repeat(3, &list, |run, i, _| {
            order.push((run, i));
            Ok(result(60.0))
        });
        let want: Vec<_> = (1..=3).flat_map(|r| (0..5).map(move |i| (r, i))).collect();
        assert_eq!((runs.len(), order), (3, want));
        let runs = repeat(3, &list, |run, i, _| match (run, i) {
            (2, 1) => Err(Gap::Aborted),
            _ => Ok(result(60.0)),
        });
        assert_eq!(runs.len(), 2);
        assert_eq!(exit_code(&head(), &runs), 1);
    }

    #[test]
    fn exit_codes() {
        let run = |info: f32, gate: f32| {
            measure_all(&scenes(More::Nothing), |_, s| {
                let mut r = result(60.0);
                r.stats.low1_fps = if s.gate { gate } else { info };
                Ok(r)
            })
        };
        assert_eq!(exit_code(&head(), &[run(20.0, 55.0)]), 0);
        assert_eq!(exit_code(&head(), &[run(60.0, 54.9)]), MISSED);
        // Ein schlechter Lauf von dreien genügt.
        let runs = [run(60.0, 60.0), run(60.0, 50.0), run(60.0, 60.0)];
        assert_eq!(exit_code(&head(), &runs), MISSED);
        // Eine Probe sagt nichts über das Ziel.
        let probe = Header {
            seconds: 2,
            ..head()
        };
        assert_eq!(exit_code(&probe, &[run(60.0, 20.0)]), 0);
        let gone = measure_all(&scenes(More::Nothing), |_, _| Err(Gap::NoResult));
        assert_eq!(exit_code(&head(), &[run(60.0, 20.0), gone]), 1);
    }

    /// Ein Lauf sieht aus wie bisher; bei mehreren folgen Übersicht und Vergleich.
    #[test]
    fn bericht() {
        let list = scenes(More::Nothing);
        let of = |n| repeat(n, &list, |_, _, _| Ok(result(60.0)));
        let (one, json) = report(&head(), &list, &of(1), None).unwrap();
        assert_eq!(one, table(&head(), &of(1)[0]));
        let old = Series::read(&json).unwrap();
        let (text, _) = report(&head(), &list, &of(2), Some(&old)).unwrap();
        for part in ["Lauf 1 von 2", "Lauf 2 von 2", "## Vergleich mit Commit"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.rfind("Lauf 2 von 2") < text.find("## Vergleich"));
    }

    /// Die Meldung nennt die Datei, die der Nutzer angegeben hat.
    #[test]
    fn gegen_ohne_datei() {
        let error = read_series(Path::new("gibt-es-nicht.json")).err().unwrap();
        assert!(error.starts_with("--gegen gibt-es-nicht.json: "), "{error}");
    }

    /// Das Kind versteht genau, was die Eltern verlangen, auch das Licht der Szene.
    #[test]
    fn child_gets_the_options() {
        for extra in [
            &[][..],
            &["--size", "640x360", "--msaa", "1", "--no-shadows"],
            &["--kaesten", "--assets", "modelle"],
            &["--kapseln", "--assets", "modelle"],
            &["--figuren"],
            &["--graubox"],
            &["--laeufe", "3", "--gegen", "alt.json"],
        ] {
            let list = [&["--messen", "5", "licht", "gpu"], extra].concat();
            let given = args::parse(list.into_iter().map(str::to_owned)).unwrap();
            let measure = given.measure.clone().unwrap();
            for scene in scenes(measure.more)
                .into_iter()
                .chain(&GAME_SCENES)
                .chain(&FIELD_SCENES)
            {
                let list = child_args(&given, &measure, scene, Path::new("a.json"));
                // Ohne Wirkung, also steht es nicht im Aufruf.
                assert!(!list.iter().any(|a| a == "--figuren"));
                let list = list.into_iter().map(|a| a.into_string().unwrap());
                let child = args::parse(list).unwrap();
                let saves = scene.saves(Path::new("a.json"));
                let want = Args {
                    menu: saves.is_some(),
                    saves,
                    measure: Some(Measure {
                        scene: Some((scene, "a.json".into())),
                        more: More::Nothing,
                        // Beides ist Sache der Eltern.
                        runs: 1,
                        against: None,
                        ..measure.clone()
                    }),
                    ..scene.args(given.clone())
                };
                assert_eq!(child, want);
                assert_eq!((child.light, child.field), (Some(scene.light), scene.field));
            }
        }
    }

    /// Ohne `licht` sind es die fünf alten Szenen mit festem Licht. Mit `licht` kommen
    /// danach andere dazu, jede mit Tageslicht und zum Vergleich mit festem.
    #[test]
    fn licht_misst_zusaetzlich() {
        let keys = |s: &[&MeasureScene]| s.iter().map(|s| s.key).collect::<Vec<_>>();
        let gate = scenes(More::Nothing);
        assert_eq!(gate.len(), 5);
        assert!(gate.iter().all(|s| s.light == LightMode::Fixed));
        let all = scenes(More::Daylight);
        assert_eq!(keys(&all[..5]), keys(&gate));
        for pair in all[5..].chunks(2) {
            let [day, fixed] = pair else { panic!() };
            let lights = [day.light, fixed.light];
            assert_eq!(lights, [LightMode::Day, LightMode::Fixed]);
            assert_eq!((day.at, &day.view), (fixed.at, &fixed.view));
            assert!(!day.gate && !fixed.gate);
        }
        let mut names = keys(&all);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len());
        // Der Kopf nennt das Licht.
        for more in [More::Nothing, More::Daylight] {
            let daylight = more == More::Daylight;
            let rows = measure_all(&scenes(more), |_, _| Ok(result(60.0)));
            let text = table(&Header { daylight, ..head() }, &rows);
            assert!(text.contains("- Licht fest"), "{text}");
            assert_eq!(text.contains("nach der Uhr"), daylight, "{text}");
            assert_eq!(text.contains("Übersicht 12:00, Tageslicht"), daylight);
            assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        }
    }

    /// Jede Gate-Szene steht direkt vor ihrem Gegenstück mit Lichtfeld, und die Tabelle
    /// rechnet daraus die Mehrkosten.
    #[test]
    fn feld_misst_paare() {
        let all = field_scenes();
        assert_eq!(all.len(), 8);
        for pair in all.chunks(2) {
            let [plain, field] = pair else { panic!() };
            assert!(plain.gate && !plain.field && !field.gate && field.field);
            assert_eq!((plain.at, plain.scale), (field.at, field.scale));
            assert_eq!((plain.view, plain.light), (field.view, field.light));
        }
        let of = |ms: f32| {
            let rows = measure_all(&all, |i, scene| {
                let mut r = result(60.0);
                r.stats.mean_fps = 1_000.0 / if scene.field { ms } else { 10.0 };
                match i {
                    2 => Err(Gap::NoResult),
                    _ => Ok(r),
                }
            });
            table(&head(), &rows)
        };
        let text = of(10.3);
        assert!(text.contains("| +0,30 ms |"), "{text}");
        // Ein Paar fehlt, also steht das Ergebnis aus.
        assert!(
            text.contains("Mehrkosten höchstens 0,5 ms und 1-%-Tief mindestens 55 FPS: offen"),
            "{text}"
        );
        assert!(
            of(10.7).contains("Mehrkosten höchstens 0,5 ms und 1-%-Tief mindestens 55 FPS: nein")
        );
        assert!(!table(&head(), &[(all[0], Ok(result(60.0)))]).contains("Mehrkosten"));
    }

    /// Der Kopf nennt, was gilt, nicht was gelten soll. Ein Testbau ist kein
    /// Release-Build.
    #[test]
    fn header_tells_the_conditions() {
        let head_of = |list: &[&str], repo: &Path| {
            let args = args::parse(list.iter().map(|&s| s.to_owned())).unwrap();
            header(&args, args.measure.as_ref().unwrap(), repo)
        };
        let full = head_of(&["--messen"], &root());
        assert_eq!((full.seconds, full.msaa, full.shadows), (60, 4, true));
        assert_eq!(full.release, !cfg!(debug_assertions));
        let probe = ["--messen", "5", "--msaa", "1", "--no-shadows"];
        let probe = head_of(&probe, &root());
        assert_eq!((probe.seconds, probe.msaa, probe.shadows), (5, 1, false));
        assert!(!probe.capsules && head_of(&["--messen", "--kapseln"], &root()).capsules);

        let repo = std::env::temp_dir().join(format!("messen-git-{}", std::process::id()));
        fs::create_dir_all(&repo).unwrap();
        let git = |list: &[&str]| {
            let who = ["-c", "user.name=Test", "-c", "user.email=test@example.org"];
            let mut git = Command::new("git");
            let out = git.arg("-C").arg(&repo).args(who).args(list).output();
            let out = out.unwrap();
            assert!(out.status.success(), "{list:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        fs::write(repo.join("a"), "1").unwrap();
        git(&["add", "a"]);
        git(&["-c", "commit.gpgsign=false", "commit", "-qm", "a"]);
        let clean = head_of(&["--messen"], &repo);
        assert_eq!(clean.commit, git(&["rev-parse", "--short", "HEAD"]));
        fs::write(repo.join("a"), "22").unwrap();
        let changed = head_of(&["--messen"], &repo);
        fs::remove_dir_all(&repo).unwrap();
        assert_eq!((clean.dirty, changed.dirty), (false, true));
        assert_eq!(changed.commit, clean.commit);
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(11_016), "2000-02-29");
        assert_eq!(date(20_453), "2025-12-31");
        assert_eq!(date(20_454), "2026-01-01");
    }

    /// Ein zweiter Lauf überschreibt den ersten nicht.
    #[test]
    fn reports_are_kept() {
        let dir = std::env::temp_dir().join(format!("messen-test-{}", std::process::id()));
        let names: Vec<_> = ["a", "b"]
            .iter()
            .map(|text| save(&dir, &head(), text, "{}").unwrap())
            .collect();
        assert_eq!(names, ["m3-982d862", "m3-982d862-2"]);
        let gray = Header {
            layered: false,
            ..head()
        };
        assert_eq!(save(&dir, &gray, "c", "{}").unwrap(), "m3-982d862-graubox");
        // Auch eine einzelne JSON-Datei bleibt liegen, und die Namen bleiben gleich.
        fs::write(dir.join("m3-982d862-gpu.json"), "alt").unwrap();
        let gpu = Header {
            gpu_times: true,
            ..head()
        };
        assert_eq!(save(&dir, &gpu, "d", "neu").unwrap(), "m3-982d862-gpu-2");
        let old = fs::read_to_string(dir.join("m3-982d862-gpu.json")).unwrap();
        assert_eq!(old, "alt");
        let first = fs::read_to_string(dir.join(format!("{}.md", names[0]))).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, "a");
    }

    /// Weder Rechner noch Nutzer noch Pfade, auch nicht aus Fehlern.
    #[test]
    fn table_names_no_person() {
        let args = args::parse(["--messen".to_owned()]).unwrap();
        let head = header(&args, args.measure.as_ref().unwrap(), &root());
        let rows = measure_all(&scenes(More::Nothing), |i, _| match i {
            0 => Err(Gap::Failed(Some(101))),
            1 => Err(Gap::NoResult),
            _ => Ok(result(60.0)),
        });
        let text = table(&head, &rows);
        for name in ["USER", "USERNAME", "HOSTNAME", "HOME"] {
            if let Ok(value) = std::env::var(name) {
                assert!(value.len() < 4 || !text.contains(&value), "{name}");
            }
        }
        assert!(!text.contains(env!("CARGO_MANIFEST_DIR")), "{text}");
    }
}
