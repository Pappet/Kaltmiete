use crate::history::{History, SAMPLE_MINUTES, TaskBar};
use crate::views::*;
use city_content::Registry;
use city_core::{ObjectId, SimTime, Weekday};
use city_sim::ai::LOG_CAPACITY;
use city_sim::{AbortReason, BlockHardness, BlockKind, DayPlan, PlanBlock, SimWorld};
use std::path::PathBuf;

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
        interaction: "x.do".into(),
        object: ObjectId(1),
        start,
        arrived,
        end,
        aborted: None,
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

/// Der Monitor beobachtet nur: gleicher Hash wie ein Lauf ohne Monitor.
#[test]
fn monitor_does_not_change_the_simulation() {
    let registry = registry();
    let mut watched = mini(&registry);
    let mut plain = mini(&registry);
    let mut history = History::start(&mut watched);
    for end in [
        SimTime::at(0, 7, 3),
        SimTime::at(1, 0, 0),
        SimTime::at(2, 0, 0),
    ] {
        history.advance(&mut watched, end);
        plain.run_until(end, true);
        assert_eq!(watched.state_hash(), plain.state_hash(), "{end}");
    }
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

    let bakers = AgentFilter {
        role: Some("baker".into()),
        ..AgentFilter::default()
    };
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
}
