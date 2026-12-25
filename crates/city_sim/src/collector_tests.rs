//! Der Flaschensammler im Grundviertel (Issue #79): Runden, Besuchsgedächtnis,
//! Einlösen am Pfandautomaten.

use crate::ai::DecisionOutcome;
use crate::ai::{PlaceIndex, VisitedPlaces, resolve_binding_source_in_world};
use crate::choice::RETURN_ALL_TASK as RETURN;
use crate::day_plan::{BlockKind, DayPlans, Role};
use crate::economy::{AccountId, BookingPurpose, Party};
use crate::execution::TaskEventKind;
use crate::goods::ItemRules;
use crate::goods::empties::EmptiesEventKind;
use crate::goods::{
    CarrySlot, CreateReason, DepartReason, ItemChange, ItemLocation, ItemStatus, Items,
};
use crate::objects::ObjectsByPlace;
use crate::population::Households;
use crate::scheduler::{AgentIndex, AgentRng};
use crate::tasks::Binding;
use crate::test_support::{decide_now, give_role, place, set_needs};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::Entity;
use city_content::{BindingSource, Registry};
use city_core::{AgentId, Money, PlaceId, SimTime, Weekday};
use std::collections::BTreeMap;

const ROUND: &str = "deposit.collect_round";
const COLLECTOR: &str = "bottle_collector";
/// Alle Außenbereiche des Grundviertels.
const ZONES: [&str; 11] = [
    "backyard",
    "backyard_east",
    "sidewalk_a",
    "sidewalk_b",
    "sidewalk_c",
    "main_street_west",
    "main_street",
    "main_street_east",
    "sidewalk_d",
    "sidewalk_e",
    "tram_stop",
];

/// Grundviertel, in dem der Alleinstehende in `a_flat_4` die Rolle `role` hat.
fn registry(role: &str) -> Registry {
    let mut reg = Registry::load_dir("../../content").unwrap();
    give_role(&mut reg, role);
    reg
}

fn world_at(reg: &Registry, start: SimTime) -> SimWorld {
    let mut sim = SimWorld::new(1, reg);
    sim.world_mut().resource_mut::<Clock>().now = start;
    sim.populate_district(reg, "mini").unwrap();
    sim
}

/// Der Bewohner aus `a_flat_4`.
fn resident(sim: &SimWorld) -> (AgentId, Entity) {
    let homes = &sim.world().resource::<Households>().0;
    let id = homes
        .values()
        .find(|h| h.unit == "a_flat_4")
        .unwrap()
        .members[0];
    (id, sim.world().resource::<AgentIndex>().0[&id])
}

/// Liegt `at` in einer Schicht des Sammlers, samt Streuung? Er bricht so früh auf,
/// dass er rechtzeitig am Treffpunkt wäre, und sucht unterwegs schon; dafür eine
/// halbe Stunde.
fn in_some_shift(reg: &Registry, at: SimTime) -> bool {
    let minute = u16::try_from(at.hour() * 60 + at.minute()).unwrap();
    reg.roles[COLLECTOR].shifts.iter().any(|s| {
        s.days.contains(&at.weekday())
            && (s.start_minute - s.jitter_minutes - 30..=s.end_minute + s.jitter_minutes)
                .contains(&minute)
    })
}

fn zones(sim: &SimWorld) -> BTreeMap<PlaceId, &'static str> {
    ZONES.iter().map(|&key| (place(sim, key), key)).collect()
}

/// Erst nie besuchte Zonen, die nähere zuerst; danach die mit dem ältesten
/// Besuch, egal wie weit. Gesperrte zählen nicht, und bei gleichem Alter und Weg
/// entscheidet die Kennung.
#[test]
fn round_binds_the_zone_visited_longest_ago() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (_, entity) = resident(&sim);
    let here = place(&sim, "sidewalk_a");
    let source = BindingSource::LeastRecentlyVisitedPlace("public_outdoor".into());
    let next_from = |sim: &SimWorld, here: PlaceId| {
        let access = crate::ai::agent_access(sim.world(), entity);
        let world = sim.world();
        match resolve_binding_source_in_world(world, entity, &source, here, &access) {
            Some(Binding::Place(place)) => Some(place),
            None => None,
            other => panic!("{other:?}"),
        }
    };
    let next = |sim: &SimWorld| next_from(sim, here);
    let visit = |sim: &mut SimWorld, place: PlaceId, at: u64| {
        let mut entity = sim.world_mut().entity_mut(entity);
        let mut visited = entity.entry::<VisitedPlaces>().or_default();
        visited.get_mut().0.insert(place, SimTime(at));
    };
    let names = zones(&sim);
    // Nie besucht: der Reihe nach alle elf, die nächste zuerst.
    let mut order = Vec::new();
    for at in 1..=11 {
        let zone = next(&sim).unwrap();
        order.push(names[&zone]);
        visit(&mut sim, zone, at);
    }
    assert_eq!(order[0], "sidewalk_a");
    let mut all = order.clone();
    all.sort_unstable();
    let mut expected = ZONES;
    expected.sort_unstable();
    assert_eq!(all, expected);
    // Danach in derselben Folge wieder von vorn.
    for (at, &name) in (12..).zip(&order) {
        let zone = next(&sim).unwrap();
        assert_eq!(names[&zone], name);
        visit(&mut sim, zone, at);
    }
    // Der älteste Besuch gewinnt auch gegen den Ort, an dem er steht.
    let far = place(&sim, "tram_stop");
    visit(&mut sim, far, 0);
    assert_eq!(next(&sim), Some(far));
    // Gesperrt: die nächstältere.
    sim.set_place_locked(far, true);
    let after = next(&sim).unwrap();
    assert_eq!(
        names[&after],
        order.iter().copied().find(|&n| n != "tram_stop").unwrap()
    );
    // Alles gleich alt: Der Weg entscheidet.
    for &zone in names.keys() {
        visit(&mut sim, zone, 5);
    }
    assert_eq!(next(&sim), Some(here));
    // Zwei gleich alte und gleich weite: Die kleinere Kennung entscheidet.
    let access = crate::ai::agent_access(sim.world(), entity);
    let places = sim.world().resource::<PlaceIndex>().clone();
    let (from, [low, high]) = (places.places())
        .find_map(|from| {
            let mut by_route = BTreeMap::new();
            names.keys().find_map(|&zone| {
                let route = places.route_ticks(from, zone, &access)?;
                let nearer = by_route.insert(route, zone)?;
                Some((from, [nearer, zone]))
            })
        })
        .expect("zwei gleich weite Außenbereiche");
    assert!(low < high);
    for &zone in names.keys() {
        let at = if [low, high].contains(&zone) { 5 } else { 6 };
        visit(&mut sim, zone, at);
    }
    assert_eq!(next_from(&sim, from), Some(low));
    // Ohne ein Objekt mit dem Tag gibt es kein Ziel.
    let none = BindingSource::LeastRecentlyVisitedPlace("unbekannt".into());
    let access = crate::ai::agent_access(sim.world(), entity);
    let bound = resolve_binding_source_in_world(sim.world(), entity, &none, here, &access);
    assert_eq!(bound, None);
}

/// Personal ist er am Treffpunkt, aber nie im Kiosk: Dort stünde er sonst hinter
/// der Kasse und hielte den Laden offen.
#[test]
fn collector_is_no_kiosk_staff() {
    let sim = world_at(&registry(COLLECTOR), SimTime::ZERO);
    let (_, entity) = resident(&sim);
    let staff = |key: &str| crate::ai::agent_is_staff_at(sim.world(), entity, place(&sim, key));
    assert!(staff("tram_stop"));
    assert!(!staff("kiosk_shop"));
}

/// Das Besuchsgedächtnis geht in den Hash ein, je Ort und Zeit. Ohne die
/// Komponente bleibt er, wie er war.
#[test]
fn visits_are_hashed() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (_, entity) = resident(&sim);
    let [a, b] = ["sidewalk_a", "sidewalk_b"].map(|key| place(&sim, key));
    let before = sim.state_hash();
    let mut hash = |visits: &[(PlaceId, u64)]| {
        let visits = visits.iter().map(|&(p, t)| (p, SimTime(t))).collect();
        sim.world_mut()
            .entity_mut(entity)
            .insert(VisitedPlaces(visits));
        sim.state_hash()
    };
    let hashes = [
        before,
        hash(&[(a, 1)]),
        hash(&[(b, 1)]),
        hash(&[(a, 2)]),
        hash(&[(a, 1), (b, 1)]),
    ];
    let distinct: std::collections::BTreeSet<u64> = hashes.iter().copied().collect();
    assert_eq!(distinct.len(), hashes.len());
    sim.world_mut().entity_mut(entity).remove::<VisitedPlaces>();
    assert_eq!(sim.state_hash(), before);
}

/// Eine Woche: Runden nur von Montag bis Samstag in den Schichten, durch alle
/// Zonen, jede zuletzt vor den anderen besucht. Das Gedächtnis hält den Beginn
/// jeder Suche fest. Sonst sammelt niemand, und niemand sonst merkt sich Besuche.
#[test]
fn collector_walks_all_zones_in_his_shifts() {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    let (id, entity) = resident(&sim);
    let names = zones(&sim);
    let place_of: BTreeMap<_, _> = (sim.world().resource::<ObjectsByPlace>().0)
        .iter()
        .flat_map(|(&p, objects)| objects.iter().map(move |o| (o.0, p)))
        .collect();
    let mut last: BTreeMap<PlaceId, SimTime> = BTreeMap::new();
    let mut searches = 0;
    for hour in 1..=7 * 24 {
        sim.run_until(SimTime(hour * SimTime::TICKS_PER_HOUR), true);
        let events = sim.drain_task_events();
        for e in events.iter().filter(|e| e.task_id == RETURN) {
            assert!(e.agent == id && e.at.weekday() != Weekday::Sunday, "{e:?}");
        }
        for e in events.iter().filter(|e| e.task_id == ROUND) {
            assert_eq!(e.agent, id, "{e:?}");
            match e.kind {
                TaskEventKind::Started { .. } => {
                    // Der Weg zum Dienst beginnt vorher.
                    assert_ne!(e.at.weekday(), Weekday::Sunday, "{}", e.at);
                }
                TaskEventKind::Arrived { .. } => {
                    let zone = place_of[&e.object_id.unwrap()];
                    assert!(names.contains_key(&zone));
                    assert!(in_some_shift(&reg, e.at), "{}", e.at);
                    last.insert(zone, e.at);
                    searches += 1;
                }
                _ => {}
            }
        }
    }
    let visited = sim.world().get::<VisitedPlaces>(entity).unwrap();
    assert_eq!(visited.0, last);
    assert_eq!(last.len(), names.len(), "{searches} Suchen");
    assert!(searches > 40, "{searches}");
    let world = sim.world();
    for (&other, &e) in &world.resource::<AgentIndex>().0 {
        assert_eq!(world.get::<VisitedPlaces>(e).is_some(), other == id);
    }
}

/// Ohne die Rolle sind Runde und Einlösen für niemanden Kandidaten.
#[test]
fn collector_tasks_need_the_role() {
    for role in [COLLECTOR, "unemployed"] {
        let reg = registry(role);
        let mut sim = world_at(&reg, SimTime::ZERO);
        let mut offered = 0;
        for minute in (0..24 * 60).step_by(10) {
            sim.run_until(SimTime::at(0, 0, minute), true);
            for (&id, &entity) in &sim.world().resource::<AgentIndex>().0 {
                let candidates = crate::ai::candidates_for_test(sim.world(), id);
                if candidates
                    .iter()
                    .any(|c| [ROUND, RETURN].contains(&c.task_id.as_str()))
                {
                    let role = sim.world().get::<Role>(entity).unwrap();
                    assert_eq!(role.role_id, COLLECTOR);
                    offered += 1;
                }
            }
        }
        assert_eq!(offered > 0, role == COLLECTOR, "{offered}");
    }
}

/// Kasse des Haushalts in `a_flat_4`.
fn account(sim: &SimWorld) -> AccountId {
    let homes = &sim.world().resource::<Households>().0;
    let home = homes.values().find(|h| h.unit == "a_flat_4").unwrap();
    AccountId::Household(home.id)
}

/// `id` trägt danach genau `bag` leere Flaschen des Haushalts in der Tasche und
/// je eine in den ersten `hands` Händen.
fn carry(sim: &mut SimWorld, id: AgentId, bag: u32, hands: usize) {
    let owner = account(sim);
    let mut items = sim.world_mut().resource_mut::<Items>();
    let mut changes: Vec<ItemChange> = (items.carried_by(id))
        .map(|(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::Disposal,
        })
        .collect();
    let slots = [CarrySlot::RightHand, CarrySlot::LeftHand];
    let filled = slots.into_iter().take(hands).map(|slot| (slot, 1));
    for (slot, qty) in std::iter::once((CarrySlot::Bag, bag)).chain(filled) {
        if qty > 0 {
            changes.push(ItemChange::Create {
                good: "beer_empty".into(),
                qty,
                owner: Some(owner.clone()),
                status: ItemStatus::Owned,
                at: ItemLocation::Carried { agent: id, slot },
                reason: CreateReason::Remains,
            });
        }
    }
    items.apply(&changes).unwrap();
}

/// Ende der Frühschicht von heute.
fn morning_end(sim: &SimWorld, entity: Entity) -> SimTime {
    let plans = sim.world().get::<DayPlans>(entity).unwrap();
    let day = sim.now().day();
    let blocks = &plans.for_day(day).unwrap().blocks;
    let mut work = blocks.iter().filter(|b| b.kind == BlockKind::Work);
    SimTime::at(day, 0, u64::from(work.next().unwrap().end_minute))
}

/// Der Sammler steht untätig um `now` auf dem Gehweg vor dem Kiosk.
fn collector_at(now: SimTime) -> (SimWorld, AgentId, Entity) {
    let reg = registry(COLLECTOR);
    let mut sim = world_at(&reg, SimTime::ZERO);
    sim.set_decision_logging(true);
    sim.run_until(now, true);
    let (id, entity) = resident(&sim);
    let at = place(&sim, "sidewalk_d");
    assert!(sim.park_agent_for_test(id, at, now + SimTime::TICKS_PER_HOUR));
    set_needs(&mut sim, entity, &[]);
    (sim, id, entity)
}

/// Mit genug Leergut und offenem Laden steht nur das Einlösen zur Wahl. Mit
/// weniger geht die Runde weiter, bis zu den letzten Minuten der Schicht. Bei
/// geschlossenem Laden bleibt die Runde, mit voller Tasche und vollen Händen
/// nichts von beidem.
#[test]
fn return_goes_before_the_round_when_due() {
    let choices = |now: SimTime, bag: u32, hands: usize| {
        let (mut sim, id, _) = collector_at(now);
        carry(&mut sim, id, bag, hands);
        crate::ai::pool_for_test(sim.world(), id)
    };
    let open = SimTime::at(0, 8, 10);
    assert_eq!(choices(open, 12, 0), [RETURN]);
    assert_eq!(choices(open, 20, 2), [RETURN]);
    assert_eq!(choices(open, 11, 0), [ROUND]);
    let closed = SimTime::at(0, 7, 20);
    assert_eq!(choices(closed, 12, 0), [ROUND]);
    assert_eq!(choices(closed, 20, 1), [ROUND]);
    assert_eq!(choices(closed, 20, 2), Vec::<String>::new());

    let (sim, _, entity) = collector_at(open);
    let end = morning_end(&sim, entity).ticks();
    let last_call = SimTime(end - 30 * SimTime::TICKS_PER_MINUTE);
    let before = SimTime(last_call.ticks() - 1);
    assert_eq!(choices(before, 1, 0), [ROUND]);
    assert_eq!(choices(last_call, 1, 0), [RETURN]);
    assert_eq!(choices(last_call, 0, 0), [ROUND]);
}

/// Voll beladen vor dem geschlossenen Laden sieht er alle paar Minuten nach und
/// löst bald nach dem Öffnen ein. Der Deckel ändert nur den Zeitpunkt, nicht den
/// Zufallszug, und gilt nur in der Schicht.
#[test]
fn collector_waits_for_the_kiosk() {
    let minute = SimTime::TICKS_PER_MINUTE;
    let wait = |now: SimTime, cap: u32| {
        let (mut sim, id, entity) = collector_at(now);
        let mut rules = sim.world_mut().resource_mut::<ItemRules>();
        assert_eq!(rules.0.collector_idle_recheck_minutes, 10);
        rules.0.collector_idle_recheck_minutes = cap;
        carry(&mut sim, id, 20, 2);
        decide_now(&mut sim, entity);
        let decision = sim.decision_log(entity).unwrap().latest().unwrap();
        assert_eq!(decision.outcome, DecisionOutcome::Idle, "{decision:?}");
        let ticks = decision.next_wake - now;
        let rng = sim.world().get::<AgentRng>(entity).unwrap().0.clone();
        (ticks, rng, sim, id)
    };
    let early = SimTime::at(0, 7, 20);
    let (capped, rng, mut sim, id) = wait(early, 3);
    assert_eq!(capped, 3 * minute);
    let (free, other, ..) = wait(early, 60);
    assert!(free >= 10 * minute);
    assert!(rng == other, "derselbe Zufallszug");

    sim.world_mut().resource_mut::<ItemRules>().0 = registry(COLLECTOR).balance.items;
    sim.run_until(SimTime::at(0, 8, 30), true);
    let events = sim.drain_task_events();
    let done = events
        .iter()
        .find(|e| e.agent == id && e.task_id == RETURN && e.kind == TaskEventKind::Finished);
    assert!(done.is_some(), "{events:?}");
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    // Vor 08:00 vergehen nie mehr als zehn Minuten zwischen zwei Blicken.
    let looks: Vec<SimTime> = (sim.decision_log(entity).unwrap().entries.iter())
        .map(|d| d.at)
        .filter(|&t| t >= early && t < SimTime::at(0, 8, 0))
        .collect();
    assert!(looks.len() >= 4, "{looks:?}");
    assert!(looks.windows(2).all(|w| w[1] - w[0] <= 10 * minute));

    // Dieselbe Zeit mit und ohne Ereignissprung.
    let [fast, full] = [true, false].map(|fast| {
        let (mut sim, id, entity) = collector_at(early);
        carry(&mut sim, id, 20, 2);
        decide_now(&mut sim, entity);
        let mut hashes = Vec::new();
        for minute in 21..=30 + 60 {
            sim.run_until(SimTime::at(0, 7, minute), fast);
            hashes.push(sim.state_hash());
        }
        assert!(!payouts(&mut sim).is_empty());
        hashes
    });
    assert_eq!(fast, full);

    // Sonntag früh: gleich lang, ob der Deckel klein oder groß ist.
    let sunday = SimTime::at(6, 7, 20);
    let waits = [3, 60].map(|cap| {
        let (mut sim, id, entity) = collector_at(sunday);
        let mut rules = sim.world_mut().resource_mut::<ItemRules>();
        rules.0.collector_idle_recheck_minutes = cap;
        carry(&mut sim, id, 20, 2);
        decide_now(&mut sim, entity);
        sim.decision_log(entity)
            .unwrap()
            .latest()
            .unwrap()
            .next_wake
    });
    assert_eq!(waits[0], waits[1]);
}

/// Auszahlungen an den Haushalt in `a_flat_4`.
fn payouts(sim: &mut SimWorld) -> Vec<(SimTime, Money)> {
    let own = account(sim);
    (sim.drain_empties_events().into_iter())
        .filter_map(|e| match e.kind {
            EmptiesEventKind::PaidOut {
                household, amount, ..
            } if household == own => Some((e.at, amount)),
            _ => None,
        })
        .collect()
}

/// Runden und Auszahlungen sind mit und ohne Ereignissprung dieselben.
#[test]
fn event_jump_equals_full_run_with_a_collector() {
    let reg = registry(COLLECTOR);
    let run = |fast: bool| {
        let mut sim = world_at(&reg, SimTime::ZERO);
        let (id, _) = resident(&sim);
        let mut hashes = Vec::new();
        let mut events = Vec::new();
        let mut paid = Vec::new();
        for half_hour in 1..=36 {
            sim.run_until(SimTime::at(0, 0, 30 * half_hour), fast);
            hashes.push(sim.state_hash());
            events.extend(sim.drain_task_events());
            paid.extend(payouts(&mut sim));
        }
        events.retain(|e| e.agent == id);
        (hashes, events, paid)
    };
    let fast = run(true);
    let rounds =
        (fast.1.iter()).filter(|e| e.task_id == ROUND && e.kind == TaskEventKind::Finished);
    assert!(rounds.count() > 20);
    assert!(!fast.2.is_empty());
    assert_eq!(fast, run(false));
}

/// Das Pfand ist kein Einkommen: Am Zahltag bekommt der Sammler dieselben
/// Leistungen wie als Arbeitsloser.
#[test]
fn deposit_does_not_reduce_the_benefit() {
    let benefits = |role: &str| {
        let reg = registry(role);
        let mut sim = world_at(&reg, SimTime::ZERO);
        let own = Party::Account(account(&sim));
        let mut found = Vec::new();
        let mut paid = 0;
        for hour in 1..=7 * 24 + 9 {
            sim.run_until(SimTime(hour * SimTime::TICKS_PER_HOUR), true);
            found.extend(sim.drain_bookings().into_iter().filter(|b| {
                let benefit = matches!(
                    b.purpose,
                    BookingPurpose::SocialBenefit | BookingPurpose::HousingBenefit { .. }
                );
                benefit && b.to == own
            }));
            paid += payouts(&mut sim).len();
        }
        let found: Vec<_> = (found.into_iter())
            .map(|b| (b.at, b.amount, b.purpose, b.result))
            .collect();
        (found, paid)
    };
    let (collector, paid) = benefits(COLLECTOR);
    let (jobless, _) = benefits("unemployed");
    assert!(paid > 10, "{paid}");
    let payday = SimTime::at(7, 8, 0);
    assert!(
        collector
            .iter()
            .any(|b| b.0 == payday && b.2 == BookingPurpose::SocialBenefit),
        "{collector:?}"
    );
    assert_eq!(collector, jobless);
}

/// Wer sich krankmeldet, sammelt nicht: morgens krank den ganzen Tag nicht,
/// mittags krank nur vormittags.
#[test]
fn sick_collector_stays_away() {
    let rounds = |sick_from: Option<SimTime>| {
        let reg = registry(COLLECTOR);
        let mut sim = world_at(&reg, SimTime::ZERO);
        let (id, _) = resident(&sim);
        let mut counts = [0, 0];
        for hour in 1..=48 {
            let now = SimTime(hour * SimTime::TICKS_PER_HOUR);
            sim.run_until(now, true);
            if Some(now) == sick_from {
                assert!(sim.set_status_for_test(id, "cold", 0.9));
            }
            for e in sim.drain_task_events() {
                let began = matches!(e.kind, TaskEventKind::Arrived { .. });
                if e.agent == id && e.task_id == ROUND && began && e.at.day() == 1 {
                    counts[usize::from(e.at.hour() >= 12)] += 1;
                }
            }
        }
        counts.map(|n| n > 0)
    };
    assert_eq!(rounds(None), [true, true]);
    assert_eq!(rounds(Some(SimTime::at(1, 2, 0))), [false, false]);
    assert_eq!(rounds(Some(SimTime::at(1, 11, 0))), [true, false]);
}
