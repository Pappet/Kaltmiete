use super::*;
use crate::day_plan::DayPlans;
use crate::test_support::{DISTRICT, add_counter_meals, place, spawn_role_agent};
use crate::world::SimWorld;
use city_content::AccessPurpose;
use city_core::{ObjectId, Weekday};
use std::path::Path;

const MIN: u64 = SimTime::TICKS_PER_MINUTE;

fn t(day: u64, hour: u64, minute: u64) -> SimTime {
    SimTime::at(day, hour, minute)
}

fn hours(open: u16, close: u16) -> OpeningHours {
    OpeningHours {
        days: vec![
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
        ],
        open_minute: open,
        close_minute: close,
    }
}

fn duty(spans: &[(u32, SimTime, SimTime)]) -> BTreeMap<AgentId, Vec<(SimTime, SimTime)>> {
    let mut out: BTreeMap<AgentId, Vec<(SimTime, SimTime)>> = BTreeMap::new();
    for &(agent, from, to) in spans {
        out.entry(AgentId(agent)).or_default().push((from, to));
    }
    out
}

#[test]
fn customer_windows_cut_opening_hours_with_duty_union() {
    assert_eq!(t(0, 0, 0).weekday(), Weekday::Monday);
    let duty = duty(&[
        (1, t(0, 7, 10), t(0, 10, 0)),
        (2, t(0, 9, 30), t(0, 12, 0)),
        (3, t(0, 12, 30), t(0, 14, 0)),
    ]);
    let windows = customer_windows(&hours(420, 780), &duty, 0, 15 * MIN, 15 * MIN);
    assert_eq!(
        windows,
        vec![
            // Dienstbeginn 07:10 liegt in der Toleranz: Fenster ab Öffnung.
            CustomerWindow {
                opens: t(0, 7, 0),
                last_entry: t(0, 11, 45),
                closes: t(0, 12, 0),
            },
            // Kurzes Stück: letzter Einlass nicht vor der Öffnung des Fensters.
            CustomerWindow {
                opens: t(0, 12, 30),
                last_entry: t(0, 12, 45),
                closes: t(0, 13, 0),
            },
        ]
    );
    // Sonntag ist laut Öffnungszeiten zu.
    let sunday = customer_windows(&hours(420, 780), &duty, 6, 15 * MIN, 15 * MIN);
    assert!(sunday.is_empty());
}

#[test]
fn customer_windows_tolerance_only_at_opening() {
    // Dienst ab 07:20: außerhalb der Toleranz, das Fenster beginnt später.
    let late = duty(&[(1, t(0, 7, 20), t(0, 13, 0))]);
    let windows = customer_windows(&hours(420, 780), &late, 0, 15 * MIN, 15 * MIN);
    assert_eq!(windows[0].opens, t(0, 7, 20));
    // Ohne Dienst kein Fenster.
    let none = customer_windows(&hours(420, 780), &BTreeMap::new(), 0, 15 * MIN, 15 * MIN);
    assert!(none.is_empty());
    // Dienst vor der Öffnung bis nach Ladenschluss: genau die Öffnungszeit.
    let full = duty(&[(1, t(0, 5, 0), t(0, 14, 0))]);
    let windows = customer_windows(&hours(420, 780), &full, 0, 15 * MIN, 15 * MIN);
    assert_eq!(
        windows,
        vec![CustomerWindow {
            opens: t(0, 7, 0),
            last_entry: t(0, 12, 45),
            closes: t(0, 13, 0),
        }]
    );
}

#[test]
fn merge_rebuild_keeps_finished_and_clamps_running_window() {
    let now = t(0, 10, 0);
    let done = WindowState {
        window: CustomerWindow {
            opens: t(0, 7, 0),
            last_entry: t(0, 8, 45),
            closes: t(0, 9, 0),
        },
        phase: WindowPhase::Done,
    };
    let running = WindowState {
        window: CustomerWindow {
            opens: t(0, 9, 30),
            last_entry: t(0, 12, 45),
            closes: t(0, 13, 0),
        },
        phase: WindowPhase::Open,
    };
    // Das Personal ist fort: keine frischen Fenster.
    let merged = merge_rebuild(&[done, running], Vec::new(), now);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0], done);
    assert_eq!(merged[1].phase, WindowPhase::Open);
    assert_eq!(merged[1].window.opens, t(0, 9, 30));
    assert_eq!(merged[1].window.closes, now + 1);
    assert_eq!(merged[1].window.last_entry, now + 1);
    // Frische Fenster vor dem erledigten beginnen erst an dessen Ende;
    // bereits geendete entfallen.
    let fresh = vec![
        CustomerWindow {
            opens: t(0, 7, 0),
            last_entry: t(0, 7, 45),
            closes: t(0, 8, 0),
        },
        CustomerWindow {
            opens: t(0, 7, 0),
            last_entry: t(0, 11, 45),
            closes: t(0, 12, 0),
        },
    ];
    let merged = merge_rebuild(&[done, running], fresh, now);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[1].window.opens, t(0, 9, 0));
    assert_eq!(merged[1].window.closes, t(0, 12, 0));
}

/// Testviertel, dessen Bäckerei der Betrieb `bakery` ist; mit `copies`
/// Exemplaren (`ai_test`, `ai_test_2`, …).
fn business_registry(copies: u32) -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    let district = DISTRICT.replacen(
        "name: \"Bäckerei\",",
        "name: \"Bäckerei\",\n                    business: Some(\"bakery\"),",
        1,
    );
    assert_ne!(district, DISTRICT);
    reg.load_district_str(&district).unwrap();
    reg.copy_district("ai_test", copies).unwrap();
    add_counter_meals(&mut reg);
    // Diese Tests prüfen Fenster und Fahrplan ohne Konten, Auslagen und
    // Bestand: ohne Laufkundschaft und Backen aus dem Content (seit 8a);
    // beides prüft `stock_tests.rs`.
    reg.balance.businesses.walk_in.clear();
    reg.balance.businesses.walk_in_drinks.clear();
    reg.interactions
        .get_mut("oven.bake")
        .unwrap()
        .effects
        .retain(|e| !matches!(e, city_core::rules::Effect::ProduceGoods { .. }));
    reg
}

/// Welt mit Wohnung, Bäckerei und Möbeln; mit `baker` ein Bäcker (Agent 1)
/// und zwei Kunden. Die Betriebe sind aufgenommen.
fn business_world(seed: u64, baker: bool) -> (SimWorld, Registry) {
    let reg = business_registry(1);
    let mut sim = SimWorld::new(seed, &reg);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    for (id, (ty, at)) in [
        ("bed", living),
        ("stove", living),
        ("faucet", living),
        ("toilet", bath),
        ("bakery_counter", bakery),
        ("bakery_oven", bakery),
    ]
    .into_iter()
    .enumerate()
    {
        sim.spawn_object(ObjectId(id as u32 + 1), ty, at).unwrap();
    }
    if baker {
        spawn_role_agent(&mut sim, 1, "baker", Some(bakery), living);
    }
    spawn_role_agent(&mut sim, 2, "unemployed", None, living);
    spawn_role_agent(&mut sim, 3, "retiree", None, living);
    add_district(sim.world_mut(), &reg, "ai_test");
    (sim, reg)
}

fn account() -> AccountId {
    AccountId::business("ai_test", "shop_bakery")
}

fn day_plan(sim: &SimWorld, day: u64) -> BusinessDay {
    sim.world().resource::<Businesses>().by_account[&account()].days[&day].clone()
}

/// Ende des harten Arbeitsblocks des Bäckers an `day` (unverlängert).
fn baker_shift(sim: &SimWorld, day: u64) -> (SimTime, SimTime) {
    let entity = sim.world().resource::<AgentIndex>().0[&AgentId(1)];
    let plans = sim.world().get::<DayPlans>(entity).unwrap();
    let plan = plans.for_day(day).unwrap();
    let block = plan
        .blocks
        .iter()
        .find(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
        .unwrap();
    (
        at_minute(day, block.start_minute),
        at_minute(day, block.end_minute),
    )
}

#[test]
fn bakery_window_follows_baker_shift() {
    let (sim, _) = business_world(7, true);
    let bakery = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    let (start, end) = baker_shift(&sim, 0);
    let plan = day_plan(&sim, 0);
    assert_eq!(plan.duty[&AgentId(1)], vec![(start, end)]);
    let windows = &plan.windows[&bakery];
    assert_eq!(windows.len(), 1);
    let w = windows[0];
    assert_eq!(w.phase, WindowPhase::Open);
    assert_eq!(w.window.opens, t(0, 7, 0));
    assert_eq!(w.window.closes, end.min(t(0, 18, 0)));
    assert_eq!(
        w.window.last_entry,
        SimTime::from_ticks(w.window.closes.ticks() - 15 * MIN)
    );
    // Die Sicht der Zugangsprüfung folgt.
    let view = sim.world().resource::<CustomerHoursView>().0.clone();
    let admit = |time| view.admits(bakery, time, Some(street), AccessPurpose::Move);
    assert_eq!(admit(t(0, 6, 59)), Some(false));
    assert_eq!(admit(t(0, 10, 0)), Some(true));
    assert_eq!(admit(w.window.last_entry), Some(false));
    // Fahrplan: der letzte Einlass (Beginn des Haltens, Entwurf 6.3) vor
    // dem Bau von morgen am Folgetag.
    assert_eq!(
        sim.world().resource::<BusinessSchedule>().next,
        Some(build_tick(0).min(w.window.last_entry))
    );
    // Ab 05:00: der Dienstbeginn (Ruf, Entwurf 6.4), falls noch nicht
    // vorbei, sonst der letzte Einlass; danach der Ladenschluss.
    let five = t(0, 5, 0);
    let businesses = sim.world().resource::<Businesses>();
    assert_eq!(
        businesses.next_event_tick(five),
        Some(if start >= five {
            start
        } else {
            w.window.last_entry
        })
    );
    assert_eq!(
        businesses.next_event_tick(start + 1),
        Some(w.window.last_entry)
    );
    assert_eq!(
        businesses.next_event_tick(w.window.last_entry + 1),
        Some(w.window.closes)
    );
    // Heute offen: kein „heute geschlossen“.
    let state = &sim.world().resource::<Businesses>().by_account[&account()];
    assert_eq!(state.counters.closed_days, 0);
}

#[test]
fn bakery_without_staff_stays_closed() {
    let (sim, _) = business_world(7, false);
    let bakery = place(&sim, "bakery_floor");
    let street = place(&sim, "street_main");
    let plan = day_plan(&sim, 0);
    assert!(plan.windows[&bakery].is_empty());
    assert!(plan.duty.is_empty());
    let view = sim.world().resource::<CustomerHoursView>().0.clone();
    assert_eq!(
        view.admits(bakery, t(0, 10, 0), Some(street), AccessPurpose::Move),
        Some(false)
    );
    let state = &sim.world().resource::<Businesses>().by_account[&account()];
    assert_eq!(state.counters.closed_days, 1);
}

#[test]
fn staff_of_one_copy_does_not_open_the_other() {
    let reg = business_registry(2);
    let mut sim = SimWorld::new(3, &reg);
    let living = place(&sim, "apt_1_living");
    let bakery_a = reg.place_id("ai_test", "bakery_floor").unwrap();
    let bakery_b = reg.place_id("ai_test_2", "bakery_floor").unwrap();
    assert_ne!(bakery_a, bakery_b);
    spawn_role_agent(&mut sim, 1, "baker", Some(bakery_a), living);
    add_district(sim.world_mut(), &reg, "ai_test");
    add_district(sim.world_mut(), &reg, "ai_test_2");
    let businesses = sim.world().resource::<Businesses>();
    let a = &businesses.by_account[&AccountId::business("ai_test", "shop_bakery")].days[&0];
    let b = &businesses.by_account[&AccountId::business("ai_test_2", "shop_bakery")].days[&0];
    assert_eq!(a.windows[&bakery_a].len(), 1);
    assert!(b.windows[&bakery_b].is_empty());
    assert!(b.duty.is_empty());
}

#[test]
fn build_tick_plans_tomorrow_and_drops_yesterday() {
    let (mut sim, _) = business_world(11, true);
    // Vor dem Bau-Tick gibt es nur heute.
    let days = |sim: &SimWorld| -> Vec<u64> {
        sim.world().resource::<Businesses>().by_account[&account()]
            .days
            .keys()
            .copied()
            .collect()
    };
    assert_eq!(days(&sim), vec![0]);
    sim.run_until(build_tick(0) + 1, true);
    assert_eq!(days(&sim), vec![0, 1]);
    // Ladenschluss heute: Fenster erledigt und gezählt.
    sim.run_until(t(0, 20, 0), true);
    let state = &sim.world().resource::<Businesses>().by_account[&account()];
    assert_eq!(state.counters.closings, 1);
    assert!(
        state.days[&0]
            .windows
            .values()
            .flatten()
            .all(|w| w.phase == WindowPhase::Done)
    );
    sim.run_until(build_tick(1) + 1, true);
    assert_eq!(days(&sim), vec![1, 2]);
    // Tag 1 ist ein Dienstag, Tag 6 ein Sonntag (laut Öffnungszeiten zu,
    // also kein „heute geschlossen“).
    let state = &sim.world().resource::<Businesses>().by_account[&account()];
    assert_eq!(state.counters.closed_days, 0);
}

#[test]
fn despawned_baker_closes_running_window_next_tick() {
    let (mut sim, _) = business_world(5, true);
    let bakery = place(&sim, "bakery_floor");
    sim.run_until(t(0, 10, 0), true);
    let now = sim.now();
    let before = sim.world().resource::<Businesses>().clone();
    assert!(sim.despawn_agent(AgentId(1)));
    let plan = day_plan(&sim, 0);
    assert!(plan.duty.is_empty());
    let windows = &plan.windows[&bakery];
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].phase, WindowPhase::Open);
    assert_eq!(windows[0].window.closes, now + 1);
    assert_ne!(*sim.world().resource::<Businesses>(), before);
    // Fristen liegen nie vor `now`.
    let next = sim
        .world()
        .resource::<Businesses>()
        .next_event_tick(now)
        .unwrap();
    assert!(next >= now);
    assert_eq!(next, now + 1);
    sim.run_until(now + 2, true);
    let plan = day_plan(&sim, 0);
    assert_eq!(plan.windows[&bakery][0].phase, WindowPhase::Done);
    // Morgen ohne Personal: geschlossen.
    sim.run_until(build_tick(1) + 1, true);
    let state = &sim.world().resource::<Businesses>().by_account[&account()];
    assert_eq!(state.counters.closed_days, 1);
    assert!(state.days[&1].windows[&bakery].is_empty());
}

#[test]
fn respawned_baker_reopens_after_finished_window() {
    let (mut sim, _) = business_world(5, true);
    let bakery = place(&sim, "bakery_floor");
    let living = place(&sim, "apt_1_living");
    sim.run_until(t(0, 9, 0), true);
    assert!(sim.despawn_agent(AgentId(1)));
    sim.run_until(t(0, 9, 30), true);
    // Ein neuer Bäcker kommt: frisches Fenster erst ab dem Ende des alten.
    spawn_role_agent(&mut sim, 9, "baker", Some(bakery), living);
    let plan = day_plan(&sim, 0);
    let windows = &plan.windows[&bakery];
    assert_eq!(windows[0].phase, WindowPhase::Done);
    if let Some(fresh) = windows.get(1) {
        assert_eq!(fresh.phase, WindowPhase::Open);
        assert!(fresh.window.opens >= windows[0].window.closes);
        assert!(fresh.window.closes > sim.now());
    }
    assert!(plan.duty.contains_key(&AgentId(9)));
}

/// Voller Lauf und Ereignissprung über zwei Tage mit Bau von morgen,
/// Ladenschluss und Neubau nach Wegzug des Personals.
#[test]
fn fast_path_matches_full_run_with_business() {
    let run = |fast: bool| {
        let (mut sim, _) = business_world(21, true);
        sim.run_until(t(0, 11, 7), fast);
        assert!(sim.despawn_agent(AgentId(1)));
        sim.run_until(t(1, 9, 0), fast);
        let bakery = place(&sim, "bakery_floor");
        let living = place(&sim, "apt_1_living");
        spawn_role_agent(&mut sim, 9, "baker", Some(bakery), living);
        sim.run_until(t(2, 6, 0), fast);
        let businesses = sim.world().resource::<Businesses>().clone();
        let schedule = *sim.world().resource::<BusinessSchedule>();
        // Abgeleitetes ist nach dem Lauf dasselbe wie frisch gebaut.
        let view = sim.world().resource::<CustomerHoursView>().0.clone();
        let now = sim.now();
        refresh_derived(sim.world_mut(), now);
        assert_eq!(*sim.world().resource::<BusinessSchedule>(), schedule);
        assert_eq!(*sim.world().resource::<CustomerHoursView>().0, *view);
        (sim.state_hash(), businesses, schedule)
    };
    let full = run(false);
    let fast = run(true);
    assert_eq!(full.1, fast.1);
    assert_eq!(full.2, fast.2);
    assert_eq!(full.0, fast.0);
    let state = &full.1.by_account[&account()];
    assert!(state.counters.closings >= 1);
    assert_eq!(state.days.keys().copied().collect::<Vec<_>>(), vec![2, 3]);
}

#[test]
fn state_hash_covers_business_state_only() {
    let (mut sim, _) = business_world(9, true);
    let base = sim.state_hash();
    // Abgeleitetes neu bauen ändert den Hash nicht.
    let now = sim.now();
    refresh_derived(sim.world_mut(), now);
    assert_eq!(sim.state_hash(), base);
    // Phase, Fenster, Dienst und Zähler gehen ein.
    let mutations: [fn(&mut BusinessState); 4] = [
        |s| {
            s.days
                .get_mut(&0)
                .unwrap()
                .windows
                .values_mut()
                .flatten()
                .next()
                .unwrap()
                .phase = WindowPhase::Done
        },
        |s| {
            s.days
                .get_mut(&0)
                .unwrap()
                .windows
                .values_mut()
                .flatten()
                .next()
                .unwrap()
                .window
                .closes = SimTime::from_ticks(1)
        },
        |s| {
            s.days.get_mut(&0).unwrap().duty.clear();
        },
        |s| s.counters.closed_days += 1,
    ];
    for mutate in mutations {
        let saved = sim.world().resource::<Businesses>().clone();
        mutate(
            sim.world_mut()
                .resource_mut::<Businesses>()
                .by_account
                .get_mut(&account())
                .unwrap(),
        );
        assert_ne!(sim.state_hash(), base);
        sim.world_mut().insert_resource(saved);
        assert_eq!(sim.state_hash(), base);
    }
}
