//! Messung (Issue #265): Zeit je Neuzeichnen, `last_300` nach 14 Spieltagen.
//! Ohne Fenster und Grafikkarte, also nur der Anteil der CPU. Läuft nur auf
//! Zuruf:
//!
//! ```text
//! cargo test --release -p city_monitor --bin city_monitor -- --ignored --nocapture measure_views
//! ```
//!
//! Ein anderes Szenario als `last_300` nennt die Umgebungsvariable `MESSUNG`.

use super::*;
use city_monitor::contracts::{contracts_view, tenancy};
use city_monitor::economy::economy_view;
use city_monitor::warnings::{jump_target, warning_rows_named};
use std::hint::black_box;
use std::time::Instant;

const FRAMES: usize = 40;

/// Median in Millisekunden.
fn median(mut run: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..FRAMES)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[FRAMES / 2]
}

#[test]
#[ignore = "Messung, rechnet 14 Spieltage mit 300 Bewohnern"]
fn measure_views() {
    let name = std::env::var("MESSUNG").unwrap_or_else(|_| "last_300".into());
    let (registry, scenario) = load(&name);
    let mut app = App::new(registry, &scenario, Start::default());
    let mut screen = Screen::new();
    // Wie im Fenster: der Sprung in Stücken, dazwischen je ein Bild.
    let start = Instant::now();
    app.start_jump(SimTime::at(14, 0, 0));
    let mut frames = Vec::new();
    while app.jump.is_some() {
        let start = Instant::now();
        screen.frame(&mut app);
        frames.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let total = start.elapsed().as_secs_f64();
    frames.sort_by(f64::total_cmp);
    println!(
        "Sprung über 14 Tage {total:.1} s in {} Bildern, Median {:.0} ms, längstes {:.0} ms",
        frames.len(),
        frames[frames.len() / 2],
        frames[frames.len() - 1]
    );
    // Der letzte volle Tag; Tag 15 ist noch leer.
    app.day = Some(13);

    println!("\n| Ansicht | Neuzeichnen | Tessellieren |\n|---|--:|--:|");
    for (tab, name) in Tab::ALL {
        app.tab = tab;
        for _ in 0..5 {
            screen.frame(&mut app);
        }
        let ui = median(|| {
            black_box(screen.frame(&mut app));
        });
        let shapes = screen.frame(&mut app);
        let mesh = median(|| {
            black_box(screen.ctx.tessellate(shapes.clone(), 1.0));
        });
        println!("| {name} | {ui:.2} ms | {mesh:.2} ms |");
    }

    println!("\n| Aufbereitung | je Aufruf |\n|---|--:|");
    let (sim, registry, history) = (app.run.sim(), app.run.registry(), app.run.history());
    let day = 13;
    let agents = views::agent_rows(sim, registry);
    let id = app.selected.unwrap();
    let agent = &history.agents[&id];
    let name = |id| views::known_name(sim, history, id);
    let units = buildings::unit_rows(sim, registry);
    let unit = units.iter().find(|u| Some(&u.key) == app.unit.as_ref());
    let unit = unit.unwrap();
    let room = buildings::coldest_room(unit).unwrap().place;
    let now = sim.now();
    let report = |label: &str, run: &mut dyn FnMut()| {
        println!("| `{label}` | {:.3} ms |", median(run));
    };
    report("agent_rows (je Zeitschritt)", &mut || {
        black_box(views::agent_rows(sim, registry));
    });
    report("filter", &mut || {
        black_box(agents.iter().filter(|r| app.filter.matches(r)).count());
    });
    report("goods_counters_for_day", &mut || {
        black_box(views::goods_counters_for_day(history, sim, registry, day));
    });
    report("day_summary", &mut || {
        black_box(views::day_summary(agent, day, now));
    });
    report("gantt_day", &mut || {
        let plan = agent.plans.get(&day);
        black_box(views::gantt_day(plan, &agent.tasks, day, now));
    });
    report("agent_detail", &mut || {
        black_box(views::agent_detail(sim, registry, id));
    });
    report("need_series_with_live", &mut || {
        black_box(views::need_series_with_live(&agent.needs, day, now, None));
    });
    report("status_series", &mut || {
        black_box(views::status_series(agent, registry, day, now, None));
    });
    report("inventory_overview", &mut || {
        black_box(views::inventory_overview(sim, registry));
    });
    report("economy_view, Tag", &mut || {
        black_box(economy_view(sim, registry, history, Scope::Day(day)));
    });
    report("economy_view, gesamt", &mut || {
        black_box(economy_view(sim, registry, history, Scope::Total));
    });
    report("contracts_view", &mut || {
        black_box(contracts_view(sim, registry, history));
    });
    report("unit_rows", &mut || {
        black_box(buildings::unit_rows(sim, registry));
    });
    report("defect_rows_named", &mut || {
        black_box(buildings::defect_rows_named(sim, registry, &name));
    });
    report("tenancy", &mut || {
        black_box(tenancy(sim, registry, history, &unit.key));
    });
    report("temp_chart", &mut || {
        black_box(buildings::temp_chart(sim, history, room, true, day));
    });
    report("chain_rows, ganzer Lauf", &mut || {
        black_box(buildings::chain_rows(
            sim,
            registry,
            history,
            Some(&unit.key),
            0..15,
        ));
    });
    let mut rows = Vec::new();
    report("warning_rows_named", &mut || {
        rows = warning_rows_named(sim, registry, &history.warnings, None, &name);
    });
    report("jump_target, alle Zeilen", &mut || {
        for row in &rows {
            black_box(jump_target(sim, history, row));
        }
    });
    println!(
        "\n{} Bewohner, {} Einheiten, {} Warnungen",
        agents.len(),
        units.len(),
        rows.len()
    );
}
