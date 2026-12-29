//! Der Spieler im Autopilot ohne Arbeit (Issue #167, Notiz 0058): Das Szenario
//! `autopilot_8_tage.ron` ohne offene Stelle auf den Seeds 1–3. Seine Erwartungen gelten
//! nur für die Bewohner, hier geht es um den Spieler selbst: Er versorgt sich, meldet die
//! kaputte Heizung, kauft ein und zahlt die Miete. Mit Stelle: `testspieler.rs`.
//!
//! Mit `debug_assertions` ist der Test ignoriert. CI führt ihn im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test autopilot -- --nocapture

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::maintenance::MaintenanceEventKind as Repair;
use city_sim::scheduler::AgentIndex;
use city_sim::{Location, PlaceIndex, TaskEventKind, object_id};
use std::collections::BTreeMap;
use std::path::PathBuf;

const NEEDS: [&str; 5] = ["hunger", "thirst", "energy", "bladder", "hygiene"];
/// Wie bei den Bewohnern im Szenario.
const CRITICAL: f32 = 10.0;
const MAX_CRITICAL: u64 = 120 * SimTime::TICKS_PER_MINUTE;
/// So viele Tasks beginnt er an jedem Tag mindestens.
const MIN_TASKS: usize = 5;
const REPAIR_HOURS: u64 = 72;

fn scenario(seed: u64) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let path = root.join("scenarios/autopilot_8_tage.ron");
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    // Sonst bewürbe er sich (Notiz 0065). Ohne ihn im Betrieb gilt für die Bäcker, was
    // immer gilt.
    for business in registry.businesses.values_mut() {
        business.openings.clear();
    }
    let attendance = Expectation::ShiftAttendance {
        min_share: 0.9,
        roles: BTreeMap::new(),
    };
    scenario.expectations.push(attendance);
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Was der Test in einem Lauf vom Spieler sieht.
#[derive(Default)]
struct Life {
    /// Begonnene Tasks je Tag.
    tasks: Vec<usize>,
    /// Bezahlte Einkäufe.
    purchases: Vec<(SimTime, Money)>,
    /// Längste Zeit unter der kritischen Schwelle und tiefster Wert je Bedürfnis.
    critical: BTreeMap<&'static str, (u64, f32)>,
    /// Ausfall, Meldung durch ihn und Reparatur der Heizung.
    failed: Option<SimTime>,
    reported: Option<SimTime>,
    repaired: Option<SimTime>,
    hash: String,
}

/// Hält einen Tick nach jedem 5-Minuten-Takt: `run_until` rechnet bis vor sein Ziel.
fn observe(config: &RunConfig, registry: &Registry) -> Life {
    let radiator = object_id("mini", "a_flat_2_radiator");
    let (mut sim, _) = build_world(config, registry).unwrap();
    let id = sim.player().unwrap();
    let mut life = Life {
        tasks: vec![0; config.days as usize],
        critical: NEEDS.map(|need| (need, (0, f32::MAX))).into(),
        ..Life::default()
    };
    let mut below: BTreeMap<&str, SimTime> = BTreeMap::new();
    let mut defect = None;
    let end = SimTime::at(config.days, 0, 0);
    let mut tick = SimTime::ZERO;
    while tick < end {
        sim.run_until(tick + 1, true);
        assert_eq!(sim.autopilot_since(), Some(SimTime::ZERO));
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let needs = sim.needs_now(entity).unwrap().values;
        for (need, (longest, lowest)) in &mut life.critical {
            let value = needs[*need];
            *lowest = lowest.min(value);
            if value < CRITICAL {
                let since = *below.entry(need).or_insert(tick);
                *longest = (*longest).max(tick - since);
            } else {
                below.remove(need);
            }
        }
        // Außenwelt und Tram haben kein Rechteck: Ohne Arbeit kommt er nie dorthin.
        let place = sim.world().get::<Location>(entity).unwrap().place;
        let meta = sim.world().resource::<PlaceIndex>().meta(place).unwrap();
        assert!(meta.rect.is_some(), "{tick}: {place:?} ohne Rechteck");
        for event in sim
            .drain_task_events()
            .into_iter()
            .filter(|e| e.agent == id)
        {
            match event.kind {
                TaskEventKind::Started { .. } => life.tasks[event.at.day() as usize] += 1,
                TaskEventKind::GoodsPaid { amount, .. } => {
                    life.purchases.push((event.at, amount));
                }
                _ => {}
            }
        }
        for event in sim.drain_maintenance_events() {
            match event.kind {
                Repair::Failed {
                    object, defect: d, ..
                } if object == radiator => {
                    assert_eq!(life.failed.replace(event.at), None);
                    defect = Some(d);
                }
                Repair::Reported {
                    defect: d,
                    reporter,
                    ..
                } if Some(d) == defect => {
                    assert_eq!(reporter, id);
                    life.reported = Some(event.at);
                }
                Repair::Repaired { object, .. } if object == radiator => {
                    life.repaired = Some(event.at);
                }
                _ => {}
            }
        }
        tick = tick + SimTime::NEEDS_PERIOD;
    }
    sim.run_until(end, true);
    let household = sim.player_household().unwrap();
    let contract = sim.contracts().of_tenant(household).unwrap();
    let stats = contract.stats;
    let rent = (stats.charges, stats.on_time, contract.arrears);
    assert_eq!(rent, (1, 1, Money::ZERO), "Miete am achten Tag");
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    life.hash = format!("{:016x}", sim.state_hash());
    life
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn acht_tage_im_autopilot() {
    for seed in 1..=3 {
        let (config, registry) = scenario(seed);
        let life = observe(&config, &registry);
        println!("Seed {seed}: Tasks je Tag {:?}", life.tasks);
        for (at, amount) in &life.purchases {
            println!("  Einkauf {at}: {amount}");
        }
        for (need, (longest, lowest)) in &life.critical {
            let minutes = longest / SimTime::TICKS_PER_MINUTE;
            println!("  {need}: tiefster Wert {lowest:.1}, höchstens {minutes} min unter 10");
        }
        let (failed, reported) = (life.failed.unwrap(), life.reported.unwrap());
        let repaired = life.repaired.expect("nie repariert");
        println!("  Heizung: gemeldet {reported}, repariert {repaired}");

        for (need, (longest, _)) in &life.critical {
            assert!(*longest <= MAX_CRITICAL, "Seed {seed}: {need}");
        }
        assert_eq!((failed.day(), reported.day()), (0, 0));
        assert!(repaired - reported <= REPAIR_HOURS * SimTime::TICKS_PER_HOUR);
        assert!(!life.purchases.is_empty(), "Seed {seed}: kein Einkauf");
        assert!(life.tasks.iter().all(|&n| n >= MIN_TASKS), "Seed {seed}");

        // Der Runner rechnet denselben Lauf, und die Bewohner erfüllen alles.
        let report = run(&config, &registry).unwrap();
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert_eq!(report.days.last().unwrap().hash, life.hash, "Seed {seed}");
    }
}

/// Voller Lauf gleich Ereignissprung, jede Stunde verglichen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_sprung() {
    let (config, registry) = scenario(1);
    let [mut full, mut fast] = [(); 2].map(|()| build_world(&config, &registry).unwrap().0);
    for hour in 1..=config.days * 24 {
        let at = SimTime(hour * SimTime::TICKS_PER_HOUR);
        full.run_until(at, false);
        fast.run_until(at, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{at}");
    }
    assert!(fast.schedule_runs() * 5 < full.schedule_runs());
}
