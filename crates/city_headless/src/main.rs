//! Szenario-Runner.
//!
//! ```text
//! cargo run -p city_headless -- --days 7 --seed 42
//! cargo run -p city_headless -- --check-determinism --days 3
//! cargo run -p city_headless -- --district mini --agents 150   # plus Last-Agenten
//! cargo run -p city_headless -- --scenario scenarios/mini_7_tage.ron --report json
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

use city_content::{Registry, ScenarioDef};
use city_headless::{Report, RunConfig, run};
use serde::Serialize;
use std::process::ExitCode;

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
    report: Option<ReportFormat>,
    check_determinism: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        days: None,
        agents: 0,
        district: None,
        seed: None,
        content: "content".into(),
        scenario: None,
        report: None,
        check_determinism: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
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
            "--report" => {
                args.report = Some(match value("--report")?.as_str() {
                    "json" => ReportFormat::Json,
                    "csv" => ReportFormat::Csv,
                    other => return Err(format!("--report: unbekanntes Format `{other}`")),
                })
            }
            "--check-determinism" => args.check_determinism = true,
            "-h" | "--help" => {
                println!(
                    "city_headless [--scenario DATEI] [--report json|csv] [--days N] [--district ID] \
                     [--agents N] [--seed N] [--content DIR] [--check-determinism]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    Ok(args)
}

#[derive(Serialize)]
struct DayLine<'a> {
    day: u64,
    hash: &'a str,
    /// Schedule-Läufe an diesem Tag (Statistik, nicht Teil des Hashes).
    schedule_runs: u64,
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    let mut registry = match Registry::load_dir(&args.content) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Content-Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    let mut config = RunConfig {
        name: "ad hoc".into(),
        district: "mini".into(),
        seed: 1,
        days: 1,
        load_agents: 0,
        expectations: Vec::new(),
    };
    if let Some(path) = &args.scenario {
        let scenario = match ScenarioDef::load(path).and_then(|s| {
            s.apply(&mut registry)?;
            Ok(s)
        }) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Szenario-Fehler: {e}");
                return ExitCode::from(2);
            }
        };
        config = RunConfig::from_scenario(&scenario);
    }
    // Kommandozeile vor Szenario.
    config.days = args.days.unwrap_or(config.days);
    config.seed = args.seed.unwrap_or(config.seed);
    config.district = args.district.clone().unwrap_or(config.district);
    config.load_agents = args.agents;

    let run_checked = || {
        let report = run(&config, &registry).map_err(|e| {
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
                let line = DayLine {
                    day: d.day,
                    hash: &d.hash,
                    schedule_runs: d.schedule_runs,
                };
                println!("{}", serde_json::to_string(&line).expect("serialisierbar"));
            }
        }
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
