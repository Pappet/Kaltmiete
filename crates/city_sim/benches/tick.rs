//! Benchmarks: Schedule-Overhead pro Tick und ein Spieltag mit Ereignissprung
//! für 30 und 300 Agenten (Issue #9). Vor jedem Tages-Benchmark wird
//! ausgegeben, wie oft der Schedule an diesem Tag lief.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_sim::SimWorld;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::path::Path;

fn world(agents: u32) -> SimWorld {
    let registry =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    for i in 0..agents {
        sim.spawn_agent(AgentId(i));
    }
    sim
}

fn bench(c: &mut Criterion) {
    let mut sim = world(300);
    c.bench_function("step_300_agents", |b| b.iter(|| black_box(&mut sim).step()));

    let day = SimTime::at(1, 0, 0);
    for agents in [30, 300] {
        let mut probe = world(agents);
        probe.run_until(day, true);
        eprintln!(
            "{agents} Agenten: {} Schedule-Läufe pro Spieltag (von {} Ticks)",
            probe.schedule_runs(),
            day.ticks()
        );

        c.bench_function(&format!("day_fast_path_{agents}_agents"), |b| {
            b.iter_batched(
                || world(agents),
                |mut sim| sim.run_until(day, true),
                BatchSize::LargeInput,
            )
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
