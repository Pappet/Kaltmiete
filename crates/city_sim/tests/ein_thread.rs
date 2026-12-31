//! Die Simulation rechnet auf einem Thread, auch mit den Features des Spiels (Issue #262,
//! Notiz 0072). `city_view` schaltet Bevys `multi_threaded` ein; verteilte ein Tick seine
//! winzigen Systeme darüber, dauerte ein Spieltag das Drei- bis Fünffache (behoben in #249).
//!
//! Aussagekräftig ist der Test nur dort, wo Cargo die Features vereinigt, also mit
//! `cargo test --workspace`. Er steht allein in dieser Datei: Weitere Tests im selben Prozess
//! würden eigene Threads starten.

#![cfg(target_os = "linux")]

use city_content::Registry;
use city_core::SimTime;
use city_sim::SimWorld;
use std::path::PathBuf;

/// Threads dieses Prozesses. Die Pools von Bevy bleiben bis zum Prozessende bestehen, ein
/// einmal gestarteter fällt also auch nach dem Lauf noch auf.
fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

#[test]
fn a_day_starts_no_threads() {
    let registry =
        Registry::load_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .unwrap();
    let before = threads();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(SimTime::at(1, 0, 0), true);
    assert!(
        sim.schedule_runs() > 1000,
        "der Tag hat kaum etwas gerechnet"
    );
    assert_eq!(
        threads(),
        before,
        "die Simulation hat Threads gestartet: Rechnet der Schedule noch mit dem \
         `SingleThreadedExecutor`, und nutzt kein System `par_iter`?"
    );
}
