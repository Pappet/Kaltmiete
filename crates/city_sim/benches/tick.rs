//! Benchmark-Gerüst: Schedule-Overhead pro Tick und Ereignissprung über einen Spieltag.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_sim::SimWorld;
use criterion::{Criterion, criterion_group, criterion_main};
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

    c.bench_function("day_fast_path_300_agents", |b| {
        b.iter_batched(
            || world(300),
            |mut sim| sim.run_until(SimTime::at(1, 0, 0), true),
            criterion::BatchSize::LargeInput,
        )
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
