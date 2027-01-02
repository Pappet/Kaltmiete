use crate::buildings::{
    chain_rows, defect_rows, outside_series, temp_chart, temperature_series, unit_rows,
};
use crate::economy::{Scope, economy_view};
use crate::history::{FlowKind, History, SAMPLE_MINUTES, TaskBar};
use crate::setup::{build_world, run_up};
use crate::views::*;
use crate::warnings::{WarningKind, conditions, warning_rows};
use city_content::{ContainerDef, Registry, ScenarioDef, ScenarioIntent};
use city_core::{Money, ObjectId, SimTime, TimeScale, Weekday};
use city_sim::ai::LOG_CAPACITY;
use city_sim::maintenance::MaintenanceEventKind;
use city_sim::{
    ABORT_PENALTY, AbortReason, AccountId, BlockHardness, BlockKind, DayPlan, LodLevel, NavStats,
    PlanBlock, SimWorld, Stuck, StuckKind,
};
use std::path::PathBuf;

mod buildings;
mod contracts;
mod economy;
mod run;
mod scenarios;
mod setup;
mod status;
mod warnings;

fn registry() -> Registry {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load_dir(dir).unwrap()
}

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

fn task(start: SimTime, arrived: Option<SimTime>, end: Option<SimTime>) -> TaskBar {
    TaskBar {
        task_id: "x.do".into(),
        interaction: "x.do".into(),
        object: Some(ObjectId(1)),
        start,
        arrived,
        end,
        aborted: None,
        goods: Vec::new(),
        phases: Vec::new(),
    }
}

fn spans(bars: &[GanttBar]) -> Vec<(f32, f32, BarKind)> {
    bars.iter()
        .map(|b| (b.start_minute, b.end_minute, b.kind))
        .collect()
}

/// Abnahme #16: Gantt-Zeilen trennen Weg und Interaktion, kappen am Tag und
/// zeigen laufende und abgebrochene Tasks.
#[test]
fn gantt_rows_split_travel_interaction_and_days() {
    let plan = DayPlan {
        day: Some(0),
        weekday: Some(Weekday::Monday),
        blocks: vec![
            PlanBlock {
                kind: BlockKind::Sleep,
                hardness: BlockHardness::Hard,
                start_minute: 0,
                end_minute: 420,
                allowed_tags: Vec::new(),
            },
            PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: 420,
                end_minute: 1440,
                allowed_tags: Vec::new(),
            },
        ],
    };
    let t = SimTime::at;
    let mut aborted = task(t(0, 12, 0), None, Some(t(0, 12, 20)));
    aborted.aborted = Some(AbortReason::SlotTaken);
    let tasks = vec![
        task(t(0, 7, 0), Some(t(0, 7, 10)), Some(t(0, 7, 40))),
        aborted,
        task(t(0, 23, 0), Some(t(0, 23, 0)), Some(t(1, 7, 0))),
        task(t(1, 10, 0), None, None),
    ];

    let monday = gantt_day(Some(&plan), &tasks, 0, t(1, 10, 5));
    assert_eq!(
        spans(&monday.plan),
        [
            (
                0.0,
                420.0,
                BarKind::Plan(BlockKind::Sleep, BlockHardness::Hard)
            ),
            (
                420.0,
                1440.0,
                BarKind::Plan(BlockKind::Leisure, BlockHardness::Open)
            ),
        ]
    );
    assert_eq!(monday.plan[0].label, "Schlaf · hart");
    assert_eq!(
        spans(&monday.tasks),
        [
            (420.0, 430.0, BarKind::Travel),
            (430.0, 460.0, BarKind::Interaction),
            (720.0, 740.0, BarKind::Travel),
            (739.0, 740.0, BarKind::Aborted),
            (1380.0, 1440.0, BarKind::Interaction),
        ]
    );
    assert!(
        monday.tasks[3].label.starts_with("ABBR."),
        "{:?}",
        monday.tasks[3]
    );
    assert_eq!(monday.tasks[4].task, Some(2));

    // Dienstag: Rest der Nacht, dann der laufende Task bis „jetzt“. Der Plan
    // gilt nur für Montag.
    let tuesday = gantt_day(Some(&plan), &tasks, 1, t(1, 10, 5));
    assert!(tuesday.plan.is_empty());
    assert_eq!(
        spans(&tuesday.tasks),
        [
            (0.0, 420.0, BarKind::Interaction),
            (600.0, 605.0, BarKind::Travel),
        ]
    );
    // Laufender Task nach der Ankunft.
    let running = [task(t(0, 9, 0), Some(t(0, 9, 5)), None)];
    assert_eq!(
        spans(&gantt_day(None, &running, 0, t(0, 9, 30)).tasks),
        [
            (540.0, 545.0, BarKind::Travel),
            (545.0, 570.0, BarKind::Running)
        ]
    );
}

/// Issue #190: Wer auf ein belegtes Objekt wartet, steht nicht als „nichts zu
/// tun“ im Monitor.
#[test]
fn waiting_for_a_busy_object_is_named() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(0, 12, 0));
    let mut decisions = history.agents.values().flat_map(|a| &a.decisions);
    let picked = |d: &&city_sim::Decision| d.chosen.is_some() && d.roll.is_some();
    let mut d = decisions.find(picked).expect("Wahl mit Wurf").clone();
    let chosen = d.chosen.take().unwrap();
    d.outcome = city_sim::DecisionOutcome::Idle;
    d.next_wake = SimTime::at(0, 9, 17);
    assert_eq!(outcome_text(&d), "nichts zu tun");
    d.candidates[chosen].free_at = Some(d.next_wake);
    let id = d.candidates[chosen].interaction_id.clone();
    assert_eq!(outcome_text(&d), format!("{id}: belegt, wartet bis 09:17"));
}

/// Abnahme #16 und Gate M1: Jede aufgezeichnete Entscheidung lässt sich mit
/// Kandidaten und Teilscores nachvollziehen.
#[test]
fn candidate_table_explains_every_decision() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 0, 0));
    let mut decisions = 0;
    for agent in history.agents.values() {
        for d in &agent.decisions {
            let rows = candidate_rows(d, |o| object_name(&sim, o), |p| place_name(&sim, p));
            assert_eq!(rows.len(), d.candidates.len());
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(row.rank, i + 1);
                assert!((row.sum_of_parts() - row.total).abs() < 1e-3, "{row:?}");
                assert!(!row.object.is_empty() && !row.place.is_empty());
            }
            assert!(rows.windows(2).all(|w| w[0].total >= w[1].total));
            let chosen: Vec<_> = rows.iter().filter(|r| r.chosen).collect();
            if d.chosen.is_some() {
                assert_eq!(chosen.len(), 1);
                assert!(chosen[0].share > 0.0);
                let sum: f64 = rows.iter().map(|r| r.share).sum();
                assert!((sum - 1.0).abs() < 1e-9, "{sum}");
                let mut prev_end = 0.0_f64;
                for row in &rows {
                    if row.in_pool() {
                        assert!((row.share_start - prev_end).abs() < 1e-9, "{row:?}");
                        assert!(
                            ((row.share_end - row.share_start) - row.share).abs() < 1e-9,
                            "{row:?}"
                        );
                        prev_end = row.share_end;
                    } else {
                        assert_eq!((row.share_start, row.share_end), (0.0, 0.0));
                    }
                }
                assert!((prev_end - 1.0).abs() < 1e-9, "{prev_end}");
                if let Some(roll) = d.roll {
                    assert!(
                        chosen[0].contains_roll(roll),
                        "roll {roll} nicht in {:?} ({:?})",
                        (chosen[0].share_start, chosen[0].share_end),
                        rows
                    );
                }
            } else {
                assert!(chosen.is_empty());
            }
            assert!(!outcome_text(d).is_empty());
            decisions += 1;
        }
    }
    assert!(decisions > 100, "{decisions}");

    // Der Geldkosten-Term ist eine eigene Spalte und geht in die Summe ein
    // (heute hat keine Interaktion einen Preis, daher hier gesetzt).
    let mut priced = history
        .agents
        .values()
        .flat_map(|a| a.decisions.iter())
        .find(|d| !d.candidates.is_empty())
        .unwrap()
        .clone();
    priced.candidates[0].money_cost = 7.5;
    priced.candidates[0].total -= 7.5;
    let row = &candidate_rows(&priced, |o| object_name(&sim, o), |p| place_name(&sim, p))[0];
    assert_eq!(row.money_cost, 7.5);
    assert!((row.sum_of_parts() - row.total).abs() < 1e-3, "{row:?}");

    // Ebenso der Malus nach einem Abbruch desselben Tasks (#47): eigene
    // Spalte, geht in die Summe ein (im Lauf oben gibt es keine Abbrüche).
    priced.candidates[0].abort_penalty = ABORT_PENALTY;
    priced.candidates[0].total -= ABORT_PENALTY;
    let row = &candidate_rows(&priced, |o| object_name(&sim, o), |p| place_name(&sim, p))[0];
    assert_eq!(row.abort_penalty, ABORT_PENALTY);
    assert!(
        (row.sum_of_parts() - row.total).abs() < 1e-2,
        "MALUS: {row:?}"
    );

    // Ebenso der Zuschlag der Status-Effekte (#57; im Lauf oben hat niemand
    // einen).
    priced.candidates[0].status_bonus = 40.0;
    priced.candidates[0].total += 40.0;
    let row = &candidate_rows(&priced, |o| object_name(&sim, o), |p| place_name(&sim, p))[0];
    assert_eq!(row.status_bonus, 40.0);
    assert!((row.sum_of_parts() - row.total).abs() < 1e-2, "{row:?}");

    // Ein loser Gegenstand hat kein Objekt, auch nicht die Nummer von `NONE`.
    assert_eq!(row.object_id, priced.candidates[0].object());
    priced.candidates[0].object_id = ObjectId::NONE;
    let row = &candidate_rows(&priced, |o| object_name(&sim, o), |p| place_name(&sim, p))[0];
    assert_eq!((row.object.as_str(), row.object_id), ("–", None));
}

/// Herrenlos in einem öffentlichen Behälter ist in Ordnung, in einem anderen
/// Objekt nicht.
#[test]
fn ownerless_goods_in_public_containers_are_fine() {
    let mut reg = registry();
    reg.objects.get_mut("standing_table").unwrap().container = Some(ContainerDef {
        volume: 4,
        accepts: Vec::new(),
        public: true,
    });
    let mut sim = mini(&reg);
    let bin = city_sim::object_id("mini", "kiosk_table_1");
    sim.inject_unbalanced_item("snack", 1, None, bin);
    assert_eq!(goods_counters_total(&sim, &reg).ownerless, 0);
    let fridge = city_sim::object_id("mini", "a_flat_1_fridge");
    sim.inject_unbalanced_item("snack", 1, None, fridge);
    assert_eq!(goods_counters_total(&sim, &reg).ownerless, 1);
}

/// Die Historie ist vollständig, auch über den Ringpuffer der Simulation
/// hinaus, und tastet die Bedürfnisse im Raster ab.
#[test]
fn history_is_complete_beyond_the_ring_buffer() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(2, 0, 0));
    assert_eq!(history.agents.len(), 30);
    let samples_per_day = 24 * 60 / SAMPLE_MINUTES as usize;
    for (id, agent) in &history.agents {
        assert!(!agent.lost_decisions, "{id}");
        assert!(
            agent.decisions.windows(2).all(|w| w[0].at <= w[1].at),
            "{id}"
        );
        assert!(
            agent
                .tasks
                .windows(2)
                .all(|w| w[0].end.is_some_and(|e| e <= w[1].start)),
            "{id}"
        );
        assert_eq!(agent.needs.len(), 2 * samples_per_day + 1, "{id}");
        assert!(
            agent.plans.contains_key(&0) && agent.plans.contains_key(&1),
            "{id}"
        );
        let series = need_series(&agent.needs, 1);
        let hunger = &series["hunger"];
        assert_eq!(hunger.len(), samples_per_day + 1);
        assert_eq!(hunger.first().unwrap().0, 0.0);
        assert_eq!(hunger.last().unwrap().0, 1440.0);
    }
    let most = history
        .agents
        .values()
        .map(|a| a.decisions.len())
        .max()
        .unwrap();
    assert!(most > LOG_CAPACITY, "{most}");
}

/// Der Monitor beobachtet nur: gleicher Hash wie ein Lauf ohne Monitor, auch
/// über einen Zahltag, mit Mängeln, mit einer Warnung und mit allen Ansichten
/// nach jedem Abschnitt. Läufe mit altem Mangel, Kündigung, Auszug und
/// Erkältung vergleichen die Tests in `scenarios`.
#[test]
fn monitor_does_not_change_the_simulation() {
    let (registry, mut watched) = buildings::broken_heating(1, None);
    let (_, mut plain) = buildings::broken_heating(1, None);
    let mut history = History::start(&mut watched);
    for end in [
        SimTime::at(0, 7, 3),
        SimTime::at(1, 0, 0),
        SimTime::at(2, 0, 0),
        SimTime::at(7, 8, 0),
        SimTime::at(7, 12, 0),
    ] {
        history.advance(&mut watched, end);
        for scope in [Scope::Day(end.day()), Scope::Total] {
            economy_view(&watched, &registry, &history, scope);
        }
        let units = unit_rows(&watched, &registry);
        defect_rows(&watched, &registry);
        chain_rows(&watched, &registry, &history, None, 0..end.day() + 1);
        chain_rows(&watched, &registry, &history, Some(&units[0].key), 0..1);
        temperature_series(&history, units[0].rooms[0].place, end.day());
        outside_series(&history, end.day());
        temp_chart(
            &watched,
            &history,
            units[0].rooms[0].place,
            units[0].heated,
            end.day(),
        );
        conditions(&watched, &history);
        warning_rows(&watched, &registry, &history.warnings, None);
        // Dazu Verträge, jede Einheit und jeder Bewohner mit Verlauf und
        // Tagesablauf.
        scenarios::look_at_everything(&watched, &registry, &history);
        plain.run_until(end, true);
        assert_eq!(watched.state_hash(), plain.state_hash(), "{end}");
        // Ein zweiter Mangel mitten im Lauf, in beiden Welten.
        if end == SimTime::at(0, 7, 3) {
            let faucet = city_sim::object_id("mini", "a_flat_1_faucet");
            assert!(watched.fail_object_for_test(faucet));
            assert!(plain.fail_object_for_test(faucet));
        }
        // Ab Tag 2 fehlt das Gegenstück einer Buchung, in beiden Welten.
        if end == SimTime::at(1, 0, 0) {
            let bakery = AccountId::Business("mini/bakery".into());
            for sim in [&mut watched, &mut plain] {
                sim.inject_unbalanced_booking(&bakery, Money::from_cents(500))
                    .unwrap();
            }
        }
    }
    let warnings = warning_rows(&watched, &registry, &history.warnings, None);
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:#?}");
    };
    assert_eq!(warning.kind, WarningKind::MoneyNotConserved);
    assert_eq!(warning.raised, SimTime::at(1, 0, 10));
    assert_eq!(warning.ended, None);
    // Der Zahltag lag im letzten Abschnitt.
    let payday = history.money[&7].flows.keys();
    assert!(payday.map(|k| &k.kind).any(|k| *k == FlowKind::Pension));
    // Beide Mängel sind ausgefallen und behoben, jedes Ereignis kennt sein
    // Objekt.
    assert!(history.maintenance.iter().all(|e| e.object.is_some()));
    let count = |wanted: fn(&MaintenanceEventKind) -> bool| {
        history
            .maintenance
            .iter()
            .filter(|e| wanted(&e.kind))
            .count()
    };
    assert!(count(|k| matches!(k, MaintenanceEventKind::Failed { .. })) >= 2);
    assert!(count(|k| matches!(k, MaintenanceEventKind::Repaired { .. })) >= 2);
}

/// Agentenliste: Filter nach Rolle, Gebäude, Text und kritischem Bedürfnis.
#[test]
fn agent_list_filters() {
    let registry = registry();
    let mut sim = mini(&registry);
    sim.run_until(SimTime::at(0, 10, 0), true);
    let rows = agent_rows(&sim, &registry);
    assert_eq!(rows.len(), 30);
    assert!(rows.windows(2).all(|w| w[0].id < w[1].id));
    let count = |f: &AgentFilter| rows.iter().filter(|r| f.matches(r)).count();
    assert_eq!(count(&AgentFilter::default()), 30);
    assert!(!AgentFilter::default().is_active());

    let bakers = AgentFilter {
        role: Some("baker".into()),
        ..AgentFilter::default()
    };
    assert!(bakers.is_active());
    let n = count(&bakers);
    assert!(n > 0 && n < 30);
    assert!(
        rows.iter()
            .filter(|r| bakers.matches(r))
            .all(|r| r.role_name == "Bäcker")
    );

    let buildings = filter_options(rows.iter().map(|r| r.building.as_ref()));
    assert!(!buildings.is_empty());
    let sum: usize = buildings
        .iter()
        .map(|b| {
            count(&AgentFilter {
                building: Some(b.clone()),
                ..AgentFilter::default()
            })
        })
        .sum();
    assert_eq!(sum, rows.iter().filter(|r| r.building.is_some()).count());

    let first = &rows[0];
    let by_name = AgentFilter {
        text: first.name.to_uppercase(),
        ..AgentFilter::default()
    };
    assert!(by_name.matches(first));

    let by_place = AgentFilter {
        text: first.place.clone(),
        ..AgentFilter::default()
    };
    assert!(by_place.matches(first));

    let mut hungry = first.clone();
    hungry.critical = vec!["hunger".into()];
    let critical = AgentFilter {
        critical_only: true,
        ..AgentFilter::default()
    };
    assert!(critical.matches(&hungry));
    let mut fed = first.clone();
    fed.critical.clear();
    assert!(!critical.matches(&fed));
}

#[test]
fn jump_to_clock_time() {
    assert_eq!(parse_clock("07:30"), Some((7, 30)));
    assert_eq!(parse_clock(" 0:05 "), Some((0, 5)));
    assert_eq!(parse_clock("24:00"), None);
    assert_eq!(parse_clock("7"), None);
    let now = SimTime::at(2, 8, 0);
    assert_eq!(next_occurrence(now, 9, 0), SimTime::at(2, 9, 0));
    assert_eq!(next_occurrence(now, 8, 0), SimTime::at(3, 8, 0));
    assert_eq!(next_occurrence(now, 6, 0), SimTime::at(3, 6, 0));

    // Sprung mit optionalem Spieltag (1-basiert).
    assert_eq!(parse_jump("09:30", now), Some(SimTime::at(2, 9, 30)));
    assert_eq!(parse_jump("4 06:15", now), Some(SimTime::at(3, 6, 15)));
    assert_eq!(parse_jump("T4 06:15", now), Some(SimTime::at(3, 6, 15)));
    assert_eq!(parse_jump("Tag 4 06:15", now), Some(SimTime::at(3, 6, 15)));
    assert_eq!(parse_jump("3 08:00", now), None); // nicht strikt nach `now`
    assert_eq!(parse_jump("1 10:00", now), None); // Vergangenheit
    assert_eq!(parse_jump("0 10:00", now), None); // Tag 0 ungültig
}

/// Gantt-Balken und Entscheidungen sind in beiden Richtungen verknüpft;
/// auch ein Abbruch ohne Dauer bleibt im Gantt sichtbar.
#[test]
fn gantt_links_tasks_and_decisions() {
    // Mit Freizeit steht zum Ladenschluss kaum noch jemand herum (Notiz 0067), deshalb
    // zeigt ein zweiter Lauf ohne sie den Kehraus.
    let (with, mut without) = (registry(), registry());
    without.balance.pastime = Default::default();
    let mut runs = [with, without].map(|registry| {
        let mut sim = mini(&registry);
        let mut history = History::start(&mut sim);
        history.advance(&mut sim, SimTime::at(4, 0, 0));
        (sim, history)
    });

    let mut linked = 0;
    let (mut leaving, mut pastimes) = (0, 0);
    let agents = (runs.iter_mut()).flat_map(|(sim, h)| h.agents.values().map(|a| (&*sim, a)));
    for (sim, agent) in agents {
        for (task_idx, t) in agent.tasks.iter().enumerate() {
            let dec_idx = decision_for_task(&agent.decisions, t).expect("Entscheidung zum Task");
            let dec = &agent.decisions[dec_idx];
            if let Some(id) = forced_task(dec) {
                // Ohne Bewertung, am Starttick, mit eigenem Text im Entscheidungslog:
                // Ladenschluss (Issue #51) und Freizeit (Issue #246).
                assert_eq!((id, &*t.interaction), (&*t.task_id, &*t.task_id));
                assert_eq!(t.object, None);
                assert_eq!(dec.at, t.start);
                if id == city_content::SHOP_LEAVE_TASK {
                    assert!(dec.candidates.is_empty(), "{:?}", dec.candidates);
                    assert!(outcome_text(dec).starts_with(LEAVE_TEXT));
                    leaving += 1;
                } else {
                    assert!(outcome_text(dec).starts_with("Freizeit: "));
                    pastimes += 1;
                }
            } else {
                let chosen = dec.chosen_candidate().expect("gewählter Kandidat");
                assert_eq!(chosen.task_id, t.task_id);
                // Beim Getränkekauf entscheiden Automat und Regel erst im Laden
                // über das erste Ziel (Issue #79).
                // In der Kneipe wählt dieselbe Art Regel (Notiz 0107).
                if !["kiosk.buy_drink", "pub.drink"].contains(&t.task_id.as_str()) {
                    assert_eq!(chosen.interaction_id, t.interaction);
                    assert_eq!(chosen.object(), t.object);
                }
            }
            assert_eq!(task_for_decision(&agent.tasks, dec), Some(task_idx));
            let tip = task_tooltip(t, sim, sim.now());
            assert!(tip.contains(&t.interaction), "{tip}");
            linked += 1;
        }
    }
    assert!(linked > 50, "{linked}");
    // Die Bäckerei schließt um 13:00; mindestens einmal von Montag bis
    // Donnerstag steht dann noch jemand im Laden und wird hinausgeführt.
    // Ein einzelner Tag reicht nicht: Seit dem zweiten Kiosk-Stehtisch
    // (#93) ist der Montag-Laden um 13:00 auf diesem Seed schon leer. Seit
    // #105 (1A, keine Werktagsaufgabe in `b_flat_3`/`b_flat_6`) führt der
    // Kehraus bei Seed 1 erst am Donnerstag Kundschaft hinaus, wie im
    // Schlangentest von city_headless.
    assert!(leaving > 0, "kein erzwungenes shop.leave");
    assert!(pastimes > 0, "keine Freizeit");

    // Sofortiger Abbruch (Dauer 0) bekommt trotzdem eine 1-Minuten-Marke.
    let mut instant_abort = task(SimTime::at(0, 10, 0), None, Some(SimTime::at(0, 10, 0)));
    instant_abort.aborted = Some(AbortReason::Unreachable);
    let bars = gantt_day(None, &[instant_abort], 0, SimTime::at(0, 12, 0));
    assert_eq!(spans(&bars.tasks), [(600.0, 601.0, BarKind::Aborted)]);
}

/// Bedürfnisverläufe hängen auf dem laufenden Tag den Live-Wert an und lassen
/// sich punktgenau interpolieren.
#[test]
fn need_series_live_and_interpolation() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let at = SimTime::at(0, 7, 3);
    history.advance(&mut sim, at);

    let (&id, agent) = history.agents.iter().next().unwrap();
    let entity = sim.world().resource::<city_sim::scheduler::AgentIndex>().0[&id];
    let live = sim.needs_now(entity).unwrap();

    let series = need_series_with_live(&agent.needs, 0, at, Some(&live.values));
    let hunger = &series["hunger"];
    let last = hunger.last().copied().unwrap();
    assert!((last.0 - 423.0).abs() < 1e-3, "{last:?}");
    assert!((last.1 - live.values["hunger"]).abs() < 1e-4);

    // Vergangene Tage bekommen keinen Live-Punkt angehängt.
    let past = need_series_with_live(&agent.needs, 0, SimTime::at(1, 7, 3), Some(&live.values));
    assert_eq!(past["hunger"].last().unwrap().0, 420.0);

    // Interpolation zwischen Stützpunkten und außerhalb des Bereichs.
    let pts = [(0.0, 100.0), (10.0, 80.0), (20.0, 90.0)];
    let (_, mid) = interpolate_need(&pts, 5.0).unwrap();
    assert!((mid - 90.0).abs() < 1e-4);
    assert!(interpolate_need(&pts, 25.0).is_none());
    assert!(interpolate_need(&[(0.0, 50.0)], 2.0).is_some());
    assert!(interpolate_need(&[(0.0, 50.0)], 20.0).is_none());
}

/// Steckbrief und Tages-Zusammenfassung liefern konsistente Daten und lassen
/// den Simulations-Hash unverändert.
#[test]
fn agent_detail_and_day_summary() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 0, 0));
    let hash_before = sim.state_hash();

    for (&id, agent) in &history.agents {
        let detail = agent_detail(&sim, &registry, id).expect("Bewohner-Steckbrief");
        assert_eq!(detail.id, id);
        assert!(!detail.name.is_empty());
        assert!(detail.home.is_some(), "{detail:?}");
        assert!(detail.personality.is_some());
        assert!(detail.next_wake.is_some());

        let summary = day_summary(agent, 0, sim.now());
        assert!(summary.decisions > 0, "{id}");
        assert!(summary.interaction_minutes > 0.0, "{id}");
    }
    assert_eq!(sim.state_hash(), hash_before);
}

/// Waren-Ereignisse als Textzeilen im Tooltip (Issue #49, Entwurf 8.4).
#[test]
fn goods_events_as_text() {
    use crate::history::goods_line;
    use city_core::{ItemId, Money};
    use city_sim::{AccountId, ReturnCause, TaskEventKind};
    assert_eq!(
        goods_line(&TaskEventKind::GoodsTaken {
            item: ItemId(1),
            good: "bread".into()
        })
        .as_deref(),
        Some("nimmt bread")
    );
    assert_eq!(
        goods_line(&TaskEventKind::GoodsPaid {
            business: AccountId::business("mini", "bakery"),
            goods: vec![("bread".into(), 1)],
            amount: Money::from_cents(350),
        })
        .as_deref(),
        Some("zahlt 3,50 € an mini/bakery")
    );
    assert_eq!(
        goods_line(&TaskEventKind::GoodsReturned {
            item: ItemId(1),
            good: "bread".into(),
            qty: 1,
            cause: ReturnCause::Aborted(AbortReason::Impatience),
        })
        .as_deref(),
        Some("gibt bread zurück (Ungeduld)")
    );
    assert_eq!(goods_line(&TaskEventKind::Finished), None);
    let mut bar = task(SimTime::ZERO, None, None);
    bar.goods.push("nimmt bread".into());
    let sim = SimWorld::new(1, &registry());
    assert!(task_tooltip(&bar, &sim, sim.now()).contains("nimmt bread"));
}

#[test]
fn gantt_wait_and_queue_phases_and_tooltips() {
    use city_core::{AgentId, ItemId};
    use city_sim::{ReturnCause, TaskEvent, TaskEventKind};

    let reg = registry();
    let empty_sim = SimWorld::new(1, &reg);
    let agent = AgentId(1);
    let queue_obj = ObjectId(10);
    let register_obj = ObjectId(11);
    let ev = |at: SimTime,
              task_id: &str,
              step: u16,
              object_id: Option<ObjectId>,
              interaction_id: Option<&str>,
              kind: TaskEventKind| TaskEvent {
        at,
        agent,
        task_id: task_id.into(),
        step,
        object_id,
        interaction_id: interaction_id.map(str::to_owned),
        kind,
    };

    // 1) Echte Ereignisfolge durch `History::apply_event`:
    //    Started -> StepStarted -> QueueJoined -> QueueLeft -> Arrived -> Finished
    //    -> GoodsReturned(TaskEnded) im selben Tick.
    let mut hist = History::default();
    let t0 = SimTime::at(0, 8, 0);
    let t1 = SimTime::at(0, 8, 5);
    let t2 = SimTime::at(0, 8, 10);
    let t3 = SimTime::at(0, 8, 13);
    for event in [
        ev(
            t0,
            "shop.buy",
            0,
            None,
            None,
            TaskEventKind::Started {
                route_ticks: 5 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            t0,
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::StepStarted {
                route_ticks: 5 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            t1,
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::QueueJoined {
                queue: queue_obj,
                position: 2,
                expected_wait_ticks: 3 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            t2,
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::QueueLeft {
                queue: queue_obj,
                served: true,
            },
        ),
        ev(
            t2,
            "shop.buy",
            1,
            Some(register_obj),
            Some("checkout.pay"),
            TaskEventKind::StepStarted { route_ticks: 0 },
        ),
        ev(
            t2,
            "shop.buy",
            1,
            Some(register_obj),
            Some("checkout.pay"),
            TaskEventKind::Arrived { ends_at: t3 },
        ),
        ev(
            t3,
            "shop.buy",
            1,
            Some(register_obj),
            Some("checkout.pay"),
            TaskEventKind::StepFinished,
        ),
        ev(t3, "shop.buy", 1, None, None, TaskEventKind::Finished),
        ev(
            t3,
            "shop.buy",
            1,
            None,
            None,
            TaskEventKind::GoodsReturned {
                item: ItemId(1),
                good: "bread".into(),
                qty: 1,
                cause: ReturnCause::TaskEnded,
            },
        ),
    ] {
        hist.apply_event(&event);
    }
    let ah = &hist.agents[&agent];
    assert_eq!(ah.tasks.len(), 1);
    let gantt = gantt_day(None, &ah.tasks, 0, SimTime::at(0, 8, 20));
    assert_eq!(
        spans(&gantt.tasks),
        vec![
            (480.0, 485.0, BarKind::Travel),
            (485.0, 490.0, BarKind::Queued),
            (490.0, 493.0, BarKind::Interaction),
        ]
    );
    let summary = day_summary(ah, 0, SimTime::at(0, 8, 20));
    assert_eq!(summary.travel_minutes, 5.0);
    assert_eq!(summary.queued_minutes, 5.0);
    assert_eq!(summary.interaction_minutes, 3.0);
    assert_eq!(summary.aborts, 0);
    let tip = task_tooltip(&ah.tasks[0], &empty_sim, empty_sim.now());
    assert!(tip.contains("in der Schlange"), "tooltip: {tip}");
    assert!(tip.contains("Platz 3"), "tooltip: {tip}");
    assert!(
        tip.contains("gibt bread zurück (Task ohne Bezahlung beendet)"),
        "tooltip: {tip}"
    );

    // 2) Aborted(Impatience) in der Schlange – einmal mit Dauer, einmal im selben Tick
    //    wie QueueJoined (Phase ohne Länge, Issue #96 #1).
    let mut hist_abort = History::default();
    for event in [
        ev(
            SimTime::at(0, 9, 0),
            "shop.buy",
            0,
            None,
            None,
            TaskEventKind::Started {
                route_ticks: 4 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 9, 0),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::StepStarted {
                route_ticks: 4 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 9, 4),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::QueueJoined {
                queue: queue_obj,
                position: 1,
                expected_wait_ticks: 2 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 9, 9),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::Aborted(AbortReason::Impatience),
        ),
        ev(
            SimTime::at(0, 9, 9),
            "shop.buy",
            0,
            None,
            None,
            TaskEventKind::GoodsReturned {
                item: ItemId(2),
                good: "bread".into(),
                qty: 1,
                cause: ReturnCause::Aborted(AbortReason::Impatience),
            },
        ),
        // Zweiter Task: Queued bricht im selben Tick ab (Länge 0).
        ev(
            SimTime::at(0, 10, 0),
            "shop.buy",
            0,
            None,
            None,
            TaskEventKind::Started {
                route_ticks: 3 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 10, 0),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::StepStarted {
                route_ticks: 3 * SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 10, 3),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::QueueJoined {
                queue: queue_obj,
                position: 0,
                expected_wait_ticks: SimTime::TICKS_PER_MINUTE,
            },
        ),
        ev(
            SimTime::at(0, 10, 3),
            "shop.buy",
            0,
            Some(queue_obj),
            None,
            TaskEventKind::Aborted(AbortReason::Interrupted),
        ),
    ] {
        hist_abort.apply_event(&event);
    }
    let ah_abort = &hist_abort.agents[&agent];
    let gantt_abort = gantt_day(None, &ah_abort.tasks, 0, SimTime::at(0, 11, 0));
    assert_eq!(
        spans(&gantt_abort.tasks),
        vec![
            (540.0, 544.0, BarKind::Travel),
            (544.0, 549.0, BarKind::Queued),
            (548.0, 549.0, BarKind::Aborted),
            (600.0, 603.0, BarKind::Travel),
            (602.0, 603.0, BarKind::Aborted),
        ]
    );
    let sum_abort = day_summary(ah_abort, 0, SimTime::at(0, 11, 0));
    assert_eq!(sum_abort.aborts, 2);
    assert_eq!(sum_abort.queued_minutes, 5.0);
    let tip_abort = task_tooltip(&ah_abort.tasks[0], &empty_sim, empty_sim.now());
    assert!(
        tip_abort.contains("gibt bread zurück (Ungeduld)"),
        "tooltip: {tip_abort}"
    );
    assert!(
        tip_abort.contains("Abgebrochen um 09:09: Ungeduld"),
        "tooltip: {tip_abort}"
    );

    // 3) Phase über Mitternacht + `StepDef::Wait`-Schritt (Issue #96 #5/#6).
    let mut hist_night = History::default();
    for event in [
        ev(
            SimTime::at(0, 23, 55),
            "shift.wait",
            0,
            None,
            None,
            TaskEventKind::Started { route_ticks: 0 },
        ),
        ev(
            SimTime::at(0, 23, 55),
            "shift.wait",
            0,
            None,
            None,
            TaskEventKind::StepStarted { route_ticks: 0 },
        ),
        ev(
            SimTime::at(1, 0, 10),
            "shift.wait",
            0,
            None,
            None,
            TaskEventKind::StepFinished,
        ),
        // Sofort erledigter 0-Tick-Schritt darf keine leere Wartephase hinterlassen.
        ev(
            SimTime::at(1, 0, 10),
            "shift.wait",
            1,
            None,
            None,
            TaskEventKind::StepStarted { route_ticks: 0 },
        ),
        ev(
            SimTime::at(1, 0, 10),
            "shift.wait",
            1,
            None,
            None,
            TaskEventKind::StepFinished,
        ),
        ev(
            SimTime::at(1, 0, 10),
            "shift.wait",
            1,
            None,
            None,
            TaskEventKind::Finished,
        ),
    ] {
        hist_night.apply_event(&event);
    }
    let ah_night = &hist_night.agents[&agent];
    assert_eq!(ah_night.tasks[0].phases.len(), 1);
    let d0_night = gantt_day(None, &ah_night.tasks, 0, SimTime::at(1, 1, 0));
    let d1_night = gantt_day(None, &ah_night.tasks, 1, SimTime::at(1, 1, 0));
    assert_eq!(
        spans(&d0_night.tasks),
        vec![(1435.0, 1440.0, BarKind::AwaitingPartners)]
    );
    assert_eq!(
        spans(&d1_night.tasks),
        vec![(0.0, 10.0, BarKind::AwaitingPartners)]
    );
    assert_eq!(
        day_summary(ah_night, 0, SimTime::at(1, 1, 0)).waiting_minutes,
        5.0
    );
    assert_eq!(
        day_summary(ah_night, 1, SimTime::at(1, 1, 0)).waiting_minutes,
        10.0
    );

    // 4) Echte Simulation in `mini` über Tag 1: Queue- und Partner-Wartephasen entstehen.
    let mut sim = mini(&reg);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 0, 0));

    let mut saw_queued = false;
    let mut saw_waiting = false;
    let mut linked = 0usize;
    for hist in history.agents.values() {
        let gantt = gantt_day(None, &hist.tasks, 0, sim.now());
        for bar in &gantt.tasks {
            if bar.kind == BarKind::Queued {
                saw_queued = true;
            }
            if bar.kind == BarKind::AwaitingPartners {
                saw_waiting = true;
            }
            if let Some(idx) = bar.task
                && decision_for_task(&hist.decisions, &hist.tasks[idx]).is_some()
            {
                linked += 1;
            }
        }
    }
    assert!(saw_queued, "Tag 1 in mini sollte Queued-Balken enthalten");
    assert!(
        saw_waiting,
        "Tag 1 in mini sollte AwaitingPartners-Balken enthalten"
    );
    assert!(linked > 0);
}

#[test]
fn inventory_overview_and_unpaid_highlighting() {
    use city_core::Money;
    use city_sim::{ItemStatus, Items};

    let reg = registry();
    let mut sim = mini(&reg);
    let mut saw_unpaid_snapshot = false;

    for minute in 0..SimTime::TICKS_PER_DAY / SimTime::TICKS_PER_MINUTE {
        sim.run_until(
            SimTime::from_ticks(minute * SimTime::TICKS_PER_MINUTE),
            false,
        );
        let has_unpaid = sim
            .world()
            .resource::<Items>()
            .iter()
            .any(|(_, item)| matches!(item.status, ItemStatus::Unpaid { .. }));
        if has_unpaid {
            saw_unpaid_snapshot = true;
            break;
        }
    }
    assert!(
        saw_unpaid_snapshot,
        "Auf Tag 1 sollte mindestens ein Bewohner vor dem Bezahlen unbezahlte Ware tragen"
    );

    let rows = agent_rows(&sim, &reg);
    let unpaid_rows: Vec<_> = rows.iter().filter(|r| r.unpaid_qty > 0).collect();
    assert!(!unpaid_rows.is_empty());
    for r in &unpaid_rows {
        assert!(r.bag_qty >= r.unpaid_qty);
        assert!(r.unpaid_summary.is_some());
    }

    let filter = AgentFilter {
        unpaid_only: true,
        ..Default::default()
    };
    let filtered: Vec<_> = rows.iter().filter(|r| filter.matches(r)).collect();
    assert_eq!(filtered.len(), unpaid_rows.len());

    let detail = agent_detail(&sim, &reg, unpaid_rows[0].id).unwrap();
    assert!(
        detail
            .bag
            .iter()
            .any(|item| item.unpaid.is_some() && item.status_label == "unbezahlt")
    );

    let inv = inventory_overview(&sim, &reg);
    assert!(inv.unpaid_posts > 0);
    assert!(inv.unpaid_qty > 0);
    assert!(inv.unpaid_value > Money::ZERO);
    assert!(!inv.agents.is_empty());
    assert!(inv.agents[0].unpaid_qty > 0);
    assert_eq!(
        inv.agents[0].items,
        agent_bag(&sim, &reg, inv.agents[0].agent)
    );
    assert!(inv.businesses.iter().any(|b| b.business == "mini/bakery"));
    assert!(inv.businesses.iter().any(|b| b.business == "mini/kiosk"));
    assert!(
        inv.businesses
            .iter()
            .any(|b| b.total_unpaid_carried > 0 && !b.unpaid_carried_by_good.is_empty())
    );
    assert_eq!(inv.all_items.len(), inv.total_items);
    assert_eq!(
        inv.total_items,
        sim.world().resource::<Items>().iter().count()
    );
    assert_eq!(
        inv.total_qty,
        inv.all_items.iter().map(|i| i.qty).sum::<u32>()
    );

    assert!(inv.businesses.iter().any(|b| !b.displays.is_empty()));
    for biz in &inv.businesses {
        let display_sum: u32 = biz.displays.iter().map(|d| d.total_qty).sum();
        assert_eq!(biz.total_in_displays, display_sum);
        assert_eq!(
            biz.stock_by_good.values().sum::<u32>(),
            biz.total_in_displays
        );
        for disp in &biz.displays {
            for item in &disp.items {
                assert_eq!(item.status_label, "Bestand");
            }
        }
    }

    // Im Laufe von Tag 1 landet zurückgelegte Ware in der Auslage (`ItemStatus::Owned`
    // eines Betriebs -> Status-Label „Bestand“, nicht „bezahlt“, Issue #96 #2/#8).
    let mut saw_display_stock = inv.businesses.iter().any(|b| b.total_in_displays > 0);
    if !saw_display_stock {
        let start_min = sim.now().ticks() / SimTime::TICKS_PER_MINUTE;
        for minute in (start_min + 1)..=SimTime::TICKS_PER_DAY / SimTime::TICKS_PER_MINUTE {
            sim.run_until(
                SimTime::from_ticks(minute * SimTime::TICKS_PER_MINUTE),
                false,
            );
            let has_display_item = sim.world().resource::<Items>().iter().any(|(_, item)| {
                matches!(item.location, city_sim::ItemLocation::InObject { .. })
                    && matches!(item.owner, Some(city_sim::AccountId::Business(_)))
            });
            if has_display_item {
                let stock_inv = inventory_overview(&sim, &reg);
                for biz in &stock_inv.businesses {
                    let display_sum: u32 = biz.displays.iter().map(|d| d.total_qty).sum();
                    assert_eq!(biz.total_in_displays, display_sum);
                    assert_eq!(
                        biz.stock_by_good.values().sum::<u32>(),
                        biz.total_in_displays
                    );
                    for disp in &biz.displays {
                        for item in &disp.items {
                            saw_display_stock = true;
                            assert_eq!(item.status_label, "Bestand");
                        }
                    }
                }
                break;
            }
        }
    }
    assert!(
        saw_display_stock,
        "Im Laufe von Tag 1 sollte mindestens einmal Auslagenbestand im Betrieb liegen"
    );

    // Am Ende von Tag 1: Auslagenbestand-Summen und Kühlschrank-Labels prüfen (Issue #96 #2/#8).
    sim.run_until(SimTime::at(1, 0, 0), false);
    let end_inv = inventory_overview(&sim, &reg);
    assert!(end_inv.total_fridges > 0);
    assert!(end_inv.businesses.iter().any(|b| !b.displays.is_empty()));
    for biz in &end_inv.businesses {
        let display_sum: u32 = biz.displays.iter().map(|d| d.total_qty).sum();
        assert_eq!(biz.total_in_displays, display_sum);
        assert_eq!(
            biz.stock_by_good.values().sum::<u32>(),
            biz.total_in_displays
        );
        for disp in &biz.displays {
            for item in &disp.items {
                assert_eq!(item.status_label, "Bestand");
            }
        }
    }
    for obj in &end_inv.objects {
        for item in &obj.items {
            assert_eq!(item.status_label, "bezahlt");
        }
    }
}

#[test]
fn goods_counters_daily_and_total_summary() {
    use city_core::Money;
    use city_sim::{GoodsCounters, Items, ReturnCause};

    let reg = registry();
    let mut sim = mini(&reg);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 12, 0));

    // 1) Tageswechsel-Schnappschuss gegen unabhängigen Lauf bei `at(1, 0, 0)` prüfen.
    let mut ref_sim = mini(&reg);
    ref_sim.run_until(SimTime::at(1, 0, 0), false);
    assert_eq!(
        history.goods_at_day_start.get(&1),
        Some(ref_sim.world().resource::<Items>().counters()),
        "goods_at_day_start[1] muss exakt dem Stand um 00:00 an Tag 2 entsprechen"
    );

    // 2) Live-Zweig mitten an Tag 2 (`day == sim.now().day()`).
    let d1_mid = goods_counters_for_day(&history, &sim, &reg, 1);
    let d1_expected = goods_counters_diff(
        &history.goods_at_day_start[&1],
        sim.world().resource::<Items>().counters(),
        &sim,
        &reg,
    );
    assert_eq!(d1_mid, d1_expected);
    assert!(d1_mid.total_sold > 0);
    assert!(d1_mid.total_revenue > Money::ZERO);

    // 3) Weiter bis Ende Tag 2: Abgeschlossene Tage vs. Gesamt.
    history.advance(&mut sim, SimTime::at(2, 0, 0));
    let d0 = goods_counters_for_day(&history, &sim, &reg, 0);
    let d1 = goods_counters_for_day(&history, &sim, &reg, 1);
    let total = goods_counters_total(&sim, &reg);

    assert!(d0.total_sold > 0);
    assert!(d0.total_revenue > Money::ZERO);
    assert!(d0.total_consumed > 0);
    assert!(d1.total_sold >= d1_mid.total_sold);
    assert_eq!(d0.total_sold + d1.total_sold, total.total_sold);
    assert_eq!(
        Money::from_cents(d0.total_revenue.cents() + d1.total_revenue.cents()),
        total.total_revenue
    );
    assert!(
        total.conservation_gaps.is_empty(),
        "Waren-Erhaltung verletzt: {:?}",
        total.conservation_gaps
    );
    assert_eq!(total.ownerless, 0);

    // 4) `returns_by_cause` und `safety_net` mit handgebauten `GoodsCounters`.
    let before = GoodsCounters::default();
    let mut after = GoodsCounters::default();
    after.returned.insert(
        (
            "bread".into(),
            ReturnCause::Aborted(AbortReason::Impatience),
        ),
        2,
    );
    after
        .returned
        .insert(("snack".into(), ReturnCause::TaskEnded), 1);
    let diff = goods_counters_diff(&before, &after, &sim, &reg);
    assert_eq!(diff.total_returned, 3);
    assert_eq!(diff.returns_by_cause.get("Ungeduld"), Some(&2));
    assert_eq!(
        diff.returns_by_cause.get("Task ohne Bezahlung beendet"),
        Some(&1)
    );
    let impatience = diff
        .returns
        .iter()
        .find(|r| r.good == "bread")
        .expect("bread-Rückgabe vorhanden");
    assert_eq!(impatience.qty, 2);
    assert!(!impatience.safety_net);
    let safety = diff
        .returns
        .iter()
        .find(|r| r.good == "snack")
        .expect("snack-Rückgabe vorhanden");
    assert_eq!(safety.qty, 1);
    assert!(safety.safety_net);
}

/// Mit einem Fokus im Szenario zeigt der Monitor alle im Haus in LOD 0, in
/// Liste, Steckbrief und Summenzeile, bis die Zeit schneller läuft. Ohne
/// Intents bleiben alle in LOD 2.
#[test]
fn monitor_zeigt_stufe() {
    let registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.intents = vec![
        ScenarioIntent::Focus {
            at: "1 04:00".into(),
            place: "a_flat_5_living".into(),
        },
        ScenarioIntent::TimeScale {
            at: "1 04:10".into(),
            scale: TimeScale::X5,
        },
    ];
    let mut sim = build_world(&registry, &scenario).unwrap();
    let mut history = History::start(&mut sim);
    let full = |rows: &[AgentRow]| rows.iter().filter(|r| r.lod == LodLevel::Full).count();

    history.advance(&mut sim, SimTime::at(0, 4, 0));
    assert_eq!(full(&agent_rows(&sim, &registry)), 0);
    history.advance(&mut sim, SimTime::at(0, 4, 5));
    let rows = agent_rows(&sim, &registry);
    let focused = (rows.iter()).find(|r| r.place.starts_with("a_flat_5"));
    let building = focused.unwrap().building.clone();
    let inside = rows.iter().filter(|r| r.building == building).count();
    assert!(inside > 0 && inside < rows.len());
    for row in &rows {
        // Nachts ist niemand auf der Straße.
        assert_eq!(
            row.lod == LodLevel::Full,
            row.building == building,
            "{row:?}"
        );
        let detail = agent_detail(&sim, &registry, row.id).unwrap();
        assert_eq!(detail.lod, row.lod);
    }
    let summary = format!("LOD 0: {inside} · LOD 2: {}", rows.len() - inside);
    assert_eq!(lod_summary(&rows), summary);
    history.advance(&mut sim, SimTime::at(0, 4, 11));
    assert_eq!(full(&agent_rows(&sim, &registry)), 0);

    scenario.intents.clear();
    let mut plain = build_world(&registry, &scenario).unwrap();
    History::start(&mut plain).advance(&mut plain, SimTime::at(0, 4, 5));
    assert_eq!(full(&agent_rows(&plain, &registry)), 0);
    assert!(plain.schedule_runs() < 1_000 && sim.schedule_runs() > 1_200);
}

/// Der Spieler zieht zur Startzeit ein, der Verlauf reicht bis zum ersten Tag zurück, und
/// die Welt ist dieselbe wie auf dem Startweg der übrigen Programme.
#[test]
fn spieler_zieht_spaeter_ein() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/start/schichtbeginn.ron"
    );
    let scenario = ScenarioDef::load(path).unwrap();
    let registry = registry();
    let mut sim = build_world(&registry, &scenario).unwrap();
    assert_eq!(sim.player(), None);
    let mut history = History::start(&mut sim);
    run_up(&mut sim, &mut history, &registry, &scenario).unwrap();
    let at = scenario.start_time().unwrap().unwrap();
    assert_eq!(sim.now(), at);
    assert!(sim.player().is_some());
    assert!(history.goods_at_day_start.contains_key(&1));

    let mut other = SimWorld::new(scenario.seed, &registry);
    other.populate_district(&registry, "mini").unwrap();
    let player = scenario.player.as_ref().unwrap();
    let mut lines = 0;
    other
        .run_to_entry(&registry, "mini", player, at, |_| lines += 1)
        .unwrap();
    assert_eq!(lines, 2);
    assert_eq!(sim.state_hash(), other.state_hash());
}

/// Der Monitor zeigt die Festhänger und die Zahl der Wege, bei mehr als 0 mit
/// Bewohner, Ort, Zeit und Grund des letzten (Issue #121). Ging noch niemand
/// als Körper, zeigt er keine 0.
#[test]
fn monitor_zeigt_festhaenger() {
    let registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.intents = vec![ScenarioIntent::Focus {
        at: "1 06:00".into(),
        place: "a_flat_5_living".into(),
    }];
    let mut sim = build_world(&registry, &scenario).unwrap();
    assert_eq!(stuck_summary(&sim, &sim.nav_stats()), "Festhänger: –");
    History::start(&mut sim).advance(&mut sim, SimTime::at(0, 7, 0));
    let stats = sim.nav_stats();
    let walks = stats.edges + stats.inner;
    assert!(stats.edges > 0);
    let expected = format!("Festhänger: 0 · Wege {walks}");
    assert_eq!(stuck_summary(&sim, &stats), expected);

    let who = agent_rows(&sim, &registry).remove(0);
    let layout = registry.district_layout("mini").unwrap();
    let stats = NavStats {
        fallbacks: 1,
        late: 1,
        last_stuck: Some(Stuck {
            at: SimTime::at(1, 7, 30),
            agent: who.id,
            place: layout.place_id("bakehouse").unwrap(),
            kind: StuckKind::Late,
        }),
        ..stats
    };
    let expected = format!(
        "Festhänger: 2 · Wege {walks} · zuletzt {} in bakehouse, {}: zu spät",
        who.name,
        SimTime::at(1, 7, 30)
    );
    assert_eq!(stuck_summary(&sim, &stats), expected);
}

/// Intents und Kopien des Viertels zusammen lehnt der Monitor ab.
#[test]
fn intents_with_copies_are_rejected() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.copies = 2;
    scenario.apply(&mut registry).unwrap();
    assert!(build_world(&registry, &scenario).is_ok());
    scenario.intents = vec![ScenarioIntent::TimeScale {
        at: "1 04:00".into(),
        scale: TimeScale::X5,
    }];
    let error = build_world(&registry, &scenario).err().unwrap();
    assert!(error.contains("nur mit einem Viertel"), "{error}");
}
