use super::super::StatusEvent;
use super::super::tests::registry_with_cold;
use super::*;
use crate::business::Businesses;
use crate::craft::{JobOrigin, OrderRequest, place_order};
use crate::day_plan::{BlockHardness, BlockKind, PlanBlock, Role, SICK_TAGS};
use crate::economy::AccountId;
use crate::population::HouseholdMember;
use crate::scheduler::AgentIndex;
use crate::test_support::{home_known, place};
use crate::world::SimWorld;

const COMMUTER: AgentId = AgentId(1);
const PERIOD: u64 = SimTime::NEEDS_PERIOD;

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

/// Leeres Testviertel mit einem Bewohner der Rolle `role`.
fn one(role: &str) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(1, &registry_with_cold());
    let agent = sim.spawn_agent_with_role(COMMUTER, role, None).unwrap();
    let known = home_known(&sim);
    let home = place(&sim, "apt_1_living");
    sim.place_agent(agent, home, known);
    (sim, agent)
}

/// Pflicht- bzw. Krank-Block des Tages.
fn shift_block(sim: &SimWorld, agent: Entity, day: u64) -> PlanBlock {
    let plans = sim.world().get::<DayPlans>(agent).unwrap();
    let blocks = &plans.for_day(day).unwrap().blocks;
    let mut found = blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Work | BlockKind::Sick));
    let block = found.next().unwrap().clone();
    assert!(found.next().is_none());
    block
}

fn start_of(sim: &SimWorld, agent: Entity, day: u64) -> SimTime {
    let minute = shift_block(sim, agent, day).start_minute;
    SimTime::at(day, 0, 0) + u64::from(minute) * SimTime::TICKS_PER_MINUTE
}

/// Takt, in dem die Entscheidung über eine Schicht ab `start` fällt.
fn decision(start: SimTime) -> SimTime {
    let latest = start.ticks() - SICK_NOTE_LEAD_TICKS;
    SimTime(latest.next_multiple_of(PERIOD))
}

fn set_intensity(sim: &mut SimWorld, agent: Entity, intensity: f32) {
    let mut effects = sim.world_mut().get_mut::<StatusEffects>(agent).unwrap();
    effects.active.get_mut("cold").unwrap().intensity = intensity;
}

/// Krankmeldungen aus der Zeitleiste: (Zeit, Agent, Spieltag).
fn notes(events: &[StatusEvent]) -> Vec<(SimTime, AgentId, u64)> {
    events
        .iter()
        .filter_map(|e| match e.kind {
            StatusEventKind::SickNote { day, .. } => Some((e.at, e.agent, day)),
            _ => None,
        })
        .collect()
}

/// Jede Schicht trifft das Entscheidungsfenster in genau einem Takt, 3 h bis
/// 2 h 55 vor Beginn.
#[test]
fn every_shift_start_is_decided_exactly_once() {
    for minute in 270..1380 {
        let start = SimTime::at(1, 0, minute);
        let due: Vec<u64> = (0..=start.ticks())
            .step_by(PERIOD as usize)
            .filter(|&t| is_due(start, SimTime(t)))
            .collect();
        assert_eq!(due, [decision(start).ticks()], "Beginn {start}");
    }
}

/// Die Krankmeldung kommt genau zum Entscheidungstakt. Aus dem Arbeitsblock wird
/// ein weicher Krank-Block mit denselben Zeiten; alle anderen Blöcke bleiben.
#[test]
fn sick_note_replaces_the_shift_and_nothing_else() {
    let (mut sim, agent) = one("commuter");
    let start = start_of(&sim, agent, 0);
    let due = decision(start);
    let before = sim.world().get::<DayPlans>(agent).unwrap().clone();
    assert!(sim.set_status_for_test(COMMUTER, "cold", 0.9));

    sim.run_until(due, true);
    assert_eq!(
        sim.world().get::<DayPlans>(agent).unwrap().current,
        before.current
    );
    assert!(notes(&sim.drain_status_events()).is_empty());
    assert!(!on_sick_leave(sim.world(), agent, 0));

    sim.run_until(due + 1, true);
    let events = sim.drain_status_events();
    assert_eq!(notes(&events), [(due, COMMUTER, 0)]);
    assert!(
        events.iter().any(
            |e| matches!(e.kind, StatusEventKind::SickNote { intensity, .. } if intensity > 0.7)
        )
    );
    assert!(on_sick_leave(sim.world(), agent, 0) && !on_sick_leave(sim.world(), agent, 1));
    let plans = sim.world().get::<DayPlans>(agent).unwrap();
    assert_eq!(plans.next_shift_start(sim.now()).map(SimTime::day), Some(1));
    for (old, new) in before.current.blocks.iter().zip(&plans.current.blocks) {
        if old.kind == BlockKind::Work {
            let expected = PlanBlock {
                kind: BlockKind::Sick,
                hardness: BlockHardness::Soft,
                allowed_tags: SICK_TAGS.map(str::to_owned).to_vec(),
                ..old.clone()
            };
            assert_eq!(*new, expected);
        } else {
            assert_eq!(new, old);
        }
    }
    // Bis zum Abend keine zweite Entscheidung; der Block bleibt, auch über die
    // Planerzeugung hinweg.
    sim.run_until(SimTime::at(0, 23, 0), true);
    assert!(notes(&sim.drain_status_events()).is_empty());
    assert_eq!(shift_block(&sim, agent, 0).kind, BlockKind::Sick);
    assert_eq!(shift_block(&sim, agent, 1).kind, BlockKind::Work);
}

/// Bäcker melden sich vor der Planerzeugung um 04:00, Pendler danach. In beiden
/// Fällen überlebt der Krank-Block, und der Plan von morgen bleibt Arbeit, bis
/// über ihn entschieden ist.
#[test]
fn notes_before_and_after_plan_generation() {
    let four = SimTime::at(0, 4, 0);
    for (role, after_four) in [("baker", false), ("commuter", true)] {
        let (mut sim, agent) = one(role);
        let due = decision(start_of(&sim, agent, 0));
        assert_eq!(due > four, after_four, "{role}: {due}");
        assert!(sim.set_status_for_test(COMMUTER, "cold", 0.9));
        sim.run_until(due.max(four) + SimTime::TICKS_PER_HOUR, true);
        assert_eq!(notes(&sim.drain_status_events()), [(due, COMMUTER, 0)]);
        assert_eq!(shift_block(&sim, agent, 0).kind, BlockKind::Sick, "{role}");
        assert_eq!(shift_block(&sim, agent, 1).kind, BlockKind::Work, "{role}");
        let next = decision(start_of(&sim, agent, 1));
        sim.run_until(next + 1, true);
        assert_eq!(shift_block(&sim, agent, 1).kind, BlockKind::Sick, "{role}");
    }
}

/// Unter der Schwelle wird gearbeitet. Eine Krankmeldung gilt dagegen bis zur
/// Genesung, auch wenn die Intensität sinkt; danach wird wieder gearbeitet.
#[test]
fn note_starts_at_the_threshold_and_lasts_until_recovery() {
    let (mut sim, agent) = one("commuter");
    // Kurz unter der Schwelle: Tag 0 wird gearbeitet.
    let day_0 = decision(start_of(&sim, agent, 0));
    assert!(sim.set_status_for_test(COMMUTER, "cold", 0.4));
    sim.run_until(day_0, true);
    set_intensity(&mut sim, agent, 0.65);
    sim.run_until(day_0 + 1, true);
    assert!(!on_sick_leave(sim.world(), agent, 0));

    // Nach der Entscheidung ändert sich an der Schicht von heute nichts mehr.
    set_intensity(&mut sim, agent, 0.9);
    sim.run_until(SimTime::at(0, 23, 0), true);
    assert!(!on_sick_leave(sim.world(), agent, 0));
    assert_eq!(shift_block(&sim, agent, 0).kind, BlockKind::Work);

    // Tag 1: genau an der Schwelle, krankgemeldet.
    let day_1 = decision(start_of(&sim, agent, 1));
    sim.run_until(day_1, true);
    set_intensity(&mut sim, agent, 0.7);
    sim.run_until(day_1 + 1, true);
    assert!(on_sick_leave(sim.world(), agent, 1));

    // Tag 2: weit unter der Schwelle, aber noch krank.
    let day_2 = decision(start_of(&sim, agent, 2));
    sim.run_until(day_2, true);
    set_intensity(&mut sim, agent, 0.2);
    sim.run_until(day_2 + 1, true);
    assert!(on_sick_leave(sim.world(), agent, 2));

    // Tag 3: Genau im Entscheidungstakt gesund, also Arbeit.
    let day_3 = decision(start_of(&sim, agent, 3));
    sim.run_until(day_3, true);
    let mut effects = sim.world_mut().get_mut::<StatusEffects>(agent).unwrap();
    effects.active.get_mut("cold").unwrap().remaining = 1;
    sim.run_until(day_3 + 1, true);
    assert!(!on_sick_leave(sim.world(), agent, 3));
    assert_eq!(shift_block(&sim, agent, 3).kind, BlockKind::Work);
    let days: Vec<u64> = notes(&sim.drain_status_events())
        .into_iter()
        .map(|(_, _, day)| day)
        .collect();
    assert_eq!(days, [1, 2]);
}

/// Ein Effekt ohne `sick_leave_from`, ein Bewohner ohne Schicht und einer ohne
/// Tagesplan melden sich nie krank.
#[test]
fn no_note_without_threshold_or_shift() {
    for (role, status) in [("commuter", "exhaustion"), ("retiree", "cold")] {
        let (mut sim, _) = one(role);
        assert!(sim.set_status_for_test(COMMUTER, status, 1.0));
        sim.run_until(SimTime::at(1, 0, 0), true);
        assert!(notes(&sim.drain_status_events()).is_empty(), "{role}");
    }
    let mut sim = SimWorld::new(1, &registry_with_cold());
    sim.spawn_agent(COMMUTER);
    assert!(sim.set_status_for_test(COMMUTER, "cold", 1.0));
    sim.run_until(SimTime::at(1, 0, 0), true);
    assert!(notes(&sim.drain_status_events()).is_empty());
}

/// `SickLeave` behält 14 Tage.
#[test]
fn sick_leave_forgets_old_days() {
    let (mut sim, agent) = one("commuter");
    sim.run_until(SimTime::at(14, 0, 0), true);
    sim.world_mut().entity_mut(agent).insert(SickLeave {
        days: [0, 1, 10].into(),
    });
    assert!(sim.set_status_for_test(COMMUTER, "cold", 0.9));
    let due = decision(start_of(&sim, agent, 14));
    sim.run_until(due + 1, true);
    let leave = sim.world().get::<SickLeave>(agent).unwrap();
    assert_eq!(leave.days, [1, 10, 14].into());
}

/// Bewohner von `mini` mit der Rolle `role`, nach `AgentId`.
fn with_role(sim: &SimWorld, role: &str) -> Vec<AgentId> {
    let index = &sim.world().resource::<AgentIndex>().0;
    index
        .iter()
        .filter(|&(_, &e)| {
            sim.world()
                .get::<Role>(e)
                .is_some_and(|r| r.role_id == role)
        })
        .map(|(&id, _)| id)
        .collect()
}

/// Ein Handwerker mit offenem Auftrag in der eigenen Wohnung arbeitet trotz
/// Krankheit, auch wenn schon eine Krankmeldung läuft. Ein Defekt ohne Auftrag und
/// ein Auftrag anderswo ändern nichts, ein anderer Kranker im Haushalt bleibt zu
/// Hause. Nach der Reparatur meldet auch er sich wieder krank.
#[test]
fn craftsman_with_a_job_at_home_works_until_it_is_done() {
    let reg = registry_with_cold();
    // Kaputter Heizkörper, Auftrag vergeben, laufende Krankmeldung; meldet er sich krank?
    let cases = [
        (None, false, false, true),
        (Some("a_flat_5_radiator"), false, false, true),
        (Some("a_flat_1_radiator"), true, false, true),
        (Some("a_flat_5_radiator"), true, false, false),
        (Some("a_flat_5_radiator"), true, true, false),
    ];
    for case in cases {
        let (radiator, ordered, noted, absent) = case;
        let mut sim = SimWorld::new(1, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        let craftsman = with_role(&sim, "craftsman")[0];
        let agent = entity(&sim, craftsman);
        let household = |id| {
            let member = sim.world().get::<HouseholdMember>(entity(&sim, id));
            member.unwrap().0
        };
        let mut commuters = with_role(&sim, "commuter").into_iter();
        let flatmate = commuters
            .find(|&id| household(id) == household(craftsman))
            .unwrap();
        for id in [craftsman, flatmate] {
            assert!(sim.set_status_for_test(id, "cold", 0.9));
        }
        let due = decision(start_of(&sim, agent, 0));
        sim.run_until(due, true);
        if noted {
            // Unter der Schwelle: Nur die laufende Krankmeldung zählte.
            set_intensity(&mut sim, agent, 0.3);
            let mut effects = sim.world_mut().get_mut::<StatusEffects>(agent).unwrap();
            effects.active.get_mut("cold").unwrap().sick_note = true;
        }
        let radiator = radiator.map(|key| crate::population::object_id("mini", key));
        if let Some(object) = radiator {
            assert!(sim.fail_object_for_test(object));
            if ordered {
                let order = OrderRequest {
                    object,
                    payer: AccountId::owner("mini", "landlord_a"),
                    origin: JobOrigin::OwnerPolicy,
                    defect: None,
                };
                place_order(sim.world_mut(), order, due).unwrap();
            }
        }
        sim.run_until(due + 1, true);
        assert_eq!(on_sick_leave(sim.world(), agent, 0), absent, "{case:?}");
        let expected = if absent {
            BlockKind::Sick
        } else {
            BlockKind::Work
        };
        assert_eq!(shift_block(&sim, agent, 0).kind, expected, "{case:?}");
        let flatmate = entity(&sim, flatmate);
        let commuting = decision(start_of(&sim, flatmate, 0));
        sim.run_until(commuting + 1, true);
        assert!(on_sick_leave(sim.world(), flatmate, 0), "{case:?}");
        if absent {
            continue;
        }

        let next = decision(start_of(&sim, agent, 1));
        sim.run_until(next, true);
        assert!(
            sim.defects().open_at(radiator.unwrap()).is_none(),
            "{case:?}"
        );
        set_intensity(&mut sim, agent, if noted { 0.3 } else { 0.9 });
        sim.run_until(next + 1, true);
        assert!(on_sick_leave(sim.world(), agent, 1), "{case:?}");
    }
}

/// Voller Lauf und Ereignissprung sind über drei Tage an jedem Halt gleich:
/// erst ein kranker Bäcker, ab Tag 1 beide, dazu ein kranker Pendler, der sich nach
/// 04:00 meldet. Ohne Arbeitslose im Viertel ist die Bäckerei dann zu, sonst öffnet sie mit
/// einer Vertretung (Notiz 0094). Halte liegen direkt an den Meldungen.
#[test]
fn fast_path_matches_full_run_with_sick_staff() {
    for substitutes in [false, true] {
        sick_staff_fast_and_full(substitutes);
    }
}

fn sick_staff_fast_and_full(substitutes: bool) {
    let mut reg = registry_with_cold();
    // Kurz genug, dass auch die Genesung im Lauf liegt.
    reg.status_effects.get_mut("cold").unwrap().end = city_content::StatusEnd::Duration {
        min_hours: 40.0,
        max_hours: 44.0,
        warm_percent: 125,
        asleep_percent: 25,
        working_percent: 50,
    };
    let bakery = AccountId::business("mini", "bakery");
    let run = |fast: bool| {
        let mut sim = SimWorld::new(1, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        let bakers = with_role(&sim, "baker");
        let commuter = with_role(&sim, "commuter")[0];
        assert_eq!(bakers.len(), 2);
        if !substitutes {
            for id in with_role(&sim, "unemployed") {
                assert!(sim.despawn_agent(id));
            }
        }
        let mut hashes = Vec::new();
        let mut tasks = Vec::new();
        let mut run_to = |sim: &mut SimWorld, to: SimTime| {
            sim.run_until(to, fast);
            hashes.push((to, sim.state_hash()));
            tasks.extend(sim.drain_task_events());
        };
        let note =
            |sim: &SimWorld, id: AgentId, day: u64| decision(start_of(sim, entity(sim, id), day));
        run_to(&mut sim, SimTime(13));
        assert!(sim.set_status_for_test(bakers[0], "cold", 0.9));
        assert!(sim.set_status_for_test(commuter, "cold", 0.9));
        let baker_note = note(&sim, bakers[0], 0);
        let commuter_note = note(&sim, commuter, 0);
        assert!(commuter_note > SimTime::at(0, 4, 0));
        for at in [baker_note, commuter_note] {
            run_to(&mut sim, at);
            run_to(&mut sim, at + 1);
            run_to(&mut sim, at + 2);
        }
        run_to(&mut sim, SimTime::at(0, 9, 3) + 5);
        // Bis zur Entscheidung sinkt die Intensität um höchstens 0,26.
        assert!(sim.set_status_for_test(bakers[1], "cold", 1.0));
        let mut closing: Vec<SimTime> = bakers.iter().map(|&id| note(&sim, id, 1)).collect();
        closing.sort_unstable();
        for at in closing {
            run_to(&mut sim, at + 1);
        }
        for hour in (3..=48).step_by(3) {
            run_to(&mut sim, SimTime::at(1, hour, 0) + 1);
        }
        let businesses = sim.world().resource::<Businesses>();
        let closed = businesses.by_account[&bakery].counters.closed_days;
        let stepped_in = businesses.substitutes.counters.get(&bakery);
        let stepped_in = stepped_in.map_or(0, |c| c.shifts);
        (
            hashes,
            tasks,
            sim.drain_status_events(),
            sim.drain_bookings(),
            (closed, stepped_in),
            sim.schedule_runs(),
        )
    };
    let full = run(false);
    let fast = run(true);
    assert_eq!(full.0, fast.0);
    assert_eq!(full.1, fast.1);
    assert_eq!(full.2, fast.2);
    assert_eq!(full.3, fast.3);
    assert!(fast.5 * 10 < full.5, "{} von {}", fast.5, full.5);
    // Nicht leer: Meldungen vor und nach 04:00, geschlossen und wieder gesund.
    let notes = notes(&fast.2);
    let after_four = |t: SimTime| t.tick_of_day() > 4 * SimTime::TICKS_PER_HOUR;
    assert!(notes.iter().any(|&(at, ..)| after_four(at)), "{notes:?}");
    assert!(notes.iter().any(|&(at, ..)| !after_four(at)), "{notes:?}");
    let (closed, stepped_in) = fast.4;
    assert_eq!(fast.4, full.4);
    assert_eq!((closed >= 1, stepped_in >= 1), (!substitutes, substitutes));
    assert!(
        fast.2
            .iter()
            .any(|e| matches!(&e.kind, StatusEventKind::Ended { status, .. } if status == "cold"))
    );
}
