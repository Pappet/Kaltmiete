//! Der Spieler als Aushilfe in der Bäckerei (Issue #168, Notiz 0063), acht Tage auf den
//! Seeds 1–3 in drei Lagen: Es gibt keine Stelle, er arbeitet im Autopilot, oder er hat sie
//! und kommt nicht. Ist sie frei, bewirbt er sich (Notiz 0065): `testspieler.rs`.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test stelle -- --nocapture

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::economy::{AccountId, BookingPurpose};
use city_sim::execution::TaskEventKind;
use city_sim::goods::{CreateReason, Items};
use city_sim::object_id;
use city_sim::objects::ActiveInteraction;
use city_sim::player::MessageKind;
use city_sim::scheduler::AgentIndex;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Vacant,
    Helping,
    Absent,
}

fn scenario(seed: u64, case: Case) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/aushilfe_8_tage.ron")).unwrap();
    scenario.seed = seed;
    let player = scenario.player.as_mut().unwrap();
    match case {
        Case::Vacant => {
            player.job = None;
            registry
                .businesses
                .get_mut("bakery")
                .unwrap()
                .openings
                .clear();
        }
        Case::Helping => {}
        Case::Absent => player.autopilot = false,
    }
    // Ohne seine Arbeit gilt für die Bäcker dasselbe wie sonst.
    if case != Case::Helping {
        let attendance = Expectation::ShiftAttendance {
            min_share: 0.9,
            roles: BTreeMap::new(),
        };
        scenario.expectations.push(attendance);
    }
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Eine Woche in der Bäckerei.
#[derive(Debug, Default)]
struct Week {
    /// Bezahlungen an ihren Theken, und wie viele davon er bediente.
    paid: usize,
    by_player: usize,
    /// Gebackene Stück.
    baked: u64,
    wages: Vec<Money>,
    messages: Vec<MessageKind>,
    hash: String,
}

fn observe(config: &RunConfig, registry: &Registry) -> Week {
    let counters = ["bakery_counter_1", "bakery_counter_2"].map(|key| object_id("mini", key));
    let mut sim = build_world(config, registry).unwrap().0;
    let id = sim.player().unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let mut week = Week::default();
    let mut last = None;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        // Kürzer als jede Bezahlung (80 Ticks).
        sim.run_until((sim.now() + 40).min(end), true);
        let active = sim.world().get::<ActiveInteraction>(entity);
        let serves = active.filter(|a| a.interaction_id == "checkout.pay" && a.slot == "staff");
        let since = serves.map(|a| a.started_at);
        week.by_player += usize::from(since.is_some() && since != last);
        last = since.or(last);
        for event in sim.drain_task_events() {
            let here = event.object_id.is_some_and(|o| counters.contains(&o));
            week.paid += usize::from(here && matches!(event.kind, TaskEventKind::GoodsPaid { .. }));
        }
    }
    let bookings = sim.bookings().iter();
    week.wages = bookings
        .filter(|b| b.purpose == BookingPurpose::Wage(id))
        .map(|b| b.amount)
        .collect();
    let items = sim.world().resource::<Items>();
    let created = items.counters().created.iter();
    week.baked = created
        .filter(|((_, reason), _)| *reason == CreateReason::Produced)
        .map(|(_, n)| n)
        .sum();
    week.messages = sim.player_messages().map(|m| m.kind.clone()).collect();
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    for good in registry.goods.keys() {
        assert_eq!(items.conservation_gap(good), 0, "{good}");
    }
    week.hash = format!("{:016x}", sim.state_hash());
    week
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn baeckerei_mit_und_ohne_aushilfe() {
    for seed in 1..=3 {
        let [vacant, helping, absent] = [Case::Vacant, Case::Helping, Case::Absent].map(|case| {
            let (config, registry) = scenario(seed, case);
            let week = observe(&config, &registry);
            println!("Seed {seed}, {case:?}: {week:?}");
            // Öffnungszeit und Erhaltung gelten in jeder Lage.
            let report = run(&config, &registry).unwrap();
            assert!(report.violations.is_empty(), "{:?}", report.violations);
            assert_eq!(report.days.last().unwrap().hash, week.hash, "{case:?}");
            week
        });
        // Er bedient die meisten, alle werden bedient, und gebacken wird nicht weniger.
        assert_eq!((vacant.by_player, absent.by_player), (0, 0));
        assert!(helping.by_player * 2 > helping.paid, "Seed {seed}");
        for week in [&vacant, &helping, &absent] {
            assert!(week.paid > 40, "Seed {seed}: {}", week.paid);
        }
        assert!(helping.baked * 100 >= vacant.baked * 95, "Seed {seed}");

        // Fünf ganze Schichten; wer nie kam, hat nach der dritten keine Stelle mehr.
        let paid = |w: &Week| w.wages.iter().copied().sum::<Money>();
        assert!(paid(&helping) >= Money(26_000), "{}", paid(&helping));
        assert!(paid(&helping) <= Money(26_500));
        assert!(vacant.wages.is_empty() && absent.wages.is_empty());
        let lost = |w: &Week| {
            let mut kinds = w.messages.iter();
            kinds.any(|k| {
                matches!(
                    k,
                    MessageKind::Dismissal { .. } | MessageKind::Warning { .. }
                )
            })
        };
        assert!(!lost(&vacant) && !lost(&helping) && lost(&absent));
    }
}

/// Voller Lauf gleich Ereignissprung, jede Stunde verglichen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_sprung() {
    for case in [Case::Helping, Case::Absent] {
        let (config, registry) = scenario(1, case);
        let [mut full, mut fast] = [(); 2].map(|()| build_world(&config, &registry).unwrap().0);
        for hour in 1..=config.days * 24 {
            let at = SimTime(hour * SimTime::TICKS_PER_HOUR);
            full.run_until(at, false);
            fast.run_until(at, true);
            assert_eq!(full.state_hash(), fast.state_hash(), "{case:?} {at}");
        }
    }
}

/// Die Bäckerei zahlt den Lohn aus eigener Tasche, auch über acht Wochen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn acht_wochen_lohn() {
    let (config, registry) = scenario(1, Case::Helping);
    let mut sim = build_world(&config, &registry).unwrap().0;
    let account = AccountId::business("mini", "bakery");
    let start = sim.ledger().balance(&account).unwrap();
    let id = sim.player().unwrap();
    for week in 1..=8 {
        sim.run_until(SimTime::at(week * 7, 9, 0), true);
        let balance = sim.ledger().balance(&account).unwrap();
        let paid = sim.bookings().iter();
        let paid = paid.filter(|b| b.at >= SimTime::at(week * 7, 8, 0));
        let wage: Money = paid
            .filter(|b| b.purpose == BookingPurpose::Wage(id))
            .map(|b| b.amount)
            .sum();
        println!("Woche {week}: Lohn {wage}, Konto {balance}");
        assert_eq!(wage, Money(26_500), "Woche {week}");
        assert!(balance > Money::ZERO, "Woche {week}");
    }
    let end = sim.ledger().balance(&account).unwrap();
    println!("Konto {start} → {end}");
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}
