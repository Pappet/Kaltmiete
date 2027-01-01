//! Laufkundschaft mit Getränken (Issue #79) im Viertel `mini`.

use super::super::stock_tests::assert_conserved;
use super::*;
use crate::day_plan::Role;
use crate::goods::{CreateReason, Item};
use crate::objects::ObjectIndex;
use crate::scheduler::{AgentIndex, AgentRng};
use crate::world::SimWorld;
use city_content::{CrateDef, Registry, WalkInDrinksDef};
use city_core::AgentId;
use std::path::Path;

const CRATE: &str = "beer_crate_empty";

fn account() -> AccountId {
    AccountId::business("mini", "kiosk")
}

/// `mini` mit diesen Werten für den Kiosk und ohne Flaschensammler, damit liegen bleibt, was
/// die Laufkundschaft hinterlässt; `edit` ändert den Rest.
fn registry(edit: impl Fn(&mut WalkInDrinksDef)) -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    crate::test_support::without_collector(&mut reg);
    let mut def = WalkInDrinksDef {
        per_hour: [("water", 2), ("lemonade", 2), ("beer", 3)]
            .map(|(good, n)| (good.to_owned(), n))
            .into(),
        drunk_here_permille: 750,
        crate_offer: None,
        place_weights: PlaceWeights {
            tram_stop: 3,
            sidewalk: 2,
            courtyard: 1,
            street: 0,
        },
    };
    edit(&mut def);
    let drinks = &mut reg.balance.businesses.walk_in_drinks;
    drinks.insert("kiosk".into(), def);
    reg
}

fn with_crate(day_permille: u32) -> impl Fn(&mut WalkInDrinksDef) {
    move |def| {
        def.crate_offer = Some(CrateDef {
            good: CRATE.into(),
            day_permille,
        });
    }
}

fn world(reg: &Registry, seed: u64) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    sim.populate_district(reg, "mini").unwrap();
    sim
}

/// Verkauf der Stunde `now`, nur geplant.
fn planned(sim: &SimWorld, now: SimTime) -> Sale {
    let spec = sim.world().resource::<BusinessCatalog>().0[&account()].clone();
    let mut litter = Litter::new(sim.world());
    plan(sim.world(), &spec, &account(), &mut litter, now)
}

fn items(sim: &SimWorld) -> &Items {
    sim.world().resource::<Items>()
}

fn deposit(sim: &SimWorld, good: &str) -> Money {
    sim.world().resource::<GoodsCatalog>().unit_deposit(good)
}

fn key(sim: &SimWorld, room: PlaceId) -> &str {
    &sim.world().resource::<PlaceIndex>().meta(room).unwrap().key
}

fn counters(sim: &SimWorld) -> &crate::business::BusinessCounters {
    &sim.world().resource::<Businesses>().by_account[&account()].counters
}

/// Buchungen der Laufkundschaft mit Getränken: Zeit, Betrag, Zweck.
fn booked(sim: &SimWorld) -> Vec<(SimTime, Money, BookingPurpose)> {
    let ours = [BookingPurpose::WalkInDrinks, BookingPurpose::WalkInDeposit];
    let all = sim.bookings().iter();
    all.filter(|b| ours.contains(&b.purpose))
        .map(|b| {
            assert!(b.result.is_ok());
            assert_eq!(b.to, Party::Account(account()));
            (b.at, b.amount, b.purpose.clone())
        })
        .collect()
}

fn loose(sim: &SimWorld) -> Vec<(PlaceId, Item)> {
    let all = items(sim).iter();
    all.filter_map(|(_, i)| match i.location {
        ItemLocation::Loose { room, .. } => Some((room, i.clone())),
        _ => None,
    })
    .collect()
}

fn departed(sim: &SimWorld, good: &str) -> u64 {
    let key = (good.to_owned(), DepartReason::WalkIn);
    let all = &items(sim).counters().departed;
    all.get(&key).copied().unwrap_or(0)
}

/// Eine Stunde: feste Stückzahl, zwei Buchungen, und jedes Stück hinterlässt
/// Leergut oder verlässt das Viertel.
#[test]
fn an_hour_sells_a_fixed_count() {
    let mut sim = world(&registry(|_| ()), 3);
    let nine = SimTime::at(0, 9, 0);
    sim.run_until(nine, true);
    let (units, sold) = (counters(&sim).walk_in_units.clone(), booked(&sim).len());
    let before = (counters(&sim).clone(), loose(&sim).len());
    sim.drain_empties_events();
    sim.step();
    let c = counters(&sim);
    let hour = [("beer", 3), ("lemonade", 2), ("water", 2)];
    for (good, n) in hour {
        let had = units.get(good).copied().unwrap_or(0);
        assert_eq!(c.walk_in_units[good], had + n, "{good}");
    }
    let catalog = &sim.world().resource::<GoodsCatalog>().goods;
    let price: Money = hour
        .iter()
        .map(|(good, n)| catalog[*good].price.times(*n as u32))
        .sum();
    let paid: Money = hour
        .iter()
        .map(|(good, n)| deposit(&sim, good).times(*n as u32))
        .sum();
    let new = [
        (nine, price, BookingPurpose::WalkInDrinks),
        (nine, paid, BookingPurpose::WalkInDeposit),
    ];
    assert_eq!(booked(&sim)[sold..], new);
    assert_eq!(c.walk_in_revenue - before.0.walk_in_revenue, price);
    assert_eq!(c.deposit.collected - before.0.deposit.collected, paid);

    let left = loose(&sim);
    let gone: u64 = hour.iter().map(|(good, _)| departed(&sim, good)).sum();
    let all: u64 = hour.iter().map(|(good, _)| c.walk_in_units[*good]).sum();
    assert_eq!(left.len() as u64 + gone, all);
    assert!(left.len() > before.1 && gone > 0);
    // Je neuer Flasche zwei Ereignisse für den Report.
    let events = sim.drain_empties_events();
    let news = events.iter().filter(|e| {
        assert_eq!(e.at, nine);
        matches!(&e.kind, EmptiesEventKind::New { buyer, .. } if *buyer == Buyer::WalkIn)
    });
    let lying = EmptiesEventKind::Fate(EmptiesFate::Left);
    let fates = events.iter().filter(|e| e.kind == lying);
    let new = left.len() - before.1;
    assert_eq!((news.count(), fates.count()), (new, new));
    for (_, item) in &left {
        assert_eq!((item.owner.as_ref(), item.qty), (None, 1));
        assert!(item.good.ends_with("_empty"), "{}", item.good);
    }
    assert_conserved(&sim);
    for (good, _) in hour {
        assert_eq!(items(&sim).conservation_gap(good), 0);
        assert_eq!(items(&sim).conservation_gap(&format!("{good}_empty")), 0);
    }
}

/// Verkauft wird höchstens der Bestand. Die letzten Stücke eines Postens gehen
/// einzeln, auch wenn die einen hier getrunken werden und die anderen nicht.
#[test]
fn the_last_pieces_have_mixed_fates() {
    let reg = registry(|def| {
        def.per_hour = [("beer".to_owned(), 100)].into();
        def.drunk_here_permille = 500;
    });
    let mut sim = world(&reg, 3);
    let stock = reg.businesses["kiosk"].offer("beer").unwrap().target;
    let now = sim.now();
    let sale = planned(&sim, SimTime::at(0, 8, 0));
    assert_eq!(sale.units["beer"], u64::from(stock));
    let drunk = |c: &&ItemChange| matches!(c, ItemChange::Consume { .. });
    let here = sale.changes.iter().filter(drunk).count() as u64;
    assert!(here > 0 && here < u64::from(stock), "{here}");
    apply(sim.world_mut(), &account(), sale, now);
    let beer = items(&sim).iter().filter(|(_, i)| i.good == "beer");
    assert_eq!(beer.count(), 0);
    assert_eq!(loose(&sim).len() as u64, here);
    assert_eq!(departed(&sim, "beer"), u64::from(stock) - here);
    assert_eq!(items(&sim).counters().consumed["beer"], here);
    assert_eq!(items(&sim).conservation_gap("beer"), 0);
    assert_eq!(items(&sim).conservation_gap("beer_empty"), 0);
    assert!(items(&sim).check_invariants());
}

/// Orte nur nach Gewicht, jeder kommt vor, und die Häufigkeit folgt dem Gewicht.
/// Derselbe Seed gibt dieselben Orte, ein anderer andere.
#[test]
fn places_follow_their_weights() {
    let reg = registry(|def| def.drunk_here_permille = 1_000);
    let rooms = |seed: u64| {
        let sim = world(&reg, seed);
        let mut rooms: Vec<String> = Vec::new();
        for hour in 0..24 * 60 {
            let sale = planned(&sim, SimTime::at(0, hour, 0));
            for change in &sale.changes {
                if let ItemChange::Create { at, .. } = change {
                    let ItemLocation::Loose { room, pose, .. } = at else {
                        panic!("{at:?}");
                    };
                    let places = sim.world().resource::<PlaceIndex>();
                    let rect = places.meta(*room).unwrap().rect.unwrap();
                    assert!(pose.is_inside(&rect));
                    rooms.push(key(&sim, *room).to_owned());
                }
            }
        }
        rooms
    };
    let seen = rooms(3);
    assert_eq!(seen, rooms(3));
    assert_ne!(seen, rooms(4));
    assert_eq!(seen.len(), 24 * 60 * 7);
    let share = |key: &str| {
        let n = seen.iter().filter(|k| *k == key).count();
        n as f64 / seen.len() as f64
    };
    // Haltestelle 3, fünf Gehwege je 2, zwei Höfe je 1.
    for (key, weight) in [
        ("tram_stop", 3),
        ("sidewalk_a", 2),
        ("sidewalk_e", 2),
        ("backyard", 1),
        ("backyard_east", 1),
        ("main_street", 0),
    ] {
        let want = f64::from(weight) / 15.0;
        assert!((share(key) - want).abs() < 0.02, "{key}: {}", share(key));
    }
}

/// Voller Raum: in seinen Mülleimer, der es fasst; ohne Mülleimer oder mit
/// vollem verlässt das Stück das Viertel. Die Grenzen rechnen mit dem, was
/// dieselbe Runde schon abgelegt hat.
#[test]
fn full_rooms_use_the_bin_and_then_nothing() {
    let edit = |def: &mut WalkInDrinksDef| {
        def.per_hour = [("beer".to_owned(), 12)].into();
        def.drunk_here_permille = 1_000;
        // Nur die Haltestelle, sie hat einen Mülleimer.
        def.place_weights = PlaceWeights {
            tram_stop: 1,
            ..PlaceWeights::default()
        };
    };
    let count = |sale: &Sale| {
        let mut n = [0; 3];
        for change in &sale.changes {
            match change {
                ItemChange::Create {
                    at: ItemLocation::Loose { .. },
                    ..
                } => {
                    n[0] += 1;
                }
                ItemChange::Create { .. } => n[1] += 1,
                ItemChange::DepartPart { .. } => n[2] += 1,
                _ => {}
            }
        }
        n
    };
    let now = SimTime::at(0, 8, 0);
    for (room, total, volume, want) in [
        (40, 400, 40, [12, 0, 0]),
        (5, 400, 40, [5, 7, 0]),
        (40, 5, 40, [5, 7, 0]),
        (5, 400, 3, [5, 3, 4]),
    ] {
        let mut reg = registry(edit);
        reg.balance.items.max_loose_public_room = room;
        reg.balance.items.max_loose_public_total = total;
        let bin = reg.objects.get_mut("street_trash_can").unwrap();
        bin.container.as_mut().unwrap().volume = volume;
        let mut sim = world(&reg, 3);
        let sale = planned(&sim, now);
        assert_eq!(count(&sale), want, "{room} {total} {volume}");
        apply(sim.world_mut(), &account(), sale, now);
        assert_eq!(loose::ownerless_misplaced(sim.world()), 0);
        // Die nächste Runde zählt, was schon liegt; im Regal stehen noch sechs.
        let next = count(&planned(&sim, SimTime::at(0, 9, 0)));
        assert_eq!(next[0], (room.min(total) - want[0]).min(6), "{next:?}");
    }
    // Ohne Mülleimer bleibt nur der Abgang.
    let mut reg = registry(edit);
    reg.balance.items.max_loose_public_room = 5;
    reg.objects.get_mut("street_trash_can").unwrap().container = None;
    let sale = planned(&world(&reg, 3), now);
    assert_eq!(count(&sale), [5, 0, 7]);
}

/// Wie [`registry`]; Bewohner kaufen keine Getränke. Für Rechnungen, die nur die
/// Laufkundschaft kennen.
fn walk_ins_only(edit: impl Fn(&mut WalkInDrinksDef)) -> Registry {
    let mut reg = registry(edit);
    reg.tasks.remove("kiosk.buy_drink").unwrap();
    reg
}

/// Höchstens ein Kasten am Tag, in der Stunde aus den festen Öffnungszeiten;
/// auch wenn der Tagesplan mittags neu gebaut wird. Er bleibt herrenlos stehen,
/// bezahlt mit Pfand.
#[test]
fn one_crate_a_day() {
    let reg = walk_ins_only(|def| {
        with_crate(1_000)(def);
        def.per_hour.clear();
    });
    let mut sim = world(&reg, 3);
    let shopkeeper = {
        let businesses = sim.world().resource::<Businesses>();
        let days = &businesses.by_account[&account()].days;
        *days[&0].duty.keys().next().unwrap()
    };
    let mut hours = Vec::new();
    for day in 0..3 {
        for hour in 0..24 {
            sim.run_until(SimTime::at(day, hour, 1), true);
            crate::business::staff_changed(sim.world_mut(), shopkeeper);
        }
        let sold = counters(&sim).walk_in_units.get(CRATE).copied();
        assert_eq!(sold, Some(day + 1));
        let last = booked(&sim).last().cloned().unwrap();
        assert_eq!(last.1, deposit(&sim, CRATE));
        assert_eq!((last.0.day(), last.2), (day, BookingPurpose::WalkInDeposit));
        hours.push(last.0.hour());
    }
    assert!(hours.iter().any(|h| *h != hours[0]), "{hours:?}");
    // Die Räumfrist ist noch nicht um.
    let crates = loose(&sim);
    assert_eq!(crates.len(), 3);
    let rooms: BTreeSet<&str> = crates.iter().map(|(room, _)| key(&sim, *room)).collect();
    assert!(!rooms.contains("main_street"));
    assert!(crates.iter().all(|(_, i)| i.owner.is_none() && i.qty == 1));
    assert_eq!(items(&sim).conservation_gap(CRATE), 0);
}

/// Der Anteil der Tage mit Kasten folgt `day_permille`, und die Stunde liegt in
/// den Öffnungszeiten; sonntags gibt es keinen.
#[test]
fn crates_follow_seed_and_day() {
    let sim = world(&registry(with_crate(300)), 3);
    let spec = &sim.world().resource::<BusinessCatalog>().0[&account()];
    let hour = |seed: u64, day: u64| {
        let mut rng = business_rng(seed, CRATE_STREAM, SimTime::at(day, 0, 0), &account());
        crate_hour(&mut rng, spec, 300, day)
    };
    let mut days = 0;
    let mut seen = BTreeSet::new();
    for day in 0..7_000 {
        let Some(at) = hour(3, day) else { continue };
        assert!((8..18).contains(&at), "{at}");
        assert_ne!(day % 7, 6, "Sonntag");
        days += 1;
        seen.insert(at);
    }
    assert!((1_700..1_900).contains(&days), "{days}");
    assert_eq!(seen.len(), 10);
}

/// Ohne offenes Kundenfenster kauft niemand: sonntags und wenn der Dienst fehlt.
#[test]
fn a_closed_shop_sells_nothing() {
    let mut sim = world(&registry(with_crate(1_000)), 3);
    // Auch niemand, der einspringen könnte (Notiz 0094).
    let staff: Vec<AgentId> = {
        let world = sim.world();
        let roles = world.resource::<AgentIndex>().0.iter();
        roles
            .filter(|&(_, &e)| {
                let role = world.get::<Role>(e).map(|r| r.role_id.as_str());
                matches!(role, Some("shopkeeper" | "unemployed"))
            })
            .map(|(&id, _)| id)
            .collect()
    };
    sim.run_until(SimTime::at(0, 7, 0), true);
    for id in staff {
        assert!(sim.despawn_agent(id));
    }
    assert_eq!(sim.business_closed_on(&account(), 0), Some(true));
    sim.run_until(SimTime::at(1, 0, 0), true);
    assert_eq!(booked(&sim), []);
    assert!(loose(&sim).is_empty());

    let mut sim = world(&registry(|_| ()), 3);
    sim.run_until(SimTime::at(6, 0, 0), true);
    let saturday = booked(&sim).len();
    // Montag bis Samstag je zehn Stunden mit zwei Buchungen.
    assert_eq!(saturday, 6 * 10 * 2);
    sim.run_until(SimTime::at(7, 0, 0), true);
    assert_eq!(booked(&sim).len(), saturday);
}

/// Der Ereignissprung überspringt keine Stunde: über Ladenschluss, volle Stunden
/// und Leerungstag hinweg derselbe Zustand.
#[test]
fn event_jumps_change_nothing() {
    let reg = registry(with_crate(1_000));
    let mut runs = [true, false].map(|fast| (world(&reg, 5), fast));
    for hour in [9, 18, 24 + 12, 48 + 5] {
        let hashes = runs.each_mut().map(|(sim, fast)| {
            sim.run_until(SimTime::at(0, hour, 0) + 1, *fast);
            sim.state_hash()
        });
        assert_eq!(hashes[0], hashes[1], "Stunde {hour}");
    }
    assert!(!loose(&runs[0].0).is_empty());
}

/// Ein eigener Strom: Mit Laufkundschaft oder ohne ziehen die Bewohner dieselben
/// Zahlen. Eigene Käufe am Kiosk sind aus dem Spiel, sonst hinge der Vergleich
/// an deren Gewichten.
#[test]
fn residents_draw_the_same_numbers() {
    let mut without = walk_ins_only(|_| ());
    without.balance.businesses.walk_in_drinks.clear();
    let state = |reg: &Registry| {
        let mut sim = world(reg, 7);
        sim.run_until(SimTime::at(1, 12, 0), true);
        let agents = sim.world().resource::<crate::scheduler::AgentIndex>();
        let all = agents.0.iter().map(|(id, &entity)| {
            let rng = &sim.world().get::<AgentRng>(entity).unwrap().0;
            (*id, rng.get_word_pos())
        });
        let all: Vec<(AgentId, u128)> = all.collect();
        (all, loose(&sim).len())
    };
    let (with, bottles) = state(&walk_ins_only(with_crate(1_000)));
    let (plain, none) = state(&without);
    assert_eq!(with, plain);
    assert!(bottles > 0 && none == 0);
}

/// Getränke und Leergut der Laufkundschaft bleiben durch Pfand gedeckt.
#[test]
fn walk_in_deposit_stays_backed() {
    let mut sim = world(&walk_ins_only(with_crate(1_000)), 11);
    sim.run_until(SimTime::at(2, 3, 0), true);
    let d = &counters(&sim).deposit;
    let sold: Money = counters(&sim)
        .walk_in_units
        .iter()
        .map(|(good, n)| deposit(&sim, good).times(u32::try_from(*n).unwrap()))
        .sum();
    assert_eq!(d.collected, sold);
    // Was der Großhandel an Pfand bekam, steckt in Ware oder ging an
    // Laufkundschaft; noch hat niemand etwas zurückgebracht.
    let held: Money = items(&sim)
        .iter()
        .filter(|(_, i)| i.owner.as_ref() == Some(&account()))
        .map(|(_, i)| deposit(&sim, &i.good).times(i.qty))
        .sum();
    assert_eq!(d.initial + d.paid, held + sold);
    let remains = |(_, i): (ItemId, &Item)| i.good.ends_with("_empty") && i.owner.is_none();
    let objects = &sim.world().resource::<ObjectIndex>().0;
    assert!(objects.len() > 100 && items(&sim).iter().any(remains));
    let created = &items(&sim).counters().created;
    let key = ("beer_empty".to_owned(), CreateReason::Remains);
    assert!(created[&key] > 0);
}
