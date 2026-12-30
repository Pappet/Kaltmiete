//! Freizeit der Untätigen (Issue #246, Notiz 0067): Wo stehen Bewohner, die gerade
//! nichts zu tun haben, und wie lange am selben Ort?
//!
//! Mit `debug_assertions` ignoriert. CI führt den Test im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test freizeit -- --nocapture

use city_content::{PlaceCategory, Registry, ScenarioDef};
use city_core::{AgentId, PlaceId, SimTime};
use city_headless::{RunConfig, build_world};
use city_sim::components::Agent;
use city_sim::{
    ActiveInteraction, BlockKind, CurrentTask, DayPlans, KnownPlaces, Location, PlaceIndex,
    TaskEventKind, object_id,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Abstand der Stichproben in Spielminuten.
const STEP: u64 = 5;

fn registry() -> Registry {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load_dir(&root).unwrap()
}

/// Untätige Zeit außerhalb der Schicht über alle Bewohner.
#[derive(Debug, Default)]
struct Idle {
    /// Stichproben je Art des Orts.
    by_kind: BTreeMap<String, u64>,
    total: u64,
    /// Längste Zeit am Stück untätig am selben Ort außer Haus, in Minuten.
    longest_away: (u64, String),
    /// Stehzeiten am selben Ort außer Haus über drei Stunden.
    away_over_3h: u64,
    /// Meiste Untätige zugleich je Ort außer Haus.
    crowd: BTreeMap<String, usize>,
    /// Stichproben in Freizeitblöcken je Beschäftigung, auch unterwegs dorthin.
    leisure: BTreeMap<&'static str, u64>,
    /// Begonnene Gänge je Task `pastime.*`.
    outings: BTreeMap<String, u64>,
    /// Bewohner und Beschäftigungen, die sie in ihrer Freizeit begonnen haben.
    variety: BTreeMap<AgentId, BTreeSet<String>>,
    /// Längster Gang am Stück, in dem niemand neu entscheidet, in Ticks.
    longest_outing: u64,
    /// Benutzungen im Waschraum für alle, je Interaktion.
    washroom: BTreeMap<String, u64>,
    /// Benutzungen derselben Interaktionen überall.
    washing: BTreeMap<String, u64>,
}

fn observe(registry: &Registry, seed: u64, days: u64) -> Idle {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/mini_14_tage.ron");
    let config = RunConfig {
        seed,
        days,
        ..RunConfig::from_scenario(&ScenarioDef::load(&path).unwrap())
    };
    let (mut sim, _) = build_world(&config, registry).unwrap();
    let residents = sim
        .world()
        .resource::<city_sim::scheduler::AgentIndex>()
        .0
        .len() as u64;
    let mut seen = Idle::default();
    let washroom = ["community_faucet", "community_shower"].map(|key| object_id("mini", key));
    let mut begun: BTreeMap<AgentId, SimTime> = BTreeMap::new();
    let mut standing: BTreeMap<AgentId, (PlaceId, u64)> = BTreeMap::new();
    for step in 1..=days * 24 * 60 / STEP {
        let now = SimTime::from_ticks(step * STEP * SimTime::TICKS_PER_MINUTE);
        sim.run_until(now, true);
        let world = sim.world();
        let places = world.resource::<PlaceIndex>();
        let mut crowd: BTreeMap<String, usize> = BTreeMap::new();
        for (&id, &entity) in &world.resource::<city_sim::scheduler::AgentIndex>().0 {
            let here = world.get::<Location>(entity).map(|l| l.place);
            let block = world.get::<DayPlans>(entity).and_then(|p| p.block_at(now));
            let block = block.map(|b| b.kind);
            let working = block == Some(BlockKind::Work);
            let leisure = block == Some(BlockKind::Leisure);
            let task = world.get::<CurrentTask>(entity);
            let outing = task.map(|t| t.task_id.as_str()).unwrap_or_default();
            if leisure && outing.starts_with("pastime.") {
                let on_the_way = if outing == "pastime.walk" {
                    "spazieren"
                } else {
                    "unterwegs"
                };
                *seen.leisure.entry(on_the_way).or_default() += 1;
            }
            let idle = world.get::<Agent>(entity).is_some()
                && world.get::<CurrentTask>(entity).is_none()
                && world.get::<ActiveInteraction>(entity).is_none();
            let (Some(here), true, false) = (here, idle, working) else {
                standing.remove(&id);
                continue;
            };
            let meta = places.meta(here).unwrap();
            let unit = |p: PlaceId| places.meta(p).and_then(|m| m.unit_id.clone());
            let home = world.get::<KnownPlaces>(entity).and_then(|k| k.home);
            let at_home =
                home.is_some_and(|h| h == here || (unit(h).is_some() && unit(h) == unit(here)));
            let kind = match meta.category {
                _ if at_home => "zuhause".to_owned(),
                PlaceCategory::Outdoor(_) => "draussen".to_owned(),
                _ => meta.kind.clone(),
            };
            if leisure {
                let what = match kind.as_str() {
                    "zuhause" => "zuhause",
                    "draussen" => "spazieren",
                    "kiosk" => "kiosk",
                    _ => "sonst",
                };
                *seen.leisure.entry(what).or_default() += 1;
            }
            seen.total += 1;
            *seen.by_kind.entry(kind).or_default() += 1;
            let since = standing.entry(id).or_insert((here, step));
            if since.0 != here {
                *since = (here, step);
            }
            if !at_home {
                *crowd.entry(meta.key.clone()).or_default() += 1;
                let minutes = (step - since.1) * STEP;
                if minutes > seen.longest_away.0 {
                    seen.longest_away = (minutes, format!("{} an {} um {now}", id.raw(), meta.key));
                }
                if minutes == 180 {
                    seen.away_over_3h += 1;
                }
            }
        }
        for event in sim.drain_task_events() {
            if let (TaskEventKind::Arrived { .. }, Some(object), Some(what)) =
                (&event.kind, event.object_id, &event.interaction_id)
                && (what.starts_with("faucet.") || what == "shower.use")
            {
                *seen.washing.entry(what.clone()).or_default() += 1;
                if washroom.contains(&object) {
                    *seen.washroom.entry(what.clone()).or_default() += 1;
                }
            }
            if !event.task_id.starts_with("pastime.") {
                continue;
            }
            match event.kind {
                TaskEventKind::Started { .. } => {
                    begun.insert(event.agent, event.at);
                    let kinds = seen.variety.entry(event.agent).or_default();
                    kinds.insert(event.task_id.clone());
                    *seen.outings.entry(event.task_id).or_default() += 1;
                }
                TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
                    let took = event.at - begun.remove(&event.agent).unwrap();
                    seen.longest_outing = seen.longest_outing.max(took);
                }
                _ => {}
            }
        }
        for (place, n) in crowd {
            let most = seen.crowd.entry(place).or_default();
            *most = (*most).max(n);
        }
    }
    let hours = seen.total as f64 * STEP as f64 / 60.0 / (residents * days) as f64;
    println!("Seed {seed}, {days} Tage: untätig {hours:.2} h je Bewohner und Tag");
    for (kind, n) in &seen.by_kind {
        println!("  {kind}: {:.1} %", *n as f64 / seen.total as f64 * 100.0);
    }
    let leisure: u64 = seen.leisure.values().sum();
    for (what, n) in &seen.leisure {
        println!(
            "  Freizeit {what}: {:.1} %",
            *n as f64 / leisure as f64 * 100.0
        );
    }
    println!("  Gänge: {:?}", seen.outings);
    println!("  Waschraum: {:?} von {:?}", seen.washroom, seen.washing);
    println!("  am längsten außer Haus: {:?}", seen.longest_away);
    println!("  über 3 h am selben Ort außer Haus: {}", seen.away_over_3h);
    println!("  meiste zugleich: {:?}", seen.crowd);
    seen
}

/// Untätige verteilen sich: Die meiste Freizeit sind sie zu Hause, daneben spazieren sie und
/// stehen ab und zu im Kiosk. Niemand steht lange herum, und nirgends drängt es sich. Vor
/// Issue #246 waren es 21 bis 25 % im Kiosk, dort bis zu 11 zugleich und bis zu vier Stunden
/// am Stück, und 3 bis 5 % draußen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn untaetige_verteilen_sich() {
    let registry = registry();
    let limit = registry.balance.pastime.max_per_shop as usize;
    for seed in 1..=3 {
        let seen = observe(&registry, seed, 14);
        let total: u64 = seen.leisure.values().sum();
        let share = |what: &str| {
            let n = seen.leisure.get(what).copied().unwrap_or(0);
            n as f64 / total as f64
        };
        assert!(share("zuhause") > 0.5, "Seed {seed}: {:?}", seen.leisure);
        assert!(share("spazieren") > 0.1, "Seed {seed}: {:?}", seen.leisure);
        let kiosk = share("kiosk");
        assert!((0.02..0.1).contains(&kiosk), "Seed {seed}: {kiosk}");
        // Einer darf nach dem Bezahlen noch dazukommen, bis er wieder geht.
        let crowd = seen.crowd.get("kiosk_shop").copied().unwrap_or(0);
        assert!(crowd <= limit + 1, "Seed {seed}: {crowd}");
        assert!(seen.longest_away.0 <= 90, "{:?}", seen.longest_away);
        let minutes = seen.longest_outing / SimTime::TICKS_PER_MINUTE;
        println!("  längster Gang am Stück: {minutes} min");
        assert!(minutes <= 15, "Seed {seed}: {minutes} min");
        let all = seen.variety.values().filter(|kinds| kinds.len() == 3);
        let all = all.count();
        println!("  alle drei Beschäftigungen: {all} Bewohner");
        assert!(all >= 15, "Seed {seed}: {all}");
        // Der Waschraum hilft, aber niemand zieht seinetwegen aus dem eigenen Bad aus.
        for (what, &n) in &seen.washroom {
            assert!(
                n * 100 <= seen.washing[what] * 15,
                "Seed {seed}: {what} {n}"
            );
        }
    }
}
