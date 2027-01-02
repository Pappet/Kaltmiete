//! Krankmeldungen in den Erwartungen „Schichtzeit“ und „Öffnungszeit“ (Issue
//! #57). Die Tests ersetzen die Erkältung aus dem Content durch eine, die nur sie
//! selbst setzen.

use super::*;
use city_content::{IntensityDef, StatusEffectDef, StatusEnd, StatusTrigger};
use city_sim::day_plan::BlockKind;

/// Erkältung, die im Lauf weder schwankt noch endet und nur durch Tests beginnt.
pub(super) fn registry_with_cold() -> Registry {
    let mut registry = registry();
    registry.status_effects.insert(
        "cold".into(),
        StatusEffectDef {
            id: "cold".into(),
            name: "Erkältung".into(),
            cause: None,
            trigger: StatusTrigger::ColdExposure {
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
                min_hours: 200.0,
                max_hours: 200.0,
                warm_percent: 100,
                asleep_percent: 0,
                working_percent: 100,
            },
            need_decay: BTreeMap::from([("energy".to_owned(), 1.5)]),
            utility_by_tag: BTreeMap::new(),
            duration_by_tag: BTreeMap::new(),
            work_quality: -0.3,
            sick_leave_from: Some(0.7),
        },
    );
    registry
}

/// Bewohner von `mini` mit der Rolle `role`, nach `AgentId`.
pub(super) fn with_role(registry: &Registry, role: &str) -> Vec<AgentId> {
    let (sim, _) = build_world(&config(1, Vec::new()), registry).unwrap();
    residents_of(&sim, registry)
        .into_iter()
        .filter(|(_, r)| r.role.as_deref() == Some(role))
        .map(|(id, _)| id)
        .collect()
}

/// Lauf über `days` Tage mit „Schichtzeit“ und „Öffnungszeit“ wie in
/// `mini_7_tage`: `sick` sind ab dem ersten Halt krank, `parked` sitzen
/// ohne Meldung den ganzen Lauf zu Hause.
pub(super) fn run_with(
    registry: &Registry,
    days: u64,
    sick: &[AgentId],
    parked: &[AgentId],
    mut look: impl FnMut(&SimWorld),
) -> Report {
    let expectations = vec![
        Expectation::ShiftAttendance {
            min_share: 0.9,
            roles: BTreeMap::new(),
        },
        Expectation::OpeningTime {
            max_delay_minutes: 5,
        },
    ];
    let mut started = false;
    run_with_hook(&config(days, expectations), registry, |sim| {
        if !started {
            started = true;
            for &id in sick {
                assert!(sim.set_status_for_test(id, "cold", 0.9));
            }
            for &id in parked {
                let world = sim.world();
                let entity = world.resource::<AgentIndex>().0[&id];
                let home = world.get::<KnownPlaces>(entity).unwrap().home.unwrap();
                assert!(sim.park_agent_for_test(id, home, SimTime::at(days, 0, 0)));
            }
        }
        look(sim);
    })
    .unwrap()
}

fn has_agent(v: &Violation, id: AgentId) -> bool {
    v.agent
        .as_deref()
        .is_some_and(|a| a.starts_with(&format!("{id} ")))
}

/// Abnahme: Ein krankgemeldeter Pendler verletzt „Schichtzeit“ nicht. Bleibt er
/// ohne Meldung zu Hause, wird er an jedem Tag gemeldet.
#[test]
fn sick_note_excuses_from_attendance() {
    let registry = registry_with_cold();
    let commuter = with_role(&registry, "commuter")[0];
    let mut sick_blocks = 0;
    let report = run_with(&registry, 2, &[commuter], &[], |sim| {
        let entity = sim.world().resource::<AgentIndex>().0[&commuter];
        let plans = sim.world().get::<DayPlans>(entity).unwrap();
        let block = plans.block_at(sim.now()).map(|b| b.kind);
        sick_blocks += u32::from(block == Some(BlockKind::Sick));
        assert_ne!(block, Some(BlockKind::Work));
    });
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
    assert!(sick_blocks > 0);

    let report = run_with(&registry, 2, &[], &[commuter], |_| {});
    assert_eq!(rules(&report), BTreeSet::from(["Schichtzeit"]));
    assert_eq!(report.violations.len(), 2);
    assert!(report.violations.iter().all(|v| has_agent(v, commuter)));
}

/// Abnahme: Sind beide Bäcker krankgemeldet und springt niemand ein, bleibt die Bäckerei ohne
/// Verstoß zu. Kein Kundenfenster, und jeder Tag zählt einmal als geschlossen.
#[test]
fn bakery_with_all_staff_sick_may_stay_closed() {
    let mut registry = registry_with_cold();
    // Im Viertel gibt es keine Arbeitslosen (Notiz 0094).
    registry
        .replace_household_role("mini", "unemployed", "retiree")
        .unwrap();
    let bakers = with_role(&registry, "baker");
    assert_eq!(bakers.len(), 2);
    let bakery = AccountId::business("mini", "bakery");
    let shop = registry.place_id("mini", "bakery_shop").unwrap();
    let mut closed_days = BTreeMap::new();
    let report = run_with(&registry, 2, &bakers, &[], |sim| {
        let state = &sim.world().resource::<Businesses>().by_account[&bakery];
        let now = sim.now();
        if now.hour() == 12 {
            assert!(state.days[&now.day()].windows[&shop].is_empty());
            closed_days.insert(now.day(), state.counters.closed_days);
        }
    });
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
    assert_eq!(closed_days, BTreeMap::from([(0, 1), (1, 2)]));
    for day in &report.days {
        let bakery = &day.businesses["mini/bakery"];
        assert!(bakery.closed_today && bakery.open_minutes == 0);
        assert!(!day.businesses["mini/kiosk"].closed_today);
    }
}

/// Abnahme (Issue #170, Notiz 0094): Sind beide Bäcker krankgemeldet, öffnet die Bäckerei an
/// jedem Tag pünktlich mit einer Vertretung, und der Report nennt Schicht und Lohn.
#[test]
fn bakery_with_all_staff_sick_opens_with_a_substitute() {
    let registry = registry_with_cold();
    let bakers = with_role(&registry, "baker");
    let report = run_with(&registry, 2, &bakers, &[], |_| {});
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
    for day in &report.days {
        let bakery = &day.businesses["mini/bakery"];
        assert!(!bakery.closed_today && bakery.open_minutes >= 350);
        assert_eq!(bakery.substitute_shifts, 1);
        assert!(bakery.substitute_wages.is_positive());
        assert_eq!(day.businesses["mini/kiosk"].substitute_shifts, 0);
        assert_eq!(day.status.sick_shifts["baker"], 2);
    }
    let csv = report.to_csv();
    for row in [
        "1,vertretung_schichten,mini/bakery,1",
        "1,vertretung_lohn_cent,mini/kiosk,0",
    ] {
        assert!(csv.lines().any(|line| line == row), "{row}");
    }
}

/// Abnahme: Fehlt ein Bäcker ohne Meldung, wird er gemeldet. Ist der andere
/// krankgemeldet, bleibt auch „Öffnungszeit“ rot: Es gab verfügbares Personal.
/// Mit einem Kranken und einem Gesunden öffnet die Bäckerei pünktlich.
#[test]
fn missing_baker_without_note_is_reported() {
    let registry = registry_with_cold();
    let [first, second] = with_role(&registry, "baker")[..] else {
        panic!("zwei Bäcker erwartet");
    };
    let report = run_with(&registry, 1, &[], &[first], |_| {});
    assert_eq!(rules(&report), BTreeSet::from(["Schichtzeit"]));
    assert!(report.violations.iter().all(|v| has_agent(v, first)));

    let report = run_with(&registry, 1, &[second], &[first], |_| {});
    assert_eq!(
        rules(&report),
        BTreeSet::from(["Schichtzeit", "Öffnungszeit"])
    );
    for v in &report.violations {
        assert!(v.agent.is_none() || has_agent(v, first), "{v}");
        assert!(!v.message.contains("Kiosk"), "{v}");
    }

    let report = run_with(&registry, 1, &[second], &[], |_| {});
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
    assert!(report.days[0].businesses["mini/bakery"].open_minutes > 0);
}

/// Ein Laden ohne jedes Personal ist nicht entschuldigt, auch nicht durch
/// Kranke, die woanders arbeiten oder an dem Tag frei haben.
#[test]
fn only_own_staff_with_a_shift_excuses_the_shop() {
    let registry = registry();
    let (sim, _) = build_world(&config(1, Vec::new()), &registry).unwrap();
    let residents = residents_of(&sim, &registry);
    let shop = registry.place_id("mini", "kiosk_shop").unwrap();
    let staff: Vec<AgentId> = residents
        .iter()
        .filter(|(_, r)| r.role.as_deref() == Some("shopkeeper"))
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(staff.len(), 2);
    let excused_after = |left: &BTreeMap<HouseholdId, SimTime>, sick: &[(AgentId, u64)], day| {
        let sick = sick.iter().copied().collect();
        status::all_staff_sick(&registry, &residents, &sick, left, shop, day)
    };
    let excused = |sick: &[(AgentId, u64)], day| excused_after(&BTreeMap::new(), sick, day);
    assert!(!excused(&[], 0));
    assert!(!excused(&[(staff[0], 0)], 0));
    assert!(!excused(&[(staff[0], 0), (staff[1], 1)], 0));
    assert!(excused(&[(staff[0], 0), (staff[1], 0)], 0));
    // Sonntag hat im Kiosk niemand Schicht.
    assert!(!excused(&[(staff[0], 6), (staff[1], 6)], 6));
    let nobody = BTreeMap::new();
    let all = staff.iter().map(|&id| (id, 0)).collect();
    let none = BTreeMap::new();
    assert!(!status::all_staff_sick(
        &registry, &nobody, &all, &none, shop, 0
    ));
    // Wer an einem früheren Tag weggezogen ist, wird nicht mehr erwartet. Sind alle
    // weg, ist der Laden ohne Personal.
    let home = |id: AgentId| residents[&id].household.unwrap();
    assert_ne!(home(staff[0]), home(staff[1]));
    let left_on = |ids: &[AgentId], day| -> BTreeMap<_, _> {
        let at = SimTime::at(day, 8, 0);
        ids.iter().map(|&id| (home(id), at)).collect()
    };
    let sick = [(staff[0], 2)];
    assert!(!excused_after(&left_on(&staff[1..], 2), &sick, 2));
    assert!(excused_after(&left_on(&staff[1..], 1), &sick, 2));
    assert!(!excused_after(&left_on(&staff, 1), &sick, 2));
}
