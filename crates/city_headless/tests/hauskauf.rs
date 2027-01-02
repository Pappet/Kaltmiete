//! Hauskauf (M5, Notiz 0093): `hauskauf_29_tage.ron` auf den Seeds 1–3. Der Spieler kauft
//! Haus C und lebt danach vier Zahltage lang im Autopilot. Alle Beträge kommen aus den
//! Buchungen und müssen auf den Cent stimmen, auch im vollen Lauf ohne Ereignissprung.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test hauskauf -- --nocapture

use city_content::{Registry, ScenarioDef};
use city_core::{FlowCategory, Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::economy::{AccountId, BookingPurpose, Party};
use city_sim::objects::ObjectState;
use city_sim::{ObjectIndex, SimWorld, object_id, player::MessageKind};
use std::collections::BTreeMap;
use std::path::PathBuf;

const PAYDAYS: u32 = 4;

fn scenario(seed: u64) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root.join("scenarios/hauskauf_29_tage.ron")).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Was zwischen dem Kauf und dem Ende geschah.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sums {
    /// Mieten aus Haus C nach Empfänger.
    rents: BTreeMap<AccountId, Money>,
    /// Alles an den Verkäufer und alles von ihm.
    to_seller: Money,
    from_seller: Money,
    hash: u64,
}

fn observe(config: &RunConfig, registry: &Registry, fast: bool) -> (SimWorld, Sums) {
    let mut sim = build_world(config, registry).unwrap().0;
    let seller = AccountId::owner("mini", "landlord_c");
    let mut sums = Sums::default();
    let mut units = BTreeMap::new();
    for contract in sim.contracts().active.values() {
        units.insert(contract.id, contract.unit.0.clone());
    }
    sim.drain_bookings();
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        sim.run_until((sim.now() + SimTime::TICKS_PER_DAY).min(end), fast);
        let bookings = sim.drain_bookings();
        for booking in bookings.iter().filter(|b| b.result.is_ok()) {
            if let (BookingPurpose::Rent { contract, .. }, Party::Account(to)) =
                (&booking.purpose, &booking.to)
                && units[contract].starts_with("mini/c_")
            {
                *sums.rents.entry(to.clone()).or_default() += booking.amount;
            }
            let party = Party::Account(seller.clone());
            if booking.to == party {
                sums.to_seller += booking.amount;
            }
            if booking.from == party {
                sums.from_seller += booking.amount;
            }
        }
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    }
    sums.hash = sim.state_hash();
    (sim, sums)
}

/// Der Kaufpreis fließt auf den Cent an den Verkäufer, jede Miete aus Haus C an den Spieler,
/// Steuer und Nebenkosten zur Stadt. Andere Häuser behalten ihre Eigentümer.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn kauf_und_vier_zahltage() {
    for seed in 1..=3 {
        let (config, registry) = scenario(seed);
        let (sim, sums) = observe(&config, &registry, true);
        let estate = &registry.balance.estate;
        let household = sim.player_household().unwrap();
        let house = sim.player_house().expect("gekauft");

        let rates = estate.weekly_rate.times(PAYDAYS);
        assert_eq!(sums.to_seller, estate.down_payment + rates, "Seed {seed}");
        assert_eq!(sums.from_seller, Money::ZERO, "Seed {seed}");
        assert_eq!(house.owed(), estate.financed() - rates);
        assert_eq!(
            (house.open_rates, house.open_tax),
            (Money::ZERO, Money::ZERO)
        );

        let weekly: Money = sim
            .player_tenants()
            .iter()
            .map(|c| c.cold_rent + c.utilities)
            .sum();
        let mine = BTreeMap::from([(AccountId::Household(household), weekly.times(PAYDAYS))]);
        assert_eq!(sums.rents, mine, "Seed {seed}");
        let outflow = |category| sim.ledger().outflow(category);
        let tax = estate.weekly_tax.times(PAYDAYS);
        assert_eq!(outflow(FlowCategory::PropertyTax), tax);
        assert_eq!(outflow(FlowCategory::ClosingCosts), estate.closing_costs());

        for contract in sim.contracts().active.values() {
            let mine = contract.landlord == AccountId::Household(household);
            assert_eq!(mine, contract.unit.0.starts_with("mini/c_"));
        }
        let mail: Vec<_> = sim.player_messages().map(|m| &m.kind).collect();
        let count = |pick: fn(&&&MessageKind) -> bool| mail.iter().filter(pick).count();
        assert_eq!(count(|k| matches!(k, MessageKind::HouseOffer { .. })), 1);
        assert_eq!(count(|k| matches!(k, MessageKind::HouseRateOpen { .. })), 0);
        println!(
            "Seed {seed}: Kasse {} nach {PAYDAYS} Zahltagen, Mieten {}",
            sim.player_funds().unwrap(),
            weekly.times(PAYDAYS)
        );
    }
}

/// Alle Erwartungen des Szenarios auf den Seeds 1–3, und die Kennzahlen zum Haus stehen nur
/// da, solange es eins gibt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn erwartungen_und_kennzahlen() {
    for seed in 1..=3 {
        let (config, registry) = scenario(seed);
        let report = run(&config, &registry).unwrap();
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {:?}",
            report.violations
        );
        let houses: Vec<_> = (report.days.iter())
            .map(|day| day.player.as_ref().and_then(|p| p.house))
            .collect();
        assert!(houses.iter().skip(1).all(Option::is_some), "{houses:?}");
        let last = houses.last().unwrap().unwrap();
        assert_eq!((last.tenants, last.open), (2, Money::ZERO));
        // Am Tag des Kaufs gehört noch keine Miete dem Spieler, am ersten Zahltag jede.
        let gross = |day: usize, owner: &str| {
            let rent = &report.days[day].rent.gross_by_owner;
            rent.iter()
                .find(|(k, _)| k.contains(owner))
                .map(|(_, &m)| m)
        };
        assert_eq!(gross(7, "landlord_c"), None, "Seed {seed}");
        assert_eq!(gross(7, "spieler"), Some(Money(33_600)), "Seed {seed}");
    }
}

/// Jeder Tick einzeln gerechnet ergibt dasselbe.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn voller_lauf_gleich() {
    let (mut config, registry) = scenario(1);
    config.days = 9;
    let fast = observe(&config, &registry, true).1;
    assert_eq!(fast, observe(&config, &registry, false).1);
}

/// „Heruntergekommen“ gilt am Kauftag noch (Notiz 0106), mit dem Profil „MVP“ an Tag 8 und sonst in
/// der sechsten Woche: Der Verkäufer repariert nur, was ausfällt. Andere Häuser sind in gutem
/// Zustand.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn beim_kauf_ist_haus_c_abgenutzt() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for seed in 1..=8 {
        let mut registry = Registry::load_dir(root.join("content")).unwrap();
        let mut scenario = ScenarioDef::load(root.join("scenarios/mini_56_tage.ron")).unwrap();
        scenario.seed = seed;
        scenario.apply(&mut registry).unwrap();
        let config = RunConfig::from_scenario(&scenario);
        let mut sim = build_world(&config, &registry).unwrap().0;
        let layout = registry.district_layout("mini").unwrap();
        // Zustand in ganzen Punkten, nur was verschleißt.
        let conditions = |sim: &SimWorld, flats: &str| -> Vec<u32> {
            let all = layout.placed_objects().iter();
            let worn = all.filter(|o| o.key.starts_with(flats)).filter(|o| {
                let wear = &registry.objects[&o.object_type].wear;
                wear.per_day > 0.0 || wear.per_use > 0.0
            });
            let world = sim.world();
            worn.map(|o| {
                let entity = world.resource::<ObjectIndex>().0[&object_id("mini", &o.key)];
                world.get::<ObjectState>(entity).unwrap().condition_milli / 1_000
            })
            .collect()
        };
        let mean = |values: &[u32]| values.iter().sum::<u32>() / values.len() as u32;
        for day in [8, 36] {
            sim.run_until(SimTime::at(day - 1, 9, 0), true);
            let (c, b) = (conditions(&sim, "c_flat_"), conditions(&sim, "b_flat_"));
            println!(
                "Seed {seed}, Tag {day}: Haus C {} {c:?}, Haus B {}",
                mean(&c),
                mean(&b)
            );
            assert_eq!(c.len(), 15);
            assert!(mean(&c) <= 50, "Seed {seed}, Tag {day}: {c:?}");
            let low = c.iter().filter(|&&value| value < 50).count();
            assert!(low >= 8, "Seed {seed}, Tag {day}: {c:?}");
            assert!(mean(&b) >= 75, "Seed {seed}, Tag {day}: {b:?}");
        }
    }
}
