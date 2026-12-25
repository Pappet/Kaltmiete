use super::super::tests::{active, cold, fixed_room, idle_at, need, registry_with_cold, room_with};
use super::super::{StatusEvent, StatusEventKind};
use super::*;
use crate::objects::InteractionContext;
use crate::test_support::{place, set_needs};
use crate::world::SimWorld;
use city_content::Registry;
use city_core::{AgentId, ObjectId};
use std::collections::BTreeSet;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;

/// Rechnet bis einschließlich zum Takt `at`: `run_until` hört vor seinem Ziel
/// auf.
fn run_through(sim: &mut SimWorld, at: SimTime) {
    assert!(at.is_aligned(PERIOD), "{at:?} liegt nicht auf dem Raster");
    sim.run_until(at + 1, true);
}

/// Setzt die Temperatur im Wohnraum neu.
fn set_living(sim: &mut SimWorld, temp: f32) {
    fixed_room(sim, "apt_1_living", temp);
}

fn progress(sim: &SimWorld, agent: Entity, id: &str) -> Option<TriggerProgress> {
    sim.world()
        .get::<StatusEffects>(agent)?
        .progress
        .get(id)
        .copied()
}

/// Ereignisse des Effekts `id`. Andere fallen weg: In langen Läufen ohne
/// Schlaf wird jeder Agent auch erschöpft.
fn events_of(sim: &mut SimWorld, id: &str) -> Vec<StatusEvent> {
    sim.drain_status_events()
        .into_iter()
        .filter(|e| match &e.kind {
            StatusEventKind::Started { status, .. } | StatusEventKind::Ended { status, .. } => {
                status == id
            }
            _ => false,
        })
        .collect()
}

/// Ein Agent im Wohnraum mit fester Temperatur.
fn one_in(reg: &Registry, temp: f32) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(1, reg);
    let room = fixed_room(&mut sim, "apt_1_living", temp);
    let agent = idle_at(&mut sim, 1, room);
    (sim, agent)
}

// ---------------------------------------------------------------------------
// Auslöser
// ---------------------------------------------------------------------------

/// Abnahme: Nach 7 h 30 und 7 h 55 unter 16 °C ist niemand krank, nach 8 h bricht
/// genau eine Erkältung aus. Knapp über der Schwelle bricht keine aus.
#[test]
fn cold_breaks_out_after_eight_hours_and_not_before() {
    let reg = registry_with_cold();
    let (mut sim, agent) = one_in(&reg, 14.0);
    for (at, ticks) in [
        (SimTime::at(0, 7, 30), 7 * HOUR + HOUR / 2),
        (SimTime::at(0, 7, 55), 8 * HOUR - PERIOD),
    ] {
        run_through(&mut sim, at);
        assert_eq!(active(&sim, agent, "cold"), None, "{at:?}");
        let expected = TriggerProgress {
            ticks,
            sampled: true,
        };
        assert_eq!(progress(&sim, agent, "cold"), Some(expected));
    }
    let outbreak = SimTime::at(0, 8, 0);
    sim.run_until(outbreak, true);
    assert_eq!(active(&sim, agent, "cold"), None, "vor dem Takt");
    run_through(&mut sim, outbreak);
    let source = StatusSource::Cold(place(&sim, "apt_1_living"));
    let started = active(&sim, agent, "cold").unwrap();
    assert_eq!(
        (started.intensity, started.since, started.source),
        (0.4, outbreak, source)
    );
    assert!((48 * HOUR..=96 * HOUR).contains(&started.remaining));
    assert_eq!(progress(&sim, agent, "cold"), None, "Zähler ruht");

    // Weitere Kälte löst keinen zweiten Ausbruch aus.
    run_through(&mut sim, SimTime::at(1, 0, 0));
    assert_eq!(progress(&sim, agent, "cold"), None);
    let events = events_of(&mut sim, "cold");
    assert_eq!(
        events,
        [StatusEvent {
            at: outbreak,
            agent: AgentId(1),
            kind: StatusEventKind::Started {
                status: "cold".into(),
                intensity: 0.4,
                source,
            },
        }]
    );

    let (mut sim, agent) = one_in(&reg, 16.0);
    run_through(&mut sim, SimTime::at(0, 12, 0));
    assert!(events_of(&mut sim, "cold").is_empty());
    assert_eq!(progress(&sim, agent, "cold"), None);
}

/// Wer zwischen zwei Takten in die Kälte kommt, wird 8 h nach der ersten kalten
/// Stichprobe krank, also nie zu früh.
#[test]
fn cold_that_begins_between_samples_counts_from_the_first_sample() {
    let (mut sim, agent) = one_in(&registry_with_cold(), 21.0);
    sim.run_until(SimTime::at(0, 1, 2) + 7, true);
    set_living(&mut sim, 14.0);
    run_through(&mut sim, SimTime::at(0, 9, 0));
    assert_eq!(active(&sim, agent, "cold"), None);
    run_through(&mut sim, SimTime::at(0, 9, 5));
    assert_eq!(
        active(&sim, agent, "cold").unwrap().since,
        SimTime::at(0, 9, 5)
    );
}

/// Abnahme: Der Zähler sinkt ab 18 °C halb so schnell, wie er in der Kälte
/// steigt, und steht dazwischen und draußen. Danach zählt die Kälte weiter, und
/// ein leerer Zähler verschwindet.
#[test]
fn cold_counter_recovers_at_half_speed_and_pauses_outdoors() {
    let reg = registry_with_cold();
    let mut sim = SimWorld::new(1, &reg);
    crate::climate::init_district(sim.world_mut(), &reg, "ai_test");
    let living = fixed_room(&mut sim, "apt_1_living", 14.0);
    let agent = idle_at(&mut sim, 1, living);
    let ticks = |sim: &SimWorld| progress(sim, agent, "cold").map(|p| p.ticks);
    run_through(&mut sim, SimTime::at(0, 4, 0));
    assert_eq!(ticks(&sim), Some(4 * HOUR));

    // Warm: eine Stunde nimmt eine halbe zurück.
    set_living(&mut sim, 18.0);
    run_through(&mut sim, SimTime::at(0, 5, 0));
    let expected = TriggerProgress {
        ticks: 4 * HOUR - HOUR / 2,
        sampled: false,
    };
    assert_eq!(progress(&sim, agent, "cold"), Some(expected));

    // Zwischen 16 und 18 °C und auf der kalten Straße steht er.
    set_living(&mut sim, 17.0);
    run_through(&mut sim, SimTime::at(0, 6, 0));
    assert_eq!(progress(&sim, agent, "cold"), Some(expected));
    let street = place(&sim, "street_main");
    sim.place_agent(agent, street, crate::ai::KnownPlaces::default());
    run_through(&mut sim, SimTime::at(0, 9, 0));
    let outside = *sim.room_climate().place(street).unwrap();
    assert!(!outside.indoor && outside.temp < 16.0, "{outside:?}");
    assert_eq!(progress(&sim, agent, "cold"), Some(expected));

    // Zurück in die Kälte: Es fehlen 4 h 30 ab der ersten kalten Stichprobe.
    set_living(&mut sim, 14.0);
    sim.place_agent(agent, living, crate::ai::KnownPlaces::default());
    run_through(&mut sim, SimTime::at(0, 13, 30));
    assert_eq!(active(&sim, agent, "cold"), None);
    assert_eq!(ticks(&sim), Some(8 * HOUR - PERIOD));

    // Lange Wärme leert den Zähler ganz.
    set_living(&mut sim, 21.0);
    set_needs(&mut sim, agent, &[]);
    run_through(&mut sim, SimTime::at(1, 5, 30));
    assert_eq!(progress(&sim, agent, "cold"), None);
    assert!(sim.world().get::<StatusEffects>(agent).is_none());
    assert!(events_of(&mut sim, "cold").is_empty());
}

/// Abnahme: Energie unter 15 löst nach 4 h die Erschöpfung aus, nach 3 h 55
/// noch nicht.
#[test]
fn exhaustion_needs_four_hours_of_low_energy() {
    let (mut sim, agent) = one_in(&registry_with_cold(), 21.0);
    set_needs(&mut sim, agent, &[("energy", 14.0)]);
    run_through(&mut sim, SimTime::at(0, 3, 55));
    assert_eq!(active(&sim, agent, "exhaustion"), None);
    run_through(&mut sim, SimTime::at(0, 4, 0));
    let started = active(&sim, agent, "exhaustion").unwrap();
    assert_eq!(
        started,
        ActiveStatus {
            intensity: 1.0,
            remaining: 6 * HOUR,
            since: SimTime::at(0, 4, 0),
            source: StatusSource::LowNeed,
            sick_note: false,
            asleep: false,
        }
    );
}

/// Eine Stichprobe mit Energie ab 15 setzt den Zähler der Erschöpfung zurück.
/// Gezählt wird der fortgeschriebene Wert, nicht der gespeicherte.
#[test]
fn energy_at_the_threshold_resets_exhaustion() {
    let (mut sim, agent) = one_in(&registry_with_cold(), 21.0);
    // 17 − 4 je Stunde: um 00:30 genau 15, um 00:35 darunter.
    set_needs(&mut sim, agent, &[("energy", 17.0)]);
    sim.run_until(SimTime::at(0, 0, 30), true);
    assert_eq!(need(&sim, agent, "energy"), 15.0);
    run_through(&mut sim, SimTime::at(0, 0, 30));
    assert_eq!(progress(&sim, agent, "exhaustion"), None);
    run_through(&mut sim, SimTime::at(0, 4, 0));
    let expected = TriggerProgress {
        ticks: 3 * HOUR + 5 * PERIOD,
        sampled: true,
    };
    assert_eq!(progress(&sim, agent, "exhaustion"), Some(expected));

    // 15,4: um 04:05 noch über 15, um 04:10 wieder darunter.
    set_needs(&mut sim, agent, &[("energy", 15.4)]);
    run_through(&mut sim, SimTime::at(0, 4, 5));
    assert_eq!(progress(&sim, agent, "exhaustion"), None);
    run_through(&mut sim, SimTime::at(0, 8, 5));
    assert_eq!(active(&sim, agent, "exhaustion"), None);
    run_through(&mut sim, SimTime::at(0, 8, 10));
    assert!(active(&sim, agent, "exhaustion").is_some());
}

// ---------------------------------------------------------------------------
// Verlauf und Ende
// ---------------------------------------------------------------------------

/// Wirkung eines Abschnitts auf Restdauer und Intensität je Temperatur und
/// Schlaf: 600, 750 oder 900 Ticks. Bei der Arbeit sind es überall 300, und die
/// Intensität sinkt halb so schnell; in der Kälte steigt sie wie sonst.
#[test]
fn section_advances_a_cold_by_warmth_and_sleep() {
    let def = cold();
    let room = |temp: f32| Some((PlaceId(1), temp));
    let (start, now) = (SimTime::at(0, 1, 0), SimTime::at(0, 1, 5));
    let running = |asleep: bool| ActiveStatus {
        intensity: 0.5,
        remaining: 10_000,
        since: start,
        source: StatusSource::Test,
        sick_note: false,
        asleep,
    };
    for (what, room, asleep, working, elapsed, per_hour) in [
        ("kalt, wach", room(15.9), false, false, 600, 0.05),
        ("kalt, schlafend", room(15.9), true, false, 750, 0.05),
        ("16 °C, wach", room(16.0), false, false, 600, 0.0),
        ("17 °C, schlafend", room(17.0), true, false, 750, 0.0),
        ("18 °C, wach", room(18.0), false, false, 750, -0.01),
        ("21 °C, schlafend", room(21.0), true, false, 900, -0.015),
        ("draußen, wach", None, false, false, 600, 0.0),
        ("Arbeit, 21 °C", room(21.0), false, true, 300, -0.005),
        ("Arbeit, 17 °C", room(17.0), false, true, 300, 0.0),
        ("Arbeit, kalt", room(15.9), false, true, 300, 0.05),
        ("Arbeit auswärts", None, false, true, 300, 0.0),
    ] {
        let sample = Sample {
            now,
            room,
            asleep,
            working,
        };
        // Für die Restdauer zählt nur die Stichprobe am Ende des Abschnitts.
        for before in [false, true] {
            let mut a = running(before);
            assert!(!advance(&def, &mut a, &sample), "{what}");
            assert_eq!(10_000 - a.remaining, elapsed, "{what}");
            assert!(
                (a.intensity - (0.5 + per_hour / 12.0)).abs() < 1e-6,
                "{what}: {}",
                a.intensity
            );
            assert_eq!(a.asleep, asleep, "{what}");
        }
        // Angebrochener erster Abschnitt: Nur der Schlaf wird abgetastet.
        let mut a = running(!asleep);
        a.since = start + 1;
        assert!(!advance(&def, &mut a, &sample));
        assert_eq!((a.remaining, a.intensity), (10_000, 0.5), "{what}");
        assert_eq!(a.asleep, asleep, "{what}");
    }
    // Das Ende kommt mit dem Abschnitt, der die Restdauer aufbraucht.
    let sample = Sample {
        now,
        room: room(17.0),
        asleep: false,
        working: false,
    };
    for (remaining, ends) in [(599, true), (600, true), (601, false)] {
        let mut a = running(false);
        a.remaining = remaining;
        assert_eq!(advance(&def, &mut a, &sample), ends, "{remaining}");
    }
}

/// Verläufe von 200 Bewohnern (gleicher Seed) mit Erkältung ab Mitternacht im
/// Raum mit `temp`: gezogene Dauer und Ende je Agent.
fn courses(temp: f32) -> Vec<(u64, Option<u64>)> {
    let (mut sim, agents) = room_with(200, temp);
    let drawn: Vec<u64> = agents
        .iter()
        .enumerate()
        .map(|(i, &agent)| {
            assert!(sim.set_status_for_test(AgentId(i as u32 + 1), "cold", 0.4));
            active(&sim, agent, "cold").unwrap().remaining
        })
        .collect();
    run_through(&mut sim, SimTime::at(4, 0, 0));
    let mut ends = BTreeMap::new();
    for e in events_of(&mut sim, "cold") {
        if matches!(e.kind, StatusEventKind::Ended { .. }) {
            assert!(ends.insert(e.agent, e.at.ticks()).is_none());
        }
    }
    (0..200)
        .map(|i| (drawn[i], ends.get(&AgentId(i as u32 + 1)).copied()))
        .collect()
}

/// Abnahme: Die Dauer liegt für 200 IDs in 48–96 h. Bei 17 °C wach endet die
/// Erkältung im ersten Takt ab der gezogenen Dauer, bei 21 °C mit demselben
/// Wurf um ein Fünftel früher. In dauerhafter Kälte von 14 °C endet sie auch, und
/// 8 h später bricht die nächste aus.
#[test]
fn cold_lasts_the_drawn_duration_and_warmth_shortens_it() {
    let neutral = courses(17.0);
    let warm = courses(21.0);
    for (&(drawn, end), &(same, warm_end)) in neutral.iter().zip(&warm) {
        assert!((48 * HOUR..=96 * HOUR).contains(&drawn), "{drawn}");
        assert_eq!(end, Some(drawn.div_ceil(PERIOD) * PERIOD));
        assert_eq!(same, drawn, "gleicher Seed, gleicher Wurf");
        assert_eq!(warm_end, Some(drawn.div_ceil(750) * PERIOD));
        assert!(warm_end < end);
    }

    let (mut sim, agent) = one_in(&registry_with_cold(), 14.0);
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.4));
    let drawn = active(&sim, agent, "cold").unwrap().remaining;
    let end = SimTime(drawn.next_multiple_of(PERIOD));
    run_through(&mut sim, end + 8 * HOUR);
    let events = events_of(&mut sim, "cold");
    let times: Vec<SimTime> = events.iter().map(|e| e.at).collect();
    assert_eq!(times, [SimTime::ZERO, end, end + 8 * HOUR], "{events:?}");
}

/// Die Intensität steigt in der Kälte von 0,4 bis 1, überschreitet 0,7 nach
/// rund 6 h und sinkt in Wärme bis zur Untergrenze.
#[test]
fn intensity_rises_in_the_cold_and_falls_in_warmth() {
    let (mut sim, agent) = one_in(&registry_with_cold(), 14.0);
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.4));
    let intensity = |sim: &SimWorld| active(sim, agent, "cold").unwrap().intensity;
    run_through(&mut sim, SimTime::at(0, 5, 30));
    assert!(intensity(&sim) < 0.69, "{}", intensity(&sim));
    run_through(&mut sim, SimTime::at(0, 6, 30));
    assert!(intensity(&sim) > 0.71, "{}", intensity(&sim));
    run_through(&mut sim, SimTime::at(0, 13, 0));
    assert_eq!(intensity(&sim), 1.0);
    set_living(&mut sim, 21.0);
    run_through(&mut sim, SimTime::at(0, 23, 0));
    assert!((intensity(&sim) - 0.9).abs() < 1e-3, "{}", intensity(&sim));

    // 0,3 in Wärme: nach 20 h an der Untergrenze 0,1, dort bleibt sie.
    let (mut sim, agent) = one_in(&registry_with_cold(), 21.0);
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.3));
    run_through(&mut sim, SimTime::at(1, 6, 0));
    assert_eq!(active(&sim, agent, "cold").unwrap().intensity, 0.1);
}

/// Der Takt sieht die Temperatur, die das Raumklima im selben Takt schreibt: Im
/// ersten Takt mit unter 16 °C steht schon die erste kalte Stichprobe.
#[test]
fn status_sees_the_room_temperature_of_the_same_tick() {
    let reg = registry_with_cold();
    let mut sim = SimWorld::new(1, &reg);
    // Ohne Heizkörper kühlt die Wohnung aus.
    crate::climate::init_district(sim.world_mut(), &reg, "ai_test");
    let living = place(&sim, "apt_1_living");
    let agent = idle_at(&mut sim, 1, living);
    let mut tick = SimTime::ZERO;
    loop {
        run_through(&mut sim, tick);
        if sim.room_climate().temperature(living).unwrap() < 16.0 {
            break;
        }
        assert_eq!(progress(&sim, agent, "cold"), None, "{tick:?}");
        tick = tick + PERIOD;
        assert!(tick < SimTime::at(1, 0, 0), "kühlt nicht aus");
    }
    assert!(tick > SimTime::ZERO);
    let first = TriggerProgress {
        ticks: 0,
        sampled: true,
    };
    assert_eq!(progress(&sim, agent, "cold"), Some(first));
}

/// Registry mit einer Erkältung von genau 10 h.
fn ten_hours() -> Registry {
    let mut reg = registry_with_cold();
    let cold = reg.status_effects.get_mut("cold").unwrap();
    if let StatusEnd::Duration {
        min_hours,
        max_hours,
        ..
    } = &mut cold.end
    {
        (*min_hours, *max_hours) = (10.0, 10.0);
    }
    reg
}

/// Dieselbe Erkältung ab Mitternacht im selben warmen Raum: frei, krankgemeldet,
/// in der Schicht zu Hause oder in der Schicht am Arbeitsplatz. Nur die letzte
/// heilt langsamer, und erst ab Schichtbeginn. Der Bäcker im warmen Laden bekommt
/// keinen Zuschlag für die Wärme.
#[test]
fn working_while_sick_slows_the_recovery() {
    let reg = ten_hours();
    // Ohne Objekte und bekannte Orte bleibt der Bewohner, wo er ist.
    let run = |role: &str, at: &str, intensity: f32| {
        let mut sim = SimWorld::new(1, &reg);
        let shop = place(&sim, "bakery_floor");
        let here = fixed_room(&mut sim, at, 21.0);
        let id = AgentId(1);
        let agent = sim.spawn_agent_with_role(id, role, Some(shop)).unwrap();
        sim.place_agent(agent, here, crate::ai::KnownPlaces::default());
        assert!(sim.set_status_for_test(id, "cold", intensity));
        let plans = sim.world().get::<DayPlans>(agent).unwrap().clone();
        run_through(&mut sim, SimTime::at(0, 23, 0));
        let events = events_of(&mut sim, "cold");
        assert_eq!(events.len(), 2, "{events:?}");
        (events[1].at, plans.next_shift_start(SimTime::ZERO))
    };
    // 10 h mit 125 %.
    let normal = SimTime::at(0, 8, 0);
    assert_eq!(run("retiree", "bakery_floor", 0.4).0, normal);
    assert_eq!(run("baker", "bakery_floor", 0.9).0, normal, "krankgemeldet");
    assert_eq!(run("baker", "apt_1_living", 0.4).0, normal, "zu Hause");

    let (end, shift) = run("baker", "bakery_floor", 0.4);
    // Abschnitte vor der Schicht zu je 750, danach zu je 300 Ticks.
    let before = shift.unwrap().ticks().div_ceil(PERIOD) - 1;
    let after = (10 * HOUR - 750 * before).div_ceil(300);
    assert_eq!(end, SimTime((before + after) * PERIOD));
    assert!(end > normal + 4 * HOUR, "{end}");
}

/// Wer Flaschen sammelt, arbeitet in der Schicht an jedem Außenort, nicht nur am
/// Treffpunkt (Issue #79): Zwei Stunden davon kosten eine. Drinnen, in der
/// Freizeit und in anderen Rollen heilt dieselbe Erkältung auf dem Gehweg normal.
#[test]
fn collector_works_outdoors_everywhere() {
    let reg = ten_hours();
    let end = |role: &str, at: &str, day: u64| {
        let mut sim = SimWorld::new(1, &reg);
        sim.world_mut().resource_mut::<Clock>().now = SimTime::at(day, 0, 0);
        let meeting = place(&sim, "bakery_floor");
        let here = place(&sim, at);
        let id = AgentId(1);
        let agent = sim.spawn_agent_with_role(id, role, Some(meeting)).unwrap();
        sim.place_agent(agent, here, crate::ai::KnownPlaces::default());
        // Innen neutral: weder kalt noch warm.
        if at != "street_main" {
            fixed_room(&mut sim, at, 17.0);
        }
        assert!(sim.set_status_for_test(id, "cold", 0.4));
        run_through(&mut sim, SimTime::at(day, 13, 0));
        assert_eq!(sim.world().get::<Location>(agent).unwrap().place, here);
        let events = events_of(&mut sim, "cold");
        assert_eq!(events.len(), 2, "{events:?}");
        events[1].at
    };
    // Abschnitte zu 5 Minuten: Zwei Stunden Schicht sind 24, gleich wo sie im
    // Raster beginnt.
    let normal = SimTime::at(0, 10, 0);
    assert_eq!(end("bottle_collector", "street_main", 0), normal + HOUR);
    assert_eq!(end("bottle_collector", "bakery_floor", 0), normal + HOUR);
    assert_eq!(end("bottle_collector", "apt_1_living", 0), normal);
    assert_eq!(end("unemployed", "street_main", 0), normal);
    assert_eq!(end("baker", "street_main", 0), normal);
    let sunday = SimTime::at(6, 10, 0);
    assert_eq!(end("bottle_collector", "street_main", 6), sunday);
}

/// Im Mini-Viertel arbeiten drei leicht Kranke wirklich: Bäcker im Laden, Pendler
/// auswärts, Handwerker in der Werkstatt und beim Kunden. Jeder Abschnitt dort
/// zählt halb, jeder andere mindestens voll, auch in der Schicht auf dem Weg.
#[test]
fn sick_workers_heal_at_half_speed_only_at_work() {
    let reg = registry_with_cold();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    let radiator = crate::population::object_id("mini", "b_flat_1_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let mut sick = BTreeMap::new();
    for (&id, &entity) in &sim.world().resource::<AgentIndex>().0 {
        if let Some(role) = sim.world().get::<crate::day_plan::Role>(entity) {
            sick.entry(role.role_id.clone()).or_insert((id, entity));
        }
    }
    sick.retain(|role, _| ["baker", "commuter", "craftsman"].contains(&role.as_str()));
    assert_eq!(sick.len(), 3);
    for &(id, _) in sick.values() {
        assert!(sim.set_status_for_test(id, "cold", 0.4));
    }
    let key = |sim: &SimWorld, entity: Entity| {
        let here = sim.world().get::<Location>(entity).unwrap().place;
        let places = sim.world().resource::<crate::ai::PlaceIndex>();
        places.meta(here).unwrap().key.clone()
    };
    let mut seen: BTreeMap<(String, bool, u64), BTreeSet<String>> = BTreeMap::new();
    let mut tick = SimTime::ZERO;
    let left = |sim: &SimWorld, entity| active(sim, entity, "cold").map(|a| a.remaining);
    while tick < SimTime::at(1, 20, 0) {
        run_through(&mut sim, tick);
        let before: Vec<_> = sick.values().map(|&(_, e)| left(&sim, e)).collect();
        tick = tick + PERIOD;
        run_through(&mut sim, tick);
        for ((role, &(_, entity)), before) in sick.iter().zip(before) {
            let (Some(before), Some(after)) = (before, left(&sim, entity)) else {
                continue;
            };
            let plans = sim.world().get::<DayPlans>(entity).unwrap();
            let shift = working_at(plans, tick);
            let entry = seen.entry((role.clone(), shift, before - after));
            entry.or_default().insert(key(&sim, entity));
        }
    }
    let at = |role: &str, shift: bool, ticks: u64| {
        let places = seen.get(&(role.to_owned(), shift, ticks));
        places.cloned().unwrap_or_default()
    };
    assert_eq!(seen.keys().filter(|k| !k.1 && k.2 < PERIOD).count(), 0);
    let half: BTreeSet<_> = seen.keys().filter(|k| k.2 < PERIOD).map(|k| k.2).collect();
    assert_eq!(half, [PERIOD / 2].into(), "{seen:#?}");
    assert!(at("baker", true, 300).contains("bakery_shop"));
    assert_eq!(at("commuter", true, 300).len(), 1, "{seen:#?}");
    let craftsman = at("craftsman", true, 300);
    assert!(
        craftsman.iter().any(|p| p.starts_with("b_flat_1")),
        "{craftsman:?}"
    );
    // Unterwegs in der Schicht heilt jeder normal.
    let on_the_way = seen.iter().filter(|(k, _)| k.1 && k.2 >= PERIOD);
    assert!(on_the_way.count() > 0, "{seen:#?}");
}

/// Nach der Genesung zählt ein kalter Raum wieder von vorn.
#[test]
fn counter_starts_over_after_recovery() {
    let mut reg = registry_with_cold();
    reg.status_effects.get_mut("cold").unwrap().end = StatusEnd::Duration {
        min_hours: 1.0,
        max_hours: 1.0,
        warm_percent: 125,
        asleep_percent: 25,
        working_percent: 50,
    };
    let (mut sim, agent) = one_in(&reg, 17.0);
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.4));
    run_through(&mut sim, SimTime::at(0, 0, 55));
    assert_eq!(active(&sim, agent, "cold").unwrap().remaining, PERIOD);
    run_through(&mut sim, SimTime::at(0, 1, 0));
    assert_eq!(active(&sim, agent, "cold"), None);
    assert!(sim.world().get::<StatusEffects>(agent).is_none());
    set_living(&mut sim, 14.0);
    run_through(&mut sim, SimTime::at(0, 9, 0));
    assert_eq!(active(&sim, agent, "cold"), None);
    run_through(&mut sim, SimTime::at(0, 9, 5));
    assert!(active(&sim, agent, "cold").is_some());
}

/// Abnahme: Die Erschöpfung endet nach 6 h Schlaf, auch in zwei Stücken. Ein
/// Abschnitt zählt nur, wenn der Agent an beiden Enden schläft; wach vergeht
/// nichts.
#[test]
fn exhaustion_ends_after_six_hours_of_sleep_in_two_pieces() {
    let mut sim = SimWorld::new(1, &registry_with_cold());
    // Ohne Ort entscheidet der Agent nichts selbst.
    let agent = sim.spawn_agent(AgentId(1));
    let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
    set_needs(&mut sim, agent, &[("energy", 20.0)]);
    let sleep = |sim: &mut SimWorld, ticks: u64| {
        let ctx = InteractionContext::npc(true, false);
        sim.start_interaction_with_duration(agent, bed, "bed.sleep", ctx, Some(ticks))
            .unwrap()
    };
    let missing = |sim: &SimWorld| active(sim, agent, "exhaustion").map(|a| a.remaining);
    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));

    // Von 00:02 bis 03:07 geschlafen: Stichproben 00:05 bis 03:05, also 3 h.
    sim.run_until(SimTime::at(0, 0, 2), true);
    let first_end = sleep(&mut sim, 3 * HOUR + PERIOD);
    assert_eq!(first_end, SimTime::at(0, 3, 7));
    run_through(&mut sim, SimTime::at(0, 5, 0));
    assert_eq!(missing(&sim), Some(3 * HOUR));

    let second_end = sleep(&mut sim, 5 * HOUR);
    assert!(second_end > SimTime::at(0, 8, 5));
    // Erste schlafende Stichprobe 05:05.
    run_through(&mut sim, SimTime::at(0, 8, 0));
    assert_eq!(missing(&sim), Some(PERIOD));
    run_through(&mut sim, SimTime::at(0, 8, 5));
    assert_eq!(missing(&sim), None);
    let events = events_of(&mut sim, "exhaustion");
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1].at, SimTime::at(0, 8, 5));
}

// ---------------------------------------------------------------------------
// Hash, Ereignissprung, Protokoll
// ---------------------------------------------------------------------------

/// Abnahme: Voller Lauf und Ereignissprung sowie Lauf mit und ohne `DecisionLog`
/// haben an jedem Halt denselben Hash. Mini-Viertel mit kaputter Heizung,
/// kurzer Erkältung und einem Effekt auf krummem Tick; Beginn aus Kälte und
/// beide Enden kommen vor.
#[test]
fn fast_path_and_logging_do_not_change_the_course() {
    let mut reg = registry_with_cold();
    reg.status_effects.get_mut("cold").unwrap().end = StatusEnd::Duration {
        min_hours: 10.0,
        max_hours: 14.0,
        warm_percent: 125,
        asleep_percent: 25,
        working_percent: 50,
    };
    let breakdown = SimTime::at(0, 20, 3) + 7;
    let repair = SimTime::at(1, 22, 1) + 3;
    let run = |fast: bool, logging: bool| {
        let mut sim = SimWorld::new(3, &reg);
        sim.set_decision_logging(logging);
        sim.populate_district(&reg, "mini").unwrap();
        let radiator = crate::population::object_id("mini", "a_flat_1_radiator");
        let mut hashes = Vec::new();
        let mut run_to = |sim: &mut SimWorld, to: SimTime| {
            sim.run_until(to, fast);
            hashes.push(sim.state_hash());
        };
        run_to(&mut sim, SimTime::at(0, 13, 1) + 5);
        let id = *sim
            .world()
            .resource::<AgentIndex>()
            .0
            .keys()
            .next()
            .unwrap();
        assert!(sim.set_status_for_test(id, "exhaustion", 1.0));
        run_to(&mut sim, breakdown);
        assert!(sim.set_object_flag(radiator, "broken", true));
        for to in [SimTime::at(1, 5, 0) + 1, SimTime::at(1, 14, 7) + 3, repair] {
            run_to(&mut sim, to);
        }
        assert!(sim.set_object_flag(radiator, "broken", false));
        run_to(&mut sim, SimTime::at(2, 9, 0));
        run_to(&mut sim, SimTime::at(3, 0, 0) + 1);
        (hashes, sim.drain_status_events(), sim.schedule_runs())
    };
    let (hashes, events, fast_runs) = run(true, false);
    let (full_hashes, full_events, full_runs) = run(false, false);
    assert_eq!(hashes, full_hashes);
    assert_eq!(events, full_events);
    assert!(fast_runs * 10 < full_runs, "{fast_runs} von {full_runs}");
    let (logged_hashes, logged_events, _) = run(true, true);
    assert_eq!(hashes, logged_hashes);
    assert_eq!(events, logged_events);

    // Nicht leer: Kälte hat krank gemacht, und beide Effekte sind zu Ende.
    let started_by_cold = events.iter().any(|e| {
        matches!(&e.kind, StatusEventKind::Started { status, source: StatusSource::Cold(_), .. }
            if status == "cold")
    });
    let ended = |id: &str| {
        events
            .iter()
            .any(|e| matches!(&e.kind, StatusEventKind::Ended { status, .. } if status == id))
    };
    assert!(started_by_cold, "{events:?}");
    assert!(ended("cold") && ended("exhaustion"), "{events:?}");
}
