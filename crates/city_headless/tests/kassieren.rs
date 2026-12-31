//! Der Spieler kassiert in der Vorlage `kasse_uebernehmen` (Issue #169, Notiz 0061).
//!
//! Die Läufe sind mit `debug_assertions` ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test kassieren

use city_content::{Registry, ScenarioDef, content_checksum};
use city_core::{Intent, Money, ObjectId, SimTime};
use city_headless::replay::replay;
use city_headless::{NavMode, RunConfig, build_world};
use city_save::replay::{REPLAY_FORMAT, ReplayEntry, ReplayHeader, ReplayWriter};
use city_sim::economy::Ledger;
use city_sim::execution::TaskEventKind;
use city_sim::goods::Items;
use city_sim::{SimWorld, object_id};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Früher endete die Bezahlung nach 270 Ticks von selbst.
const LATE: u64 = 300;

struct Shift {
    sim: SimWorld,
    scenario: ScenarioDef,
    till: ObjectId,
    /// Aufnahme: Eingaben und Hashes.
    lines: Vec<(SimTime, ReplayEntry)>,
    /// Bezahlt an seiner Kasse: Ende und Posten.
    served: Vec<(SimTime, Vec<(String, u32)>)>,
}

/// Ein Dienst ab dem Einzug. Jeden Kunden schließt er nach `ticks` Ticks ab, reihum gut,
/// mäßig, mit der Automatik und erst nach [`LATE`]: Ein Zeitlimit gibt es nicht
/// (Notiz 0066). `alone`: Die andere Kasse ist kaputt, alle stehen bei ihm an.
fn shift(hours: u64, ticks: u64, alone: bool) -> Shift {
    let path = root().join("scenarios/start/kasse_uebernehmen.ron");
    let scenario = ScenarioDef::load(path).unwrap();
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.set_object_flag(object_id("mini", "kiosk_counter_2"), "broken", alone);
    let mut shift = Shift {
        sim,
        scenario,
        till: object_id("mini", "kiosk_counter_1"),
        lines: Vec::new(),
        served: Vec::new(),
    };
    shift.sim.drain_task_events();
    shift.send(Intent::ChooseInteraction {
        object: shift.till,
        interaction: "checkout.pay".into(),
    });
    let end = shift.sim.now() + hours * SimTime::TICKS_PER_HOUR;
    while shift.sim.now() < end {
        shift.sim.step();
        let now = shift.sim.now();
        let till = shift.sim.player_till().expect("er bleibt im Dienst");
        if let Some(customer) = till.customer.filter(|c| c.active) {
            let gone = now.ticks() - customer.since.ticks();
            match shift.served.len() % 4 {
                0 if gone == ticks => shift.complete(1.0, gone),
                1 if gone == ticks => shift.complete(0.6, gone),
                2 if gone == ticks => shift.send(Intent::AutomateInteraction),
                3 if gone == LATE => shift.complete(1.0, gone),
                _ => assert!(gone <= LATE, "sein Abschluss gilt"),
            }
        }
        for event in shift.sim.drain_task_events() {
            if let (Some(at), TaskEventKind::GoodsPaid { goods, .. }) =
                (event.object_id, event.kind)
                && at == shift.till
            {
                shift.served.push((event.at, goods));
            }
        }
        if now.ticks().is_multiple_of(3_600) {
            let hash = shift.sim.state_hash();
            shift.lines.push((now, ReplayEntry::Hash(hash)));
        }
    }
    shift
}

impl Shift {
    fn send(&mut self, intent: Intent) {
        let now = self.sim.now();
        self.sim.push_intent(now, intent.clone()).unwrap();
        self.lines.push((now, ReplayEntry::Intent(intent)));
    }

    fn complete(&mut self, quality: f32, elapsed: u64) {
        self.send(Intent::CompleteInteraction { quality, elapsed });
    }
}

/// Abnahme: zehn Kunden hintereinander aus der Vorlage, ohne die Kasse zu verlassen. Er
/// bedient sie selbst, auch wer trödelt; Geld und Ware bleiben erhalten. Damit der Andrang nicht
/// am Zufall des Tages hängt, ist die andere Kasse kaputt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn zehn_kunden_hintereinander() {
    let shift = shift(1, 240, true);
    let start = shift.scenario.start_time().unwrap().unwrap();
    let real_seconds = |at: SimTime| (at.ticks() - start.ticks()) / 30;
    let ends: Vec<u64> = shift.served.iter().map(|s| real_seconds(s.0)).collect();
    println!("{} in einer Stunde: {ends:?}", shift.served.len());
    // Vier Echtminuten bei 1×.
    assert!(ends.len() >= 10 && ends[9] <= 240, "{ends:?}");
    let world = shift.sim.world();
    assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    for good in ["snack", "groceries", "beer", "lemonade", "water"] {
        assert_eq!(world.resource::<Items>().conservation_gap(good), 0);
    }
}

/// Eine Aufnahme mit allen Eingaben der Kasse spielt bitgleich nach.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn aufnahme_spielt_gleich_nach() {
    let shift = shift(3, 150, false);
    let checksum = content_checksum(root().join("content")).unwrap();
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(&shift.scenario).unwrap(),
        content_checksum: checksum,
        load_agents: 0,
        nav: NavMode::Off.name().into(),
        start_tick: shift.scenario.start_time().unwrap().unwrap().ticks(),
        save: None,
    };
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    for (tick, entry) in &shift.lines {
        match entry {
            ReplayEntry::Intent(intent) => writer.intent(*tick, intent).unwrap(),
            ReplayEntry::Hash(hash) => writer.hash(*tick, *hash).unwrap(),
        }
    }
    let file = writer.finish().unwrap();
    for word in ["complete", "automate", "choose"] {
        assert!(String::from_utf8_lossy(&file).contains(word), "{word}");
    }
    let registry = Registry::load_dir(root().join("content")).unwrap();
    let report = replay(file.as_slice(), registry, checksum).unwrap();
    assert_eq!((report.hashes, report.divergence), (6, None));
}
