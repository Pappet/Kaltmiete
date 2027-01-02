//! Krankmeldung des Personals (Issue #57) neben laufenden Fenstern, Halten und
//! Schlangen, mit einer zweiten Schicht am Nachmittag.

use super::*;
use crate::status::{SickLeave, StatusEventKind};
use city_content::{IntensityDef, ShiftDef, StatusEffectDef, StatusEnd, StatusTrigger as Trigger};

/// Bäcker der zweiten Schicht.
const LATE: AgentId = AgentId(5);

/// Ruft den Neubau wie der Takt der Status-Effekte.
fn called_in_sick(sim: &mut SimWorld, absent: &[(AgentId, u64)]) {
    let next = sim.now() + 1;
    staff_absent(sim.world_mut(), absent, next);
}

/// Testviertel mit der Rolle `late_baker` ab `start` bis 19:00 und einer
/// Erkältung, die nur Tests setzen.
fn late_registry(start: u16) -> Registry {
    let mut reg = closing_registry();
    let mut late = reg.roles["baker"].clone();
    late.id = "late_baker".into();
    late.shifts = vec![ShiftDef {
        start_minute: start,
        end_minute: 19 * 60,
        jitter_minutes: 0,
        ..late.shifts[0].clone()
    }];
    reg.insert_role(late).unwrap();
    let staff = &mut reg.businesses.get_mut("bakery").unwrap().staff_roles;
    staff.push("late_baker".into());
    let cold = StatusEffectDef {
        id: "cold".into(),
        name: "Erkältung".into(),
        cause: None,
        trigger: Trigger::ColdExposure {
            below_c: -50.0,
            hours: 8.0,
            warm_from_c: 18.0,
            recovery: 0.5,
        },
        intensity: IntensityDef {
            start: 0.4,
            rise_cold: 0.0,
            fall_warm: 0.0,
            fall_warm_asleep: 0.0,
            min: 0.1,
        },
        end: StatusEnd::Duration {
            min_hours: 48.0,
            max_hours: 96.0,
            warm_percent: 100,
            asleep_percent: 0,
            working_percent: 100,
        },
        need_decay: BTreeMap::new(),
        utility_by_tag: BTreeMap::new(),
        duration_by_tag: BTreeMap::new(),
        work_quality: 0.0,
        sick_leave_from: Some(0.7),
    };
    reg.status_effects.insert(cold.id.clone(), cold);
    reg
}

/// Wie [`closing_world`] ab 07:30, dazu der Bäcker der zweiten Schicht ab
/// `start` zu Hause; er wählt nicht selbst. Ein Fenster je Schicht oder ein
/// gemeinsames bis 18:00.
fn late_world(start: u16) -> SimWorld {
    late_world_in(&late_registry(start))
}

fn late_world_in(reg: &Registry) -> SimWorld {
    let mut sim = closing_world(reg, 11, SimTime::at(0, 7, 30));
    let floor = place(&sim, "bakery_floor");
    let living = place(&sim, "apt_1_living");
    spawn_role_agent(&mut sim, LATE.raw(), "late_baker", Some(floor), living);
    quiet(&mut sim, LATE);
    let last = windows(&sim).last().copied().unwrap();
    assert_eq!(last.window.closes, SimTime::at(0, 18, 0));
    sim
}

fn windows(sim: &SimWorld) -> Vec<WindowState> {
    state(sim).days[&0].windows[&place(sim, "bakery_floor")].clone()
}

fn early_end(sim: &SimWorld) -> SimTime {
    state(sim).days[&0].duty[&BAKER][0].1
}

fn queued(sim: &SimWorld, agent: AgentId) -> bool {
    sim.world()
        .resource::<crate::queues::Queues>()
        .queue_of(agent)
        .is_some()
}

fn noted(sim: &mut SimWorld) -> Vec<(SimTime, AgentId)> {
    sim.drain_status_events()
        .into_iter()
        .filter(|e| matches!(e.kind, StatusEventKind::SickNote { .. }))
        .map(|e| (e.at, e.agent))
        .collect()
}

/// Eine Kundin steht im Laden, der Bäcker ist auf der Toilette.
fn enter_customer(sim: &mut SimWorld) {
    let floor = place(sim, "bakery_floor");
    let bath = place(sim, "apt_1_bath");
    move_agent(sim, BAKER, bath);
    add_customer(sim, floor);
}

/// Die Kundin nimmt Brot und steht an. Ohne Bäcker wartet sie, bis sie
/// ungeduldig wird.
fn queue_customer(sim: &mut SimWorld, events: &mut Vec<TaskEvent>) {
    let floor = place(sim, "bakery_floor");
    begin_customer_task(sim, "shop.buy_bread", floor);
    events.extend(sim.drain_task_events());
    run_until_pred(sim, events, "Schlange", |sim, _| queued(sim, CUSTOMER));
}

/// Der Bäcker kommt zurück und bedient die Kundin; nichts wurde abgebrochen.
fn serve_customer(sim: &mut SimWorld, events: &mut Vec<TaskEvent>) {
    let floor = place(sim, "bakery_floor");
    assert!(queued(sim, CUSTOMER));
    move_agent(sim, BAKER, floor);
    events.extend(sim.drain_task_events());
    run_until_pred(sim, events, "bezahlt", |_, events| {
        paid_at(events, CUSTOMER).is_some()
    });
    assert!(
        !of(events, CUSTOMER)
            .iter()
            .any(|e| matches!(e.kind, TaskEventKind::Aborted(_))),
        "{events:#?}"
    );
    assert_conserved(sim);
}

/// Überlappende Schichten: Der zweite Bäcker (ab 11:00) meldet sich um 08:00
/// krank, während der Laden offen ist und eine Kundin ansteht. Das laufende
/// Fenster bleibt offen und endet jetzt mit der ersten Schicht; die Schlange
/// bleibt, der Tag zählt nicht als geschlossen.
#[test]
fn overlapping_shift_shortens_the_running_window() {
    let mut sim = late_world(11 * 60);
    let mut events = sim.drain_task_events();
    let before = windows(&sim);
    assert_eq!(before.len(), 1);
    assert!(sim.set_status_for_test(LATE, "cold", 0.9));
    let note = SimTime::at(0, 8, 0);
    let arrival = back(note, 4 * SimTime::TICKS_PER_MINUTE);
    events.extend(run_collect(&mut sim, arrival, true));
    enter_customer(&mut sim);
    queue_customer(&mut sim, &mut events);
    assert!(sim.now() < note);
    events.extend(run_collect(&mut sim, note, true));
    assert_eq!(windows(&sim), before);
    events.extend(run_collect(&mut sim, note + 1, true));
    assert_eq!(noted(&mut sim), [(note, LATE)]);

    let after = windows(&sim);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].phase, WindowPhase::Open);
    assert_eq!(after[0].window.opens, before[0].window.opens);
    assert_eq!(after[0].window.closes, early_end(&sim));
    let st = state(&sim);
    assert!(!st.days[&0].duty.contains_key(&LATE));
    assert_eq!((st.counters.closed_days, st.counters.closings), (0, 0));
    // Sicht und Fahrplan sind frisch gebaut, für die Ticks nach diesem.
    let view = sim.world().resource::<CustomerHoursView>().0.clone();
    let schedule = *sim.world().resource::<BusinessSchedule>();
    let now = sim.now();
    refresh_derived(sim.world_mut(), now);
    assert_eq!(*sim.world().resource::<CustomerHoursView>().0, *view);
    assert_eq!(*sim.world().resource::<BusinessSchedule>(), schedule);

    serve_customer(&mut sim, &mut events);
    // Ladenschluss auf dem normalen Weg.
    events.extend(run_collect(&mut sim, SimTime::at(0, 19, 0), true));
    let st = state(&sim);
    assert_eq!((st.counters.closed_days, st.counters.closings), (0, 1));
    assert!(st.held.is_empty());
    assert_eq!(windows(&sim)[0].phase, WindowPhase::Done);
}

/// Der Ladenschluss der ersten Schicht läuft noch (Kundin in der Schlange,
/// Bäcker gehalten), als sich die zweite krankmeldet: Fenster und Halten
/// bleiben, nur das zweite Fenster entfällt.
#[test]
fn note_during_closing_keeps_queue_and_held_staff() {
    // Meldung im ersten Takt nach dem Schluss der ersten Schicht.
    let close = early_end(&late_world(16 * 60));
    let note = (close + 1).next_aligned(SimTime::NEEDS_PERIOD);
    let start = minute_of(note) + 180;
    let mut sim = late_world(start);
    let mut events = sim.drain_task_events();
    assert_eq!(windows(&sim).len(), 2);
    assert_eq!(windows(&sim)[0].window.closes, close);
    assert!(sim.set_status_for_test(LATE, "cold", 0.9));
    // Vor dem letzten Einlass im Laden, kurz vor dem Schluss in der Schlange.
    let enter = back(close, 20 * SimTime::TICKS_PER_MINUTE);
    events.extend(run_collect(&mut sim, enter, true));
    enter_customer(&mut sim);
    let queue = back(close, 2 * SimTime::TICKS_PER_MINUTE);
    events.extend(run_collect(&mut sim, queue, true));
    queue_customer(&mut sim, &mut events);
    assert!(sim.now() < close);
    events.extend(run_collect(&mut sim, note, true));
    let before = windows(&sim);
    assert_eq!(before[0].phase, WindowPhase::Closing);
    assert!(state(&sim).held.contains_key(&BAKER));

    events.extend(run_collect(&mut sim, note + 1, true));
    assert_eq!(noted(&mut sim), [(note, LATE)]);
    assert_eq!(windows(&sim), before[..1]);
    assert!(state(&sim).held.contains_key(&BAKER));
    assert_eq!(state(&sim).counters.closed_days, 0);

    serve_customer(&mut sim, &mut events);
    run_until_pred(&mut sim, &mut events, "Freigabe", |sim, _| {
        windows(sim)[0].phase == WindowPhase::Done
    });
    assert!(state(&sim).held.is_empty());
}

/// Fällt die Meldung auf eine Kante des Fahrplans (hier den Schichtbeginn des
/// ersten Bäckers am nächsten Morgen), zeigt der neue Fahrplan trotzdem hinter
/// diesen Tick.
#[test]
fn note_on_a_schedule_edge_plans_from_the_next_tick() {
    let mut reg = late_registry(0);
    let early = &mut reg.roles.get_mut("baker").unwrap().shifts[0];
    early.jitter_minutes = 0;
    let start = early.start_minute;
    reg.roles.get_mut("late_baker").unwrap().shifts[0].start_minute = start + 180;
    let mut sim = late_world_in(&reg);
    let note = SimTime::at(1, 0, 0) + u64::from(start) * SimTime::TICKS_PER_MINUTE;
    assert!(sim.set_status_for_test(LATE, "cold", 0.9));
    sim.run_until(note, true);
    assert_eq!(state(&sim).days[&1].duty[&BAKER][0].0, note);
    sim.run_until(note + 1, true);
    assert_eq!(noted(&mut sim), [(note, LATE)]);
    let next = sim.world().resource::<BusinessSchedule>().next.unwrap();
    assert!(next > note, "{next:?}");
}

/// Fällt die einzige Besetzung eines laufenden Fensters weg (kommt mit der
/// Meldung 3 h vor der Schicht nicht vor), schließt es im Folgetick auf dem
/// normalen Weg. Der Laden war offen, also zählt der Tag nicht als geschlossen.
#[test]
fn running_window_without_staff_closes_next_tick() {
    let mut sim = late_world(16 * 60);
    let mut events = run_collect(&mut sim, SimTime::at(0, 10, 0), true);
    enter_customer(&mut sim);
    queue_customer(&mut sim, &mut events);
    let before = windows(&sim);
    let baker = entity(&sim, BAKER);
    sim.world_mut()
        .entity_mut(baker)
        .insert(SickLeave { days: [0].into() });
    // Im Spiel ruft der Takt am Ende des Ticks; hier steht die Uhr schon vor dem
    // nächsten, deshalb schließt das Fenster einen Tick später.
    called_in_sick(&mut sim, &[(BAKER, 0)]);
    let now = sim.now();
    let after = windows(&sim);
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].phase, WindowPhase::Open);
    assert_eq!(after[0].window.closes, now + 1);
    assert_eq!(after[1], before[1]);
    assert_eq!(state(&sim).counters.closed_days, 0);
    step_collect(&mut sim, &mut events);
    step_collect(&mut sim, &mut events);
    assert!(
        of(&events, CUSTOMER)
            .iter()
            .any(|e| e.kind == TaskEventKind::Aborted(AbortReason::ShopClosing)),
        "{events:#?}"
    );
    assert_eq!(state(&sim).counters.closings, 1);
    assert_conserved(&sim);
}

/// Melden sich alle krank, auch im selben Takt, bleibt der Laden zu: keine
/// Fenster, keine Dienste, der Tag zählt genau einmal als geschlossen. Der
/// Kiosk ist nicht betroffen, morgen ist noch offen geplant.
#[test]
fn all_staff_sick_closes_the_day_once() {
    for together in [true, false] {
        let mut sim = late_world(11 * 60);
        sim.run_until(SimTime::at(0, 12, 0), true);
        let (kiosk_before, base) = (
            sim.world().resource::<Businesses>().by_account[&kiosk()].clone(),
            state(&sim).counters.closed_days,
        );
        assert!(!closed_on(sim.world(), &bakery(), 1).unwrap());
        let absent = [(BAKER, 1), (LATE, 1)];
        let mut call_in = |absent: &[(AgentId, u64)]| {
            for &(agent, day) in absent {
                let e = entity(&sim, agent);
                let days = [day].into();
                sim.world_mut().entity_mut(e).insert(SickLeave { days });
            }
            called_in_sick(&mut sim, absent);
        };
        if together {
            call_in(&absent);
        } else {
            call_in(&absent[..1]);
            call_in(&absent[1..]);
        }
        let st = state(&sim);
        assert_eq!(st.counters.closed_days, base + 1, "{together}");
        assert!(st.days[&1].windows.values().all(Vec::is_empty));
        assert!(st.days[&1].duty.is_empty());
        assert!(!st.days[&0].duty.is_empty());
        let kiosk_after = &sim.world().resource::<Businesses>().by_account[&kiosk()];
        assert_eq!(*kiosk_after, kiosk_before);
        // Ein Spätruf für dieselben Tage zählt nicht noch einmal.
        called_in_sick(&mut sim, &absent);
        assert_eq!(state(&sim).counters.closed_days, base + 1);
    }
}
