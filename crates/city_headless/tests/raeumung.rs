//! Räumung und Rückweg des Spielers (Issue #171, Notiz 0070, Kriterium 8):
//! `raeumung_spieler.ron` auf den Seeds 1–3. Erst zahlt er nicht und wird geräumt, dann führt
//! ihn der Autopilot ohne Geld, ohne Sozialleistung und ohne Stelle zurück in die Wohnung.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test raeumung -- --nocapture

use city_content::{Registry, ScenarioDef};
use city_core::{ContractId, Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::economy::{AccountId, BookingPurpose, Party};
use city_sim::goods::{Items, world_invariant_violations};
use city_sim::player::MessageKind;
use city_sim::rent::{Contract, EndCause, RentEventKind};
use city_sim::{ActiveInteraction, Location, PlaceIndex, SimWorld, scheduler::AgentIndex};
use std::collections::BTreeMap;
use std::path::PathBuf;

const RENT: Money = Money(12_425);
const DEPOSIT: Money = Money(21_300);
/// Spieltag der Räumung, ab 0 gezählt, um 08:00.
const EVICTION: SimTime = SimTime::at(28, 8, 0);
/// Spätestens so viele Tage danach hat er wieder einen Vertrag (Issue #171).
const BACK_WITHIN: u64 = 28;
/// So lange dürfen Hunger, Durst, Energie, Blase und Hygiene auf dem Rückweg am Stück bei 0
/// stehen. Er beginnt ihn mit allen bei 0, denn vier Wochen lang tat er nichts.
const MAX_EMPTY_HOURS: f64 = 12.0;
/// Spaß und Gesellschaft dürfen länger leer sein, aber keine Woche am Stück.
const MAX_DULL_HOURS: f64 = 7.0 * 24.0;

fn scenario(seed: u64) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/raeumung_spieler.ron")).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Was auf dem Weg geschah.
#[derive(Debug, Default)]
struct Way {
    /// Mahnstufen mit dem Zeitpunkt.
    chain: Vec<(SimTime, &'static str)>,
    /// Ende des ersten Vertrags: Rückstand, aus der Kaution, erstattet, abgeschrieben.
    settled: Option<[Money; 4]>,
    /// Beginn des neuen Vertrags.
    back: Option<Contract>,
    /// Stunden Schlaf je Ort zwischen Räumung und Wiedereinzug.
    slept: BTreeMap<String, f64>,
    /// Längste Zeit am Stück bei 0 je Bedürfnis zwischen Räumung und Wiedereinzug, in Stunden.
    empty: BTreeMap<String, f64>,
    /// Buchungen seiner Kasse in dieser Zeit nach Zweck.
    money: BTreeMap<&'static str, Money>,
    /// Essfertige Portionen: erhalten und gegessen.
    meals: (u64, u64),
    messages: Vec<&'static str>,
    hash: String,
}

fn observe(config: &RunConfig, registry: &Registry) -> Way {
    const STEP: u64 = 5 * SimTime::TICKS_PER_MINUTE;
    let mut sim = build_world(config, registry).unwrap().0;
    let id = sim.player().unwrap();
    let household = sim.player_household().unwrap();
    let account = AccountId::Household(household);
    let first = sim.contracts().of_tenant(household).unwrap().clone();
    let entity = |sim: &SimWorld| sim.world().resource::<AgentIndex>().0[&id];
    let mut way = Way::default();
    let mut streak: BTreeMap<String, f64> = BTreeMap::new();
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        sim.run_until(sim.now() + STEP, true);
        for event in sim.drain_rent_events() {
            if event.contract == first.id {
                note(&mut way, event.at, &event.kind);
            }
        }
        let contract = sim.contracts().of_tenant(household);
        if way.back.is_none() && sim.now() > EVICTION {
            way.back = contract.cloned();
        }
        // Er bleibt im Viertel, an genau einem Ort.
        assert_eq!(sim.player(), Some(id));
        assert_eq!(sim.player_homeless(), contract.is_none());
        let homeless = sim.player_homeless();
        for booking in sim.drain_bookings() {
            let homeless = booking.at >= EVICTION && way.back.is_none();
            let own = Party::Account(account.clone());
            let amount = match booking.amount {
                _ if booking.result.is_err() || !homeless && booking.at != back_at(&way) => {
                    continue;
                }
                amount if booking.to == own => amount,
                amount if booking.from == own => Money::ZERO - amount,
                _ => continue,
            };
            *way.money.entry(purpose(&booking.purpose)).or_default() += amount;
        }
        let hours = STEP as f64 / SimTime::TICKS_PER_HOUR as f64;
        if homeless {
            let world = sim.world();
            let here = world.get::<Location>(entity(&sim)).unwrap().place;
            let active = world.get::<ActiveInteraction>(entity(&sim));
            if active.is_some_and(|a| a.interaction_id == "bed.sleep") {
                let places = world.resource::<PlaceIndex>();
                let key = places.meta(here).unwrap().key.clone();
                *way.slept.entry(key).or_default() += hours;
            }
            for (need, value) in sim.player_needs().unwrap().values {
                let streak = streak.entry(need.clone()).or_default();
                *streak = if value > 0.0 { 0.0 } else { *streak + hours };
                let longest = way.empty.entry(need).or_default();
                *longest = longest.max(*streak);
            }
        }
        if sim.now().tick_of_day() == 0 {
            assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
            let items = sim.world().resource::<Items>();
            for good in registry.goods.keys() {
                assert_eq!(items.conservation_gap(good), 0, "{good} um {}", sim.now());
            }
            assert_eq!(world_invariant_violations(sim.world()), [""; 0]);
        }
    }
    let items = sim.world().resource::<Items>().counters();
    let created = items
        .created
        .iter()
        .filter(|((good, _), _)| good == "ready_meal");
    way.meals.0 = created.map(|(_, n)| n).sum();
    way.meals.1 = items.consumed.get("ready_meal").copied().unwrap_or(0);
    way.messages = (sim.player_messages())
        .filter_map(|m| match m.kind {
            MessageKind::Reminder { .. } => Some("Mahnung"),
            MessageKind::SecondReminder { .. } => Some("zweite Mahnung"),
            MessageKind::Termination { .. } => Some("Kündigung"),
            MessageKind::Eviction { .. } => Some("Räumung"),
            MessageKind::Stored { .. } => Some("eingelagert"),
            MessageKind::MovedIn { .. } => Some("eingezogen"),
            _ => None,
        })
        .collect();
    way.hash = format!("{:016x}", sim.state_hash());
    way
}

fn back_at(way: &Way) -> SimTime {
    way.back.as_ref().map_or(SimTime::ZERO, |c| c.start)
}

fn purpose(purpose: &BookingPurpose) -> &'static str {
    match purpose {
        BookingPurpose::Gig => "Jobs",
        BookingPurpose::Purchase { .. } => "Einkäufe",
        BookingPurpose::DepositPayout => "Pfand",
        BookingPurpose::RentDepositPaid { .. } => "Kaution",
        BookingPurpose::Rent { .. } => "Miete",
        BookingPurpose::RentDepositRefund { .. } => "Kaution zurück",
        other => panic!("unerwartete Buchung {other:?}"),
    }
}

fn note(way: &mut Way, at: SimTime, kind: &RentEventKind) {
    let stage = match kind {
        RentEventKind::Charged { charge, paid, .. } => {
            assert_eq!((charge.total(), *paid), (RENT, Money::ZERO));
            "Miete"
        }
        RentEventKind::Reminder { .. } => "Mahnung",
        RentEventKind::SecondReminder { fee, .. } => {
            assert_eq!(*fee, RENT.percent(5));
            "zweite Mahnung"
        }
        RentEventKind::Terminated { eviction_at, .. } => {
            assert_eq!(*eviction_at, EVICTION);
            "Kündigung"
        }
        RentEventKind::Ended {
            cause: EndCause::Eviction,
            arrears,
            from_deposit,
            refund,
            written_off,
            ..
        } => {
            way.settled = Some([*arrears, *from_deposit, *refund, *written_off]);
            "Räumung"
        }
        other => panic!("unerwartet: {other:?}"),
    };
    way.chain.push((at, stage));
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn geraeumt_und_zurueck() {
    // Eine längere Probe: `RAEUMUNG_SEEDS=12`.
    let seeds = std::env::var("RAEUMUNG_SEEDS").map_or(3, |n| n.parse().unwrap());
    for seed in 1..=seeds {
        let (config, registry) = scenario(seed);
        let way = observe(&config, &registry);
        println!("Seed {seed}: {way:?}");

        // Erster Teil: die Kette mit den Fristen aus #55.
        let at = |day| SimTime::at(day, 8, 0);
        let chain = [
            (at(7), "Miete"),
            (at(8), "Mahnung"),
            (at(14), "zweite Mahnung"),
            (at(14), "Miete"),
            (at(21), "Kündigung"),
            (at(21), "Miete"),
            (EVICTION, "Räumung"),
        ];
        assert_eq!(way.chain, chain, "Seed {seed}");
        let arrears = RENT.times(3) + RENT.percent(5);
        let settled = [arrears, DEPOSIT, Money::ZERO, arrears - DEPOSIT];
        assert_eq!(way.settled, Some(settled), "Seed {seed}");

        // Zweiter Teil: zurück in dieselbe Wohnung, Kaution und erste Woche auf den Cent.
        let back = way.back.as_ref().expect("wieder ein Mietvertrag");
        let days = (back.start - EVICTION) as f64 / SimTime::TICKS_PER_DAY as f64;
        println!("Seed {seed}: nach {days:.1} Tagen zurück");
        assert!(days <= BACK_WITHIN as f64, "Seed {seed}: {days:.1} Tage");
        assert_eq!(back.unit.0, "mini/a_flat_2");
        assert_ne!(back.id, ContractId(0));
        assert_eq!(way.money["Kaution"], Money::ZERO - DEPOSIT);
        assert_eq!(way.money["Miete"], Money::ZERO - RENT);

        // Er schläft nur in der Notunterkunft und isst von der Tafel.
        let slept: Vec<&str> = way.slept.keys().map(String::as_str).collect();
        assert_eq!(slept, ["shelter_dorm"], "Seed {seed}");
        assert!(way.meals.1 > 20, "Seed {seed}: {:?}", way.meals);
        for need in ["hunger", "thirst", "energy", "bladder", "hygiene"] {
            let hours = way.empty[need];
            assert!(hours <= MAX_EMPTY_HOURS, "Seed {seed}: {need} {hours} h");
        }
        for need in ["fun", "social"] {
            let hours = way.empty[need];
            assert!(hours <= MAX_DULL_HOURS, "Seed {seed}: {need} {hours} h");
        }
        assert_eq!(
            way.messages,
            [
                "Mahnung",
                "zweite Mahnung",
                "Kündigung",
                "Räumung",
                "eingelagert",
                "eingezogen"
            ],
            "Seed {seed}"
        );

        let report = run(&config, &registry).unwrap();
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert_eq!(report.days.last().unwrap().hash, way.hash, "Seed {seed}");
    }
}

/// Voller Lauf gleich Ereignissprung: Tick für Tick rund um die Räumung, dann stündlich.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_sprung() {
    let (config, registry) = scenario(2);
    let [mut full, mut fast] = [(); 2].map(|()| build_world(&config, &registry).unwrap().0);
    let minute = SimTime::TICKS_PER_MINUTE;
    let before = SimTime::at(28, 7, 55);
    fast.run_until(before, true);
    full.run_until(before, false);
    for tick in 0..10 * minute {
        let at = before + tick;
        full.run_until(at, false);
        fast.run_until(at, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{at}");
    }
    for hour in 1..=(config.days - 29) * 24 {
        let at = EVICTION + 5 * minute + hour * SimTime::TICKS_PER_HOUR;
        full.run_until(at, false);
        fast.run_until(at, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{at}");
    }
}
