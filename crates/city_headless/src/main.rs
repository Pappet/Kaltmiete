//! Szenario-Runner (Gerüst).
//!
//! ```text
//! cargo run -p city_headless -- --days 7 --seed 42
//! cargo run -p city_headless -- --check-determinism --days 3
//! cargo run -p city_headless -- --district mini --agents 150   # plus Last-Agenten
//! ```
//!
//! Die Welt entsteht aus dem Viertel `--district` (Standard `mini`):
//! Möbel, Haushalte und Bewohner aus der Belegung (1.10). `--agents N` fügt
//! N anonyme Agenten ohne Ort hinzu (Last). Gibt pro Spieltag eine JSON-Zeile
//! mit Zustands-Hash und Anzahl der Schedule-Läufe aus.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_sim::SimWorld;
use serde::Serialize;
use std::process::ExitCode;

struct Args {
    days: u64,
    agents: u32,
    district: String,
    seed: u64,
    content: String,
    check_determinism: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        days: 1,
        agents: 0,
        district: "mini".into(),
        seed: 1,
        content: "content".into(),
        check_determinism: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} erwartet einen Wert"));
        match flag.as_str() {
            "--days" => {
                args.days = value("--days")?
                    .parse()
                    .map_err(|e| format!("--days: {e}"))?
            }
            "--agents" => {
                args.agents = value("--agents")?
                    .parse()
                    .map_err(|e| format!("--agents: {e}"))?
            }
            "--seed" => {
                args.seed = value("--seed")?
                    .parse()
                    .map_err(|e| format!("--seed: {e}"))?
            }
            "--content" => args.content = value("--content")?,
            "--district" => args.district = value("--district")?,
            "--check-determinism" => args.check_determinism = true,
            "-h" | "--help" => {
                println!(
                    "city_headless [--days N] [--district ID] [--agents N] [--seed N] [--content DIR] [--check-determinism]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unbekannte Option: {other}")),
        }
    }
    Ok(args)
}

#[derive(Serialize)]
struct DayReport {
    day: u64,
    hash: String,
    /// Schedule-Läufe an diesem Tag (Statistik, nicht Teil des Hashes).
    schedule_runs: u64,
}

fn run(args: &Args, registry: &Registry) -> Result<Vec<DayReport>, String> {
    let mut sim = SimWorld::new(args.seed, registry);
    let summary = sim
        .populate_district(registry, &args.district)
        .map_err(|e| format!("Viertel `{}`: {e}", args.district))?;
    eprintln!(
        "Viertel `{}`: {} Haushalte, {} Bewohner, {} Objekte",
        args.district, summary.households, summary.residents, summary.objects
    );
    // Anonyme Last-Agenten; kleine IDs kollidieren nie mit generierten.
    for i in 0..args.agents {
        sim.spawn_agent(AgentId(i));
    }
    Ok((1..=args.days)
        .map(|day| {
            let runs_before = sim.schedule_runs();
            sim.run_until(SimTime::at(day, 0, 0), true);
            DayReport {
                day,
                hash: format!("{:016x}", sim.state_hash()),
                schedule_runs: sim.schedule_runs() - runs_before,
            }
        })
        .collect())
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Fehler: {e}");
            return ExitCode::from(2);
        }
    };
    let registry = match Registry::load_dir(&args.content) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Content-Fehler: {e}");
            return ExitCode::from(2);
        }
    };

    let run_checked = || {
        run(&args, &registry).map_err(|e| {
            eprintln!("Fehler: {e}");
            ExitCode::from(2)
        })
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
        for (a, b) in first.iter().zip(&second) {
            if a.hash != b.hash {
                eprintln!("Determinismus verletzt: erster abweichender Tag {}", a.day);
                return ExitCode::FAILURE;
            }
        }
        eprintln!("Determinismus ok über {} Spieltage", args.days);
    }
    for report in &first {
        println!("{}", serde_json::to_string(report).expect("serialisierbar"));
    }
    ExitCode::SUCCESS
}
