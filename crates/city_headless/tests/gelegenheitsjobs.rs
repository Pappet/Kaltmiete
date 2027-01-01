//! Gelegenheitsjobs vom Schwarzen Brett (Issue #170, Notiz 0064), acht Tage im Autopilot auf
//! den Seeds 1–3: ohne Stelle, mit der Stelle in der Bäckerei, und zum Vergleich ein Spieler,
//! der nichts annimmt. Dazu voller Lauf gegen Ereignissprung.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test gelegenheitsjobs -- --nocapture

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{FlowCategory, Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::economy::{AccountId, BookingPurpose, Party};
use city_sim::goods::Items;
use city_sim::player::{GigWork, MessageKind};
use city_sim::population::object_id;
use city_sim::scheduler::AgentIndex;
use std::collections::BTreeSet;
use std::path::PathBuf;

const WAGE: Money = Money(2_000);
/// So lange liegt seine Hygiene höchstens am Stück unter 10. Ohne Jobs sind es auf den Seeds
/// 1–12 bis 60 min. Als der Job noch vor dem Waschen kam, waren es bis 250.
const MAX_DIRTY: u64 = 60 * SimTime::TICKS_PER_MINUTE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    /// Ohne Stelle, im Autopilot. Es ist auch keine offen.
    Gigs,
    /// Dazu die Stelle in der Bäckerei.
    WithJob,
    /// Er tut nichts, alles bleibt hängen.
    Idle,
}

fn scenario(seed: u64, case: Case) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let path = root.join("scenarios/gelegenheitsjobs_8_tage.ron");
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    let player = scenario.player.as_mut().unwrap();
    player.autopilot = case != Case::Idle;
    if case == Case::WithJob {
        player.job = Some("bakery".into());
    } else {
        // Sonst bewürbe er sich im Autopilot (Notiz 0065). Ohne ihn arbeiten die Bäcker, was
        // sie immer arbeiten.
        for business in registry.businesses.values_mut() {
            business.openings.clear();
        }
        for expectation in &mut scenario.expectations {
            if let Expectation::ShiftAttendance { roles, .. } = expectation {
                roles.clear();
            }
        }
    }
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Was am Brett hing: Tag, Art und Ort.
type Posted = BTreeSet<(u64, String)>;

#[derive(Debug, Default)]
struct Week {
    posted: Posted,
    /// Lohn aus der Außenwelt und von Eigentümern, je mit Tag.
    crates: Vec<(u64, Money)>,
    repairs: Vec<(u64, Money)>,
    /// Tage, an denen ein Handwerker den Wasserhahn repariert hat.
    craft: Vec<u64>,
    /// Einkäufe des Haushalts in den ersten sieben Tagen.
    food: Money,
    benefit: Vec<Money>,
    wages: Vec<Money>,
    warned: bool,
    /// Längste Zeit am Stück mit Hygiene unter 10, in Ticks.
    dirty: u64,
    hash: String,
}

fn observe(config: &RunConfig, registry: &Registry) -> Week {
    let mut sim = build_world(config, registry).unwrap().0;
    let id = sim.player().unwrap();
    let account = AccountId::Household(sim.player_household().unwrap());
    let faucet = object_id("mini", "b_flat_5_faucet");
    let mut week = Week::default();
    let end = SimTime::at(config.days, 0, 0);
    let mut dirty_since = None;
    while sim.now() < end {
        sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        if sim.needs_now(entity).unwrap().values["hygiene"] < 10.0 {
            let since = *dirty_since.get_or_insert(sim.now());
            week.dirty = week.dirty.max(sim.now() - since);
        } else {
            dirty_since = None;
        }
        for gig in sim.player_gigs() {
            let kind = match gig.work {
                GigWork::Crates { shop, .. } => format!("Kisten {shop:?}"),
                GigWork::Repair { object, .. } => format!("Reparatur {object:?}"),
                GigWork::Shift { .. } => panic!("hier fällt kein Personal aus"),
            };
            week.posted.insert((sim.now().day(), kind));
        }
    }
    for b in sim.bookings().iter() {
        let to_him = b.to == Party::Account(account.clone());
        let by_him = b.from == Party::Account(account.clone());
        match &b.purpose {
            BookingPurpose::Gig => {
                assert!(to_him, "{b:?}");
                if b.from == Party::OutsideWorld(FlowCategory::OddJobs) {
                    week.crates.push((b.at.day(), b.amount));
                } else {
                    week.repairs.push((b.at.day(), b.amount));
                }
            }
            BookingPurpose::Repair { object, .. } if *object == faucet => {
                week.craft.push(b.at.day());
            }
            BookingPurpose::Purchase { .. } if by_him && b.at.day() < 7 => week.food += b.amount,
            BookingPurpose::SocialBenefit if to_him => week.benefit.push(b.amount),
            BookingPurpose::Wage(agent) if *agent == id => week.wages.push(b.amount),
            _ => {}
        }
    }
    week.warned = sim.player_messages().any(|m| {
        matches!(
            m.kind,
            MessageKind::Warning { .. } | MessageKind::Dismissal { .. }
        )
    });
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    let items = sim.world().resource::<Items>();
    for good in registry.goods.keys() {
        assert_eq!(items.conservation_gap(good), 0, "{good}");
    }
    week.hash = format!("{:016x}", sim.state_hash());
    week
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn eine_woche_am_brett() {
    let mut repaired = 0;
    for seed in 1..=3 {
        let [gigs, with_job, idle] = [Case::Gigs, Case::WithJob, Case::Idle].map(|case| {
            let (config, registry) = scenario(seed, case);
            let week = observe(&config, &registry);
            println!("Seed {seed}, {case:?}: {week:?}");
            let report = run(&config, &registry).unwrap();
            assert!(report.violations.is_empty(), "{:?}", report.violations);
            assert_eq!(report.days.last().unwrap().hash, week.hash, "{case:?}");
            // Eigene Zeile im Report, an jedem Tag höchstens ein Aushang des Großhandels.
            for (day, stats) in report.days.iter().enumerate() {
                let inflow = stats.money.inflows.get("gelegenheitsjobs");
                let inflow = inflow.copied().unwrap_or_default();
                let paid = week.crates.iter().filter(|(d, _)| *d == day as u64);
                assert_eq!(inflow, paid.map(|(_, wage)| *wage).sum::<Money>());
                assert!(inflow <= WAGE, "Seed {seed}, Tag {day}: {inflow}");
            }
            week
        });

        // An jedem Öffnungstag hängt etwas; Tag 6 ist ein Sonntag.
        for week in [&gigs, &with_job, &idle] {
            for day in [0, 1, 2, 3, 4, 5, 7] {
                let crates = week.posted.iter();
                let mut crates = crates.filter(|(d, kind)| *d == day && kind.starts_with("Kisten"));
                assert!(crates.next().is_some(), "Seed {seed}, Tag {day}");
            }
        }

        // Den Wasserhahn repariert genau einer: er oder ein Handwerker.
        for week in [&gigs, &with_job, &idle] {
            assert_eq!(week.repairs.len() + week.craft.len(), 1, "Seed {seed}");
        }

        // Er wäscht sich trotz der Jobs, und keine Annahme bleibt liegen.
        for week in [&gigs, &with_job] {
            let minutes = week.dirty / SimTime::TICKS_PER_MINUTE;
            println!("Seed {seed}: Hygiene höchstens {minutes} min unter 10");
            assert!(week.dirty <= MAX_DIRTY, "Seed {seed}: {minutes} min");
            assert!(week.crates.len() + week.repairs.len() >= 7, "Seed {seed}");
        }

        // Ohne Stelle verdient er in sieben Tagen mehr, als er für Essen ausgibt.
        let sum = |paid: &[(u64, Money)]| {
            let week = paid.iter().filter(|(day, _)| *day < 7);
            week.map(|(_, wage)| *wage).sum::<Money>()
        };
        let earned = sum(&gigs.crates) + sum(&gigs.repairs);
        println!("Seed {seed}: verdient {earned}, eingekauft {}", gigs.food);
        assert!(earned >= gigs.food, "Seed {seed}: {earned} < {}", gigs.food);
        assert!(gigs.food.is_positive());
        for (_, wage) in gigs.crates.iter().chain(&gigs.repairs) {
            assert_eq!(*wage, WAGE);
        }
        // Auch der Handwerker kann schneller sein.
        repaired += gigs.repairs.len();
        assert!(idle.crates.is_empty() && idle.repairs.is_empty());

        // Die Jobs mindern die Sozialleistung nicht.
        assert_eq!(gigs.benefit, idle.benefit, "Seed {seed}");
        assert_eq!(gigs.benefit.len(), 1);

        // Mit Stelle geht die Schicht vor: voller Lohn, keine Verwarnung, und trotzdem Jobs.
        assert!(!with_job.warned, "Seed {seed}");
        let wages = with_job.wages.iter().copied().sum::<Money>();
        assert!(wages >= Money(26_000), "Seed {seed}: {wages}");
        assert!(!with_job.crates.is_empty(), "Seed {seed}: keine Zeit");
    }
    // Wer zuerst am Wasserhahn ist, entscheidet sich am ersten Morgen: Auf den Seeds 1–24 war
    // er es 13-mal, vor der Freizeit der Bewohner (Notiz 0067) 8-mal.
    for seed in 4..=12 {
        if repaired == 0 {
            let (config, registry) = scenario(seed, Case::Gigs);
            repaired += observe(&config, &registry).repairs.len();
        }
    }
    assert!(repaired > 0, "nie repariert");
}

/// Voller Lauf gleich Ereignissprung, jede Stunde verglichen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_sprung() {
    for case in [Case::Gigs, Case::WithJob] {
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
