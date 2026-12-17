//! Tests der Haushaltsaufgaben (Issue #52).

use super::*;
use crate::day_plan::{BlockHardness, BlockKind, PlanBlock};
use crate::test_support::{
    household_members, household_registry, household_world, household_world_from,
};
use crate::world::SimWorld;
use std::path::Path;

fn bal() -> HouseholdBalance {
    HouseholdBalance::default()
}

fn member(agent: u32, segments: &[(u16, u16)], shift: bool, c: i32) -> MemberAvailability {
    MemberAvailability {
        agent: AgentId(agent),
        segments: segments.iter().map(|&(a, b)| Segment::new(a, b)).collect(),
        shift_today: shift,
        conscientiousness_milli: c,
    }
}

fn block(
    kind: BlockKind,
    hardness: BlockHardness,
    start: u16,
    end: u16,
    tags: &[&str],
) -> PlanBlock {
    PlanBlock {
        kind,
        hardness,
        start_minute: start,
        end_minute: end,
        allowed_tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    }
}

fn chores(sim: &SimWorld) -> &HouseholdChores {
    sim.world().resource::<HouseholdChores>()
}

/// Lässt die Welt bis kurz nach der Verteilung um 04:00 von `day` laufen.
fn run_to_distribution(sim: &mut SimWorld, day: u64) {
    sim.run_until(SimTime::at(day, 4, 0) + 20, true);
}

#[test]
fn rank_members_order() {
    let b = bal();
    let last = 1070;
    // 1: spätes Fenster ohne Platz für eine Neuverteilung (≥ 1070 − 120).
    // 2: mit Schicht, früh. 3 und 4: ohne Schicht, gleicher Beginn, 4
    // gewissenhafter. 5: ohne Schicht, später Beginn.
    let members = [
        member(1, &[(960, 1070)], false, 900),
        member(2, &[(600, 900)], true, 900),
        member(3, &[(600, 900)], false, 300),
        member(4, &[(600, 900)], false, 700),
        member(5, &[(700, 900)], false, 900),
        member(6, &[(600, 900)], false, 700),
    ];
    let ranked = rank_members(&members, &b, 60, last);
    assert_eq!(
        ranked,
        [4, 6, 3, 5, 2, 1].map(AgentId).to_vec(),
        "Neuverteilung vor Schicht vor Beginn vor Gewissenhaftigkeit vor Id"
    );
    // Ohne Segmente fällt ein Mitglied heraus.
    let ranked = rank_members(&[member(7, &[], false, 0)], &b, 60, last);
    assert!(ranked.is_empty());
}

#[test]
fn deadline_rounds_up_and_keeps_slack() {
    let b = bal();
    // Obergrenze: Fensterbeginn + 120.
    assert_eq!(deadline_minute(&b, 600, 900, 1070), 720);
    // Obergrenze: Segmentende.
    assert_eq!(deadline_minute(&b, 600, 680, 1070), 680);
    // Untergrenze: Beginn + 60 schlägt letzte Startzeit − 60.
    assert_eq!(deadline_minute(&b, 1000, 1060, 1070), 1060);
    // Aufrunden auf das 5-Minuten-Raster.
    assert_eq!(deadline_minute(&b, 881, 1100, 1070), 1005);
    // Nie hinter die letzte Startzeit.
    assert_eq!(deadline_minute(&b, 1050, 1070, 1070), 1070);
}

#[test]
fn availability_intersects_plan_and_place() {
    let plan = DayPlan {
        day: Some(0),
        weekday: None,
        blocks: vec![
            block(BlockKind::Sleep, BlockHardness::Hard, 0, 420, &["sleep"]),
            block(
                BlockKind::MorningRoutine,
                BlockHardness::Soft,
                420,
                480,
                &["eat"],
            ),
            block(
                BlockKind::Work,
                BlockHardness::Hard,
                480,
                990,
                &["commute.work"],
            ),
            block(
                BlockKind::Leisure,
                BlockHardness::Open,
                990,
                1140,
                &["shop", "fun"],
            ),
            block(BlockKind::Dinner, BlockHardness::Soft, 1140, 1200, &["eat"]),
            block(
                BlockKind::Leisure,
                BlockHardness::Open,
                1200,
                1320,
                &["shop"],
            ),
            block(
                BlockKind::Night,
                BlockHardness::Hard,
                1320,
                1440,
                &["sleep"],
            ),
        ],
    };
    let shop = vec!["shop".to_owned()];
    let windows = [Segment::new(480, 1070)];
    // Nach der Schicht erst 30 Minuten später, bis zur letzten Startzeit.
    assert_eq!(
        availability(&plan, &shop, &windows, 30),
        vec![Segment::new(1020, 1070)]
    );
    // Ohne Heimweg ab Schichtende.
    assert_eq!(
        availability(&plan, &shop, &windows, 0),
        vec![Segment::new(990, 1070)]
    );
    // Zwei Ortsfenster, zwei Freizeitblöcke.
    let windows = [Segment::new(600, 1100), Segment::new(1250, 1300)];
    assert_eq!(
        availability(&plan, &shop, &windows, 30),
        vec![Segment::new(1020, 1100), Segment::new(1250, 1300)]
    );
    // Aneinanderstoßende passende Blöcke verschmelzen.
    let eat_or_shop = vec!["shop".to_owned(), "eat".to_owned()];
    assert_eq!(
        availability(&plan, &eat_or_shop, &[Segment::new(0, 1440)], 30),
        vec![Segment::new(420, 480), Segment::new(1020, 1320)]
    );
}

#[test]
fn trigger_and_target() {
    let b = bal();
    assert_eq!(trigger(&b, 3, 1), 9);
    assert_eq!(target(&b, 3, 1), 15);
    assert_eq!(trigger(&b, 3, 2), 18);
    assert_eq!(target(&b, 3, 2), 24);
    assert_eq!(trigger(&b, 1, 3), 9);
    assert_eq!(target(&b, 1, 3), 11);
}

#[test]
fn cover_days_by_weekday() {
    let reg = household_registry(&["unemployed"], 30);
    let sim = household_world(&reg, 1);
    let rules = sim.world().resource::<ChoreRules>();
    let kind = &rules.kinds[&HouseholdKind::Groceries];
    assert_eq!(kind.task_id, crate::test_support::GROCERIES_TASK);
    assert_eq!(kind.place_kinds, ["kiosk"]);
    assert_eq!(kind.price, reg.goods["groceries"].price);
    let home = crate::test_support::place(&sim, "apt_1_living");
    // Kiosk Mo–Sa: Mo–Fr bis morgen, Sa bis Montag, So bis Montag.
    let days: Vec<u32> = (0..7)
        .map(|d| cover_days(sim.world(), kind, home, d))
        .collect();
    assert_eq!(days, [1, 1, 1, 1, 1, 2, 1]);
}

#[test]
fn content_without_household_tasks_has_no_kinds() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let rules = ChoreRules::from_registry(&reg);
    assert!(
        rules
            .kinds
            .values()
            .all(|k| reg.tasks.contains_key(&k.task_id)),
        "Arten nur aus Tasks mit `household`"
    );
}

/// Drei Arbeitslose: Um 04:00 wird genau eine zuständig, mit Fenster und
/// Frist am Tag; die anderen bleiben außen vor.
#[test]
fn unemployed_household_gets_assignment() {
    let reg = household_registry(&["unemployed", "unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 3);
    let (hh, members) = household_members(&sim);
    assert_eq!(members.len(), 3);
    assert_eq!(chores(&sim), &HouseholdChores::default());
    run_to_distribution(&mut sim, 0);
    let c = chores(&sim);
    let day = &c.days[&hh];
    assert_eq!(day.day, 0);
    assert!(!day.unreliable);
    let chore = day.active().expect("aktive Aufgabe");
    assert_eq!(chore.kind, HouseholdKind::Groceries);
    assert_eq!(chore.origin, TaskOrigin::Planned);
    // Kein Vorrat: Ziel = 3 · 3 · 1 + 2 · 3.
    assert_eq!(chore.target, 15);
    assert_eq!(pantry_need(sim.world(), hh), 15);
    let ChoreStatus::Assigned {
        agent,
        from,
        deadline,
    } = chore.status
    else {
        panic!("zugewiesen erwartet: {chore:?}");
    };
    assert!(members.contains(&agent));
    assert!(from >= SimTime::at(0, 8, 0) && from < deadline);
    assert!(deadline <= SimTime::at(0, 17, 0));
    assert!(deadline.is_aligned(SimTime::NEEDS_PERIOD));
    assert_eq!(c.counters.assigned[&HouseholdKind::Groceries], 1);
    assert!(c.counters.opened.is_empty());
    // `may_take`: nur die Zuständige, und erst 30 Minuten vor dem Fenster.
    let early = SimTime(from.ticks() - u64::from(LEAD_MINUTES) * SimTime::TICKS_PER_MINUTE - 1);
    assert!(!c.may_take(hh, HouseholdKind::Groceries, agent, early));
    assert!(c.may_take(hh, HouseholdKind::Groceries, agent, from));
    for other in members.iter().filter(|&&m| m != agent) {
        assert!(!c.may_take(hh, HouseholdKind::Groceries, *other, from));
    }
    // Die Rampe der Dringlichkeit endet an der Frist.
    let u_from = c.urgency(hh, from).unwrap();
    let u_end = c.urgency(hh, deadline).unwrap();
    assert!((0.5..1.0).contains(&u_from) && (u_end - 1.0).abs() < 1e-6);
}

/// Sonntags hat der Kiosk zu: kein Datensatz mit Aufgabe.
#[test]
fn no_chore_on_sunday() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world_from(&reg, 5, SimTime::at(6, 0, 0));
    let (hh, _) = household_members(&sim);
    run_to_distribution(&mut sim, 6);
    let c = chores(&sim);
    assert_eq!(c.days[&hh].day, 6);
    assert!(c.days[&hh].current.is_none());
    assert!(c.counters.assigned.is_empty() && c.counters.opened.is_empty());
}

/// Zwei Verkäufer (Schicht 08:00–18:00, solange der Kiosk offen hat): Kein
/// Mitglied hat eine Stunde im Fenster. (Pendler gehen nicht: Das
/// Testviertel hat keinen Arbeitsort `outside_world`.) Die Aufgabe ist offen, der Haushalt unzuverlässig
/// (Deckung + 1 Tag), und sie verfällt zur letzten Startzeit.
#[test]
fn shift_workers_only_get_open_chore_and_expire() {
    let reg = household_registry(&["shopkeeper", "shopkeeper"], 30);
    let mut sim = household_world(&reg, 7);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let c = chores(&sim);
    let day = &c.days[&hh];
    assert!(day.unreliable);
    let chore = day.active().expect("offene Aufgabe");
    let ChoreStatus::Open { until } = chore.status else {
        panic!("offen erwartet: {chore:?}");
    };
    // Deckung 1 + 1 Tag: 3 · 2 · 2 + 2 · 2.
    assert_eq!(chore.target, 16);
    assert_eq!(c.counters.opened[&HouseholdKind::Groceries], 1);
    // Offen darf jeder (nicht Ausgeschlossene) übernehmen.
    for m in &members {
        assert!(c.may_take(hh, HouseholdKind::Groceries, *m, SimTime(until.ticks() - 1)));
    }
    assert!(c.urgency(hh, until).is_some());
    // Niemand kauft (ohne KI-Anbindung, Commit 4): Verfall zur letzten
    // Startzeit, danach kein spontaner Bedarf mehr für die Art.
    sim.run_until(until + 1, true);
    let c = chores(&sim);
    let day = &c.days[&hh];
    assert!(day.active().is_none());
    assert!(matches!(
        day.current.as_ref().map(|c| c.status),
        Some(ChoreStatus::Expired {
            reason: ExpireReason::NoOneAvailable,
            ..
        })
    ));
    assert!(day.tried.contains(&HouseholdKind::Groceries));
    assert_eq!(
        c.counters.expired[&(HouseholdKind::Groceries, ExpireReason::NoOneAvailable)],
        1
    );
    sim.run_until(SimTime::at(0, 20, 0), true);
    assert_eq!(chores(&sim).counters.opened[&HouseholdKind::Groceries], 1);
}

/// Die Zuständige kauft nicht (noch keine KI-Anbindung in Commit 3): An
/// der Frist wird sie ausgeschlossen, die Aufgabe geht an ein anderes
/// Mitglied, und zuletzt verfällt sie.
#[test]
fn deadline_reassigns_then_expires() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let ChoreStatus::Assigned {
        agent: first,
        deadline,
        ..
    } = chores(&sim).active(hh).unwrap().status
    else {
        panic!("zugewiesen erwartet");
    };
    sim.run_until(deadline + 1, true);
    let c = chores(&sim);
    let day = &c.days[&hh];
    assert!(day.excluded.contains(&first));
    let chore = day.active().expect("weiter aktiv");
    match chore.status {
        ChoreStatus::Assigned { agent, .. } => {
            assert_ne!(agent, first);
            assert!(members.contains(&agent));
            assert_eq!(chore.reassigned, 1);
            assert_eq!(c.counters.reassigned[&HouseholdKind::Groceries], 1);
        }
        ChoreStatus::Open { .. } => {}
        other => panic!("zugewiesen oder offen erwartet: {other:?}"),
    }
    sim.run_until(SimTime::at(0, 19, 0), true);
    let c = chores(&sim);
    assert!(c.active(hh).is_none());
    assert_eq!(c.counters.expired.values().sum::<u64>(), 1);
}

/// Mini-Viertel mit dem echten Content: Ohne Task mit `household` bleibt
/// der Zustand leer (Neutralität bis Commit 7).
#[test]
fn mini_without_household_tasks_stays_default() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    sim.run_until(SimTime::at(1, 6, 0), true);
    assert!(sim.world().resource::<ChoreRules>().kinds.is_empty());
    assert_eq!(chores(&sim), &HouseholdChores::default());
}

/// Der Zustand geht in `state_hash` ein.
#[test]
fn state_hash_covers_chores() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 2);
    run_to_distribution(&mut sim, 0);
    let before = sim.state_hash();
    let (hh, _) = household_members(&sim);
    sim.world_mut()
        .resource_mut::<HouseholdChores>()
        .days
        .get_mut(&hh)
        .unwrap()
        .unreliable ^= true;
    assert_ne!(sim.state_hash(), before);
}
