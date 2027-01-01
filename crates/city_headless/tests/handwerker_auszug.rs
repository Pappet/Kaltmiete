//! Zieht der einzige Handwerker aus, repariert ein auswärtiger Betrieb weiter
//! (Issue #221, Notiz 0028).
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation:
//! Szenarien und Gates“ aus:
//!   cargo test --profile ci -p city_headless --test handwerker_auszug

use city_content::{ObjectOverride, Registry, ScenarioDef};
use city_core::SimTime;
use city_headless::{RunConfig, build_world};
use city_sim::AccountId;
use city_sim::craft::CraftCatalog;
use std::path::PathBuf;

/// `mini_56_tage_gebraucht` mit kaputter Heizung beim Handwerker und einem
/// Eigentümer, der dort nie repariert: Er zieht nach drei Wochen aus.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Profil")]
fn repairs_go_on_after_the_only_craftsman_moved_out() {
    std::thread::scope(|s| {
        for seed in 1..=3 {
            s.spawn(move || check(seed));
        }
    });
}

fn check(seed: u64) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario =
        ScenarioDef::load(root.join("scenarios/mini_56_tage_gebraucht.ron")).unwrap();
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    let radiator = scenario.objects.insert("a_flat_5_radiator".into(), broken);
    assert!(radiator.is_some());
    scenario.owners.insert("landlord_a".into(), "nie".into());
    scenario.apply(&mut registry).unwrap();
    let mut config = RunConfig::from_scenario(&scenario);
    config.seed = seed;
    let (mut sim, _) = build_world(&config, &registry).unwrap();

    let house_b = AccountId::owner("mini", "landlord_b");
    let homes = |sim: &city_sim::SimWorld| {
        let contracts = sim.world().resource::<city_sim::Contracts>();
        let of_b = |c: &&city_sim::Contract| c.landlord == house_b;
        contracts.active.values().filter(of_b).count()
    };
    let before = homes(&sim);
    assert!(before > 0);
    let mut left = None;
    let mut done = 0;
    while sim.now() < SimTime::at(config.days, 0, 0) {
        let next = sim.now() + SimTime::TICKS_PER_DAY;
        sim.run_until(next, true);
        let staff = sim.world().resource::<CraftCatalog>().staff_of("mini");
        if staff.is_empty() && left.is_none() {
            left = Some(sim.now().day());
            done = sim.craft_jobs().counters.done;
        }
    }
    let left = left.unwrap_or_else(|| panic!("Seed {seed}: Der Handwerker bleibt"));
    let since = sim.craft_jobs().counters.done - done;
    let open_b = (sim.defects().open.values())
        .filter(|d| d.owner.as_ref() == Some(&house_b))
        .filter(|d| (sim.now() - d.failed_at) / SimTime::TICKS_PER_DAY > 7)
        .count();
    println!("Seed {seed}: weg an Tag {left}, danach {since} Reparaturen");
    assert!(since > 0, "Seed {seed}: Niemand repariert mehr");
    assert_eq!(open_b, 0, "Seed {seed}: alte Mängel in Haus B");
    assert_eq!(homes(&sim), before, "Seed {seed}: Auszug aus Haus B");
}
