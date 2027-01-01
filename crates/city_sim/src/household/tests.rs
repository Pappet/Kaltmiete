//! Tests der Haushaltsaufgaben (Issue #52).

use super::*;
use crate::ai::{DecisionOutcome, DecisionTrigger, KnownPlaces, Location};
use crate::day_plan::{BlockHardness, BlockKind, PlanBlock, Role, RoleCatalog};
use crate::execution::{CurrentTask, TaskEventKind};
use crate::goods::ItemLocation;
use crate::scheduler::{AgentIndex, SimLod, WakeQueue};
use crate::test_support::{
    GROCERIES_TASK, HH_DISPLAY_1, HH_DISPLAY_2, HH_FRIDGE, abort_cooldown, credit, drain_household,
    place, set_needs,
};
use crate::test_support::{
    household_members, household_registry, household_registry_with_food_bank, household_world,
    household_world_from, household_world_with_food_bank,
};
use crate::world::SimWorld;
use city_content::{AccessContext, AccessPurpose};
use city_core::ItemId;
use city_core::ObjectId;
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
    assert_eq!(trigger(&b, 3, 1, 1), 9);
    assert_eq!(target(&b, 3, 1, 1), 15);
    assert_eq!(trigger(&b, 3, 2, 2), 18);
    assert_eq!(target(&b, 3, 2, 2), 24);
    assert_eq!(trigger(&b, 1, 3, 3), 9);
    assert_eq!(target(&b, 1, 3, 3), 11);
}

/// #105 (Entwurf 4.1/3, Mengenteil): Mit `full_rate_days == cover` (und
/// darüber) ist die Mengenregel die Formel aus #52; mit verlängerter
/// Deckung gilt für die Tage über die nächste Öffnung hinaus der verminderte
/// Satz (Tabelle in 2.5).
#[test]
fn daily_window_household_keeps_cover_days() {
    let b = bal();
    for n in 1..=4 {
        for cover in 1..=7 {
            let old_trigger = b.daily_portions_per_member * n * cover;
            assert_eq!(
                trigger(&b, n, cover, cover),
                old_trigger,
                "n {n}, Deckung {cover}"
            );
            assert_eq!(
                trigger(&b, n, cover, cover + 2),
                old_trigger,
                "n {n}, Deckung {cover}"
            );
            assert_eq!(
                target(&b, n, cover, cover),
                old_trigger + b.reserve_per_member * n,
                "n {n}, Deckung {cover}"
            );
        }
    }
    // `b_flat_6` samstags: Deckung 7, davon 2 Tage bis zur nächsten Öffnung.
    assert_eq!((trigger(&b, 2, 7, 2), target(&b, 2, 7, 2)), (22, 26));
    // Startvorrat s1 ab Montag: Deckung 5, 1 Tag bis zur nächsten Öffnung.
    assert_eq!((trigger(&b, 2, 5, 1), target(&b, 2, 5, 1)), (14, 18));
    // Notkauf am Mittwoch: Deckung 3, 1 Tag.
    assert_eq!((trigger(&b, 2, 3, 1), target(&b, 2, 3, 1)), (10, 14));

    // Aufgabe (1A, Neutralität): Zwei Arbeitslose haben täglich ein
    // Fenster. Die Deckung des Tages ist die bis zur nächsten Öffnung
    // (Montag 1, Samstag 2), mit vollem Satz; das Ziel wie vor #105.
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    for (day, cover) in [(0, 1), (5, 2)] {
        let mut sim = household_world_from(&reg, 2, SimTime::at(day, 0, 0));
        let (hh, _) = household_members(&sim);
        run_to_distribution(&mut sim, day);
        let record = &chores(&sim).days[&hh];
        assert!(!record.unreliable);
        assert_eq!(
            record.cover,
            Some(DayCover {
                kind: HouseholdKind::Groceries,
                days: cover,
                full_rate_days: cover,
                wait: false,
            }),
            "Tag {day}"
        );
        let chore = record.active().expect("Aufgabe");
        assert_eq!(chore.target, target(&b, 2, cover, cover), "Tag {day}");
        assert!(matches!(chore.status, ChoreStatus::Assigned { .. }));
    }
}

/// #105 (Entwurf 4.1/5): Die Vorschau auf Fenstertage stimmt für morgen mit
/// dem nach 04:00 erzeugten Plan überein: Die Pläne der Vorschau sind
/// dieselben, und „morgen ist ein Fenstertag“ gilt genau dann, wenn ein
/// Mitglied laut `DayPlans::next` mindestens `min_window_minutes` im
/// statischen Ortsfenster hat. Mini-Viertel (Pendler, Verkäufer,
/// Arbeitslose), mehrere Seeds und Wochentage.
#[test]
fn window_day_preview_matches_plan() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let mut seen = BTreeSet::new();
    for seed in 1..=3 {
        let mut sim = SimWorld::new(seed, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        for day in 0..7u64 {
            // Nach der Erzeugung aller Pläne für morgen.
            sim.run_until(
                SimTime::at(day, 4, 0) + crate::day_plan::DAY_PLAN_SPREAD_TICKS + 1,
                true,
            );
            let world = sim.world();
            let spec = &world.resource::<ChoreRules>().kinds[&HouseholdKind::Groceries];
            let bal = world.resource::<ChoreRules>().balance;
            let index = &world.resource::<AgentIndex>().0;
            let roles = &world.resource::<RoleCatalog>().roles;
            let world_seed = world.resource::<crate::world::WorldSeed>().0;
            for hh in world.resource::<Households>().0.values() {
                let windows = static_place_windows(world, spec, hh.home.unwrap(), day + 1);
                let mut window_tomorrow = false;
                for &agent in &hh.members {
                    let entity = index[&agent];
                    let plan = world
                        .get::<DayPlans>(entity)
                        .and_then(|p| p.for_day(day + 1))
                        .expect("Plan für morgen");
                    let role = &roles[&world.get::<Role>(entity).unwrap().role_id];
                    assert_eq!(
                        &generate_day_plan(world_seed, agent, day + 1, role),
                        plan,
                        "Seed {seed}, Tag {day}, {agent:?}"
                    );
                    window_tomorrow |= total(&availability(
                        plan,
                        &spec.allowed_in,
                        &windows,
                        bal.after_shift_minutes,
                    )) >= bal.min_window_minutes;
                }
                let preview = days_to_window_day(world, spec, hh.home.unwrap(), &hh.members, day);
                assert_eq!(
                    preview == Some(1),
                    window_tomorrow,
                    "Seed {seed}, Tag {day}, {}/{}: {preview:?}",
                    hh.district,
                    hh.unit
                );
                seen.insert((hh.unit.clone(), day, preview));
            }
        }
    }
    // Zwei Pendler (`b_flat_3`): Montag bis Freitag erst samstags, samstags
    // eine Woche; Haushalte mit Arbeitsloser täglich (So → Mo).
    for (day, expected) in [(0, 5), (2, 3), (4, 1), (5, 7), (6, 6)] {
        assert!(
            seen.contains(&("b_flat_3".to_owned(), day, Some(expected))),
            "b_flat_3 Tag {day}: {:?}",
            seen.iter()
                .filter(|s| s.0 == "b_flat_3")
                .collect::<Vec<_>>()
        );
    }
    assert!(seen.contains(&("b_flat_1".to_owned(), 0, Some(1))));
    assert!(seen.contains(&("b_flat_1".to_owned(), 5, Some(2))));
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
    let early =
        SimTime(from.ticks() - u64::from(bal().lead_minutes) * SimTime::TICKS_PER_MINUTE - 1);
    assert!(!c.may_take(&bal(), hh, HouseholdKind::Groceries, agent, early));
    assert!(c.may_take(&bal(), hh, HouseholdKind::Groceries, agent, from));
    for other in members.iter().filter(|&&m| m != agent) {
        assert!(!c.may_take(&bal(), hh, HouseholdKind::Groceries, *other, from));
    }
    // Die Rampe der Dringlichkeit endet an der Frist.
    let u_from = c.urgency(&bal(), hh, from).unwrap();
    let u_end = c.urgency(&bal(), hh, deadline).unwrap();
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
/// Testviertel hat keinen Arbeitsort `outside_world`.) Auch in den nächsten
/// 7 Tagen kommt kein Fenstertag, also gilt der Rückfall wie vor #105 (1A,
/// `no_window_day_in_a_week_falls_back_to_open_chore`): Die Aufgabe ist
/// offen, der Haushalt unzuverlässig (Deckung + 1 Tag), und sie verfällt zur
/// letzten Startzeit.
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
        assert!(c.may_take(
            &bal(),
            hh,
            HouseholdKind::Groceries,
            *m,
            SimTime(until.ticks() - 1)
        ));
    }
    assert!(c.urgency(&bal(), hh, until).is_some());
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
    // Ohne Einkaufsaufgabe kein Startvorrat in den Wohnungen (er entsteht
    // beim Bevölkern); im Besitz eines Haushalts ist nur die getragene
    // Ausrüstung des Handwerkers (Issue #54).
    let (own, equipment) = split_equipment(&sim);
    assert!(own.is_empty(), "{own:?}");
    assert_equipment(&sim, &own, &equipment);
    // Unterwegs kann ein Bewohner auf eigene Faust einkaufen
    // (`shop.buy_bread` hat kein `household`) und satt einlagern
    // (`satiated_buyer_stores_bread_hungry_buyer_eats`). Was ein Haushalt
    // danach besitzt, ist deshalb je Ware höchstens das, was seine
    // Mitglieder bezahlt haben.
    let mut paid: BTreeMap<(HouseholdId, String), u32> = BTreeMap::new();
    for hour in 1..=30 {
        sim.run_until(SimTime::at(0, hour, 0), true);
        for event in sim.drain_task_events() {
            if let TaskEventKind::GoodsPaid { goods, .. } = event.kind {
                let entity = sim.world().resource::<AgentIndex>().0[&event.agent];
                let Some(AccountId::Household(hh)) =
                    crate::economy::household_account(sim.world(), entity)
                else {
                    panic!("Käufer {} ohne Haushalt", event.agent);
                };
                for (good, qty) in goods {
                    *paid.entry((hh, good)).or_default() += qty;
                }
            }
        }
    }
    assert!(sim.world().resource::<ChoreRules>().kinds.is_empty());
    assert_eq!(chores(&sim), &HouseholdChores::default());
    let (own, equipment) = split_equipment(&sim);
    let mut owned: BTreeMap<(HouseholdId, String), u32> = BTreeMap::new();
    for (_, hh, item) in &own {
        *owned.entry((*hh, item.good.clone())).or_default() += item.qty;
    }
    for (key, qty) in &owned {
        assert!(
            *qty <= paid.get(key).copied().unwrap_or(0),
            "{key:?}: {qty} im Besitz, bezahlt {paid:?}"
        );
    }
    // Jeder Posten im Besitz ist erst nach dem Bevölkern entstanden, also
    // neuer als die Ausrüstung des Handwerkers.
    assert_equipment(&sim, &Vec::new(), &equipment);
    for (id, _, item) in &own {
        assert!(
            equipment.iter().all(|(e, ..)| e < id),
            "{item:?} älter als die Ausrüstung"
        );
    }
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

/// Abnahme 7 (Issue #52): Jedes Feld der Haushaltsaufgaben, die Zuständige
/// und der Vorrat im Kühlschrank gehen in den Zustands-Hash. Jede Änderung
/// wird einzeln auf den Stand nach der Verteilung angewandt.
#[test]
fn state_hash_covers_chore_fields_and_pantry() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 2);
    run_to_distribution(&mut sim, 0);
    let (hh, _) = household_members(&sim);
    let base_chores = chores(&sim).clone();
    let base = sim.state_hash();
    let Some(ChoreStatus::Assigned {
        agent,
        from,
        deadline,
    }) = status(&sim, hh)
    else {
        panic!("zugewiesen erwartet: {:?}", status(&sim, hh));
    };
    let at = sim.now();
    let other = AgentId(agent.raw() + 1);
    type Change = Box<dyn Fn(&mut HouseholdChores)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "Zuständige",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .status = ChoreStatus::Assigned {
                    agent: other,
                    from,
                    deadline,
                };
            }),
        ),
        (
            "Frist",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .status = ChoreStatus::Assigned {
                    agent,
                    from,
                    deadline: deadline + 5 * SimTime::TICKS_PER_MINUTE,
                };
            }),
        ),
        (
            "in Arbeit",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .status = ChoreStatus::InProgress { agent, since: at };
            }),
        ),
        (
            "erledigt",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .status = ChoreStatus::Done { agent, at };
            }),
        ),
        (
            "verfallen",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .status = ChoreStatus::Expired {
                    at,
                    reason: ExpireReason::NoOneAvailable,
                };
            }),
        ),
        (
            "Art",
            Box::new(move |c| {
                c.days.get_mut(&hh).unwrap().current.as_mut().unwrap().kind =
                    HouseholdKind::FoodBank;
            }),
        ),
        (
            "Herkunft",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .origin = TaskOrigin::FollowUp;
            }),
        ),
        (
            "Ziel",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .target += 1;
            }),
        ),
        (
            "neu verteilt",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .current
                    .as_mut()
                    .unwrap()
                    .reassigned += 1;
            }),
        ),
        (
            "keine Aufgabe",
            Box::new(move |c| c.days.get_mut(&hh).unwrap().current = None),
        ),
        (
            "ausgeschlossen",
            Box::new(move |c| {
                c.days.get_mut(&hh).unwrap().excluded.insert(agent);
            }),
        ),
        (
            "versucht",
            Box::new(move |c| {
                c.days
                    .get_mut(&hh)
                    .unwrap()
                    .tried
                    .insert(HouseholdKind::FoodBank);
            }),
        ),
        (
            "erledigt heute",
            Box::new(move |c| c.days.get_mut(&hh).unwrap().done += 1),
        ),
        (
            "Tag",
            Box::new(move |c| c.days.get_mut(&hh).unwrap().day += 1),
        ),
        (
            "Zähler",
            Box::new(|c| {
                *c.counters
                    .duplicate
                    .entry(HouseholdKind::Groceries)
                    .or_default() += 1;
            }),
        ),
        (
            "Tafel-Portionen",
            Box::new(move |c| {
                c.counters.food_bank_portions.insert(hh, 1);
            }),
        ),
    ];
    for (what, change) in &changes {
        let mut changed = base_chores.clone();
        change(&mut changed);
        assert_ne!(changed, base_chores, "{what}: Änderung ohne Wirkung");
        sim.world_mut().insert_resource(changed);
        assert_ne!(sim.state_hash(), base, "{what}");
        sim.world_mut().insert_resource(base_chores.clone());
        assert_eq!(sim.state_hash(), base, "{what}: zurückgesetzt");
    }

    // Vorrat: eine Portion mehr im Kühlschrank des Haushalts.
    let stock = pantry_stock(sim.world(), hh);
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "groceries".into(),
            qty: 1,
            owner: Some(AccountId::Household(hh)),
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object: HH_FRIDGE },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    assert_eq!(pantry_stock(sim.world(), hh), stock + 1);
    assert_ne!(sim.state_hash(), base, "Vorrat");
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
    let mut seen_in_progress = false;
    while t <= SimTime::at(0, 19, 0) {
        // Minütlich: Solange zugewiesen oder in Arbeit, darf nur die
        // Käuferin den Einkauf nehmen (direkt über `may_take`, nicht nur
        // über die protokollierten Kandidaten der anderen).
        let mut m_t = SimTime(t.0 - SimTime::NEEDS_PERIOD + SimTime::TICKS_PER_MINUTE);
        while m_t <= t {
            sim.run_until(m_t, true);
            seen_in_progress |= matches!(status(&sim, hh), Some(ChoreStatus::InProgress { .. }));
            for &m in members.iter().filter(|&&m| m != buyer) {
                assert!(
                    !chores(&sim).may_take(&bal(), hh, HouseholdKind::Groceries, m, sim.now()),
                    "{m:?} darf den Einkauf nehmen: {:?}",
                    status(&sim, hh)
                );
            }
            m_t = m_t + SimTime::TICKS_PER_MINUTE;
        }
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
    assert!(seen_in_progress, "Einkauf nie in Arbeit beobachtet");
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
    let cap = city_content::DecisionBalance::default().household_money_cost_cap;
    assert!(0.0 < chosen.money_cost && chosen.money_cost <= cap);
}

/// Issue #58: Die Obergrenze der Geldkosten kommt aus `balance.ron`.
#[test]
fn household_money_cost_is_capped_by_the_balance() {
    let mut reg = household_registry(&["unemployed"], 30);
    reg.balance.decision.household_money_cost_cap = 0.25;
    let mut sim = household_world(&reg, 3);
    let (hh, _) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let buyer = assignee(&sim, hh);
    sim.run_until(SimTime::at(0, 4, 5), true);
    let now = sim.now();
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Open {
            until: SimTime::at(0, 18, 0),
        },
    );
    sim.world_mut().resource_mut::<Clock>().now = SimTime::at(0, 12, 0);
    let candidates = crate::ai::candidates_for_test(sim.world(), buyer);
    sim.world_mut().resource_mut::<Clock>().now = now;
    let shop = candidates.iter().find(|c| c.task_id == GROCERIES_TASK);
    assert_eq!(shop.expect("Einkauf im Angebot").money_cost, 0.25);
}

/// Issue #58: Vorlauf und Anfang der Rampe kommen aus `balance.ron`.
#[test]
fn lead_and_base_urgency_come_from_the_balance() {
    let mut reg = household_registry(&["unemployed"], 30);
    let balance = &mut reg.balance.household;
    (balance.lead_minutes, balance.base_urgency) = (45, 0.25);
    let balance = *balance;
    let mut sim = household_world(&reg, 3);
    let (hh, _) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let agent = assignee(&sim, hh);
    let (from, deadline) = (SimTime::at(0, 9, 0), SimTime::at(0, 11, 0));
    let assigned = ChoreStatus::Assigned {
        agent,
        from,
        deadline,
    };
    set_status(&mut sim, hh, assigned);

    let c = chores(&sim);
    let urgency = |h, m| c.urgency(&balance, hh, SimTime::at(0, h, m));
    assert_eq!(urgency(9, 0), Some(0.25));
    assert_eq!(urgency(10, 0), Some(0.625));
    assert_eq!(urgency(11, 0), Some(1.0));
    let lead = SimTime::at(0, 8, 15);
    let may = |at| c.may_take(&balance, hh, HouseholdKind::Groceries, agent, at);
    assert!(may(lead) && !may(SimTime(lead.ticks() - 1)));

    // Auch der Weckruf vor dem Fenster richtet sich nach dem Vorlauf.
    let home = place(&sim, "apt_1_living");
    sim.park_agent_for_test(agent, home, SimTime::at(0, 23, 0));
    sim.run_until(lead + 1, true);
    let next_wake = |sim: &SimWorld| {
        let lod = sim.world().get::<SimLod>(entity(sim, agent)).unwrap();
        lod.next_wake
    };
    assert_eq!(next_wake(&sim), lead + 1);

    // Ebenso der Weckruf beim Zuweisen, für ein Fenster am Nachmittag.
    let later = ChoreStatus::Assigned {
        agent,
        from: SimTime::at(0, 14, 0),
        deadline: SimTime::at(0, 16, 0),
    };
    set_status(&mut sim, hh, later);
    assert!(sim.park_agent_for_test(agent, home, SimTime::at(0, 23, 0)));
    let now = sim.now();
    wake_for(sim.world_mut(), hh, now);
    assert_eq!(next_wake(&sim), SimTime::at(0, 13, 15));
}

/// Issue #58: Wie viel Zeit bis zur letzten Startzeit für eine offene Aufgabe
/// bleiben muss, kommt aus `balance.ron`; der Vorlauf ändert daran nichts.
#[test]
fn min_remaining_minutes_come_from_the_balance() {
    let opened = |min_remaining: u16| {
        let mut reg = household_registry(&["unemployed"], 30);
        let balance = &mut reg.balance.household;
        (balance.lead_minutes, balance.min_remaining_minutes) = (0, min_remaining);
        let mut sim = household_world(&reg, 2);
        let (hh, _) = household_members(&sim);
        run_to_distribution(&mut sim, 0);
        let agent = assignee(&sim, hh);
        let home = place(&sim, "apt_1_living");
        assert!(sim.park_agent_for_test(agent, home, SimTime::at(0, 23, 0)));
        // Die Zuständige verpasst ihre Frist 45 Minuten vor der letzten Startzeit.
        let last = last_groceries_start(&sim, 0);
        let deadline = SimTime(last.ticks() - 45 * SimTime::TICKS_PER_MINUTE);
        let assigned = ChoreStatus::Assigned {
            agent,
            from: SimTime::at(0, 4, 0),
            deadline,
        };
        set_status(&mut sim, hh, assigned);
        sim.run_until(deadline + 1, true);
        matches!(status(&sim, hh), Some(ChoreStatus::Open { .. }))
    };
    assert!(opened(45));
    assert!(!opened(50));
}

/// Issue #58: Dieselbe Mindestzeit gilt, wenn der Vorrat tagsüber ausgeht und eine
/// spontane Aufgabe entstünde.
#[test]
fn min_remaining_minutes_limit_spontaneous_chores() {
    let opened = |min_remaining: u16| {
        let mut reg = household_registry(&["unemployed"], 30);
        let balance = &mut reg.balance.household;
        (balance.lead_minutes, balance.min_remaining_minutes) = (0, min_remaining);
        let mut sim = household_world(&reg, 2);
        let (hh, _) = household_members(&sim);
        run_to_distribution(&mut sim, 0);
        // Der Vorrat ist leer, die Aufgabe des Morgens gab es nicht.
        assert_eq!(pantry_stock(sim.world(), hh), 0);
        let mut chores = sim.world_mut().resource_mut::<HouseholdChores>();
        let day = chores.days.get_mut(&hh).unwrap();
        day.current = None;
        assert!(day.tried.is_empty());
        // 45 Minuten vor der letzten Startzeit.
        let last = last_groceries_start(&sim, 0);
        let now = SimTime(last.ticks() - 45 * SimTime::TICKS_PER_MINUTE);
        open_on_demand(sim.world_mut(), now);
        matches!(status(&sim, hh), Some(ChoreStatus::Open { until }) if until == last)
    };
    assert!(opened(45));
    assert!(!opened(50));
}

/// Issue #58: Mit einem anderen Vorlauf (35 Minuten) ergibt der Ereignissprung
/// denselben Zustand wie der volle Lauf.
#[test]
fn event_jump_equals_full_run_with_another_lead() {
    let run = |lead_minutes: u16, fast: bool| {
        let mut reg = household_registry(&["unemployed", "unemployed", "unemployed"], 3);
        reg.balance.household.lead_minutes = lead_minutes;
        let mut sim = household_world(&reg, 9);
        [(0, 12), (1, 0), (1, 12), (2, 0)].map(|(day, h)| {
            sim.run_until(SimTime::at(day, h, 0), fast);
            sim.state_hash()
        })
    };
    let fast = run(35, true);
    assert_ne!(fast, run(30, true));
    assert_eq!(fast, run(35, false));
}

/// Issue #58: Die Ladeprüfung erlaubt die Wiedervorlage bis zur längsten
/// gezogenen Untätigkeit; `city_content` kennt die Konstante nicht.
#[test]
fn recheck_limit_matches_the_longest_idle_time() {
    let longest = u16::try_from(crate::scheduler::IDLE_MINUTES.1).unwrap();
    let findings = |minutes| {
        let balance = HouseholdBalance {
            assigned_idle_recheck_minutes: minutes,
            ..bal()
        };
        balance.findings().len()
    };
    assert_eq!([longest, longest + 1].map(findings), [0, 1]);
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

/// Kriterium 3 in der Welt, Ankunft vor `AgentId`: Zwei Mitglieder wählen
/// die offene Aufgabe im selben Tick, das mit der größeren `AgentId` steht
/// aber schon auf der Straße vor dem Kiosk. Es kommt früher an und gewinnt;
/// das andere bekommt `ChoreTaken`.
#[test]
fn open_chore_goes_to_earlier_arrival() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 5);
    sim.set_decision_logging(true);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Open {
            until: SimTime::at(0, 17, 0),
        },
    );
    let near = *members.iter().max().unwrap();
    let far = *members.iter().min().unwrap();
    assert!(near > far);
    assert!(sim.park_agent_for_test(far, place(&sim, "apt_1_living"), SimTime::at(0, 23, 0)));
    assert!(sim.park_agent_for_test(near, place(&sim, "street_main"), SimTime::at(0, 23, 0)));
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
    // Beide haben den Einkauf gewählt, mit verschiedenem Weg.
    let route = |m: AgentId| {
        let d = sim
            .decision_log(entity(&sim, m))
            .unwrap()
            .entries
            .back()
            .cloned()
            .unwrap();
        assert_eq!(d.at, t);
        let c = d.chosen_candidate().cloned().expect("gewählt");
        assert_eq!(c.task_id, GROCERIES_TASK);
        (d.outcome, c.claim_route_ticks.unwrap_or(c.route_ticks))
    };
    let (far_outcome, far_route) = route(far);
    let (_, near_route) = route(near);
    assert!(near_route < far_route, "{near_route} < {far_route}");
    assert_eq!(far_outcome, DecisionOutcome::ChoreTaken);
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::InProgress { agent, .. }) if agent == near
    ));
    assert_eq!(
        sim.world()
            .get::<CurrentTask>(entity(&sim, near))
            .map(|t| t.task_id.as_str()),
        Some(GROCERIES_TASK)
    );
    assert!(sim.world().get::<CurrentTask>(entity(&sim, far)).is_none());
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
    let lead = SimTime(from.ticks() - u64::from(bal().lead_minutes) * SimTime::TICKS_PER_MINUTE);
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

/// Ereignissprung == voller Lauf über Fristablauf, Neuverteilung und
/// Zahltag (Entwurf 14.1, Abnahme 7): Start Tag 7 03:00. Nach der
/// Verteilung wird die Zuständige geparkt, ihre Frist auf 09:00 gesetzt;
/// um 08:00 bucht der Wochentakt die Sozialleistung, um 09:00 wird neu
/// verteilt, am Tag 8 folgt die nächste Verteilung.
#[test]
fn event_jump_equals_full_run_over_deadline_and_payday() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let run = |fast: bool| {
        let mut sim = household_world_from(&reg, 11, SimTime::at(7, 3, 0));
        let (hh, _) = household_members(&sim);
        sim.run_until(SimTime::at(7, 4, 0) + 20, fast);
        let first = assignee(&sim, hh);
        let home = place(&sim, "apt_1_living");
        assert!(sim.park_agent_for_test(first, home, SimTime::at(7, 23, 0)));
        set_status(
            &mut sim,
            hh,
            ChoreStatus::Assigned {
                agent: first,
                from: SimTime::at(7, 4, 0),
                deadline: SimTime::at(7, 9, 0),
            },
        );
        let mut out = Vec::new();
        for t in [
            SimTime::at(7, 8, 0) + 1,
            SimTime::at(7, 9, 0) + 1,
            SimTime::at(7, 13, 0),
            SimTime::at(8, 5, 0),
        ] {
            sim.run_until(t, fast);
            let benefit = sim
                .world()
                .resource::<crate::economy::BenefitStats>()
                .clone();
            out.push((sim.state_hash(), chores(&sim).clone(), benefit));
        }
        (hh, out)
    };
    let (hh, fast) = run(true);
    let (_, full) = run(false);
    assert_eq!(fast, full);
    // Der Lauf deckt wirklich Zahltag, Neuverteilung und Erledigung ab.
    let (_, after_payday, benefit) = &fast[0];
    assert!(benefit.recipients[&7].contains(&hh), "{benefit:?}");
    assert!(after_payday.counters.reassigned.is_empty());
    let (_, last, _) = fast.last().unwrap();
    assert_eq!(last.counters.reassigned[&HouseholdKind::Groceries], 1);
    assert!(last.counters.done[&HouseholdKind::Groceries] >= 1);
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
    assert!(pantry_stock(sim.world(), hh) < trigger(&bal(), 2, 1, 1));
    assert!(c.active(hh).is_none());
}

/// Letzte Startzeit des Einkaufs an `day` in der Haushalt-Testwelt
/// (Kundenfenster des Kiosks).
fn last_groceries_start(sim: &SimWorld, day: u64) -> SimTime {
    let spec = &sim.world().resource::<ChoreRules>().kinds[&HouseholdKind::Groceries];
    let home = place(sim, "apt_1_living");
    let last = last_start(&place_windows(sim.world(), spec, home, day)).expect("Kiosk offen");
    at_minute(day, last)
}

/// #105 (E10, Entwurf 4.1/11): Ein Einpersonenhaushalt verpasst die Frist.
/// Kein anderes Mitglied kann zuständig werden: Die Aufgabe wird bis zur
/// letzten Startzeit offen, auch für die bisherige Zuständige (vor E10:
/// sofort verfallen mit `NoOneAvailable`). Sie bleibt ausgeschlossen (keine
/// neue Zuweisung), wird aber geweckt, darf die offene Aufgabe nehmen und
/// kauft ein.
#[test]
fn missed_deadline_opens_chore_for_excluded_member() {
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
    assert_eq!(
        status(&sim, hh),
        Some(ChoreStatus::Open {
            until: last_groceries_start(&sim, 0)
        })
    );
    let day = &c.days[&hh];
    assert!(day.excluded.contains(&only));
    assert!(!day.tried.contains(&HouseholdKind::Groceries));
    assert!(c.may_take(&bal(), hh, HouseholdKind::Groceries, only, deadline + 1));
    assert_eq!(c.counters.opened[&HouseholdKind::Groceries], 1);
    assert!(c.counters.reassigned.is_empty());
    assert!(c.counters.expired.is_empty());
    // Weckruf der offenen Aufgabe auch für die Ausgeschlossene (untätig,
    // Weckzeit künstlich 23:00).
    assert_eq!(
        sim.world()
            .get::<SimLod>(entity(&sim, only))
            .unwrap()
            .next_wake,
        deadline + 1
    );
    sim.run_until(SimTime::at(0, 17, 0), true);
    assert!(
        matches!(status(&sim, hh), Some(ChoreStatus::Done { agent, .. }) if agent == only),
        "{:?}",
        status(&sim, hh)
    );
    let c = chores(&sim);
    assert_eq!(c.counters.done[&HouseholdKind::Groceries], 1);
    assert!(c.counters.duplicate.is_empty());
}

/// #105 (E10): Bleibt die offene Aufgabe liegen, verfällt sie an der
/// letzten Startzeit mit `NoOneAvailable`; die Art kommt heute nicht wieder.
#[test]
fn reopened_chore_expires_at_last_start() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 2);
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 0);
    let only = members[0];
    let home = place(&sim, "apt_1_living");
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
    // Den ganzen Tag beschäftigt: nach jedem Weckruf wieder geparkt.
    let until = last_groceries_start(&sim, 0);
    let mut t = sim.now();
    while t <= until {
        assert!(sim.park_agent_for_test(only, home, SimTime::at(0, 23, 0)));
        t = t + 5 * SimTime::TICKS_PER_MINUTE;
        sim.run_until(t, true);
    }
    let c = chores(&sim);
    assert!(matches!(
        status(&sim, hh),
        Some(ChoreStatus::Expired {
            reason: ExpireReason::NoOneAvailable,
            at,
        }) if at == until
    ));
    assert!(c.days[&hh].tried.contains(&HouseholdKind::Groceries));
    assert!(c.counters.done.is_empty());
    sim.run_until(SimTime::at(0, 17, 45), true);
    assert!(chores(&sim).active(hh).is_none());
}

/// #105 (E10, Entwurf 4.1/12, Neutralität): Hat ein anderes Mitglied noch
/// ein Fenster, geht die Neuverteilung wie bisher vor: zugewiesen an das
/// zweite Mitglied; die erste darf die zugewiesene Aufgabe nicht nehmen.
#[test]
fn missed_deadline_still_reassigns_first() {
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
    let Some(ChoreStatus::Assigned { agent, from, .. }) = status(&sim, hh) else {
        panic!("zugewiesen erwartet: {:?}", status(&sim, hh));
    };
    assert_eq!(agent, other);
    assert!(c.days[&hh].excluded.contains(&first));
    assert!(!c.may_take(&bal(), hh, HouseholdKind::Groceries, first, from));
    assert!(c.may_take(&bal(), hh, HouseholdKind::Groceries, other, from));
    assert!(!c.counters.opened.contains_key(&HouseholdKind::Groceries));
    assert_eq!(c.counters.reassigned[&HouseholdKind::Groceries], 1);
}

/// #105 (E10, Entwurf 4.1/13): Samstag, Haushalt aus einer Arbeitslosen und
/// einer Verkäuferin (Schicht im Kiosk bis Ladenschluss). Die Arbeitslose
/// verpasst die Frist; die Verkäuferin hat kein Fenster. Die Aufgabe wird
/// offen, und die Ausgeschlossene darf sie nehmen (vor E10: offen nur für
/// die arbeitende Verkäuferin, Verfall um 17:35, wie in `b_flat_6`).
#[test]
fn saturday_chore_stays_open_for_commuter_beside_working_shopkeeper() {
    let reg = household_registry(&["unemployed", "shopkeeper"], 30);
    let mut sim = household_world_from(&reg, 4, SimTime::at(5, 0, 0));
    let (hh, members) = household_members(&sim);
    run_to_distribution(&mut sim, 5);
    let roles = |a: AgentId| {
        sim.world()
            .get::<Role>(entity(&sim, a))
            .unwrap()
            .role_id
            .clone()
    };
    let free = *members.iter().find(|&&m| roles(m) == "unemployed").unwrap();
    let seller = *members.iter().find(|&&m| roles(m) == "shopkeeper").unwrap();
    assert_eq!(assignee(&sim, hh), free);
    let home = place(&sim, "apt_1_living");
    assert!(sim.park_agent_for_test(free, home, SimTime::at(5, 23, 0)));
    let deadline = SimTime::at(5, 9, 0);
    set_status(
        &mut sim,
        hh,
        ChoreStatus::Assigned {
            agent: free,
            from: SimTime::at(5, 4, 0),
            deadline,
        },
    );
    sim.run_until(deadline + 1, true);
    let c = chores(&sim);
    assert!(matches!(status(&sim, hh), Some(ChoreStatus::Open { .. })));
    assert!(c.days[&hh].excluded.contains(&free));
    assert!(!c.days[&hh].excluded.contains(&seller));
    assert!(c.may_take(&bal(), hh, HouseholdKind::Groceries, free, deadline + 1));
    assert!(c.may_take(&bal(), hh, HouseholdKind::Groceries, seller, deadline + 1));
    sim.run_until(SimTime::at(5, 17, 0), true);
    assert!(
        matches!(status(&sim, hh), Some(ChoreStatus::Done { agent, .. }) if agent == free),
        "{:?}",
        status(&sim, hh)
    );
}

/// #105 (E10, Entwurf 4.2/15, Risiko Abbruch-Schleife): Die Zuständige
/// eines Einpersonenhaushalts bricht den Einkauf ab (Reservierung verfallen),
/// die Aufgabe wird offen. Der Abbruch-Malus hält sie zwei Spielstunden vom
/// Einkauf ab; danach nimmt sie die offene Aufgabe und kauft ein.
#[test]
fn reopened_chore_after_abort_respects_abort_penalty() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, members) = household_members(&sim);
    let only = members[0];
    run_to_distribution(&mut sim, 0);
    let mut t = sim.now();
    while !matches!(status(&sim, hh), Some(ChoreStatus::InProgress { .. })) {
        assert!(
            t < SimTime::at(0, 12, 0),
            "kein Beginn: {:?}",
            status(&sim, hh)
        );
        t = t + 1;
        sim.run_until(t, true);
    }
    let e = entity(&sim, only);
    crate::execution::abort_for_test(
        sim.world_mut(),
        e,
        crate::execution::AbortReason::ReservationExpired,
    );
    let aborted = sim.now();
    assert!(matches!(status(&sim, hh), Some(ChoreStatus::Open { .. })));
    assert!(chores(&sim).days[&hh].excluded.contains(&only));
    assert!(
        sim.world()
            .get::<crate::tasks::TaskPenalties>(e)
            .is_some_and(|p| p.active(GROCERIES_TASK, aborted))
    );
    // In den zwei Stunden des Malus kein neuer Beginn.
    let penalty_end = aborted + abort_cooldown();
    let mut t = aborted;
    while t + 5 * SimTime::TICKS_PER_MINUTE < penalty_end {
        t = t + 5 * SimTime::TICKS_PER_MINUTE;
        sim.run_until(t, true);
        assert!(
            matches!(status(&sim, hh), Some(ChoreStatus::Open { .. })),
            "{}: {:?}",
            sim.now(),
            status(&sim, hh)
        );
    }
    sim.run_until(SimTime::at(0, 17, 30), true);
    assert!(
        matches!(status(&sim, hh), Some(ChoreStatus::Done { agent, at }) if agent == only && at >= penalty_end),
        "{:?}",
        status(&sim, hh)
    );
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

/// Posten der Haushalte in `mini`, getrennt in Vorrat und die getragene
/// Ausrüstung der Handwerker (Issue #54, Entwurf 6.5).
type HouseholdItems = Vec<(ItemId, HouseholdId, Item)>;
fn split_equipment(sim: &SimWorld) -> (HouseholdItems, HouseholdItems) {
    let staff = sim
        .world()
        .resource::<crate::craft::CraftCatalog>()
        .staff_of("mini")
        .to_vec();
    household_items(sim).into_iter().partition(|(_, _, item)| {
        !matches!(item.location, ItemLocation::Carried { agent, .. } if staff.contains(&agent))
    })
}

/// Genau Werkzeug und Ersatzteil je Handwerker, nach allen Vorräten.
fn assert_equipment(sim: &SimWorld, own: &HouseholdItems, equipment: &HouseholdItems) {
    let catalog = sim.world().resource::<crate::craft::CraftCatalog>();
    let staff = catalog.staff_of("mini");
    assert_eq!(staff.len(), 1);
    let mut goods: Vec<&str> = equipment.iter().map(|(_, _, i)| i.good.as_str()).collect();
    goods.sort_unstable();
    let mut expected: Vec<&str> = catalog.equipment.iter().map(String::as_str).collect();
    expected.sort_unstable();
    assert_eq!(goods, expected, "{equipment:?}");
    for (id, _, item) in equipment {
        assert_eq!((item.qty, item.status), (1, ItemStatus::Owned), "{item:?}");
        assert!(
            own.iter().all(|(o, ..)| o < id),
            "Ausrüstung nach dem Vorrat"
        );
    }
}

/// Je Haushalt in `mini` genau ein Posten eigener Zutaten
/// (`start_pantry_per_member` je Mitglied, in `b_flat_3` und `b_flat_6`
/// ohne Werktagsfenster 18 nach s1, #105) im Kühlschrank der eigenen
/// Wohnung; die Item-IDs folgen der `HouseholdId`.
#[test]
fn start_pantry_lands_in_fridge_in_household_order() {
    let (reg, sim) = mini_world();
    let per_member = reg.balance.household.start_pantry_per_member;
    assert!(per_member > 0);
    let world = sim.world();
    let households = world.resource::<Households>();
    // Hinter dem Vorrat: die Ausrüstung des Handwerkers (Issue #54, Entwurf
    // 6.5), je ein Stück, getragen, im Besitz seines Haushalts.
    let (own, equipment) = split_equipment(&sim);
    assert_equipment(&sim, &own, &equipment);
    assert_eq!(own.len(), households.0.len(), "{own:?}");
    let mut last = None;
    for ((id, hh, item), (&expected, household)) in own.iter().zip(&households.0) {
        assert_eq!(*hh, expected, "Reihenfolge nach HouseholdId");
        assert!(last < Some(*id));
        last = Some(*id);
        assert_eq!(item.good, "groceries");
        assert_eq!(item.status, ItemStatus::Owned);
        let expected = if ["b_flat_3", "b_flat_6"].contains(&household.unit.as_str()) {
            18
        } else {
            per_member * household.members.len() as u32
        };
        assert_eq!(item.qty, expected, "{}", household.unit);
        let ItemLocation::InObject { object } = item.location else {
            panic!("nicht im Objekt: {item:?}");
        };
        let entity = world.resource::<crate::objects::ObjectIndex>().0[&object];
        let so = world.get::<crate::objects::SmartObject>(entity).unwrap();
        assert_eq!(so.type_id, "fridge");
        assert!(
            world
                .resource::<PlaceIndex>()
                .places_in_unit(household.home.unwrap())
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
/// dann 160 €). An der Frist der Zuständigen verfällt die Tafel-Aufgabe
/// als `NotEligible` (`tried`), ohne Ausschluss (Notiz 0027, abweichend
/// von Entwurf 5.7), und am selben Tag entsteht eine offene
/// Einkaufsaufgabe, die ein Mitglied erledigt. Die Tafel gibt nichts aus.
/// Den Haushalt aus einer Person prüft
/// `food_bank_expired_single_member_falls_back_same_day`.
#[test]
fn food_bank_expired_falls_back_to_groceries() {
    let (mut sim, hh, members) = food_bank_world(&["unemployed", "unemployed"], 60, 6);
    let account = AccountId::Household(hh);
    run_to_distribution(&mut sim, 1);
    assert_eq!(
        chores(&sim).active(hh).unwrap().kind,
        HouseholdKind::FoodBank
    );
    assert!(members.contains(&assignee(&sim, hh)));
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
    assert!(
        c.days[&hh].excluded.is_empty(),
        "{:?}",
        c.days[&hh].excluded
    );
    assert_eq!(c.counters.done.get(&HouseholdKind::Groceries), Some(&1));
    assert!(matches!(
        c.days[&hh].current.as_ref().map(|c| (c.kind, c.origin, c.status)),
        Some((HouseholdKind::Groceries, TaskOrigin::Spontaneous, ChoreStatus::Done { agent, .. }))
            if members.contains(&agent)
    ));
    assert!(!c.counters.food_bank_portions.contains_key(&hh));
    assert_eq!(food_bank_created(&sim), 0);
    assert!(sold_groceries(&sim) > 0);
}

/// Entwurf 5.10, O13, Notiz 0027 (Rückfall am selben Tag, Haushalt aus
/// einer Person): Die Kasse steigt vor der Öffnung über die Schwelle (30 €
/// < 50 €, dann 70 €). An der Frist prüft `check_deadlines` zuerst die
/// Berechtigung und lässt die Tafel-Aufgabe ohne Ausschluss als
/// `NotEligible` verfallen. Dieselbe Person übernimmt am selben Tag die
/// offene Einkaufsaufgabe und kauft am Kiosk ein. Ereignissprung und
/// voller Lauf ergeben denselben Zustand.
#[test]
fn food_bank_expired_single_member_falls_back_same_day() {
    let run = |fast: bool| {
        let (mut sim, hh, members) = food_bank_world(&["unemployed"], 30, 6);
        let account = AccountId::Household(hh);
        sim.run_until(SimTime::at(1, 4, 0) + 20, fast);
        assert_eq!(
            chores(&sim).active(hh).unwrap().kind,
            HouseholdKind::FoodBank
        );
        assert_eq!(assignee(&sim, hh), members[0]);
        sim.run_until(SimTime::at(1, 9, 30), fast);
        credit(&mut sim, &account, Money::from_euros(40));
        sim.run_until(SimTime::at(1, 18, 0), fast);
        (sim, hh, members)
    };
    let (mut sim, hh, members) = run(true);
    let (mut full, _, _) = run(false);
    assert_eq!(sim.state_hash(), full.state_hash());
    assert_eq!(chores(&sim), chores(&full));
    let c = chores(&sim);
    assert_eq!(
        c.counters
            .expired
            .get(&(HouseholdKind::FoodBank, ExpireReason::NotEligible)),
        Some(&1),
        "{:?}",
        c.counters
    );
    let day = &c.days[&hh];
    assert!(day.tried.contains(&HouseholdKind::FoodBank));
    assert_eq!(c.counters.done.get(&HouseholdKind::Groceries), Some(&1));
    assert!(
        matches!(
            day.current.as_ref().map(|c| (c.kind, c.origin, c.status)),
            Some((HouseholdKind::Groceries, TaskOrigin::Spontaneous, ChoreStatus::Done { agent, .. }))
                if agent == members[0]
        ),
        "{day:?}"
    );
    assert!(
        day.excluded.is_empty(),
        "kein Ausschluss: {:?}",
        day.excluded
    );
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

// ---------------------------------------------------------------------------
// Notunterkunft bei kaputter Wohnung (Commit 9, Entwurf 7, Kriterien 5 und 6)
// ---------------------------------------------------------------------------

/// Bedürfnisse wie in `mini` (seit #54 mit `water` im Notbad, ohne Code),
/// unabhängig vom Content gehalten.
fn shelter_needs_for_test() -> ShelterNeeds {
    ShelterNeeds {
        needs: [
            ("sleep_place", true),
            ("toilet", false),
            ("shower", false),
            ("water", false),
        ]
        .map(|(t, p)| (t.to_owned(), p))
        .into(),
        required: ["sleep_place", "toilet", "water"].map(str::to_owned).into(),
    }
}

fn lacking(sim: &SimWorld, hh: HouseholdId) -> Vec<String> {
    home_lacking(sim.world(), hh).into_iter().collect()
}

/// Entwurf 7.1 (`missing_shower_is_not_lacking`, `missing_toilet_is_lacking`,
/// `two_members_one_broken_bed`): je Mitglied gezählt (Fehlen wie kaputt),
/// Pflicht-Tags fehlen wie kaputt, sonst nur „vorhanden und alle kaputt“. Die
/// Wohnung der Testwelt hat anfangs nur einen Kühlschrank.
#[test]
fn home_lacking_counts_members_required_and_present() {
    let reg = household_registry(&["unemployed", "unemployed"], 30);
    let mut sim = household_world(&reg, 11);
    let (hh, _) = household_members(&sim);
    // Ohne `HomelessOrLacking` im Content wird nichts gerechnet.
    sim.world_mut().insert_resource(ShelterNeeds::default());
    assert!(lacking(&sim, hh).is_empty());
    sim.world_mut().insert_resource(shelter_needs_for_test());
    // Kein Bett, keine Toilette, kein Wasser: fehlen. Keine Dusche: gültig.
    assert_eq!(lacking(&sim, hh), ["sleep_place", "toilet", "water"]);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    for (id, ty, at) in [
        (101, "toilet", bath),
        (102, "shower", bath),
        (103, "faucet", living),
        (104, "bed", living),
    ] {
        sim.spawn_object(ObjectId(id), ty, at).unwrap();
    }
    // Ein Bett für zwei Mitglieder reicht nicht.
    assert_eq!(lacking(&sim, hh), ["sleep_place"]);
    sim.spawn_object(ObjectId(105), "bed", living).unwrap();
    assert!(lacking(&sim, hh).is_empty());
    // Ein kaputtes von zwei Betten: Mangel für den ganzen Haushalt.
    assert!(sim.set_object_flag(ObjectId(105), BROKEN_FLAG, true));
    assert_eq!(lacking(&sim, hh), ["sleep_place"]);
    assert!(sim.set_object_flag(ObjectId(105), BROKEN_FLAG, false));
    // Dusche vorhanden und kaputt: Mangel. Toilette kaputt: Mangel.
    sim.set_object_flag(ObjectId(102), BROKEN_FLAG, true);
    assert_eq!(lacking(&sim, hh), ["shower"]);
    sim.set_object_flag(ObjectId(101), BROKEN_FLAG, true);
    assert_eq!(lacking(&sim, hh), ["shower", "toilet"]);
    // Wasserhahn kaputt: `water` fehlt, allein über den Content.
    sim.set_object_flag(ObjectId(103), BROKEN_FLAG, true);
    assert_eq!(lacking(&sim, hh), ["shower", "toilet", "water"]);
}

/// `ShelterNeeds` aus dem ausgelieferten Content: genau die Tags der Regeln
/// in `mini.ron`; Pflicht sind Bett, Toilette und Wasser (#54), die Dusche
/// nicht.
#[test]
fn shelter_needs_follow_mini_rules() {
    let (reg, _) = mini_world();
    let needs = ShelterNeeds::from_registry(&reg);
    assert_eq!(
        needs.needs,
        BTreeMap::from([
            ("shower".to_owned(), false),
            ("sleep_place".to_owned(), true),
            ("toilet".to_owned(), false),
            ("water".to_owned(), false),
        ])
    );
    assert_eq!(
        needs.required,
        BTreeSet::from([
            "sleep_place".to_owned(),
            "toilet".to_owned(),
            "water".to_owned()
        ])
    );
    assert_eq!(needs, shelter_needs_for_test());
}

/// Objekte eines Typs in der Wohnung `unit` von `mini` (nach Schlüssel).
fn unit_objects(reg: &Registry, sim: &SimWorld, unit: &str, ty: &str) -> Vec<ObjectId> {
    let places = sim.world().resource::<PlaceIndex>();
    let home = places.place_id(&format!("{unit}_bath")).unwrap();
    let rooms: BTreeSet<PlaceId> = places.places_in_unit(home).into_iter().collect();
    reg.district_layout("mini")
        .unwrap()
        .placed_objects()
        .iter()
        .filter(|o| o.object_type == ty && rooms.contains(&o.place))
        .map(|o| crate::population::object_id("mini", &o.key))
        .collect()
}

fn resident(unit: &str, index: usize) -> AgentId {
    crate::population::resident_id("mini", unit, index)
}

fn shelter(sim: &SimWorld) -> (PlaceId, PlaceId) {
    (place(sim, "shelter_dorm"), place(sim, "shelter_bath"))
}

fn with_purpose(access: &AccessContext, purpose: AccessPurpose, time: SimTime) -> AccessContext {
    AccessContext {
        purpose,
        time: Some(time),
        ..access.clone()
    }
}

/// Kriterium 6 (`broken_bed_admits_to_dorm`, `home_lacking_reaches_all_access_paths`):
/// In `a_flat_4` (eine Arbeitslose) ist das Bett kaputt. Ihr Zugangskontext
/// trägt `sleep_place` über `agent_access` und die Bewertung; der Schlafsaal
/// ist für Weg und Aktivität offen, das Notbad nur als Weg aus dem Schlafsaal.
/// Nachts sind die Betten im Schlafsaal Kandidaten, und sie schläft dort.
#[test]
fn broken_bed_admits_to_dorm() {
    let (reg, mut sim) = mini_world();
    let bed = unit_objects(&reg, &sim, "a_flat_4", "bed");
    assert_eq!(bed.len(), 1);
    sim.run_until(SimTime::at(0, 20, 0), true);
    assert!(sim.set_object_flag(bed[0], BROKEN_FLAG, true));
    let agent = resident("a_flat_4", 0);
    let e = entity(&sim, agent);
    let access = crate::ai::agent_access(sim.world(), e);
    assert_eq!(
        access.home_lacking,
        BTreeSet::from(["sleep_place".to_owned()])
    );
    let (dorm, bath) = shelter(&sim);
    let places = sim.world().resource::<PlaceIndex>();
    let now = sim.now();
    assert!(places.can_enter(dorm, &with_purpose(&access, AccessPurpose::Activity, now)));
    assert!(!places.can_enter(bath, &with_purpose(&access, AccessPurpose::Activity, now)));
    // Nachbarn mit heiler Wohnung kommen nicht hinein.
    let neighbour = crate::ai::agent_access(sim.world(), entity(&sim, resident("a_flat_3", 0)));
    assert!(neighbour.home_lacking.is_empty());
    assert!(!places.can_enter(dorm, &with_purpose(&neighbour, AccessPurpose::Move, now)));
    // Bewertung (`evaluate`): Betten im Schlafsaal sind Kandidaten.
    let dorm_beds: BTreeSet<ObjectId> = (1..=4)
        .map(|i| crate::population::object_id("mini", &format!("shelter_bed_{i}")))
        .collect();
    sim.run_until(SimTime::at(0, 23, 0), true);
    let home = sim.world().get::<KnownPlaces>(e).unwrap().home.unwrap();
    sim.park_agent_for_test(agent, home, sim.now() + 1);
    let candidates = crate::ai::candidates_for_test(sim.world(), agent);
    assert!(
        candidates
            .iter()
            .any(|c| c.interaction_id == "bed.sleep" && dorm_beds.contains(&c.object_id)),
        "{:?}",
        candidates
            .iter()
            .map(|c| (&c.task_id, c.object_id))
            .collect::<Vec<_>>()
    );
    // Und sie schläft dort (Schlafblock hart, Bett zu Hause kaputt).
    let mut slept = false;
    for hour in 0..10 {
        sim.run_until(SimTime::at(1, hour, 0), true);
        slept |= sim.drain_task_events().iter().any(|ev| {
            ev.agent == agent
                && matches!(ev.kind, TaskEventKind::Started { .. })
                && ev.object_id.is_some_and(|o| dorm_beds.contains(&o))
        });
    }
    assert!(slept, "kein Schlaf im Schlafsaal");
}

/// Kriterium 6 (`broken_shower_admits_through_dorm_to_bath`,
/// `shower_lacking_never_sleeps_in_dorm`): Mit kaputter Dusche führt der Weg
/// durch den Schlafsaal ins Notbad, die Dusche dort ist Kandidat; die Betten
/// im Schlafsaal sind es nie, auch nicht aus dem Notbad heraus, und über eine
/// Nacht schläft niemand aus `a_flat_4` dort.
#[test]
fn broken_shower_admits_through_dorm_to_bath() {
    let (reg, mut sim) = mini_world();
    let shower = unit_objects(&reg, &sim, "a_flat_4", "shower");
    assert_eq!(shower.len(), 1);
    sim.run_until(SimTime::at(0, 9, 0), true);
    assert!(sim.set_object_flag(shower[0], BROKEN_FLAG, true));
    let agent = resident("a_flat_4", 0);
    let e = entity(&sim, agent);
    let access = crate::ai::agent_access(sim.world(), e);
    assert_eq!(access.home_lacking, BTreeSet::from(["shower".to_owned()]));
    let (dorm, bath) = shelter(&sim);
    let now = sim.now();
    let places = sim.world().resource::<PlaceIndex>();
    let home = places.place_id("a_flat_4_living").unwrap();
    assert!(places.route_ticks(home, bath, &access).is_some());
    assert!(places.can_enter(dorm, &with_purpose(&access, AccessPurpose::Move, now)));
    assert!(!places.can_enter(dorm, &with_purpose(&access, AccessPurpose::Activity, now)));
    let in_bath = AccessContext {
        inside: Some(bath),
        ..access.clone()
    };
    assert!(!places.can_enter(dorm, &with_purpose(&in_bath, AccessPurpose::Activity, now)));
    assert!(places.can_enter(bath, &with_purpose(&access, AccessPurpose::Activity, now)));
    let shelter_shower = crate::population::object_id("mini", "shelter_shower");
    let dorm_beds: BTreeSet<ObjectId> = (1..=4)
        .map(|i| crate::population::object_id("mini", &format!("shelter_bed_{i}")))
        .collect();
    // Aus dem Notbad heraus (untätig dort geparkt): Dusche ja, Betten nein.
    sim.park_agent_for_test(agent, bath, sim.now() + 1);
    set_needs(&mut sim, e, &[("hygiene", 10.0)]);
    let candidates = crate::ai::candidates_for_test(sim.world(), agent);
    assert!(
        candidates.iter().any(|c| c.object_id == shelter_shower),
        "{:?}",
        candidates
            .iter()
            .map(|c| (&c.task_id, c.object_id))
            .collect::<Vec<_>>()
    );
    assert!(candidates.iter().all(|c| !dorm_beds.contains(&c.object_id)));
    // Über eine Nacht: nie ein Bett im Schlafsaal.
    for hour in 10..=24 + 10 {
        sim.run_until(SimTime::at(0, 0, 0) + SimTime::at(0, hour, 0).ticks(), true);
        for ev in sim.drain_task_events() {
            assert!(
                !(ev.agent == agent
                    && matches!(ev.kind, TaskEventKind::Started { .. })
                    && ev.object_id.is_some_and(|o| dorm_beds.contains(&o))),
                "Duschlose schläft im Schlafsaal: {ev:?}"
            );
        }
    }
}

/// Entwurf 8.2 (Issue #54, O5): Mit kaputtem Hahn fehlt in `a_flat_4` nur
/// `water` (Pflicht-Tag, `validation.ron`). Das Notbad mit `shelter_faucet`
/// ist für Weg und Aktivität offen, der Schlafsaal nur als Weg dorthin;
/// Nachbarn mit heilem Hahn kommen nicht hinein.
#[test]
fn broken_faucet_lacks_only_water() {
    let (reg, mut sim) = mini_world();
    let faucet = unit_objects(&reg, &sim, "a_flat_4", "kitchen_sink");
    assert_eq!(faucet.len(), 1);
    sim.run_until(SimTime::at(0, 9, 0), true);
    assert!(sim.set_object_flag(faucet[0], BROKEN_FLAG, true));
    let e = entity(&sim, resident("a_flat_4", 0));
    assert_eq!(
        home_lacking(
            sim.world(),
            sim.world().get::<HouseholdMember>(e).unwrap().0
        ),
        BTreeSet::from(["water".to_owned()])
    );
    let access = crate::ai::agent_access(sim.world(), e);
    assert_eq!(access.home_lacking, BTreeSet::from(["water".to_owned()]));
    let (dorm, bath) = shelter(&sim);
    let places = sim.world().resource::<PlaceIndex>();
    let now = sim.now();
    for purpose in [AccessPurpose::Move, AccessPurpose::Activity] {
        assert!(
            places.can_enter(bath, &with_purpose(&access, purpose, now)),
            "{purpose:?}"
        );
    }
    assert!(places.can_enter(dorm, &with_purpose(&access, AccessPurpose::Move, now)));
    assert!(!places.can_enter(dorm, &with_purpose(&access, AccessPurpose::Activity, now)));
    let neighbour = crate::ai::agent_access(sim.world(), entity(&sim, resident("a_flat_3", 0)));
    assert!(neighbour.home_lacking.is_empty());
    assert!(!places.can_enter(bath, &with_purpose(&neighbour, AccessPurpose::Move, now)));
}

/// Entwurf 7.2 Fall 2 (`repair_while_in_bath_still_leaves`,
/// `member_leaves_while_in_dorm_bath_still_leaves`): Fällt der Mangel weg,
/// während jemand untätig im Notbad steht, kommt er trotzdem hinaus.
#[test]
fn shelter_exit_after_repair_or_member_leaving() {
    /// Läuft bis zu vier Stunden; wahr, sobald `e` die Notunterkunft
    /// verlassen hat.
    fn leaves(sim: &mut SimWorld, e: Entity) -> bool {
        let (dorm, bath) = shelter(sim);
        let start = sim.now();
        (1..=16).any(|i| {
            sim.run_until(start + SimTime::at(0, 0, 15 * i).ticks(), true);
            let at = sim.world().get::<Location>(e).unwrap().place;
            at != bath && at != dorm
        })
    }
    // Reparatur: Dusche wieder heil.
    let (reg, mut sim) = mini_world();
    let shower = unit_objects(&reg, &sim, "a_flat_4", "shower")[0];
    sim.run_until(SimTime::at(0, 10, 0), true);
    sim.set_object_flag(shower, BROKEN_FLAG, true);
    let agent = resident("a_flat_4", 0);
    let e = entity(&sim, agent);
    let (dorm, bath) = shelter(&sim);
    let home = sim.world().get::<KnownPlaces>(e).unwrap().home.unwrap();
    sim.park_agent_for_test(agent, bath, sim.now() + 1);
    sim.set_object_flag(shower, BROKEN_FLAG, false);
    let access = crate::ai::agent_access(sim.world(), e);
    assert!(access.home_lacking.is_empty());
    let places = sim.world().resource::<PlaceIndex>();
    assert!(places.route_ticks(bath, home, &access).is_some());
    assert!(!places.can_enter(
        dorm,
        &with_purpose(&access, AccessPurpose::Activity, sim.now())
    ));
    assert!(
        leaves(&mut sim, e),
        "sitzt nach der Reparatur im Notbad fest"
    );

    // Wegzug: zwei Mitglieder, ein Bett kaputt; eines steht im Notbad, das
    // andere zieht weg. Danach reichen die Betten, der Weg hinaus bleibt.
    let (reg, mut sim) = mini_world();
    let unit = ["a_flat_1", "a_flat_3", "a_flat_6", "b_flat_3"]
        .into_iter()
        .find(|u| {
            unit_objects(&reg, &sim, u, "bed").len() == 2 && {
                let hh = crate::population::household_id("mini", u);
                sim.world().resource::<crate::population::Households>().0[&hh]
                    .members
                    .len()
                    == 2
            }
        })
        .expect("Wohnung mit zwei Mitgliedern und zwei Betten");
    let hh = crate::population::household_id("mini", unit);
    let beds = unit_objects(&reg, &sim, unit, "bed");
    sim.run_until(SimTime::at(0, 10, 0), true);
    sim.set_object_flag(beds[0], BROKEN_FLAG, true);
    assert_eq!(lacking(&sim, hh), ["sleep_place"]);
    let (stay, go) = (resident(unit, 0), resident(unit, 1));
    let e = entity(&sim, stay);
    let home = sim.world().get::<KnownPlaces>(e).unwrap().home.unwrap();
    sim.park_agent_for_test(stay, bath, sim.now() + 1);
    assert!(sim.despawn_agent(go));
    assert!(lacking(&sim, hh).is_empty());
    let access = crate::ai::agent_access(sim.world(), e);
    let places = sim.world().resource::<PlaceIndex>();
    assert!(places.route_ticks(bath, home, &access).is_some());
    assert!(leaves(&mut sim, e), "sitzt nach dem Wegzug im Notbad fest");
}

/// Kriterium 6, #46 (`homeless_agent_sleeps_and_showers_in_shelter`): Ohne
/// Wohnung (kein Haushalt) gelten Schlafsaal und Notbad für Weg und
/// Aktivität wie mit `HomelessOnly`. Die Notdusche ist Kandidat; über
/// eine Nacht duscht sie im Notbad und schläft in einem Bett des
/// Schlafsaals.
#[test]
fn homeless_agent_sleeps_and_showers_in_shelter() {
    let (_, mut sim) = mini_world();
    let (dorm, bath) = shelter(&sim);
    let hall = place(&sim, "community_hall");
    sim.run_until(SimTime::at(0, 19, 0), true);
    let id = AgentId(900_001);
    let e = sim.spawn_agent_with_role(id, "unemployed", None).unwrap();
    sim.place_agent(
        e,
        hall,
        KnownPlaces {
            home: None,
            recent: Vec::new(),
            permanent: vec![hall],
        },
    );
    let access = crate::ai::agent_access(sim.world(), e);
    assert!(access.is_homeless());
    assert!(access.home_lacking.is_empty());
    let places = sim.world().resource::<PlaceIndex>();
    for purpose in [AccessPurpose::Move, AccessPurpose::Activity] {
        assert!(places.can_enter(dorm, &with_purpose(&access, purpose, sim.now())));
        assert!(places.can_enter(bath, &with_purpose(&access, purpose, sim.now())));
    }
    assert!(places.route_ticks(hall, bath, &access).is_some());
    // Duschen: mit niedriger Hygiene ist die Notdusche Kandidat.
    set_needs(&mut sim, e, &[("hygiene", 10.0)]);
    let shelter_shower = crate::population::object_id("mini", "shelter_shower");
    let candidates = crate::ai::candidates_for_test(sim.world(), id);
    assert!(
        candidates.iter().any(|c| c.object_id == shelter_shower),
        "{:?}",
        candidates
            .iter()
            .map(|c| (&c.task_id, c.object_id))
            .collect::<Vec<_>>()
    );
    // Schlafen: in einem Bett des Schlafsaals.
    let dorm_beds: BTreeSet<ObjectId> = (1..=4)
        .map(|i| crate::population::object_id("mini", &format!("shelter_bed_{i}")))
        .collect();
    let (mut slept, mut showered) = (false, false);
    for hour in 20..=24 + 8 {
        sim.run_until(SimTime::at(0, 0, 0) + SimTime::at(0, hour, 0).ticks(), true);
        for ev in sim.drain_task_events() {
            if ev.agent != id || !matches!(ev.kind, TaskEventKind::Started { .. }) {
                continue;
            }
            slept |= ev.object_id.is_some_and(|o| dorm_beds.contains(&o));
            showered |= ev.object_id == Some(shelter_shower);
        }
    }
    assert!(slept, "kein Schlaf im Schlafsaal");
    // Und die Notdusche wird im selben Lauf wirklich benutzt, nicht nur
    // als Kandidat bewertet.
    assert!(showered, "keine Dusche im Notbad");
}

/// Ereignissprung == voller Lauf mit kaputtem Bett (Entwurf 11.2): Der
/// Zugang wird bei jedem Aufbau des Kontexts gelesen, es gibt keinen
/// eigenen Termin.
#[test]
fn event_jump_equals_full_run_with_broken_bed() {
    let run = |fast: bool| {
        let (reg, mut sim) = mini_world();
        let bed = unit_objects(&reg, &sim, "a_flat_4", "bed")[0];
        sim.run_until(SimTime::at(0, 18, 0), fast);
        sim.set_object_flag(bed, BROKEN_FLAG, true);
        let mut hashes = Vec::new();
        for t in [
            SimTime::at(0, 23, 0),
            SimTime::at(1, 3, 0),
            SimTime::at(1, 9, 0),
        ] {
            sim.run_until(t, fast);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    assert_eq!(run(true), run(false));
}

// ---------------------------------------------------------------------------
// Wiedervorlage untätiger Zuständiger (#105, E11)
// ---------------------------------------------------------------------------

/// Belegt beide Kiosk-Auslagen der Haushalt-Testwelt bis `until` (zwei
/// Inhaber ohne Agent; je Agent gibt es nur eine Reservierung).
fn reserve_displays(sim: &mut SimWorld, until: SimTime) {
    use crate::reservations::{Reservations, SlotKey};
    let mut reservations = sim.world_mut().resource_mut::<Reservations>();
    for (holder, display) in [(900, HH_DISPLAY_1), (901, HH_DISPLAY_2)] {
        reservations
            .reserve(AgentId(holder), SlotKey::new(display, "customer"), until)
            .unwrap();
    }
}

/// Lage für [`idle_wait`]: Was an der Aufgabe des Haushalts gilt, wenn die
/// Arbeitslose um 10:00 ohne wählbaren Kandidaten entscheidet.
#[derive(Clone, Copy, Debug)]
enum RecheckCase {
    /// Zugewiesen an sie, Fenster ab 10:00 (sie darf jetzt nehmen).
    Assigned,
    /// Offen für alle.
    Open,
    /// Zugewiesen an sie, Fenster erst ab 11:00 (vor `from − 30`).
    AssignedLater,
    /// Keine Aufgabe.
    None,
}

/// Wartezeit nach einer Entscheidung ohne wählbaren Kandidaten um 10:00
/// (Einpersonenhaushalt, Vorrat über dem Auslöser, beide Auslagen
/// reserviert, Bedürfnisse satt) mit Deckel `cap` Minuten, und der
/// Zufallsgenerator danach.
fn idle_wait(cap: u16, case: RecheckCase) -> (u64, crate::scheduler::AgentRng) {
    let mut reg = household_registry(&["unemployed"], 30);
    reg.balance.household.assigned_idle_recheck_minutes = cap;
    // Vorrat über dem Auslöser: Um 04:00 und spontan entsteht keine Aufgabe.
    reg.balance.household.start_pantry_per_member = 20;
    // Freizeit (Notiz 0067) deckelte die Untätigkeit ein zweites Mal.
    reg.balance.pastime = Default::default();
    let mut sim = household_world(&reg, 5);
    sim.set_decision_logging(true);
    let (hh, members) = household_members(&sim);
    let only = members[0];
    let e = entity(&sim, only);
    let now = SimTime::at(0, 10, 0);
    sim.run_until(now, true);
    assert!(chores(&sim).active(hh).is_none());
    let status = match case {
        RecheckCase::Assigned => Some(ChoreStatus::Assigned {
            agent: only,
            from: now,
            deadline: SimTime::at(0, 12, 0),
        }),
        RecheckCase::AssignedLater => Some(ChoreStatus::Assigned {
            agent: only,
            from: SimTime::at(0, 11, 0),
            deadline: SimTime::at(0, 13, 0),
        }),
        RecheckCase::Open => Some(ChoreStatus::Open {
            until: last_groceries_start(&sim, 0),
        }),
        RecheckCase::None => None,
    };
    if let Some(status) = status {
        chores_mut(&mut sim).days.get_mut(&hh).unwrap().current = Some(Chore {
            kind: HouseholdKind::Groceries,
            origin: TaskOrigin::Planned,
            status,
            since: now,
            target: 40,
            reassigned: 0,
        });
    }
    reserve_displays(&mut sim, SimTime::at(0, 14, 0));
    set_needs(&mut sim, e, &[]);
    crate::test_support::decide_now(&mut sim, e);
    let log = sim.decision_log(e).unwrap();
    let last = log.entries.back().expect("Entscheidung");
    assert_eq!(last.at, now, "{case:?}");
    assert!(
        matches!(last.outcome, DecisionOutcome::Idle),
        "{case:?}: {:?}, Kandidaten {:?}",
        last.outcome,
        last.candidates
            .iter()
            .map(|c| c.task_id.clone())
            .collect::<Vec<_>>()
    );
    let wake = sim.world().get::<SimLod>(e).unwrap().next_wake;
    let rng = sim
        .world()
        .get::<crate::scheduler::AgentRng>(e)
        .unwrap()
        .clone();
    (wake.ticks() - now.ticks(), rng)
}

fn chores_mut(sim: &mut SimWorld) -> Mut<'_, HouseholdChores> {
    sim.world_mut().resource_mut::<HouseholdChores>()
}

/// #105 (E11, Entwurf 4.2/12): Eine untätige Zuständige, die ihre Aufgabe
/// jetzt nehmen dürfte, entscheidet nach höchstens
/// `assigned_idle_recheck_minutes` neu. Der Zufallszug bleibt (gleicher
/// Zustand des `AgentRng` wie ohne Deckel). Ungedeckelt bleiben: offene
/// Aufgabe (E11 a, nicht b), zugewiesen vor `from − 30`, keine Aufgabe.
/// Rot-Probe ohne Deckel (60 Minuten, die längste Untätigkeit): 10–60 min.
#[test]
fn idle_assigned_member_rechecks_within_cap() {
    let minute = SimTime::TICKS_PER_MINUTE;
    let (capped, rng_capped) = idle_wait(5, RecheckCase::Assigned);
    let (uncapped, rng_uncapped) = idle_wait(60, RecheckCase::Assigned);
    assert_eq!(capped, 5 * minute);
    assert!(
        (crate::scheduler::IDLE_MINUTES.0 * minute..=crate::scheduler::IDLE_MINUTES.1 * minute)
            .contains(&uncapped),
        "{uncapped}"
    );
    assert_eq!(rng_capped.0, rng_uncapped.0, "Zufallszug unverändert");
    for case in [
        RecheckCase::Open,
        RecheckCase::AssignedLater,
        RecheckCase::None,
    ] {
        let (wait, rng) = idle_wait(5, case);
        assert_eq!(wait, uncapped, "{case:?}");
        assert_eq!(rng.0, rng_capped.0, "{case:?}");
    }
    // Der ausgelieferte Wert liegt unter der kürzesten Untätigkeit.
    let shipped =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    assert!(
        u64::from(shipped.balance.household.assigned_idle_recheck_minutes)
            < crate::scheduler::IDLE_MINUTES.0
    );
}

/// #105 (E10, E11, Entwurf 4.1/14): Samstag im Einpersonenhaushalt, beide
/// Auslagen bis kurz vor der Frist reserviert. Die Zuständige sieht
/// untätig alle 5 Minuten nach, verpasst die Frist, die Aufgabe wird offen,
/// und sie kauft nach dem Freiwerden ein. Ereignissprung gleich vollem Lauf.
#[test]
fn event_jump_equals_full_run_over_missed_deadline() {
    let reg = household_registry(&["unemployed"], 30);
    let run = |fast: bool| {
        let mut sim = household_world_from(&reg, 11, SimTime::at(5, 3, 0));
        let (hh, _) = household_members(&sim);
        sim.run_until(SimTime::at(5, 4, 0) + 20, fast);
        let Some(ChoreStatus::Assigned { deadline, .. }) = status(&sim, hh) else {
            panic!("zugewiesen erwartet: {:?}", status(&sim, hh));
        };
        // Frei erst nach der Frist.
        reserve_displays(&mut sim, deadline + 10 * SimTime::TICKS_PER_MINUTE);
        let mut out = Vec::new();
        let mut t = SimTime::at(5, 4, 30);
        while t < SimTime::at(5, 18, 0) {
            t = t + 15 * SimTime::TICKS_PER_MINUTE;
            sim.run_until(t, fast);
            out.push((sim.state_hash(), chores(&sim).clone()));
        }
        (hh, deadline, out)
    };
    let (hh, deadline, fast) = run(true);
    let (_, _, full) = run(false);
    assert_eq!(fast, full);
    // Der Lauf deckt Frist, Wiedereröffnung und Kauf ab.
    let (_, last) = fast.last().unwrap();
    let day = &last.days[&hh];
    assert_eq!(day.excluded.len(), 1, "Frist verpasst: {day:?}");
    assert_eq!(last.counters.opened[&HouseholdKind::Groceries], 1);
    assert!(
        matches!(day.current.as_ref().map(|c| c.status), Some(ChoreStatus::Done { at, .. }) if at > deadline),
        "{day:?}"
    );
}

/// #105 (E10, E11, Entwurf 4.3 C): Mini-Viertel mit dem ausgelieferten
/// Content von Montag bis Samstag 18:00, der Andrang am Kiosk entsteht von
/// selbst. Hat `b_flat_6` (Verkäuferin und Pendler) am Samstag eine
/// Einkaufsaufgabe, wird sie auf jedem Seed erledigt, auch wenn die Frist des
/// Pendlers verpasst wird. Seeds 1–3 und, weil dort in der Basis kein
/// Samstag ausfiel, die Seeds 7 und 12 aus den Diagnose-Läufen (#105,
/// `d105/diagnose.md`): Dort verpasste der Pendler die Frist, und die
/// Aufgabe verfiel vor E10/E11 um 17:30 bzw. 17:35. Rot-Probe ohne E10 und
/// E11 (Deckel 60): Seed 7 rot (verfallen um 17:35). Mit E11 kauft der
/// Pendler dort schon vor der Frist ein.
#[test]
fn saturday_shop_survives_blocked_kiosk() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let reg = &reg;
    std::thread::scope(|s| {
        let runs: Vec<_> = [1, 2, 3, 7, 12]
            .into_iter()
            .map(|seed: u64| {
                s.spawn(move || {
                    let mut sim = SimWorld::new(seed, reg);
                    sim.populate_district(reg, "mini").unwrap();
                    let hh = *sim
                        .world()
                        .resource::<Households>()
                        .0
                        .iter()
                        .find(|(_, h)| h.unit == "b_flat_6")
                        .unwrap()
                        .0;
                    sim.run_until(SimTime::at(5, 18, 0), true);
                    let day = chores(&sim).days[&hh].clone();
                    (seed, day)
                })
            })
            .collect();
        for run in runs {
            let (seed, day) = run.join().unwrap();
            assert_eq!(day.day, 5);
            if day.current.is_some() {
                assert!(day.done >= 1, "Seed {seed}: {day:?}");
            }
            // Die Diagnose-Seeds haben samstags sicher eine Aufgabe.
            assert!(
                ![7, 12].contains(&seed) || day.current.is_some(),
                "Seed {seed}: {day:?}"
            );
        }
    });
}

// ---------------------------------------------------------------------------
// Einkauf ohne Werktagsfenster (#105, 1A, Entwurf 2.2, 2.5, 2.6)
// ---------------------------------------------------------------------------

/// Zwei Wochentags-Arbeiter ([`crate::test_support::WEEKDAY_WORKER`], Kiosk
/// Mo–Fr 08:00–18:00): ein Einkaufsfenster nur samstags.
fn weekday_registry() -> Registry {
    let w = crate::test_support::WEEKDAY_WORKER;
    household_registry(&[w, w], 30)
}

/// Verbraucht den ganzen Vorrat des Haushalts (Startvorrat nach s1).
fn empty_pantry(sim: &mut SimWorld, hh: HouseholdId) {
    let changes: Vec<ItemChange> = household_items(sim)
        .into_iter()
        .filter(|&(_, owner, _)| owner == hh)
        .map(|(item, _, i)| ItemChange::Consume { item, qty: i.qty })
        .collect();
    sim.world_mut()
        .resource_mut::<Items>()
        .apply(&changes)
        .unwrap();
    assert_eq!(pantry_stock(sim.world(), hh), 0);
}

fn day_cover(sim: &SimWorld, hh: HouseholdId) -> DayCover {
    chores(sim).days[&hh].cover.expect("Deckung des Tages")
}

/// #105 (Entwurf 4.1/1): Ohne Fenster heute und mit einem Fenstertag voraus
/// entsteht keine Aufgabe, weder um 04:00 noch spontan im 5-Minuten-Takt,
/// auch bei leerem Vorrat. Die Deckung reicht bis zum Samstag (Montag 5,
/// Dienstag 4), mit vollem Satz bis zur nächsten Öffnung. Rot-Probe ohne die
/// Sperre in `open_on_demand`: Um 04:05 entsteht eine spontane Aufgabe.
#[test]
fn weekday_without_window_creates_no_chore() {
    let reg = weekday_registry();
    let mut sim = household_world(&reg, 3);
    let (hh, _) = household_members(&sim);
    empty_pantry(&mut sim, hh);
    run_to_distribution(&mut sim, 0);
    let day = &chores(&sim).days[&hh];
    assert!(day.unreliable);
    assert!(day.current.is_none(), "{day:?}");
    assert_eq!(
        day.cover,
        Some(DayCover {
            kind: HouseholdKind::Groceries,
            days: 5,
            full_rate_days: 1,
            wait: true,
        })
    );
    sim.run_until(SimTime::at(1, 4, 0) + 20, true);
    assert_eq!(chores(&sim).days[&hh].day, 1);
    assert_eq!(day_cover(&sim, hh).days, 4);
    sim.run_until(SimTime::at(1, 20, 0), true);
    let c = chores(&sim);
    assert!(c.days[&hh].current.is_none(), "{:?}", c.days[&hh]);
    assert!(c.counters.assigned.is_empty() && c.counters.opened.is_empty());
    assert!(c.counters.expired.is_empty());
    assert_eq!(pantry_stock(sim.world(), hh), 0);
}

/// #105 (Review, 1A im Rückfall Tafel → Kiosk): Zwei Wochentags-Arbeiter,
/// Dienstag, Kasse 60 € (Tafel-berechtigt), leerer Vorrat. Um 04:00 deckt
/// die Tafel mit `wait` (kein Mitglied hat heute ein Tafel-Fenster), also
/// keine Aufgabe. Ab der letzten Tafel-Startzeit minus 30 min wählt der
/// spontane Bedarf den Kiosk; auch dort hat heute niemand ein Fenster, und
/// der Samstag ist ein Fenstertag: keine Aufgabe, nichts verfällt.
/// Rot-Probe ohne die Prüfung in `open_on_demand`: um 13:30 eine offene
/// Einkaufsaufgabe mit Ziel 16, um 17:35 verfallen (`NoOneAvailable`).
#[test]
fn food_bank_wait_blocks_kiosk_without_window() {
    let w = crate::test_support::WEEKDAY_WORKER;
    let (mut sim, hh, members) = food_bank_world(&[w, w], 60, 5);
    empty_pantry(&mut sim, hh);
    run_to_distribution(&mut sim, 1);
    let day = &chores(&sim).days[&hh];
    assert!(day.current.is_none(), "{day:?}");
    assert_eq!(
        day.cover.map(|c| (c.kind, c.wait)),
        Some((HouseholdKind::FoodBank, true))
    );
    let spec = sim.world().resource::<ChoreRules>().kinds[&HouseholdKind::Groceries].clone();
    let home = place(&sim, "apt_1_living");
    assert!(days_to_window_day(sim.world(), &spec, home, &members, 1).is_some());
    sim.run_until(SimTime::at(1, 20, 0), true);
    let c = chores(&sim);
    assert!(c.days[&hh].current.is_none(), "{:?}", c.days[&hh]);
    assert!(
        c.counters.opened.is_empty() && c.counters.assigned.is_empty(),
        "{:?}",
        c.counters
    );
    assert!(c.counters.expired.is_empty(), "{:?}", c.counters);
    assert_eq!(pantry_stock(sim.world(), hh), 0);
}

/// #105 (Entwurf 4.1/2, E12): Derselbe Haushalt samstags: Deckung 7 bis zum
/// nächsten Samstag, davon 2 Tage (bis Montag) mit vollem Satz. Auslöser
/// 3 · 2 · 2 + 1 · 2 · 5 = 22, Ziel 26, zuständig ein Mitglied. Den Kauf
/// prüft der Szenario-Test im Mini-Viertel.
#[test]
fn window_day_covers_until_next_window_day() {
    let reg = weekday_registry();
    let mut sim = household_world_from(&reg, 3, SimTime::at(5, 0, 0));
    let (hh, members) = household_members(&sim);
    // Samstag ist ein Fenstertag: kein Startvorrat nach s1.
    assert_eq!(pantry_stock(sim.world(), hh), 0);
    run_to_distribution(&mut sim, 5);
    let day = &chores(&sim).days[&hh];
    assert!(!day.unreliable);
    assert_eq!(
        day.cover,
        Some(DayCover {
            kind: HouseholdKind::Groceries,
            days: 7,
            full_rate_days: 2,
            wait: false,
        })
    );
    let chore = day.active().expect("Aufgabe");
    assert_eq!(chore.origin, TaskOrigin::Planned);
    assert_eq!(chore.target, 26);
    let bal = chores_balance(&sim);
    assert_eq!(trigger(&bal, 2, 7, 2), 22);
    assert!(matches!(
        chore.status,
        ChoreStatus::Assigned { agent, .. } if members.contains(&agent)
    ));
}

fn chores_balance(sim: &SimWorld) -> HouseholdBalance {
    sim.world().resource::<ChoreRules>().balance
}

/// #105 (Entwurf 4.1/4): Zwei Verkäufer (Mo–Sa, Kioskzeiten) haben in den
/// nächsten 7 Tagen keinen Fenstertag. Rückfall wie vor #105: offen,
/// unzuverlässig, Deckung bis zur nächsten Öffnung plus `open_extra_days`
/// mit vollem Satz, Ziel 16 (mit vermindertem Satz wäre es 12).
#[test]
fn no_window_day_in_a_week_falls_back_to_open_chore() {
    let reg = household_registry(&["shopkeeper", "shopkeeper"], 30);
    let mut sim = household_world(&reg, 7);
    let (hh, members) = household_members(&sim);
    assert_eq!(
        days_to_window_day(
            sim.world(),
            &sim.world().resource::<ChoreRules>().kinds[&HouseholdKind::Groceries],
            place(&sim, "apt_1_living"),
            &members,
            0,
        ),
        None
    );
    run_to_distribution(&mut sim, 0);
    let day = &chores(&sim).days[&hh];
    assert!(day.unreliable);
    assert_eq!(
        day.cover,
        Some(DayCover {
            kind: HouseholdKind::Groceries,
            days: 2,
            full_rate_days: 2,
            wait: false,
        })
    );
    let chore = day.active().expect("offene Aufgabe");
    assert!(matches!(chore.status, ChoreStatus::Open { .. }));
    assert_eq!(chore.target, 16);
}

/// #105 (Entwurf 4.1/8): Die Deckung des Tages geht in `state_hash` ein,
/// jedes Feld einzeln (wie `state_hash_covers_chore_fields_and_pantry`).
#[test]
fn state_hash_covers_window_fields() {
    let reg = household_registry(&["unemployed"], 30);
    let mut sim = household_world(&reg, 2);
    run_to_distribution(&mut sim, 0);
    let (hh, _) = household_members(&sim);
    let base_chores = chores(&sim).clone();
    let base = sim.state_hash();
    assert!(base_chores.days[&hh].cover.is_some());
    type Change = Box<dyn Fn(&mut DayCover)>;
    let changes: Vec<(&str, Change)> = vec![
        ("Art", Box::new(|c| c.kind = HouseholdKind::FoodBank)),
        ("Tage", Box::new(|c| c.days += 1)),
        ("Vollsatz-Tage", Box::new(|c| c.full_rate_days += 1)),
        ("Sperre", Box::new(|c| c.wait = !c.wait)),
    ];
    let mut variants: Vec<(&str, HouseholdChores)> = changes
        .iter()
        .map(|(what, change)| {
            let mut changed = base_chores.clone();
            change(changed.days.get_mut(&hh).unwrap().cover.as_mut().unwrap());
            (*what, changed)
        })
        .collect();
    let mut none = base_chores.clone();
    none.days.get_mut(&hh).unwrap().cover = None;
    variants.push(("keine Deckung", none));
    for (what, changed) in variants {
        assert_ne!(changed, base_chores, "{what}: Änderung ohne Wirkung");
        sim.world_mut().insert_resource(changed);
        assert_ne!(sim.state_hash(), base, "{what}");
        sim.world_mut().insert_resource(base_chores.clone());
        assert_eq!(sim.state_hash(), base, "{what}: zurückgesetzt");
    }
}

/// #105 (Entwurf 4.1/9): Donnerstag bis Samstag 18:00 im Haushalt ohne
/// Werktagsfenster (Startvorrat nach s1 ab Donnerstag): zwei Tage ohne
/// Aufgabe, samstags Aufgabe und Kauf. Ereignissprung gleich vollem Lauf.
#[test]
fn event_jump_equals_full_run_over_a_week_without_window() {
    let reg = weekday_registry();
    let run = |fast: bool| {
        let mut sim = household_world_from(&reg, 5, SimTime::at(3, 0, 0));
        let (hh, _) = household_members(&sim);
        let mut out = Vec::new();
        let mut t = SimTime::at(3, 0, 0);
        while t < SimTime::at(5, 18, 0) {
            t = t + 2 * 60 * SimTime::TICKS_PER_MINUTE;
            sim.run_until(t, fast);
            out.push((sim.state_hash(), chores(&sim).clone()));
        }
        (hh, out)
    };
    let (hh, fast) = run(true);
    let (_, full) = run(false);
    assert_eq!(fast, full);
    // Der Lauf deckt Sperre und Samstagskauf ab.
    let thursday = fast
        .iter()
        .filter_map(|(_, c)| c.days.get(&hh))
        .find(|d| d.day == 3)
        .expect("Donnerstag");
    assert!(thursday.cover.is_some_and(|c| c.wait && c.days == 2));
    let (_, last) = fast.last().unwrap();
    assert_eq!(last.days[&hh].day, 5);
    assert_eq!(last.counters.assigned[&HouseholdKind::Groceries], 1);
    assert!(last.counters.opened.is_empty());
    assert!(
        last.counters.done[&HouseholdKind::Groceries] >= 1,
        "{last:?}"
    );
}

/// #105 (Entwurf 4.1/10, E3d s1, E12): Ein Haushalt ohne Fenster am Starttag
/// bekommt ohne Vorgabe mindestens das Ziel bis zum ersten Fenstertag: ab
/// Montag Deckung 5, davon 1 Tag mit vollem Satz, also Auslöser 3 · 2 · 1 +
/// 1 · 2 · 4 = 14 und Ziel 18; ab Mittwoch 14. Mit Fenster am Starttag
/// (Samstag) und im Haushalt mit täglichem Fenster bleibt es bei
/// `start_pantry_per_member` je Mitglied (6).
#[test]
fn start_pantry_covers_until_first_window_day() {
    let start = |roles: &[&str], day: u64| {
        let mut reg = household_registry(roles, 30);
        reg.balance.household.start_pantry_per_member = 6;
        let sim = household_world_from(&reg, 1, SimTime::at(day, 0, 0));
        let (hh, _) = household_members(&sim);
        pantry_stock(sim.world(), hh)
    };
    let w = crate::test_support::WEEKDAY_WORKER;
    assert_eq!(start(&[w, w], 0), 18);
    assert_eq!(start(&[w, w], 2), 14);
    assert_eq!(start(&[w, w], 5), 12);
    assert_eq!(start(&["unemployed", "unemployed"], 0), 12);
    assert_eq!(start(&["unemployed", w], 0), 12);
    // Ohne Fenstertag in 7 Tagen (zwei Verkäufer) bleibt es beim Standard.
    assert_eq!(start(&["shopkeeper", "shopkeeper"], 0), 12);
}

/// #105 (Entwurf 4.3 A): Mini-Viertel mit dem ausgelieferten Content, Start
/// Montag 00:00 mit Startvorrat nach s1, Lauf bis Sonntag 20:00, Seeds 1–3,
/// alle 5 Minuten gemessen, für `b_flat_6` (Verkäuferin und Pendler) und
/// `b_flat_3` (zwei Pendler):
/// - A-1: Vorrat > 0 am Ende jedes Tages bis zum ersten Samstag;
/// - A-2: samstags auf jedem Seed mindestens ein erledigter Gang; der
///   Vorrat direkt nach dem letzten Gang (erste Messung danach) ist auf
///   mindestens 2 von 3 Seeds ≥ Ziel − 6;
/// - A-3: werktags keine Aufgabe (1A), höchstens 1 verfallene Mo–Sa;
/// - A-4: kein Mitglied mit Hunger unter 5 über 240 min oder Energie unter
///   10 über 120 min;
/// - A-5: Vorrat am Sonntagabend ≥ 10.
///
/// Rot-Probe ohne 1A (ohne Fenster heute wieder die Deckung wie vor #105,
/// offen): A-3 rot, Seed 1 mit offener Werktagsaufgabe in `b_flat_6`. Die
/// Sperre in `open_on_demand` allein lässt A-3 hier grün: Mit s1 bleibt der
/// Vorrat werktags über dem mit der Deckung sinkenden Auslöser (Montag 14,
/// Freitag 6); sie prüft `weekday_without_window_creates_no_chore`.
#[test]
fn working_household_week_with_saturday_shop() {
    let reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let reg = &reg;
    let minute = SimTime::TICKS_PER_MINUTE;
    std::thread::scope(|s| {
        let runs: Vec<_> = [1, 2, 3]
            .into_iter()
            .map(|seed: u64| {
                s.spawn(move || {
                    let mut sim = SimWorld::new(seed, reg);
                    sim.populate_district(reg, "mini").unwrap();
                    let units: Vec<(String, HouseholdId, Vec<AgentId>)> = sim
                        .world()
                        .resource::<Households>()
                        .0
                        .values()
                        .filter(|h| h.unit == "b_flat_3" || h.unit == "b_flat_6")
                        .map(|h| (h.unit.clone(), h.id, h.members.clone()))
                        .collect();
                    assert_eq!(units.len(), 2);
                    let mut streaks: BTreeMap<(AgentId, &str), u64> = BTreeMap::new();
                    let mut ends = BTreeMap::new();
                    let mut after_shop = BTreeMap::new();
                    let mut last_status = BTreeMap::new();
                    let mut weekday_chores = Vec::new();
                    let mut expired = BTreeMap::new();
                    while sim.now() < SimTime::at(6, 20, 0) {
                        sim.run_until(sim.now() + 5 * minute, true);
                        let now = sim.now();
                        for (unit, hh, members) in &units {
                            let stock = pantry_stock(sim.world(), *hh);
                            if now.tick_of_day() == 0 {
                                ends.insert((unit.clone(), now.day() - 1), stock);
                            }
                            let day = chores(&sim).days.get(hh).cloned();
                            if let Some(day) = day.filter(|d| d.day == now.day()) {
                                let status = day.current.as_ref().map(|c| (c.status, c.target));
                                if now.day() < 5 && day.current.is_some() {
                                    weekday_chores.push((unit.clone(), now, status));
                                }
                                if let Some((ChoreStatus::Expired { .. }, _)) = status
                                    && last_status.get(unit) != Some(&status)
                                {
                                    *expired.entry(unit.clone()).or_insert(0) += 1;
                                }
                                if let Some((ChoreStatus::Done { .. }, target)) = status
                                    && now.day() == 5
                                    && last_status.get(unit) != Some(&status)
                                {
                                    after_shop.insert(unit.clone(), (stock, target, day.done));
                                }
                                last_status.insert(unit.clone(), status);
                            }
                            for &m in members {
                                let needs = sim.needs_now(entity(&sim, m)).unwrap();
                                for (need, below, max) in
                                    [("hunger", 5.0, 240), ("energy", 10.0, 120)]
                                {
                                    let streak = streaks.entry((m, need)).or_insert(0);
                                    *streak = if needs.values[need] < below {
                                        *streak + 5
                                    } else {
                                        0
                                    };
                                    assert!(
                                        *streak <= max,
                                        "A-4 Seed {seed}, {unit}: {m} seit {streak} min mit \
                                         {need} unter {below} (bis {now})"
                                    );
                                }
                            }
                        }
                    }
                    let sunday: BTreeMap<String, u32> = units
                        .iter()
                        .map(|(unit, hh, _)| (unit.clone(), pantry_stock(sim.world(), *hh)))
                        .collect();
                    (seed, ends, after_shop, weekday_chores, expired, sunday)
                })
            })
            .collect();
        let mut full_after_shop = BTreeMap::new();
        for run in runs {
            let (seed, ends, after_shop, weekday_chores, expired, sunday) = run.join().unwrap();
            for unit in ["b_flat_3", "b_flat_6"] {
                for d in 0..5 {
                    let n = ends[&(unit.to_owned(), d)];
                    assert!(
                        n > 0,
                        "A-1 Seed {seed}, {unit}: Vorrat 0 am Ende von Tag {d}"
                    );
                }
                let (stock, target, done) = after_shop
                    .get(unit)
                    .copied()
                    .unwrap_or_else(|| panic!("A-2 Seed {seed}, {unit}: kein Gang am Samstag"));
                assert!(done >= 1, "A-2 Seed {seed}, {unit}");
                if stock + 6 >= target {
                    *full_after_shop.entry(unit).or_insert(0) += 1;
                }
                assert!(
                    expired.get(unit).copied().unwrap_or(0) <= 1,
                    "A-3 Seed {seed}, {unit}: {expired:?}"
                );
                assert!(
                    sunday[unit] >= 10,
                    "A-5 Seed {seed}, {unit}: Vorrat am Sonntagabend {}",
                    sunday[unit]
                );
            }
            assert!(
                weekday_chores.is_empty(),
                "A-3 Seed {seed}: werktags {weekday_chores:?}"
            );
        }
        for unit in ["b_flat_3", "b_flat_6"] {
            assert!(
                full_after_shop.get(unit).copied().unwrap_or(0) >= 2,
                "A-2 {unit}: Vorrat nach dem letzten Gang ≥ Ziel − 6 auf {:?} von 3 Seeds",
                full_after_shop.get(unit)
            );
        }
    });
}
