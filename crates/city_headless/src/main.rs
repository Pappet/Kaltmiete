//! Szenario-Runner.
//!
//! ```text
//! cargo run -p city_headless -- --days 7 --seed 42
//! cargo run -p city_headless -- --check-determinism --days 3
//! cargo run -p city_headless -- --district mini --agents 150   # plus Last-Agenten
//! cargo run -p city_headless -- --scenario scenarios/mini_7_tage.ron --report json
//! cargo run --release -p city_headless -- --scenario scenarios/last_300.ron --perf ticks
//! cargo run --release -p city_headless -- --check-determinism --days 3 --nav grid
//! cargo run --release -p city_headless -- --replay fahrt.jsonl
//! cargo run -p city_headless -- --validate [--content DIR]
//! ```
//!
//! Die Welt entsteht aus dem Viertel `--district` (Standard `mini`):
//! Möbel, Haushalte und Bewohner aus der Belegung (1.10). `--agents N` fügt
//! N anonyme Agenten ohne Ort hinzu (Last). Ohne `--report` gibt der Runner
//! pro Spieltag eine JSON-Zeile mit Zustands-Hash und Anzahl der
//! Schedule-Läufe aus; `--report json|csv` gibt den Kennzahlen-Report aus.
//!
//! `--scenario <datei>` legt Viertel, Seed, Tage und Erwartungen fest (Issue
//! #14). Exit-Code 1, wenn eine Erwartung verletzt ist; der erste Verstoß
//! steht auf stderr. Exit-Code 2 bei Bedien- oder Content-Fehlern.
//!
//! `--balance NAME` rechnet mit dem Balance-Profil `content/balance_NAME.ron` (Notiz 0099), ohne
//! gilt das des Szenarios, sonst `balance.ron`. Spielstand und Protokoll merken es sich.
//!
//! `--copies N` simuliert N unabhängige Exemplare des Viertels (Lasttest).
//! `--perf days|ticks` misst statt des Reports die Laufzeit (Issue #17):
//! pro Spieltag eine JSON-Zeile mit Echtzeit, mit `ticks` zusätzlich
//! Tick-Dauern gegen das Budget `--tick-budget-ms` (Standard 8). Neben `--perf` gibt es
//! weder `--report` noch `--check-determinism`, neben `--validate` nur `--content`:
//! sonst Exit-Code 2.
//!
//! `--nav grid` setzt die Raster-Navigation für Körper in LOD 0 (Issue #119).
//! In LOD 0 kommt nur, wer einem Fokus aus den Intents des Szenarios nahe ist
//! (Issue #120); ohne solche Intents bleiben alle Hashes gleich, CI prüft das.
//! Nur für ein einzelnes Viertel, mit Kopien Exit-Code 2.
//!
//! Ein Szenario mit `start` lässt den Spieler erst dann einziehen (Notiz 0060). Bis
//! dahin rechnet das Viertel ohne ihn, stderr nennt je Spieltag den Stand. Vorlagen
//! stehen in `scenarios/start/`; `--perf days` misst den Vorlauf.
//!
//! `--replay <datei>` rechnet ein Intent-Protokoll nach und vergleicht seine
//! Zustands-Hashes (Issue #120). Szenario, Seed und Navigation stehen im
//! Protokoll, daneben sind nur `--content` und `--package` erlaubt. Beginnt es an einem
//! Spielstand, liegt der daneben: `x.kalt` zu `x.jsonl` (Notiz 0071). Exit-Code 1 bei
//! der ersten Abweichung, mit dem Tick, in dem sie entsteht; 2 bei falschem Aufruf,
//! unlesbarem Protokoll, anderem Content, anderem Spielstand oder einem Protokoll ohne
//! Hash. Ein nach einem Absturz abgeschnittenes läuft bis zur letzten ganzen Zeile.
//!
//! `--package <ordner>` rechnet nicht, sondern legt das Protokoll mit seinem Spielstand
//! und der Version in einen neuen Ordner: das Fehlerpaket.
//!
//! ```text
//! cargo run --release -p city_headless -- --replay auto/autosave_1.jsonl
//! cargo run --release -p city_headless -- --replay auto/autosave_1.jsonl --package fehler
//! ```
//!
//! `--save <datei>` schreibt am Laufende einen Spielstand, `--autosave <ordner>`
//! einen je Spieltag, die letzten drei bleiben (Notiz 0051). Neben jedem Autosave liegt
//! ein Protokoll der Hashes ab dort. `--load <datei>` setzt
//! einen fort und gibt die Tageszeilen aus. Szenario, Seed und Navigation stehen im
//! Stand; `--days` nennt den letzten Spieltag, gezählt ab dem ersten des Spiels
//! (Standard: der des Szenarios). Report und Erwartungen gibt es dabei nicht.
//! Korrekturen am Stand nach geändertem Content stehen auf stderr. Exit-Code 1,
//! wenn der Zustands-Hash bei gleichem Content nicht der gespeicherte ist.
//!
//! ```text
//! cargo run --release -p city_headless -- --days 2 --save stand.kalt
//! cargo run --release -p city_headless -- --load stand.kalt --days 5
//! ```
//!
//! `--validate` prüft den Content (`--content`, Standard `content`) mit dem
//! Gebäude- und Content-Validator (Issue #59, Notiz 0020) und der Geometrie
//! der Graubox (Möbel, Türen, Treppen; Issue #116) und simuliert nicht. Alle
//! Befunde stehen auf stdout; Exit-Code 1 bei mindestens einem Fehler,
//! Warnungen allein ergeben 0.
//!
//! Profiling (Issue #42, `docs/perf/m1.md`, „Profil“): Mit Feature `profile`
//! steht am Ende eine Tabelle der Spans auf stderr, mit Feature `tracy`
//! verbindet sich der Runner mit dem Tracy-Profiler.
//!
//! ```text
//! cargo run --release -p city_headless --features profile -- --scenario scenarios/last_300.ron --days 2 --perf days
//! cargo run --release -p city_headless --features tracy -- --scenario scenarios/last_300.ron --days 2 --perf days
//! ```

use city_content::{Registry, ScenarioDef, ScenarioIntent, content_checksum, resolve_intents};
use city_core::SimTime;
use city_headless::package::{PROTOCOL, package};
use city_headless::perf::{TickMode, measure};
use city_headless::replay::{Divergence, ReplayReport, replay_file};
use city_headless::satisfaction::run_summary;
use city_headless::save::{Targets, continue_run, load, run_saving, setup};
use city_headless::{NavMode, Report, RunConfig, run};
use city_save::game::SavedGame;
use serde::Serialize;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReportFormat {
    Json,
    Csv,
}

struct Args {
    days: Option<u64>,
    agents: u32,
    district: Option<String>,
    seed: Option<u64>,
    content: String,
    scenario: Option<String>,
    balance: Option<String>,
    report: Option<ReportFormat>,
    copies: Option<u32>,
    perf: Option<TickMode>,
    tick_budget: Duration,
    check_determinism: bool,
    validate: bool,
    nav: NavMode,
    replay: Option<String>,
    package: Option<String>,
    targets: Targets,
    load: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        days: None,
        agents: 0,
        district: None,
        seed: None,
        content: "content".into(),
        scenario: None,
        balance: None,
        report: None,
        copies: None,
        perf: None,
        tick_budget: Duration::from_millis(8),
        check_determinism: false,
        validate: false,
        nav: NavMode::Off,
        replay: None,
        package: None,
        targets: Targets::default(),
        load: None,
    };
    // Alle Optionen außer denen zu `--replay`: Neben ihm haben sie nichts zu suchen.
    let mut others = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        if !["--replay", "--package", "--content", "-h", "--help"].contains(&flag.as_str()) {
            others.push(flag.clone());
        }
        let mut value = |name: &str| it.next().ok_or(format!("{name} erwartet einen Wert"));
        match flag.as_str() {
            "--days" => {
                args.days = Some(
                    value("--days")?
                        .parse()
                        .map_err(|e| format!("--days: {e}"))?,
                )
            }
            "--agents" => {
                args.agents = value("--agents")?
                    .parse()
                    .map_err(|e| format!("--agents: {e}"))?
            }
            "--seed" => {
                args.seed = Some(
                    value("--seed")?
                        .parse()
                        .map_err(|e| format!("--seed: {e}"))?,
                )
            }
            "--content" => args.content = value("--content")?,
            "--district" => args.district = Some(value("--district")?),
            "--scenario" => args.scenario = Some(value("--scenario")?),
            "--balance" => args.balance = Some(value("--balance")?),
            "--report" => {
                args.report = Some(match value("--report")?.as_str() {
                    "json" => ReportFormat::Json,
                    "csv" => ReportFormat::Csv,
                    other => return Err(format!("--report: unbekanntes Format `{other}`")),
                })
            }
            "--copies" => {
                args.copies = Some(
                    value("--copies")?
                        .parse()
                        .map_err(|e| format!("--copies: {e}"))?,
                )
            }
            "--perf" => {
                args.perf = Some(match value("--perf")?.as_str() {
                    "days" => TickMode::Days,
                    "ticks" => TickMode::Ticks,
                    other => return Err(format!("--perf: unbekannter Modus `{other}`")),
                })
            }
            "--tick-budget-ms" => {
                let ms: f64 = value("--tick-budget-ms")?
                    .parse()
                    .map_err(|e| format!("--tick-budget-ms: {e}"))?;
                args.tick_budget = Duration::try_from_secs_f64(ms / 1000.0).map_err(|_| {
                    format!("--tick-budget-ms: {ms} ist keine Dauer ab 0 Millisekunden")
                })?;
            }
            "--nav" => {
                let name = value("--nav")?;
                args.nav = NavMode::from_name(&name)
                    .ok_or_else(|| format!("--nav: unbekannte Navigation `{name}`"))?;
            }
            "--replay" => args.replay = Some(value("--replay")?),
            "--package" => args.package = Some(value("--package")?),
            "--save" => args.targets.save = Some(value("--save")?.into()),
            "--autosave" => args.targets.autosave = Some(value("--autosave")?.into()),
            "--load" => args.load = Some(value("--load")?),
            "--check-determinism" => args.check_determinism = true,
            "--validate" => args.validate = true,
            "-h" | "--help" => {
                println!(
                    "city_headless [--scenario DATEI] [--report json|csv] [--days N] [--district ID] \
                     [--copies N] [--agents N] [--seed N] [--content DIR] [--check-determinism] \
                     [--nav off|grid] [--balance NAME]\n\
                     city_headless … --perf days|ticks, ohne --report und --check-determinism; \
                     bei ticks auch --tick-budget-ms MS\n\
                     city_headless --validate [--content DIR]\n\
                     city_headless … --save DATEI --autosave ORDNER\n\
                     city_headless --load DATEI [--days N] [--save DATEI] [--autosave ORDNER] [--content DIR]\n\
                     city_headless --replay DATEI [--package ORDNER] [--content DIR]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    if args.package.is_some() && args.replay.is_none() {
        return Err("--package braucht --replay DATEI: Das Protokoll kommt ins Paket".into());
    }
    if args.replay.is_some() && !others.is_empty() {
        return Err(format!(
            "--replay verträgt sich nicht mit {}: Das Protokoll legt den Lauf fest",
            others.join(", ")
        ));
    }
    // `--validate` rechnet nichts, `--perf` misst statt zu prüfen oder zu berichten.
    if args.validate && others.iter().any(|o| o != "--validate") {
        others.retain(|o| o != "--validate");
        return Err(format!(
            "--validate verträgt sich nicht mit {}: Es prüft nur den Content",
            others.join(", ")
        ));
    }
    if args.perf.is_some() {
        let unmeasured = ["--check-determinism", "--report"];
        if let Some(other) = others.iter().find(|o| unmeasured.contains(&o.as_str())) {
            return Err(format!(
                "--perf verträgt sich nicht mit {other}: Es misst nur die Laufzeit"
            ));
        }
    }
    if args.perf != Some(TickMode::Ticks) && others.iter().any(|o| o == "--tick-budget-ms") {
        return Err("--tick-budget-ms braucht --perf ticks".into());
    }
    let saving = ["--save", "--autosave"];
    if args.load.is_some() {
        let allowed = ["--load", "--days", saving[0], saving[1]];
        others.retain(|o| !allowed.contains(&o.as_str()));
        if !others.is_empty() {
            return Err(format!(
                "--load verträgt sich nicht mit {}: Der Spielstand legt den Lauf fest",
                others.join(", ")
            ));
        }
    } else if others.iter().any(|o| saving.contains(&o.as_str())) {
        others.retain(|o| ["--perf", "--check-determinism", "--validate"].contains(&o.as_str()));
        if let Some(other) = others.first() {
            return Err(format!("{other} schreibt keine Spielstände"));
        }
    }
    Ok(args)
}

/// Content-Validierung: alle Befunde, Exit-Code 1 bei Fehlern.
fn run_validate(content: &str) -> ExitCode {
    let report = city_headless::validation_report(content);
    println!("{report}");
    if report.has_errors() {
        eprintln!("Content-Validierung fehlgeschlagen: {content}");
        ExitCode::from(1)
    } else {
        eprintln!("Content-Validierung ok: {content}");
        ExitCode::SUCCESS
    }
}

/// Legt ein Fehlerpaket an (Notiz 0071).
fn run_package(protocol: &str, content: &str, folder: &str) -> ExitCode {
    match package(Path::new(protocol), Path::new(content), Path::new(folder)) {
        Ok(()) => {
            eprintln!("Fehlerpaket in {folder}, nachspielen mit --replay {folder}/{PROTOCOL}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Fehlerpaket: {protocol}: {e}");
            ExitCode::from(2)
        }
    }
}

/// Rechnet ein Intent-Protokoll nach (Issue #120).
fn run_replay(path: &str, content: &str) -> ExitCode {
    let result = (|| {
        let checksum = content_checksum(content).map_err(|e| format!("{content}: {e}"))?;
        let registry = Registry::load_dir(content).map_err(|e| format!("Content: {e}"))?;
        replay_file(Path::new(path), registry, checksum).map_err(|e| format!("{path}: {e}"))
    })();
    let report = match result {
        Ok(report) => report,
        Err(e) => {
            eprintln!("Replay-Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    let last = report.last_equal.map_or("keiner".into(), at_tick);
    if let Some(divergence) = report.divergence {
        let Divergence {
            tick,
            expected,
            actual,
        } = divergence;
        eprintln!(
            "Replay weicht ab: {}, Protokoll {expected:016x}, Replay {actual:016x}; \
             letzter gleicher Hash: {last}\n{}",
            at_tick(tick),
            origin(&report, divergence)
        );
        return ExitCode::FAILURE;
    }
    eprintln!(
        "Replay ok: {} Hashes gleich, {} Intents, letzter Hash: {last}",
        report.hashes, report.intents
    );
    if report.truncated {
        eprintln!("Hinweis: Das Protokoll ist abgeschnitten, die letzte Zeile zählt nicht");
    }
    if let Some((count, first)) = report.unchecked {
        eprintln!(
            "Hinweis: {count} Intent(s) ab {} sind gerechnet, aber ungeprüft: Danach kommt kein Hash",
            at_tick(first)
        );
    }
    ExitCode::SUCCESS
}

fn at_tick(t: SimTime) -> String {
    format!("Tick {} ({t})", t.ticks())
}

/// Wo die Abweichung entsteht, so genau, wie die Hashes stehen.
fn origin(report: &ReplayReport, divergence: Divergence) -> String {
    let Some(equal) = report.last_equal else {
        return "Schon der Beginn ist ein anderer".into();
    };
    let intents = report
        .unchecked
        .map_or("kein Intent".into(), |(count, first)| {
            format!("{count} Intent(s), der erste in {}", at_tick(first))
        });
    if equal + 1 == divergence.tick {
        format!("Sie entsteht in {}; darin {intents}", at_tick(equal))
    } else {
        format!(
            "Sie entsteht ab {} und vor {}; dazwischen {intents}",
            at_tick(equal),
            at_tick(divergence.tick)
        )
    }
}

/// Setzt einen Spielstand fort (Notiz 0051).
fn run_load(path: &str, args: &Args) -> ExitCode {
    let content = args.content.as_str();
    let result = (|| {
        let checksum = content_checksum(content).map_err(|e| format!("{content}: {e}"))?;
        let mut registry = Registry::load_dir(content).map_err(|e| format!("Content: {e}"))?;
        let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let in_file = |e: String| format!("{path}: {e}");
        let (header, game) =
            SavedGame::read(std::io::BufReader::new(file)).map_err(|e| in_file(e.to_string()))?;
        let loaded = load(header, game, &mut registry, checksum).map_err(in_file)?;
        eprintln!(
            "Spielstand „{}“ von {}, Seed {}",
            loaded.scenario.name, loaded.header.sim_time, loaded.header.seed
        );
        if !loaded.same_content {
            eprintln!(
                "Hinweis: Der Content hat sich seit dem Speichern geändert, der Hash darf abweichen"
            );
        }
        for correction in &loaded.report.corrections {
            eprintln!("Ladebericht: {correction}");
        }
        if loaded.is_broken() {
            // Nicht weiterrechnen: Sonst überschriebe ein Stand mit Verlust gute.
            return Ok(None);
        }
        let days = args.days.unwrap_or(loaded.scenario.days);
        let (days, unsaved) = continue_run(loaded, days, checksum, args.targets.clone())?;
        Ok::<_, String>(Some((days, unsaved)))
    })();
    match result {
        Ok(None) => {
            eprintln!("Fehler: Der Zustands-Hash ist nach dem Laden ein anderer als gespeichert");
            ExitCode::FAILURE
        }
        Ok(Some((days, unsaved))) => {
            for d in &days {
                print_day(d.day, &d.hash, d.schedule_runs);
            }
            report_unsaved(unsaved).unwrap_or(ExitCode::SUCCESS)
        }
        Err(e) => {
            eprintln!("Fehler: {e}");
            ExitCode::from(2)
        }
    }
}

/// Fehler beim Schreiben am Laufende, nach der Ausgabe gemeldet.
fn report_unsaved(error: Option<String>) -> Option<ExitCode> {
    eprintln!("Fehler: {}", error?);
    Some(ExitCode::from(2))
}

fn print_day(day: u64, hash: &str, schedule_runs: u64) {
    let line = DayLine {
        day,
        hash,
        schedule_runs,
    };
    println!("{}", serde_json::to_string(&line).expect("serialisierbar"));
}

/// Hinweise zu Intents, die in diesem Lauf nichts oder weniger bewirken.
fn warn_about_intents(scenario: &ScenarioDef, registry: &Registry, nav: NavMode) {
    let end = SimTime::at(scenario.days, 0, 0);
    let late = resolve_intents(registry, &scenario.district, &scenario.intents)
        .map_or(0, |all| all.iter().filter(|(tick, _)| *tick >= end).count());
    if late > 0 {
        eprintln!("Hinweis: {late} Intent(s) des Szenarios liegen nach dem Laufende");
    }
    let focus = |i: &ScenarioIntent| matches!(i, ScenarioIntent::Focus { .. });
    if nav == NavMode::Off && scenario.intents.iter().any(focus) {
        eprintln!("Warnung: Fokus im Szenario ohne `--nav grid`, niemand kommt in LOD 0");
    }
}

#[derive(Serialize)]
struct DayLine<'a> {
    day: u64,
    hash: &'a str,
    /// Schedule-Läufe an diesem Tag (Statistik, nicht Teil des Hashes).
    schedule_runs: u64,
}

fn main() -> ExitCode {
    #[cfg(any(feature = "profile", feature = "tracy"))]
    let finish = install_tracing();
    let code = run_main();
    #[cfg(any(feature = "profile", feature = "tracy"))]
    finish();
    code
}

/// Richtet die `tracing`-Layer der Profiling-Features ein. Muss vor dem Aufbau
/// der Welt laufen: `bevy_ecs` legt die System-Spans schon beim Hinzufügen
/// der Systeme an (`SimWorld::new`), ohne Subscriber blieben sie dauerhaft
/// stumm. Die
/// zurückgegebene Funktion gibt am Ende das Profil aus (nur `profile`).
#[cfg(any(feature = "profile", feature = "tracy"))]
fn install_tracing() -> impl FnOnce() {
    use tracing_subscriber::layer::SubscriberExt as _;
    let subscriber = tracing_subscriber::registry();
    #[cfg(feature = "profile")]
    let profile = city_headless::profile::ProfileLayer::default();
    #[cfg(feature = "profile")]
    let subscriber = subscriber.with(profile.clone());
    #[cfg(feature = "tracy")]
    let subscriber = subscriber.with(tracing_tracy::TracyLayer::default());
    tracing::subscriber::set_global_default(subscriber).expect("nur ein globaler Subscriber");
    let start = std::time::Instant::now();
    move || {
        #[cfg(feature = "profile")]
        eprint!("{}", profile.table(start.elapsed()));
        #[cfg(not(feature = "profile"))]
        let _ = start;
    }
}

fn run_main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    if args.validate {
        return run_validate(&args.content);
    }
    if let Some(path) = &args.replay {
        if let Some(folder) = &args.package {
            return run_package(path, &args.content, folder);
        }
        return run_replay(path, &args.content);
    }
    if let Some(path) = &args.load {
        return run_load(path, &args);
    }
    let mut registry = match Registry::load_dir(&args.content) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Content-Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    let mut scenario = match &args.scenario {
        Some(path) => match ScenarioDef::load(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Szenario-Fehler: {e}");
                return ExitCode::from(2);
            }
        },
        None => ScenarioDef::ad_hoc("mini", 1, 1),
    };
    // Kommandozeile vor Szenario.
    scenario.days = args.days.unwrap_or(scenario.days);
    scenario.seed = args.seed.unwrap_or(scenario.seed);
    scenario.district = args.district.clone().unwrap_or(scenario.district);
    scenario.copies = args.copies.unwrap_or(scenario.copies);
    scenario.balance = args.balance.clone().or(scenario.balance);
    if let Err(e) = scenario.apply(&mut registry) {
        eprintln!("Szenario-Fehler: {e}");
        return ExitCode::from(2);
    }
    let mut config = RunConfig::from_scenario(&scenario);
    config.load_agents = args.agents;
    config.nav = args.nav;
    warn_about_intents(&scenario, &registry, args.nav);

    if let Some(mode) = args.perf {
        return run_perf(&config, &registry, mode, args.tick_budget);
    }

    let saves = args.targets.save.is_some() || args.targets.autosave.is_some();
    let checksum = match saves.then(|| content_checksum(&args.content)).transpose() {
        Ok(checksum) => checksum,
        Err(e) => {
            eprintln!("Fehler: {}: {e}", args.content);
            return ExitCode::from(2);
        }
    };
    let mut unsaved = None;
    let mut run_checked = || {
        let report = match checksum {
            Some(checksum) => run_saving(
                &config,
                &registry,
                setup(&scenario, args.nav),
                checksum,
                args.targets.clone(),
            )
            .map(|(report, error)| {
                unsaved = error;
                report
            }),
            None => run(&config, &registry),
        };
        let report = report.map_err(|e| {
            eprintln!("Fehler: {e}");
            ExitCode::from(2)
        })?;
        eprintln!(
            "Viertel `{}`: {} Bewohner, {} Spieltage, Seed {}",
            report.district,
            report.residents,
            report.days.len(),
            report.seed
        );
        if let Some(line) = run_summary(&report) {
            eprintln!("{line}");
        }
        Ok::<Report, ExitCode>(report)
    };
    let first = match run_checked() {
        Ok(r) => r,
        Err(code) => return code,
    };
    if args.check_determinism {
        let second = match run_checked() {
            Ok(r) => r,
            Err(code) => return code,
        };
        for (a, b) in first.days.iter().zip(&second.days) {
            if a.hash != b.hash {
                eprintln!("Determinismus verletzt: erster abweichender Tag {}", a.day);
                return ExitCode::FAILURE;
            }
        }
        eprintln!("Determinismus ok über {} Spieltage", config.days);
    }
    match args.report {
        Some(ReportFormat::Json) => println!(
            "{}",
            serde_json::to_string_pretty(&first).expect("serialisierbar")
        ),
        Some(ReportFormat::Csv) => print!("{}", first.to_csv()),
        None => {
            for d in &first.days {
                print_day(d.day, &d.hash, d.schedule_runs);
            }
        }
    }
    if let Some(code) = report_unsaved(unsaved) {
        return code;
    }
    if let Some(v) = first.violations.first() {
        eprintln!(
            "Szenario „{}“: Erwartung verletzt – {v} ({} Verstöße insgesamt)",
            first.scenario,
            first.violations.len()
        );
        return ExitCode::FAILURE;
    }
    if !config.expectations.is_empty() {
        eprintln!(
            "Szenario „{}“: alle {} Erwartungen erfüllt",
            first.scenario,
            config.expectations.len()
        );
    }
    ExitCode::SUCCESS
}

/// Laufzeitmessung statt Report (Issue #17): eine JSON-Zeile je Spieltag auf
/// stdout, Zusammenfassung auf stderr.
fn run_perf(config: &RunConfig, registry: &Registry, mode: TickMode, budget: Duration) -> ExitCode {
    let report = match measure(config, registry, mode, budget) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    for day in &report.days {
        println!("{}", serde_json::to_string(day).expect("serialisierbar"));
    }
    let walls: Vec<f64> = report.days.iter().map(|d| d.wall_ms).collect();
    let total: f64 = walls.iter().sum();
    let max = walls.iter().copied().fold(0.0, f64::max);
    eprintln!(
        "{} Bewohner in {} Viertel(n), {} Spieltage, Seed {}: Aufbau {:.0} ms, \
         gesamt {:.2} s, im Mittel {:.0} ms je Spieltag, langsamster Tag {:.0} ms",
        report.residents,
        config.districts.len(),
        report.days.len(),
        config.seed,
        report.setup_ms,
        total / 1000.0,
        total / walls.len().max(1) as f64,
        max
    );
    if let (Some(ms), Some(at)) = (report.run_up_ms, config.start) {
        eprintln!("Vorlauf bis zum Einzug ({at}): {:.2} s", ms / 1000.0);
    }
    if mode == TickMode::Ticks {
        let worst = report
            .days
            .iter()
            .filter_map(|d| d.ticks.as_ref().map(|t| (d.day, t)))
            .max_by(|a, b| a.1.tick_max_us.total_cmp(&b.1.tick_max_us));
        let over: usize = report
            .days
            .iter()
            .filter_map(|d| d.ticks.as_ref())
            .map(|t| t.ticks_over_budget)
            .sum();
        if let Some((day, t)) = worst {
            eprintln!(
                "längster Tick {:.0} µs (Tag {day}, {}), {over} Ticks über {} ms",
                t.tick_max_us,
                t.tick_max_at,
                budget.as_secs_f64() * 1000.0
            );
        }
    }
    if let Some(hwm) = peak_memory_kib() {
        eprintln!("Spitzen-Speicher (VmHWM) {:.1} MiB", hwm as f64 / 1024.0);
    }
    ExitCode::SUCCESS
}

/// Höchster Arbeitsspeicher des Prozesses (nur Linux, sonst `None`).
fn peak_memory_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}
