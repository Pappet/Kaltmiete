//! Der Spieler sammelt Pfand (Issue #177, Notiz 0081, Kriterium 7): `pfand_spieler.ron` auf den
//! Seeds 1–3. Der Autopilot hebt auf, leert Mülleimer, lagert zu Hause und gibt ab, neben
//! einem Flaschensammler im selben Viertel. Anteil und Ertrag stehen als Erwartung im
//! Szenario; hier stehen die Wege jeder Flasche und die Buchungen.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test pfand_spieler -- --nocapture

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{AgentId, ItemId, Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::goods::empties::EmptiesEventKind;
use city_sim::goods::{ItemLocation, Items, world_invariant_violations};
use city_sim::{AccountId, BookingPurpose, Party, SimWorld, SmartObject};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn content() -> Registry {
    Registry::load_dir(root().join("content")).unwrap()
}

fn scenario(seed: u64) -> (ScenarioDef, RunConfig, Registry) {
    let mut registry = content();
    let mut scenario = ScenarioDef::load(root().join("scenarios/pfand_spieler.ron")).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    (scenario, config, registry)
}

/// 20 bis 30 % des Stundenlohns der Aushilfe, aus dem Content gerechnet.
fn wage_band() -> (Money, Money) {
    let registry = content();
    let mut openings = registry.businesses.values().flat_map(|b| &b.openings);
    let role = &registry.roles[&openings.next().unwrap().role];
    let minutes: i64 = (role.shifts.iter())
        .map(|s| s.days.len() as i64 * i64::from(s.end_minute - s.start_minute))
        .sum();
    let per_hour = |percent: i64| {
        let cents = i64::from(role.weekly_wage) * 100 * percent * 60;
        Money(cents / (100 * minutes))
    };
    (per_hour(20), per_hour(30))
}

/// Wo ein Stück Leergut gerade ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Street,
    Bin,
    Player,
    Home,
    Machine,
    Elsewhere,
}

fn place_of(sim: &SimWorld, player: AgentId, item: ItemId) -> Option<Place> {
    let world = sim.world();
    let item = world.resource::<Items>().get(item)?;
    let own = sim.player_household().map(AccountId::Household);
    Some(match item.location {
        ItemLocation::Carried { agent, .. } if agent == player => Place::Player,
        ItemLocation::Carried { .. } => Place::Elsewhere,
        ItemLocation::Loose { .. } if item.owner == own => Place::Home,
        ItemLocation::Loose { .. } => Place::Street,
        ItemLocation::InObject { object } => {
            let objects = &world.resource::<city_sim::objects::ObjectIndex>().0;
            let object = world.get::<SmartObject>(objects[&object]).unwrap();
            match object.type_id.as_str() {
                "street_trash_can" => Place::Bin,
                "deposit_machine" => Place::Machine,
                _ => Place::Elsewhere,
            }
        }
    })
}

#[derive(Default)]
struct Seen {
    /// Wege einzelner Stücke je Spieltag: von, nach und wie oft.
    moves: BTreeMap<u64, BTreeMap<(Place, Place), u32>>,
    /// Auszahlungen an den Spieler: Zeit, gebuchter Betrag, Pfandwert.
    payouts: Vec<(SimTime, Money, Money)>,
    /// Pfandbuchungen in seine Kasse: Zeit und Betrag.
    bookings: Vec<(SimTime, Money)>,
    collector: Money,
    hash: u64,
}

fn observe(config: &RunConfig, registry: &Registry) -> Seen {
    let (mut sim, _) = build_world(config, registry).unwrap();
    let player = sim.player().unwrap();
    let own = AccountId::Household(sim.player_household().unwrap());
    let empties: Vec<String> = (registry.goods.values())
        .filter(|g| g.deposit > Money::ZERO)
        .map(|g| g.id.clone())
        .collect();
    let mut seen = Seen::default();
    let mut before: BTreeMap<ItemId, Place> = BTreeMap::new();
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        // Kürzer als jeder Griff samt Weg: So geht kein Schritt verloren.
        sim.run_until(sim.now() + 4, true);
        let all: Vec<ItemId> = (sim.world().resource::<Items>().iter())
            .filter(|(_, item)| empties.contains(&item.good))
            .map(|(id, _)| id)
            .collect();
        let now: BTreeMap<ItemId, Place> = (all.into_iter())
            .filter_map(|id| Some((id, place_of(&sim, player, id)?)))
            .collect();
        for (id, &to) in &now {
            if let Some(&from) = before.get(id).filter(|&&from| from != to) {
                let day = seen.moves.entry(sim.now().day()).or_default();
                *day.entry((from, to)).or_default() += 1;
            }
        }
        before = now;
        for event in sim.drain_empties_events() {
            match event.kind {
                EmptiesEventKind::PaidOut {
                    agent,
                    household,
                    amount,
                    value,
                    ..
                } if agent == player => {
                    assert_eq!(household, own);
                    seen.payouts.push((event.at, amount, value));
                }
                EmptiesEventKind::PaidOut { amount, .. } => seen.collector += amount,
                _ => {}
            }
        }
        for booking in sim.drain_bookings() {
            if booking.purpose == BookingPurpose::DepositPayout
                && booking.to == Party::Account(own.clone())
            {
                assert_eq!(booking.result, Ok(()));
                seen.bookings.push((booking.at, booking.amount));
            }
        }
    }
    assert_eq!(world_invariant_violations(sim.world()), [""; 0]);
    seen.hash = sim.state_hash();
    seen
}

/// Abnahme von #177: der ganze Weg an einem einzigen Spieltag, jede Auszahlung auf den Cent,
/// Anteil und Ertrag im Band, und der Sammler verdient auch.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn der_autopilot_sammelt_neben_dem_sammler() {
    let (least, most) = wage_band();
    std::thread::scope(|scope| {
        for seed in 1..=3 {
            scope.spawn(move || {
                let (scenario, config, registry) = scenario(seed);
                let rule = Expectation::PlayerForages {
                    min_share_percent: 40,
                    min_per_hour: least,
                    max_per_hour: most,
                };
                for required in [
                    rule,
                    Expectation::MoneyConservation,
                    Expectation::ItemConservation,
                    Expectation::DepositBacked,
                ] {
                    assert!(scenario.expectations.contains(&required), "{required:?}");
                }
                let report = run(&config, &registry).unwrap();
                assert!(report.violations.is_empty(), "{:?}", report.violations);
                let total = report.foraging.as_ref().unwrap();
                println!(
                    "Seed {seed}: {} von {} Stück ({} %, neu {}), {} in {:.1} h, {} je Stunde, \
                     {} gelagert, Band {least} bis {most}",
                    total.returned,
                    total.returned_by_all,
                    total.share_percent().unwrap(),
                    total.new_empties,
                    total.paid_out,
                    total.minutes as f64 / 60.0,
                    total.per_hour().unwrap(),
                    total.stored
                );

                let seen = observe(&config, &registry);
                let last = report.days.last().unwrap();
                assert_eq!(format!("{:016x}", seen.hash), last.hash, "anderer Lauf");
                let full_day = [
                    (Place::Street, Place::Player),
                    (Place::Bin, Place::Player),
                    (Place::Player, Place::Home),
                    (Place::Home, Place::Player),
                    (Place::Player, Place::Machine),
                ];
                let whole = seen
                    .moves
                    .iter()
                    .find(|(_, moves)| full_day.iter().all(|step| moves.contains_key(step)));
                assert!(
                    whole.is_some(),
                    "Seed {seed}: kein ganzer Tag, {:?}",
                    seen.moves
                );

                let mut paid = Money::ZERO;
                let mut expected = Vec::new();
                for &(at, amount, value) in &seen.payouts {
                    assert!(amount.is_positive(), "Seed {seed}, {at}");
                    assert_eq!(amount, value, "Seed {seed}, {at}");
                    expected.push((at, value));
                    paid += amount;
                }
                assert_eq!(seen.bookings, expected, "Seed {seed}");
                assert_eq!(paid, total.paid_out, "Seed {seed}");
                assert!(seen.collector.is_positive(), "Seed {seed}");
            });
        }
    });
}

/// Der Ereignissprung ändert nichts, auch nicht mit zwei Sammlern.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_lauf_gleich_ereignissprung() {
    let (_, config, registry) = scenario(1);
    let hash = |jump: bool| {
        let (mut sim, _) = build_world(&config, &registry).unwrap();
        sim.run_until(SimTime::at(2, 0, 0), jump);
        sim.state_hash()
    };
    assert_eq!(hash(true), hash(false));
}
