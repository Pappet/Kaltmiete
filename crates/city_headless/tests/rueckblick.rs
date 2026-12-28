//! Tagesrückblick (Notiz 0062) über Tage: Jede Änderung der Kasse und jede Nachricht steht
//! in genau einem Zeitraum, auch über Zahltag, Miete und Räumung, mit und ohne
//! Ereignissprung und über Speichern und Laden.
//!
//! Mit `debug_assertions` ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test rueckblick

use city_content::{Registry, ScenarioDef};
use city_core::{Money, SimTime};
use city_headless::{RunConfig, build_world};
use city_sim::SimWorld;
use city_sim::economy::{AccountId, Booking, Party};
use city_sim::player::{ClosedPeriod, RecapKind, RecapSums};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Die Vorlage im Autopilot: Er schläft nachts und kauft ein.
fn world(path: &str, seed: u64) -> (SimWorld, Registry) {
    let mut scenario = ScenarioDef::load(root().join(path)).unwrap();
    scenario.seed = seed;
    scenario.player.as_mut().unwrap().autopilot = true;
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    (build_world(&config, &registry).unwrap().0, registry)
}

/// Alle Zeiträume eines Laufs, seine Buchungen an der Kasse und der Hash am Ende.
struct Run {
    closed: Vec<ClosedPeriod>,
    booked: Vec<Booking>,
    hash: u64,
    start: (SimTime, Money),
    account: AccountId,
}

fn run(path: &str, seed: u64, days: u64, jump: bool, reload: bool) -> Run {
    let (mut sim, registry) = world(path, seed);
    let account = AccountId::Household(sim.player_household().unwrap());
    let start = (sim.now(), sim.ledger().balance(&account).unwrap());
    let own = Party::Account(account.clone());
    sim.drain_bookings();
    let (mut closed, mut booked) = (Vec::<ClosedPeriod>::new(), Vec::new());
    let end = start.0 + days * SimTime::TICKS_PER_DAY;
    while sim.now() < end {
        sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, jump);
        let new = sim.drain_bookings();
        booked.extend(
            new.into_iter()
                .filter(|b| b.result.is_ok() && (b.from == own || b.to == own)),
        );
        // Zwei in einer Stunde gibt es nicht: Dazwischen lägen vier Stunden Schlaf.
        let last = sim.player_recap().unwrap().last.as_ref();
        if last != closed.last() {
            closed.extend(last.cloned());
        }
        if reload {
            sim = SimWorld::restore(sim.snapshot(), &registry, None)
                .unwrap()
                .0;
        }
    }
    // Was noch läuft, zählt als letzter Zeitraum.
    let recap = sim.player_recap().unwrap();
    closed.push(ClosedPeriod {
        period: recap.open.clone(),
        until: sim.now(),
        closing: sim.ledger().balance(&account).unwrap(),
        end_message: sim.player_messages().next_back().map_or(0, |m| m.id + 1),
    });
    Run {
        closed,
        booked,
        hash: sim.state_hash(),
        start,
        account,
    }
}

/// Prüft den Lauf gegen das Protokoll der Buchungen und gibt die Summen je Art zurück.
fn check(run: &Run) -> [RecapSums; 2] {
    let first = &run.closed[0].period;
    assert_eq!((first.since, first.opening), run.start);
    assert_eq!(first.first_message, 0);
    let mut sums = [RecapSums::new(), RecapSums::new()];
    let own = Party::Account(run.account.clone());
    for pair in run.closed.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        assert_eq!(b.period.since, a.until);
        assert_eq!(b.period.opening, a.closing);
        assert_eq!(b.period.first_message, a.end_message);
    }
    for c in &run.closed {
        assert_eq!(c.period.opening + c.period.change(), c.closing);
        // Buchungen im Tick der Grenze stehen auf einer der beiden Seiten.
        let within = |b: &&Booking| c.period.since < b.at && b.at < c.until;
        let inner = |incoming: bool| -> Money {
            let all = run.booked.iter().filter(within);
            all.filter(|b| (b.to == own) == incoming)
                .map(|b| b.amount)
                .sum()
        };
        assert!(inner(true) <= c.period.income.values().sum());
        assert!(inner(false) <= c.period.expenses.values().sum());
        for (total, part) in sums.iter_mut().zip([&c.period.income, &c.period.expenses]) {
            for (kind, sum) in part {
                *total.entry(*kind).or_default() += *sum;
            }
        }
    }
    let mut want = [RecapSums::new(), RecapSums::new()];
    for b in &run.booked {
        let side = usize::from(b.from == own);
        *want[side].entry(RecapKind::of(&b.purpose)).or_default() += b.amount;
    }
    assert_eq!(sums, want);
    // Der ausgelieferte Content hat für alles eine eigene Zeile.
    assert!(!sums.iter().any(|s| s.contains_key(&RecapKind::Other)));
    sums
}

/// Acht Tage mit Einkauf, Zahltag und Miete, jeden Morgen ein Rückblick.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn jede_buchung_in_genau_einem() {
    for seed in 1..=3 {
        let path = "scenarios/autopilot_8_tage.ron";
        let runs = [(true, false), (false, false), (true, true)]
            .map(|(jump, reload)| run(path, seed, 9, jump, reload));
        for other in &runs[1..] {
            assert_eq!(runs[0].closed, other.closed, "Seed {seed}");
            assert_eq!(runs[0].hash, other.hash, "Seed {seed}");
        }
        let [income, expenses] = check(&runs[0]);
        assert!(income.contains_key(&RecapKind::SocialBenefit), "{income:?}");
        for kind in [RecapKind::Purchase, RecapKind::Rent] {
            assert!(expenses.contains_key(&kind), "{expenses:?}");
        }
        assert!(runs[0].closed.len() >= 7, "{}", runs[0].closed.len());
    }
}

/// Einzug mitten im Lauf: Der erste Zeitraum beginnt dort mit dem Startguthaben. Der
/// letzte endet mit der Räumung.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn spaeter_einzug_zahltag_und_raeumung() {
    for jump in [true, false] {
        let run = |name: &str| run(&format!("scenarios/start/{name}.ron"), 1, 2, jump, false);
        let [_, expenses] = check(&run("zahltag"));
        assert!(expenses.contains_key(&RecapKind::Rent), "{expenses:?}");
        let evicted = run("tag_vor_der_raeumung");
        let [_, expenses] = check(&evicted);
        assert!(expenses.contains_key(&RecapKind::MovingAway));
        let [.., last, after] = &evicted.closed[..] else {
            panic!("kein letzter Rückblick");
        };
        assert_eq!(
            (last.until, last.closing),
            (SimTime::at(28, 8, 0), Money::ZERO)
        );
        assert_eq!(after.period.change(), Money::ZERO);
    }
}
