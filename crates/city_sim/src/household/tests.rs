//! Tests der Haushaltsaufgaben (Issue #52).

use super::*;
use crate::ai::{DecisionOutcome, DecisionTrigger};
use crate::day_plan::{BlockHardness, BlockKind, PlanBlock};
use crate::execution::{CurrentTask, TaskEventKind};
use crate::goods::ItemLocation;
use crate::scheduler::{AgentIndex, SimLod, WakeQueue};
use crate::test_support::{GROCERIES_TASK, HH_FRIDGE, drain_household, place, set_needs};
use crate::test_support::{
    household_members, household_registry, household_registry_with_food_bank, household_world,
    household_world_from, household_world_with_food_bank,
};
use crate::world::SimWorld;
use city_core::ItemId;
use proptest::prelude::*;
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
fn no_groceries_chore_on_sunday() {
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
    // Niemand kauft (die Verkäufer stehen bis Ladenschluss an der Theke):
    // Verfall zur letzten Startzeit, danach kein spontaner Bedarf mehr für
    // die Art.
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

/// Mini-Viertel mit dem echten Content, aber ohne Task mit `household`:
/// Der Zustand bleibt leer, und es gibt keinen Startvorrat (Entwurf 5.4,
/// 8.4).
#[test]
fn mini_without_household_tasks_stays_default() {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    for task in reg.tasks.values_mut() {
        task.household = None;
    }
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    sim.run_until(SimTime::at(1, 6, 0), true);
    assert!(sim.world().resource::<ChoreRules>().kinds.is_empty());
    assert_eq!(chores(&sim), &HouseholdChores::default());
    // Ohne Einkaufsaufgabe kein Startvorrat in den Wohnungen.
    assert!(
        sim.world()
            .resource::<crate::goods::Items>()
            .iter()
            .all(|(_, item)| !matches!(item.owner, Some(AccountId::Household(_))))
    );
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
    let flipped = sim.state_hash();
    assert_ne!(flipped, before);
    // Bezieher der Sozialleistung (Commit 5) gehen ebenfalls ein.
    sim.world_mut()
        .resource_mut::<crate::economy::BenefitStats>()
        .record(hh, 7);
    assert_ne!(sim.state_hash(), flipped);
}

// ---------------------------------------------------------------------------
// Zuständigkeit, Anspruch, Freigabe, Weckruf (Commit 4)
// ---------------------------------------------------------------------------

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

fn status(sim: &SimWorld, hh: HouseholdId) -> Option<ChoreStatus> {
    chores(sim)
        .days
        .get(&hh)?
        .current
        .as_ref()
        .map(|c| c.status)
}

fn assignee(sim: &SimWorld, hh: HouseholdId) -> AgentId {
    match status(sim, hh) {
        Some(ChoreStatus::Assigned { agent, .. }) => agent,
        other => panic!("zugewiesen erwartet: {other:?}"),
    }
}

/// Setzt den Status der aktiven Aufgabe (Testaufbau).
fn set_status(sim: &mut SimWorld, hh: HouseholdId, status: ChoreStatus) {
    let now = sim.now();
    let mut chores = sim.world_mut().resource_mut::<HouseholdChores>();
    let chore = chores
        .days
        .get_mut(&hh)
        .and_then(|d| d.current.as_mut())
        .expect("Aufgabe");
    chore.status = status;
    chore.since = now;
}

fn kiosk() -> AccountId {
    AccountId::business("ai_test", "shop_kiosk")
}

fn sold_groceries(sim: &SimWorld) -> u64 {
    sim.world()
        .resource::<Items>()
        .counters()
        .sold
        .get(&(kiosk(), "groceries".to_owned()))
        .copied()
        .unwrap_or(0)
}

fn fridge_stock(sim: &SimWorld) -> u32 {
    sim.world()
        .resource::<Items>()
        .in_object(HH_FRIDGE)
        .map(|(_, i)| i.qty)
        .sum()
}

/// Invariante (Entwurf 5.7): In Arbeit heißt, der Agent hat einen Task der
/// Art.
fn assert_in_progress_has_task(sim: &SimWorld) {
    for day in chores(sim).days.values() {
        let Some(chore) = day.active() else { continue };
        if let ChoreStatus::InProgress { agent, .. } = chore.status {
            let task = sim.world().get::<CurrentTask>(entity(sim, agent));
            assert_eq!(
                task.and_then(|t| task_kind(sim.world(), &t.task_id)),
                Some(chore.kind),
                "in Arbeit ohne Task: {chore:?}"
            );
        }
    }
}

/// Kriterium 1: Drei Arbeitslose, genau eine kauft; die anderen sehen den
/// Einkauf nie als Kandidaten. Einmal bezahlt, eingeräumt, nichts doppelt.
#[test]
fn three_members_empty_pantry_exactly_one_shops() {
    let reg = household_registry(&["unemployed", "unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 3);
    sim.set_decision_logging(true);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let buyer = assignee(&sim, hh);
    let mut events = Vec::new();
    let mut chosen = None;
    let mut t = SimTime::at(0, 4, 5);
    while t <= SimTime::at(0, 19, 0) {
        sim.run_until(t, true);
        events.extend(sim.drain_task_events());
        assert_in_progress_has_task(&sim);
        let log = sim.decision_log(entity(&sim, buyer)).unwrap();
        chosen = chosen.or_else(|| {
            log.entries
                .iter()
                .filter_map(|d| d.chosen_candidate())
                .find(|c| c.task_id == GROCERIES_TASK)
                .cloned()
        });
        for &m in members.iter().filter(|&&m| m != buyer) {
            let log = sim.decision_log(entity(&sim, m)).unwrap();
            for d in &log.entries {
                assert!(
                    d.candidates.iter().all(|c| c.task_id != GROCERIES_TASK),
                    "{m:?} sieht den Einkauf: {d:?}"
                );
            }
        }
        t = t + SimTime::NEEDS_PERIOD;
    }
    let c = chores(&sim);
    assert!(
        matches!(status(&sim, hh), Some(ChoreStatus::Done { agent, .. }) if agent == buyer),
        "{:?}",
        c.days[&hh]
    );
    assert_eq!(c.days[&hh].done, 1);
    assert_eq!(c.counters.done[&HouseholdKind::Groceries], 1);
    assert!(c.counters.duplicate.is_empty());
    assert!(c.counters.reassigned.is_empty());
    let started: BTreeSet<AgentId> = events
        .iter()
        .filter(|e| e.task_id == GROCERIES_TASK)
        .map(|e| e.agent)
        .collect();
    assert_eq!(started, BTreeSet::from([buyer]));
    let payments = events
        .iter()
        .filter(|e| {
            e.task_id == GROCERIES_TASK && matches!(e.kind, TaskEventKind::GoodsPaid { .. })
        })
        .count();
    assert_eq!(payments, 1);
    // Bis zum Ziel gekauft und in den Kühlschrank geräumt.
    assert_eq!(sold_groceries(&sim), 15);
    assert_eq!(fridge_stock(&sim), 15);
    assert_eq!(pantry_stock(sim.world(), hh), 15);
    // Nach dem Kauf liegt der Vorrat über dem Auslöser: keine Folgeaufgabe.
    assert!(c.counters.opened.is_empty());
    // Bewertung (Entwurf 5.8, 5.12): Term „household“ mit Gewicht
    // 1 + 0,4 c und Dringlichkeit auf der Rampe; Geldkosten gekappt.
    let chosen = chosen.expect("Einkauf gewählt");
    let term = chosen
        .need_terms
        .iter()
        .find(|t| t.need == crate::needs::HOUSEHOLD_PRESSURE)
        .expect("Term household");
    let c = sim
        .world()
        .get::<crate::ai::Personality>(entity(&sim, buyer))
        .unwrap()
        .conscientiousness;
    assert!((term.weight - (1.0 + 0.4 * c)).abs() < 1e-6);
    assert!((0.5..=1.0).contains(&term.urgency), "{term:?}");
    assert!((term.gain - 40.0).abs() < 1e-6);
    assert!(chosen.money_cost <= crate::ai::HOUSEHOLD_MONEY_COST_CAP);
}

/// Kriterium 2: Die Zuständige ist blockiert (geparkt, Fenster schon offen,
/// kein Weckruf mehr fällig). An der Frist geht die Aufgabe an das andere
/// Mitglied, das am selben Tag kauft.
#[test]
fn blocked_assignee_is_replaced_same_day() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let first = assignee(&sim, hh);
    let other = *members.iter().find(|&&m| m != first).unwrap();
    let home = place(&sim, "apt_1_living");
    assert!(sim.park_agent_for_test(first, home, SimTime::at(0, 23, 0)));
    let deadline = SimTime::at(0, 9, 0);
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Assigned {
            agent: first,
            from: SimTime::at(0, 4, 0),
            deadline,
        },
    );
    sim.run_until(deadline + 1, true);
    let c = chores(&sim);
    assert!(c.days[&hh].excluded.contains(&first));
    let chore = c.active(hh).expect("neu verteilt");
    assert!(
        matches!(chore.status, ChoreStatus::Assigned { agent, .. } | ChoreStatus::InProgress { agent, .. } if agent == other),
        "{chore:?}"
    );
    assert_eq!(chore.reassigned, 1);
    assert_eq!(c.counters.reassigned[&HouseholdKind::Groceries], 1);
    sim.run_until(SimTime::at(0, 13, 0), true);
    assert!(
        matches!(status(&sim, hh), Some(ChoreStatus::Done { agent, .. }) if agent == other),
        "{:?}",
        status(&sim, hh)
    );
    let c = chores(&sim);
    assert_eq!(c.counters.done[&HouseholdKind::Groceries], 1);
    assert!(c.counters.duplicate.is_empty());
    assert_eq!(sold_groceries(&sim), 2 * 3 + 2 * 2);
}

proptest! {
    /// Kriterium 3: Je Haushalt gewinnt das kleinste (Ankunft, AgentId),
    /// unabhängig von der Reihenfolge der Bewerbungen.
    #[test]
    fn prop_resolve_household_claims(
        raw in prop::collection::vec((0u32..3, 0u64..50, 0u32..12), 0..16),
        rotate in 0usize..16,
    ) {
        let claims: Vec<(AgentId, HouseholdClaim)> = raw
            .iter()
            .map(|&(hh, arrival, agent)| {
                (
                    AgentId(agent),
                    HouseholdClaim {
                        household: HouseholdId(hh),
                        kind: HouseholdKind::Groceries,
                        arrival: SimTime(arrival),
                    },
                )
            })
            .collect();
        let resolved = resolve_household_claims(claims.iter().copied());
        let mut shuffled = claims.clone();
        shuffled.reverse();
        if !shuffled.is_empty() {
            let k = rotate % shuffled.len();
            shuffled.rotate_left(k);
        }
        prop_assert_eq!(&resolve_household_claims(shuffled), &resolved);
        let households: BTreeSet<HouseholdId> = claims.iter().map(|(_, c)| c.household).collect();
        prop_assert_eq!(resolved.len(), households.len());
        for (hh, winner) in &resolved {
            let best = claims
                .iter()
                .filter(|(_, c)| c.household == *hh)
                .map(|&(a, c)| (c.arrival, a))
                .min()
                .unwrap();
            prop_assert_eq!(best.1, *winner);
        }
    }
}

/// Kriterium 3 in der Welt: Zwei Mitglieder wählen die offene Aufgabe im
/// selben Tick. Die kleinere `AgentId` gewinnt (gleicher Weg), die andere
/// bekommt `ChoreTaken` und wählt im Folgetick neu.
#[test]
fn open_chore_has_exactly_one_taker() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 5);
    sim.set_decision_logging(true);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    // Offen ab 04:00 (kein Weckruf vor dem Fenster), beide geparkt bis
    // spät; um 09:00 wachen beide im selben Tick auf.
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Open {
            until: SimTime::at(0, 17, 0),
        },
    );
    let home = place(&sim, "apt_1_living");
    for &m in &members {
        assert!(sim.park_agent_for_test(m, home, SimTime::at(0, 23, 0)));
    }
    let t = SimTime::at(0, 9, 0);
    sim.run_until(t, true);
    assert!(matches!(status(&sim, hh), Some(ChoreStatus::Open { .. })));
    for &m in &members {
        let e = entity(&sim, m);
        set_needs(&mut sim, e, &[]);
        sim.world_mut().get_mut::<SimLod>(e).unwrap().next_wake = t;
        sim.world_mut().resource_mut::<WakeQueue>().schedule(m, t);
    }
    sim.step();
    let (winner, loser) = (members[0], members[1]);
    let won = sim
        .world()
        .get::<CurrentTask>(entity(&sim, winner))
        .cloned();
    assert_eq!(won.map(|t| t.task_id).as_deref(), Some(GROCERIES_TASK));
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::InProgress { agent, .. }) if agent == winner
    ));
    let last = sim
        .decision_log(entity(&sim, loser))
        .unwrap()
        .entries
        .back()
        .cloned()
        .unwrap();
    assert_eq!(last.at, t);
    assert_eq!(last.outcome, DecisionOutcome::ChoreTaken);
    assert_eq!(last.next_wake, t + 1);
    assert_eq!(
        last.chosen_candidate().map(|c| c.task_id.as_str()),
        Some(GROCERIES_TASK)
    );
    assert_eq!(
        sim.decision_log(entity(&sim, loser)).unwrap().next_trigger,
        DecisionTrigger::SlotTaken
    );
    assert!(
        sim.world()
            .get::<CurrentTask>(entity(&sim, loser))
            .is_none()
    );
    // Aus offen: zählt als zugewiesen (dazu die Zuweisung um 04:00).
    assert_eq!(chores(&sim).counters.assigned[&HouseholdKind::Groceries], 2);
    // Im Folgetick sieht die Verliererin die Aufgabe nicht mehr.
    sim.step();
    let log = sim.decision_log(entity(&sim, loser)).unwrap();
    if let Some(d) = log.entries.back().filter(|d| d.at == t + 1) {
        assert!(d.candidates.iter().all(|c| c.task_id != GROCERIES_TASK));
    }
}

/// Lebenszyklus: Abbruch vor dem Bezahlen gibt frei, die Abbrechende ist
/// ausgeschlossen, das andere Mitglied kauft am selben Tag.
#[test]
fn abort_before_payment_reassigns_and_returns_goods() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let first = assignee(&sim, hh);
    let other = *members.iter().find(|&&m| m != first).unwrap();
    let mut t = sim.now();
    while !matches!(status(&sim, hh), Some(ChoreStatus::InProgress { .. })) {
        assert!(
            t < SimTime::at(0, 17, 0),
            "kein Beginn: {:?}",
            status(&sim, hh)
        );
        t = t + 1;
        sim.run_until(t, true);
    }
    assert_eq!(sold_groceries(&sim), 0);
    let home = place(&sim, "apt_1_living");
    assert!(sim.park_agent_for_test(first, home, SimTime::at(0, 23, 0)));
    let c = chores(&sim);
    assert!(c.days[&hh].excluded.contains(&first));
    assert!(matches!(
        c.active(hh).map(|c| c.status),
        Some(ChoreStatus::Assigned { agent, .. }) if agent == other
    ));
    // Unbezahlte Ware ging zurück in die Auslage.
    assert!(
        sim.world()
            .resource::<Items>()
            .carried_by(first)
            .next()
            .is_none()
    );
    sim.run_until(SimTime::at(0, 15, 0), true);
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::Done { agent, .. }) if agent == other
    ));
    assert_eq!(chores(&sim).counters.done[&HouseholdKind::Groceries], 1);
}

/// Freigabe ohne Mittel (Entwurf 5.7, Punkt 1): Verfall `CannotAfford`,
/// ohne Ausschluss.
#[test]
fn insufficient_funds_expires_without_exclusion() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, _) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let first = assignee(&sim, hh);
    let mut t = sim.now();
    while !matches!(status(&sim, hh), Some(ChoreStatus::InProgress { .. })) {
        assert!(t < SimTime::at(0, 17, 0));
        t = t + 1;
        sim.run_until(t, true);
    }
    drain_household(&mut sim, &AccountId::Household(hh));
    let home = place(&sim, "apt_1_living");
    sim.park_agent_for_test(first, home, SimTime::at(0, 23, 0));
    let c = chores(&sim);
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::Expired {
            reason: ExpireReason::CannotAfford,
            ..
        })
    ));
    assert!(c.days[&hh].excluded.is_empty());
    assert!(c.days[&hh].tried.contains(&HouseholdKind::Groceries));
    // Ohne Geld keine neue Aufgabe heute.
    sim.run_until(SimTime::at(0, 16, 0), true);
    assert!(chores(&sim).active(hh).is_none());
}

/// Wegzug: Die Zuständige zieht aus, das andere Mitglied übernimmt; zieht
/// der Haushalt ganz weg, verschwindet der Datensatz, die Zähler bleiben.
#[test]
fn chore_dropped_when_household_moves_away() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let first = assignee(&sim, hh);
    let other = *members.iter().find(|&&m| m != first).unwrap();
    assert!(sim.despawn_agent(first));
    assert_eq!(assignee(&sim, hh), other);
    assert!(chores(&sim).days[&hh].excluded.contains(&first));
    assert!(sim.despawn_agent(other));
    let c = chores(&sim);
    assert!(!c.days.contains_key(&hh));
    assert_eq!(c.counters.assigned[&HouseholdKind::Groceries], 1);
    assert_eq!(c.counters.reassigned[&HouseholdKind::Groceries], 1);
}

/// Weckruf: Beim Zuweisen höchstens bis `from − 30 min`; vor dem Fenster
/// noch einmal am ersten Rastertick, wenn die Zuständige untätig ist.
#[test]
fn assignee_woken_before_window() {
    let reg = household_registry(&["unemployed", "unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 3);
    run_to_distribution(&mut sim, 0);
    let (hh, _) = household_members(&sim);
    let Some(ChoreStatus::Assigned { agent, from, .. }) = status(&sim, hh) else {
        panic!("zugewiesen erwartet");
    };
    let e = entity(&sim, agent);
    let lead = SimTime(from.ticks() - u64::from(LEAD_MINUTES) * SimTime::TICKS_PER_MINUTE);
    let busy = sim.world().get::<CurrentTask>(e).is_some()
        || sim
            .world()
            .get::<crate::objects::ActiveInteraction>(e)
            .is_some();
    if !busy {
        assert!(sim.world().get::<SimLod>(e).unwrap().next_wake <= lead);
    }
    // Weckzeit künstlich spät: Der Takt vor dem Fenster holt sie vor.
    let home = place(&sim, "apt_1_living");
    sim.park_agent_for_test(agent, home, SimTime::at(0, 23, 0));
    sim.run_until(lead + 1, true);
    assert_eq!(sim.world().get::<SimLod>(e).unwrap().next_wake, lead + 1);
}

/// Ereignissprung und voller Lauf ergeben denselben Zustand, je Tag
/// verglichen: Verteilung, Weckruf, Teilkauf, Folgeaufgabe, Einräumen und
/// die zweite Verteilung am nächsten Morgen.
#[test]
fn event_jump_equals_full_run_with_chores() {
    let reg = household_registry(&["unemployed", "unemployed", "unemployed"], 3);
    let run = |fast: bool| {
        let mut sim = household_world(&reg, 9);
        let mut out = Vec::new();
        for (day, h) in [(0, 12), (1, 0), (1, 12), (2, 0)] {
            sim.run_until(SimTime::at(day, h, 0), fast);
            out.push((sim.state_hash(), chores(&sim).clone()));
        }
        out
    };
    let fast = run(true);
    let full = run(false);
    assert_eq!(fast, full);
    let last = &fast.last().unwrap().1;
    assert!(last.counters.done[&HouseholdKind::Groceries] >= 3);
    assert!(last.counters.opened.contains_key(&HouseholdKind::Groceries));
}

/// Bucht `amount` aus der Außenwelt auf die Haushaltskasse.
fn credit(sim: &mut SimWorld, household: &AccountId, amount: Money) {
    use crate::economy::{BookingPurpose, Bookings, Ledger, Party, post};
    let now = sim.now();
    sim.world_mut()
        .resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::OutsideWorld(city_core::FlowCategory::SocialBenefit),
                Party::Account(household.clone()),
                amount,
                BookingPurpose::SocialBenefit,
            )
        })
        .unwrap();
    crate::goods::funds_changed(sim.world_mut(), household);
}

/// Spontaner Bedarf (Entwurf 5.10): Um 04:00 fehlt das Geld, also keine
/// Aufgabe. Kommt es um 09:58, entsteht am nächsten Rastertick eine offene
/// Aufgabe, untätige Mitglieder werden geweckt, und sie wird erledigt.
/// (Statt `spontaneous_chore_after_payday`: Arbeitslose haben bis Commit 5
/// kein Einkommen am Zahltag.)
#[test]
fn spontaneous_chore_when_money_arrives() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 4);
    let (hh, members) = household_members(&sim);
    let account = AccountId::Household(hh);
    sim.run_until(SimTime::at(0, 3, 0), true);
    drain_household(&mut sim, &account);
    run_to_distribution(&mut sim, 0);
    assert!(chores(&sim).days[&hh].current.is_none());
    sim.run_until(SimTime::at(0, 9, 58), true);
    assert!(chores(&sim).days[&hh].current.is_none());
    credit(&mut sim, &account, Money::from_euros(50));
    let tick = SimTime::at(0, 10, 0);
    sim.run_until(tick + 1, true);
    let c = chores(&sim);
    let chore = c.active(hh).expect("offene Aufgabe");
    assert_eq!(chore.origin, TaskOrigin::Spontaneous);
    assert_eq!(chore.since, tick);
    assert_eq!(c.counters.opened[&HouseholdKind::Groceries], 1);
    // Weckruf bei offen: Wer untätig war, wacht im Folgetick auf.
    for &m in &members {
        let e = entity(&sim, m);
        if sim.world().get::<CurrentTask>(e).is_none()
            && sim
                .world()
                .get::<crate::objects::ActiveInteraction>(e)
                .is_none()
        {
            assert!(sim.world().get::<SimLod>(e).unwrap().next_wake <= tick + 1);
        }
    }
    sim.run_until(SimTime::at(0, 15, 0), true);
    assert!(matches!(status(&sim, hh), Some(ChoreStatus::Done { .. })));
}

/// Spontaner Bedarf am Zahltag (Entwurf 5.10, 14.2): Um 04:00 ist die Kasse
/// leer, keine Aufgabe. Montag 08:00 bucht der Wochentakt die
/// Sozialleistung (Bezieher in `BenefitStats`); `household_tick` läuft im
/// selben Tick danach und legt die offene Aufgabe ab 08:00 an.
#[test]
fn spontaneous_chore_after_payday() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world_from(&reg, 4, SimTime::at(7, 3, 0));
    let (hh, _) = household_members(&sim);
    let account = AccountId::Household(hh);
    drain_household(&mut sim, &account);
    run_to_distribution(&mut sim, 7);
    assert!(chores(&sim).days[&hh].current.is_none());
    let payday = SimTime::at(7, 8, 0);
    sim.run_until(payday, true);
    assert!(chores(&sim).days[&hh].current.is_none());
    assert_eq!(sim.ledger().balance(&account), Some(Money::ZERO));
    sim.run_until(payday + 1, true);
    let benefit = &reg.balance.money.social_benefit;
    assert_eq!(
        sim.ledger().balance(&account),
        Some(Money(benefit.basic_need_per_member.cents() * 2))
    );
    let stats = sim.world().resource::<crate::economy::BenefitStats>();
    assert!(stats.recipients[&7].contains(&hh), "{stats:?}");
    let chore = chores(&sim).active(hh).expect("offene Aufgabe");
    assert_eq!(chore.origin, TaskOrigin::Spontaneous);
    assert_eq!(chore.since, payday);
    assert!(matches!(chore.status, ChoreStatus::Open { .. }));
}

/// Folgekauf (Entwurf 5.10): Die Auslage hat nur 3 Stück. Nach dem
/// Teilkauf liegt der Vorrat unter dem Auslöser, eine offene Folgeaufgabe
/// entsteht; höchstens zwei erledigte Aufgaben je Tag.
#[test]
fn follow_up_after_partial_purchase_at_most_two() {
    let reg = household_registry(&["unemployed", "unemployed"], 3);
    let mut sim = household_world(&reg, 3);
    let (hh, _) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    sim.run_until(SimTime::at(0, 19, 0), true);
    let c = chores(&sim);
    let day = &c.days[&hh];
    assert_eq!(day.done, 2, "{day:?}");
    assert_eq!(c.counters.done[&HouseholdKind::Groceries], 2);
    assert!(c.counters.opened[&HouseholdKind::Groceries] >= 1);
    assert_eq!(
        day.current.as_ref().map(|c| c.origin),
        Some(TaskOrigin::FollowUp)
    );
    assert!(c.counters.duplicate.is_empty());
    // Vorrat weiter unter dem Auslöser, aber keine dritte Aufgabe.
    assert!(pantry_stock(sim.world(), hh) < trigger(&bal(), 2, 1));
    assert!(c.active(hh).is_none());
}

/// Neuverteilung ohne übriges Mitglied (Entwurf 5.7): verfällt mit
/// `NoOneAvailable`, die Art kommt heute nicht wieder.
#[test]
fn expired_when_no_one_available() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 2);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let only = members[0];
    assert_eq!(assignee(&sim, hh), only);
    let home = place(&sim, "apt_1_living");
    assert!(sim.park_agent_for_test(only, home, SimTime::at(0, 23, 0)));
    let deadline = SimTime::at(0, 9, 0);
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Assigned {
            agent: only,
            from: SimTime::at(0, 4, 0),
            deadline,
        },
    );
    sim.run_until(deadline + 1, true);
    let c = chores(&sim);
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::Expired {
            reason: ExpireReason::NoOneAvailable,
            ..
        })
    ));
    assert!(c.days[&hh].tried.contains(&HouseholdKind::Groceries));
    assert!(c.counters.reassigned.is_empty());
    sim.run_until(SimTime::at(0, 17, 0), true);
    assert!(chores(&sim).active(hh).is_none());
}

/// Invariante über zwei Tage mit Teilkäufen, Folgeaufgaben und der
/// zweiten Verteilung: In Arbeit heißt immer, der Agent hat den Task.
#[test]
fn in_progress_always_has_a_task() {
    let reg = household_registry(&["unemployed", "unemployed", "unemployed"], 3);
    let mut sim = household_world(&reg, 6);
    let mut t = SimTime::at(0, 0, 5);
    let mut seen = 0;
    while t <= SimTime::at(2, 0, 0) {
        sim.run_until(t, true);
        assert_in_progress_has_task(&sim);
        seen += chores(&sim)
            .days
            .values()
            .filter(|d| {
                matches!(
                    d.active().map(|c| c.status),
                    Some(ChoreStatus::InProgress { .. })
                )
            })
            .count();
        t = t + SimTime::NEEDS_PERIOD;
    }
    assert!(seen > 0, "nie in Arbeit gesehen");
    assert!(chores(&sim).counters.done[&HouseholdKind::Groceries] >= 3);
}

// ---------------------------------------------------------------------------
// Startvorrat (Entwurf 8.4, 14.2)
// ---------------------------------------------------------------------------

fn mini_world() -> (Registry, SimWorld) {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    (reg, sim)
}

fn household_items(sim: &SimWorld) -> Vec<(ItemId, HouseholdId, Item)> {
    sim.world()
        .resource::<Items>()
        .iter()
        .filter_map(|(id, item)| match item.owner {
            Some(AccountId::Household(hh)) => Some((id, hh, item.clone())),
            _ => None,
        })
        .collect()
}

/// Je Haushalt in `mini` genau ein Posten eigener Zutaten
/// (`start_pantry_per_member` je Mitglied) im Kühlschrank der eigenen
/// Wohnung; die Item-IDs folgen der `HouseholdId`.
#[test]
fn start_pantry_lands_in_fridge_in_household_order() {
    let (reg, sim) = mini_world();
    let per_member = reg.balance.household.start_pantry_per_member;
    assert!(per_member > 0);
    let world = sim.world();
    let households = world.resource::<Households>();
    let own = household_items(&sim);
    assert_eq!(own.len(), households.0.len(), "{own:?}");
    let mut last = None;
    for ((id, hh, item), (&expected, household)) in own.iter().zip(&households.0) {
        assert_eq!(*hh, expected, "Reihenfolge nach HouseholdId");
        assert!(last < Some(*id));
        last = Some(*id);
        assert_eq!(item.good, "groceries");
        assert_eq!(item.status, ItemStatus::Owned);
        assert_eq!(item.qty, per_member * household.members.len() as u32);
        let ItemLocation::InObject { object } = item.location else {
            panic!("nicht im Objekt: {item:?}");
        };
        let entity = world.resource::<crate::objects::ObjectIndex>().0[&object];
        let so = world.get::<crate::objects::SmartObject>(entity).unwrap();
        assert_eq!(so.type_id, "fridge");
        assert!(
            world
                .resource::<PlaceIndex>()
                .places_in_unit(household.home)
                .contains(&so.place)
        );
        assert_eq!(pantry_stock(world, *hh), item.qty);
    }
}

/// Der Startvorrat entsteht nach dem Startbestand der Betriebe: Alle
/// Posten der Betriebe haben kleinere Item-IDs (Entwurf 8.4, #51).
#[test]
fn start_pantry_after_business_initial_stock() {
    let (_, sim) = mini_world();
    let first_household = household_items(&sim)
        .first()
        .map(|&(id, ..)| id)
        .expect("Startvorrat");
    let business: Vec<ItemId> = sim
        .world()
        .resource::<Items>()
        .iter()
        .filter(|(_, item)| matches!(item.owner, Some(AccountId::Business(..))))
        .map(|(id, _)| id)
        .collect();
    assert!(!business.is_empty());
    assert!(business.iter().all(|&id| id < first_household));
}

/// Der Startvorrat zählt als `CreateReason::Initial`, ohne Verkauf und
/// ohne Buchung.
#[test]
fn start_pantry_is_counted_as_initial() {
    let (_, sim) = mini_world();
    let in_pantries: u64 = household_items(&sim)
        .iter()
        .map(|(_, _, item)| u64::from(item.qty))
        .sum();
    let items = sim.world().resource::<Items>();
    let groceries: u64 = items
        .iter()
        .filter(|(_, item)| item.good == "groceries")
        .map(|(_, item)| u64::from(item.qty))
        .sum();
    let counters = items.counters();
    assert_eq!(
        counters.created[&("groceries".to_owned(), CreateReason::Initial)],
        groceries
    );
    assert!(
        in_pantries > 0 && in_pantries < groceries,
        "Kiosk und Haushalte"
    );
    assert!(counters.sold.is_empty());
}

// ---------------------------------------------------------------------------
// Tafel (Commit 8, Entwurf 6)
// ---------------------------------------------------------------------------

const FOOD_BANK_TASK: &str = "household.food_bank";
const FOOD_PARCEL: &str = "food_parcel";

/// Tafel-Testwelt ab Dienstag 03:00 (Tafel Di 10:00–14:00) mit einer Kasse
/// von `euros` für den einzigen Haushalt.
fn food_bank_world(roles: &[&str], euros: i64, seed: u64) -> (SimWorld, HouseholdId, Vec<AgentId>) {
    let reg = household_registry_with_food_bank(roles, 30);
    let mut sim = household_world_with_food_bank(&reg, seed, SimTime::at(1, 3, 0));
    let (hh, members) = household_members(&sim);
    let account = AccountId::Household(hh);
    drain_household(&mut sim, &account);
    if euros > 0 {
        credit(&mut sim, &account, Money::from_euros(euros));
    }
    (sim, hh, members)
}

fn food_bank_created(sim: &SimWorld) -> u64 {
    sim.world()
        .resource::<Items>()
        .counters()
        .created
        .get(&(FOOD_PARCEL.to_owned(), crate::goods::CreateReason::FoodBank))
        .copied()
        .unwrap_or(0)
}

/// Tafel-Portionen des Haushalts: im Kühlschrank, in Taschen und schon
/// verbraucht.
fn parcels_seen(sim: &SimWorld) -> u64 {
    let items = sim.world().resource::<Items>();
    let held: u64 = items
        .iter()
        .filter(|(_, i)| i.good == FOOD_PARCEL)
        .map(|(_, i)| u64::from(i.qty))
        .sum();
    held + items
        .counters()
        .consumed
        .get(FOOD_PARCEL)
        .copied()
        .unwrap_or(0)
}

/// Entwurf 6, 14.2 (`food_bank_preferred_when_eligible_and_open`,
/// `food_bank_portions_counted_on_receipt`, `done_set_in_record_goods`):
/// Berechtigt (30 € < 50 € je Mitglied) und Tafel heute offen → Aufgabe
/// Tafel vor Kiosk. Die Zuständige holt den Bedarf bis zum Ziel (Di → Do:
/// 2 Tage × 3 + Reserve 2 = 8), ohne Zahlung, als eigene Ware des Haushalts;
/// Zähler je Haushalt gleich dem protokollierten Zufluss.
#[test]
fn food_bank_preferred_when_eligible_and_open() {
    let (mut sim, hh, members) = food_bank_world(&["unemployed"], 30, 5);
    let account = AccountId::Household(hh);
    run_to_distribution(&mut sim, 1);
    let chore = chores(&sim).active(hh).expect("Aufgabe").clone();
    assert_eq!(chore.kind, HouseholdKind::FoodBank);
    assert_eq!(chore.target, 8);
    assert_eq!(assignee(&sim, hh), members[0]);
    let mut events = Vec::new();
    let mut t = SimTime::at(1, 4, 25);
    while t <= SimTime::at(1, 16, 0) {
        sim.run_until(t, true);
        events.extend(sim.drain_task_events());
        assert_in_progress_has_task(&sim);
        t = t + SimTime::NEEDS_PERIOD;
    }
    let c = chores(&sim);
    assert!(
        matches!(c.days[&hh].current.as_ref().map(|c| (c.kind, c.status)),
            Some((HouseholdKind::FoodBank, ChoreStatus::Done { agent, .. })) if agent == members[0]),
        "{:?}",
        c.days[&hh]
    );
    assert_eq!(c.counters.done[&HouseholdKind::FoodBank], 1);
    assert!(!c.counters.done.contains_key(&HouseholdKind::Groceries));
    assert!(c.counters.duplicate.is_empty());
    assert_eq!(c.counters.food_bank_portions[&hh], 8);
    assert_eq!(food_bank_created(&sim), 8);
    assert_eq!(parcels_seen(&sim), 8);
    // Die Portionen gehören dem Haushalt und liegen (bis auf Verbrauch) im
    // Kühlschrank: `pantry.store` lagert `food_parcel` (Tag `pantry`) ein.
    let items = sim.world().resource::<Items>();
    assert!(
        items
            .iter()
            .filter(|(_, i)| i.good == FOOD_PARCEL)
            .all(|(_, i)| i.owner.as_ref() == Some(&account) && i.status == ItemStatus::Owned)
    );
    assert!(
        items
            .in_object(HH_FRIDGE)
            .any(|(_, i)| i.good == FOOD_PARCEL),
        "eingeräumt"
    );
    // Kein Geldfluss, kein Kauf am Kiosk.
    assert_eq!(sold_groceries(&sim), 0);
    assert!(
        events
            .iter()
            .all(|e| e.task_id != FOOD_BANK_TASK
                || !matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
    );
    let started = events
        .iter()
        .filter(|e| e.task_id == FOOD_BANK_TASK && matches!(e.kind, TaskEventKind::Started { .. }))
        .count();
    assert_eq!(started, 1);
}

/// Entwurf 6.3, 5.10 (`food_bank_expired_falls_back_to_groceries`): Die
/// Kasse steigt vor der Öffnung über die Schwelle (60 € < 100 € für zwei,
/// dann 160 €). Die Zuständige ist kein Kandidat mehr, an ihrer Frist
/// verfällt die Tafel-Aufgabe als `NotEligible` (`tried`), und am selben
/// Tag entsteht eine offene Einkaufsaufgabe, die das andere Mitglied
/// erledigt. Die Tafel gibt nichts aus. (Nach Entwurf 5.7 schließt die
/// Frist die Zuständige vor der Prüfung der Erreichbarkeit aus; ein
/// Haushalt aus einer Person kauft dann heute nicht mehr ein.)
#[test]
fn food_bank_expired_falls_back_to_groceries() {
    let (mut sim, hh, _) = food_bank_world(&["unemployed", "unemployed"], 60, 6);
    let account = AccountId::Household(hh);
    run_to_distribution(&mut sim, 1);
    assert_eq!(
        chores(&sim).active(hh).unwrap().kind,
        HouseholdKind::FoodBank
    );
    let first = assignee(&sim, hh);
    sim.run_until(SimTime::at(1, 9, 30), true);
    credit(&mut sim, &account, Money::from_euros(100));
    sim.run_until(SimTime::at(1, 18, 0), true);
    let c = chores(&sim);
    assert_eq!(
        c.counters
            .expired
            .get(&(HouseholdKind::FoodBank, ExpireReason::NotEligible)),
        Some(&1),
        "{:?}",
        c.counters
    );
    assert!(c.days[&hh].tried.contains(&HouseholdKind::FoodBank));
    assert_eq!(c.counters.done.get(&HouseholdKind::Groceries), Some(&1));
    assert!(matches!(
        c.days[&hh].current.as_ref().map(|c| (c.kind, c.origin, c.status)),
        Some((HouseholdKind::Groceries, TaskOrigin::Spontaneous, ChoreStatus::Done { agent, .. }))
            if agent != first
    ));
    assert!(!c.counters.food_bank_portions.contains_key(&hh));
    assert_eq!(food_bank_created(&sim), 0);
    assert!(sold_groceries(&sim) > 0);
}

/// Entwurf 6.3: Ohne Berechtigung (Kasse 500 € für ein Mitglied) ist am
/// Dienstag der Kiosk dran, nicht die Tafel; an der Ausgabe meldet der
/// Vertrag `ConditionFailed(FoodBankEligible)` (echter Content, einziger
/// Slot ist der zahlende).
#[test]
fn food_bank_not_eligible_uses_kiosk() {
    let (mut sim, hh, members) = food_bank_world(&["unemployed"], 500, 7);
    run_to_distribution(&mut sim, 1);
    assert_eq!(
        chores(&sim).active(hh).unwrap().kind,
        HouseholdKind::Groceries
    );
    sim.run_until(SimTime::at(1, 10, 30), true);
    let agent = entity(&sim, members[0]);
    let counter = sim.world().resource::<crate::objects::ObjectIndex>().0
        [&crate::test_support::HH_FOOD_BANK_1];
    let err = sim
        .start_interaction(
            agent,
            counter,
            "foodbank.take",
            crate::objects::InteractionContext::npc(true, false),
        )
        .unwrap_err();
    assert_eq!(
        err,
        crate::objects::InteractionError::ConditionFailed(
            city_core::rules::Condition::FoodBankEligible
        )
    );
    assert_eq!(food_bank_created(&sim), 0);
}

/// Montag: Die Tafel hat zu (Di/Do/Sa). Ein berechtigter Haushalt mit Geld
/// für eine Portion bekommt die Einkaufsaufgabe.
#[test]
fn food_bank_closed_today_uses_kiosk() {
    let reg = household_registry_with_food_bank(&["unemployed"], 30);
    let mut sim = household_world_with_food_bank(&reg, 8, SimTime::at(0, 3, 0));
    let (hh, _) = household_members(&sim);
    let account = AccountId::Household(hh);
    drain_household(&mut sim, &account);
    credit(&mut sim, &account, Money::from_euros(30));
    run_to_distribution(&mut sim, 0);
    assert_eq!(
        chores(&sim).active(hh).unwrap().kind,
        HouseholdKind::Groceries
    );
}

/// Ereignissprung == voller Lauf mit Tafel (Entwurf 11.2).
#[test]
fn event_jump_equals_full_run_with_food_bank() {
    let run = |fast: bool| {
        let (mut sim, _, _) = food_bank_world(&["unemployed", "unemployed"], 30, 9);
        let mut hashes = Vec::new();
        for t in [
            SimTime::at(1, 4, 30),
            SimTime::at(1, 11, 0),
            SimTime::at(1, 14, 0),
            SimTime::at(2, 0, 0),
        ] {
            sim.run_until(t, fast);
            hashes.push((sim.state_hash(), chores(&sim).clone()));
        }
        hashes
    };
    let full = run(false);
    assert_eq!(full, run(true));
    assert!(
        full.last()
            .unwrap()
            .1
            .counters
            .food_bank_portions
            .values()
            .sum::<u64>()
            > 0,
        "Tafel genutzt"
    );
}
