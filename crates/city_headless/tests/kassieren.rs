//! Der Spieler kassiert in der Vorlage `kasse_uebernehmen` (Issue #169, Notiz 0061).
//!
//! Die Läufe sind mit `debug_assertions` ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test kassieren

use city_content::{Registry, ScenarioDef, content_checksum};
use city_core::{Intent, Money, ObjectId, SimTime};
use city_headless::replay::replay;
use city_headless::{NavMode, RunConfig, build_world};
use city_save::replay::{REPLAY_FORMAT, ReplayEntry, ReplayHeader, ReplayWriter};
use city_sim::economy::{BookingPurpose, Ledger};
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
/// (Notiz 0066). `alone`: Die andere Kasse ist kaputt, alle stehen bei ihm an, und Getränke locken
/// mehr als sonst.
fn shift(hours: u64, ticks: u64, alone: bool) -> Shift {
    let path = root().join("scenarios/start/kasse_uebernehmen.ron");
    let scenario = ScenarioDef::load(path).unwrap();
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    if alone {
        let drink = registry.tasks.get_mut("kiosk.buy_drink").unwrap();
        drink.advertises.insert("fun".into(), 25);
    }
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
/// am Zufall des Tages hängt, ist die andere Kasse kaputt, und Getränke locken mehr als sonst.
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
    let file = recording(&shift.scenario, &shift.lines);
    for word in ["complete", "automate", "choose"] {
        assert!(String::from_utf8_lossy(&file).contains(word), "{word}");
    }
    assert_replays(&file, 6);
}

/// Eingaben und Hashes als Aufnahme.
fn recording(scenario: &ScenarioDef, lines: &[(SimTime, ReplayEntry)]) -> Vec<u8> {
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(scenario).unwrap(),
        content_checksum: content_checksum(root().join("content")).unwrap(),
        load_agents: 0,
        nav: NavMode::Off.name().into(),
        start_tick: scenario.start_time().unwrap().unwrap().ticks(),
        save: None,
    };
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    for (tick, entry) in lines {
        match entry {
            ReplayEntry::Intent(intent) => writer.intent(*tick, intent).unwrap(),
            ReplayEntry::Hash(hash) => writer.hash(*tick, *hash).unwrap(),
        }
    }
    writer.finish().unwrap()
}

fn assert_replays(file: &[u8], hashes: u64) {
    let checksum = content_checksum(root().join("content")).unwrap();
    let registry = Registry::load_dir(root().join("content")).unwrap();
    let report = replay(file, registry, checksum).unwrap();
    assert_eq!((report.hashes, report.divergence), (hashes, None));
}

/// Wie er die Schicht in der Bäckerei verbringt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// Jeden Kunden selbst, richtig, nach so vielen Ticks.
    ByHand(u64),
    /// Jeden Kunden mit `K`.
    Automatic,
    Autopilot,
}

/// Lohn am Montag, und wie viele er in der Schicht am Dienstag bediente.
fn bakery_shift(seed: u64, style: Style) -> (Money, u32) {
    let path = root().join("scenarios/start/schichtbeginn.ron");
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    let player = scenario.player.as_mut().unwrap();
    if style != Style::Autopilot {
        // Er ist schon hineingegangen.
        player.place = Some("bakery_shop".into());
    }
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    let mut sim = build_world(&RunConfig::from_scenario(&scenario), &registry)
        .unwrap()
        .0;
    let id = sim.player().unwrap();
    let mut lines = Vec::new();
    let mut send = |sim: &mut SimWorld, intent: Intent| {
        sim.push_intent(sim.now(), intent.clone()).unwrap();
        lines.push((sim.now(), ReplayEntry::Intent(intent)));
    };
    send(
        &mut sim,
        match style {
            Style::Autopilot => Intent::SetAutopilot(true),
            _ => Intent::ChooseInteraction {
                object: object_id("mini", "bakery_counter_1"),
                interaction: "checkout.pay".into(),
            },
        },
    );
    let end = SimTime::at(1, 13, 0);
    let mut served = 0;
    while sim.now() < end {
        sim.step();
        let Some(till) = sim.player_till() else {
            assert_eq!(style, Style::Autopilot);
            continue;
        };
        served = till.shift.map_or(0, |s| s.served);
        if let Some(customer) = till.customer.filter(|c| c.active) {
            let elapsed = sim.now().ticks() - customer.since.ticks();
            match style {
                Style::ByHand(ticks) if elapsed == ticks => {
                    let quality = 1.0;
                    send(&mut sim, Intent::CompleteInteraction { quality, elapsed });
                }
                Style::Automatic => send(&mut sim, Intent::AutomateInteraction),
                _ => {}
            }
        }
    }
    sim.run_until(end + 1, true);
    lines.push((sim.now(), ReplayEntry::Hash(sim.state_hash())));
    assert_replays(&recording(&scenario, &lines), 1);

    sim.run_until(SimTime::at(7, 8, 1), true);
    let world = sim.world();
    assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    for good in registry.goods.keys() {
        assert_eq!(world.resource::<Items>().conservation_gap(good), 0);
    }
    let bookings = sim.bookings().iter();
    let wage = bookings.filter(|b| b.purpose == BookingPurpose::Wage(id));
    (wage.map(|b| b.amount).sum(), served)
}

/// Abnahme von Teil B: Aktiv, automatisch und mit Autopilot bringt eine Schicht Lohn. Den Bonus
/// gibt es nur für selbst kassierte Kunden, und wer trödelt, bekommt denselben. Jede
/// Schicht spielt bitgleich nach.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn schicht_aktiv_automatisch_und_im_autopilot() {
    let lone = 20 * SimTime::TICKS_PER_MINUTE;
    std::thread::scope(|scope| {
        for seed in 1..=3 {
            scope.spawn(move || {
                let [quick, slow, auto, pilot] = [
                    Style::ByHand(100),
                    Style::ByHand(lone),
                    Style::Automatic,
                    Style::Autopilot,
                ]
                .map(|style| {
                    let (wage, served) = bakery_shift(seed, style);
                    println!("Seed {seed}, {style:?}: {served} bedient, {wage}");
                    (wage, served)
                });
                for (_, served) in [quick, slow, auto] {
                    assert!(served > 0, "Seed {seed}");
                }
                assert!(slow.1 < quick.1, "Seed {seed}: getrödelt");
                // Dienstag bis Freitag: Von Hand bleibt er im Laden, kassiert aber nur am
                // Dienstag. Den Bonus gibt es nur für diese Schicht.
                let four = Money(4 * 5_300);
                assert_eq!([quick.0, slow.0], [four + Money(530); 2], "Seed {seed}");
                assert_eq!(auto.0, four, "Seed {seed}");
                assert!(
                    pilot.0 <= four && pilot.0 >= four.percent(95),
                    "{}",
                    pilot.0
                );
            });
        }
    });
}
