//! Kennzahlen der Status-Effekte im Report (Issue #57).

use super::sick_leave::{registry_with_cold, run_with, with_role};
use super::*;
use city_content::StatusEnd;
use city_sim::{StatusEventKind, StatusSource};

/// Zeilen zur Krankheit in der Reihenfolge des CSV, ohne den Kater (Notiz 0107).
fn status_rows(csv: &str) -> Vec<&str> {
    let own = |line: &&str| {
        let mut cells = line.split(',').skip(1);
        let (metric, key) = (cells.next().unwrap(), cells.next().unwrap());
        metric.starts_with("status_") && key != "hangover"
            || ["krankmeldungstage", "lohnausfall_cent"].contains(&metric)
    };
    csv.lines().filter(own).collect()
}

/// Abnahme „Kennzahlen im Report“, vom Effekt bis zur CSV-Zeile: Ein Pendler und
/// ein Bäcker sind ab Montag 00:10 genau 60 h krank. Beiden fallen drei Schichten
/// aus, am Zahltag (Tag 8) fehlt nur dem Pendler Lohn: 3 von 5 Schichten aus 640 €.
#[test]
fn status_metrics_in_csv() {
    let mut registry = registry_with_cold();
    registry.status_effects.get_mut("cold").unwrap().end = StatusEnd::Duration {
        min_hours: 60.0,
        max_hours: 60.0,
        warm_percent: 100,
        asleep_percent: 0,
        working_percent: 100,
    };
    let sick = [
        with_role(&registry, "commuter")[0],
        with_role(&registry, "baker")[0],
    ];
    let report = run_with(&registry, 8, &sick, &[], |_| {});
    assert!(report.violations.is_empty(), "{:#?}", report.violations);
    let csv = report.to_csv();
    let mut expected: Vec<String> = [
        "1,status_faelle,cold,2",
        "1,status_aktiv,cold,2",
        "1,krankmeldungstage,baker,1",
        "1,krankmeldungstage,commuter,1",
        "1,lohnausfall_cent,,0",
        "2,status_aktiv,cold,2",
        "2,krankmeldungstage,baker,1",
        "2,krankmeldungstage,commuter,1",
        "2,lohnausfall_cent,,0",
    ]
    .map(String::from)
    .to_vec();
    for day in 3..=8 {
        expected.push(format!("{day},status_dauer_mittel_h,cold,60.0"));
        expected.push(format!("{day},status_dauer_max_h,cold,60.0"));
        if day == 3 {
            expected.push("3,krankmeldungstage,baker,1".into());
            expected.push("3,krankmeldungstage,commuter,1".into());
        }
        let lost = if day == 8 { 38_400 } else { 0 };
        expected.push(format!("{day},lohnausfall_cent,,{lost}"));
    }
    assert_eq!(status_rows(&csv), expected);
    // Die Zeilen stehen am Ende ihres Tages, nach allen älteren Kennzahlen.
    for day in 1..=8 {
        let prefix = format!("{day},");
        let last = csv.lines().rfind(|l| l.starts_with(&prefix)).unwrap();
        assert!(last.starts_with(&format!("{day},lohnausfall_cent,")));
    }
}

/// Im Standard-Viertel wird niemand krank: Es bleibt die Zeile zum Lohnausfall.
#[test]
fn healthy_district_only_reports_zero_lost_wages() {
    let report = run(&config(1, Vec::new()), &registry()).unwrap();
    assert_eq!(report.days[0].status, StatusMetrics::default());
    assert_eq!(status_rows(&report.to_csv()), ["1,lohnausfall_cent,,0"]);
}

/// Zuordnung zu den Tagen: Beginn und Lohnausfall am Tag des Ereignisses (00:00
/// gehört zum neuen Tag), eine Krankmeldung am Tag der Schicht, auch wenn sie am
/// Vorabend kam. Die Dauer zählt über alle bis dahin beendeten Fälle. Wer kein
/// Bewohner ist, zählt nicht.
#[test]
fn metrics_assign_events_to_days() {
    let resident = |role: &str| Resident {
        since: SimTime::ZERO,
        role: Some(role.into()),
        duty_tags: Vec::new(),
        household: None,
        workplace: BTreeSet::new(),
    };
    let (a, b, stranger) = (AgentId(1), AgentId(2), AgentId(9));
    let residents = BTreeMap::from([(a, resident("baker")), (b, resident("commuter"))]);
    let event =
        |at: SimTime, agent: AgentId, kind: StatusEventKind| StatusEvent { at, agent, kind };
    let started = |status: &str| StatusEventKind::Started {
        status: status.into(),
        intensity: 0.4,
        source: StatusSource::Test,
    };
    let ended = |since: SimTime| StatusEventKind::Ended {
        status: "cold".into(),
        since,
    };
    let note = |day: u64| StatusEventKind::SickNote {
        day,
        intensity: 0.8,
    };
    let lost = |cents: i64| StatusEventKind::WageLost {
        week: 1,
        days: 1,
        amount: Money::from_cents(cents),
    };
    let events = [
        event(SimTime::at(0, 6, 0), a, started("cold")),
        event(SimTime::at(0, 6, 0), stranger, started("cold")),
        event(SimTime::at(0, 23, 0), a, note(1)),
        event(SimTime::at(1, 0, 0), b, started("cold")),
        event(SimTime::at(1, 5, 0), b, note(1)),
        event(SimTime::at(1, 5, 0), stranger, note(1)),
        event(SimTime::at(1, 8, 0), a, lost(100)),
        event(SimTime::at(1, 8, 0), b, lost(23)),
        event(SimTime::at(1, 8, 0), stranger, lost(1_000)),
        event(SimTime::at(1, 12, 0), a, ended(SimTime::at(0, 6, 0))),
        event(SimTime::at(1, 12, 0), a, started("exhaustion")),
        event(SimTime::at(2, 0, 0), b, ended(SimTime::at(1, 0, 0))),
        event(SimTime::at(2, 0, 0), stranger, ended(SimTime::ZERO)),
    ];
    // Wie im Lauf: nur die Ereignisse bis zum Ende des Tages.
    let day = |day: u64| {
        let until = events.iter().filter(|e| e.at.day() <= day);
        let until: Vec<StatusEvent> = until.cloned().collect();
        let mut log = status::StatusLog::default();
        log.observe(&residents, until);
        log.day_end(BTreeMap::new(), day)
    };
    let counts = |entries: &[(&str, u32)]| -> BTreeMap<String, u32> {
        entries.iter().map(|&(k, n)| (k.into(), n)).collect()
    };
    let hours = |h: f64| BTreeMap::from([("cold".to_owned(), h)]);

    let first = StatusMetrics {
        started: counts(&[("cold", 1)]),
        ..Default::default()
    };
    assert_eq!(day(0), first);
    let second = StatusMetrics {
        started: counts(&[("cold", 1), ("exhaustion", 1)]),
        mean_hours: hours(30.0),
        max_hours: hours(30.0),
        sick_shifts: counts(&[("baker", 1), ("commuter", 1)]),
        lost_wages: Money::from_cents(123),
        ..Default::default()
    };
    assert_eq!(day(1), second);
    let third = StatusMetrics {
        mean_hours: hours(27.0),
        max_hours: hours(30.0),
        ..Default::default()
    };
    assert_eq!(day(2), third);
}

/// Betroffene am Tagesende kommen aus dem Zustand: Wer krank wegzieht, zählt nicht
/// weiter, obwohl sein Fall kein Ende-Ereignis hat.
#[test]
fn active_cases_drop_departed_residents() {
    let registry = registry_with_cold();
    let (mut sim, _) = build_world(&config(1, Vec::new()), &registry).unwrap();
    let mut residents = residents_of(&sim, &registry);
    let ids: Vec<AgentId> = residents.keys().copied().take(3).collect();
    for &id in &ids {
        assert!(sim.set_status_for_test(id, "cold", 0.9));
    }
    let cases = |n: u32| BTreeMap::from([("cold".to_owned(), n)]);
    assert_eq!(status::active_cases(&sim, &residents), cases(3));
    assert!(sim.despawn_agent(ids[0]));
    assert_eq!(status::active_cases(&sim, &residents), cases(2));
    // Nur Bewohner zählen.
    residents.remove(&ids[1]);
    assert_eq!(status::active_cases(&sim, &residents), cases(1));
}
