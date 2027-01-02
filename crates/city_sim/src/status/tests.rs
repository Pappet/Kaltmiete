use super::*;
use crate::climate::{PlaceClimate, RoomClimate};
use crate::components::Needs;
use crate::needs::NeedModifiers;
use crate::objects::InteractionContext;
use crate::objects::InteractionError;
use crate::test_support::{home_known, place, registry, set_needs};
use crate::world::SimWorld;
use city_content::{
    Actor, DurationSpec, ExecutionMode, GameDuration, IntensityDef, Interruptibility, StatusTrigger,
};
use city_core::rules::Condition;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;

/// Erkältung mit festen Werten, unabhängig vom Balancing im Content.
pub(super) fn cold() -> StatusEffectDef {
    StatusEffectDef {
        id: "cold".into(),
        name: "Erkältung".into(),
        cause: None,
        trigger: StatusTrigger::ColdExposure {
            below_c: 16.0,
            hours: 8.0,
            warm_from_c: 18.0,
            recovery: 0.5,
        },
        intensity: IntensityDef {
            start: 0.4,
            rise_cold: 0.05,
            fall_warm: 0.01,
            fall_warm_asleep: 0.015,
            min: 0.1,
        },
        end: StatusEnd::Duration {
            min_hours: 48.0,
            max_hours: 96.0,
            warm_percent: 125,
            asleep_percent: 25,
            working_percent: 50,
        },
        need_decay: [("energy".to_owned(), 1.5)].into(),
        utility_by_tag: BTreeMap::new(),
        duration_by_tag: BTreeMap::new(),
        work_quality: -0.3,
        sick_leave_from: Some(0.7),
    }
}

pub(super) fn registry_with_cold() -> Registry {
    let mut reg = registry();
    reg.status_effects.insert("cold".into(), cold());
    reg.validate().unwrap();
    reg
}

/// Leere Welt mit den Agenten 1 bis `n`.
fn world_with(n: u32) -> (SimWorld, Vec<Entity>) {
    let mut sim = SimWorld::new(1, &registry_with_cold());
    let agents = (1..=n).map(|i| sim.spawn_agent(AgentId(i))).collect();
    (sim, agents)
}

pub(super) fn active(sim: &SimWorld, entity: Entity, id: &str) -> Option<ActiveStatus> {
    sim.world()
        .get::<StatusEffects>(entity)?
        .active
        .get(id)
        .cloned()
}

#[test]
fn unknown_status_or_agent_changes_nothing() {
    let (mut sim, agents) = world_with(1);
    let base = sim.state_hash();
    assert!(!sim.set_status_for_test(AgentId(1), "seasick", 0.5));
    assert!(!sim.set_status_for_test(AgentId(99), "cold", 0.5));
    assert!(!end_status(sim.world_mut(), agents[0], "cold"));
    assert_eq!(sim.state_hash(), base);
    assert!(sim.drain_status_events().is_empty());
}

/// Beginn und Ende: Restdauer aus dem Content, Ereignisse mit Zeitstempel, die
/// höhere Intensität gewinnt, und nach dem Ende ist der Zustand wie zuvor.
#[test]
fn status_starts_once_keeps_the_higher_intensity_and_ends() {
    let (mut sim, agents) = world_with(1);
    let (agent, id) = (agents[0], AgentId(1));
    sim.run_until(SimTime(7), true);
    let base = sim.state_hash();

    assert!(sim.set_status_for_test(id, "exhaustion", 0.5));
    let started = active(&sim, agent, "exhaustion").unwrap();
    assert_eq!(
        started,
        ActiveStatus {
            intensity: 0.5,
            remaining: 6 * HOUR,
            since: SimTime(7),
            source: StatusSource::Test,
            sick_note: false,
            asleep: false,
        }
    );
    for (intensity, expected) in [(0.3, 0.5), (0.8, 0.8), (3.0, 1.0)] {
        assert!(set_status(
            sim.world_mut(),
            agent,
            "exhaustion",
            intensity,
            StatusSource::LowNeed
        ));
        assert_eq!(
            active(&sim, agent, "exhaustion").unwrap(),
            ActiveStatus {
                intensity: expected,
                ..started.clone()
            }
        );
    }

    assert!(end_status(sim.world_mut(), agent, "exhaustion"));
    assert!(!end_status(sim.world_mut(), agent, "exhaustion"));
    assert!(sim.world().get::<StatusEffects>(agent).is_none());
    // `Sleep` zieht keinen Zufall: Der Zustand ist genau der alte.
    assert_eq!(sim.state_hash(), base);
    let kinds: Vec<_> = sim
        .drain_status_events()
        .into_iter()
        .map(|e| (e.at, e.agent, e.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            (
                SimTime(7),
                id,
                StatusEventKind::Started {
                    status: "exhaustion".into(),
                    intensity: 0.5,
                    source: StatusSource::Test,
                }
            ),
            (
                SimTime(7),
                id,
                StatusEventKind::Ended {
                    status: "exhaustion".into(),
                    since: SimTime(7),
                }
            ),
        ]
    );
    assert!(sim.drain_status_events().is_empty());
}

/// Die gezogene Dauer liegt in 48–96 h, streut und hängt nur von Seed und
/// Agent ab.
#[test]
fn duration_is_drawn_from_the_agent_rng() {
    let draw = || {
        let (mut sim, agents) = world_with(200);
        agents
            .iter()
            .map(|&agent| {
                assert!(set_status(
                    sim.world_mut(),
                    agent,
                    "cold",
                    0.4,
                    StatusSource::Cold(PlaceId(0))
                ));
                active(&sim, agent, "cold").unwrap().remaining
            })
            .collect::<Vec<u64>>()
    };
    let drawn = draw();
    assert!(
        drawn.iter().all(|t| (48 * HOUR..=96 * HOUR).contains(t)),
        "{drawn:?}"
    );
    let (min, max) = (drawn.iter().min().unwrap(), drawn.iter().max().unwrap());
    assert!(*min < 52 * HOUR && *max > 92 * HOUR, "{min}..{max}");
    assert_eq!(draw(), drawn);
}

/// Ein Effekt beginnt mit leerem Auslösezähler; andere Zähler bleiben, auch
/// über das Ende hinaus.
#[test]
fn start_resets_only_its_own_trigger_progress() {
    let (mut sim, agents) = world_with(1);
    let agent = agents[0];
    let progress = TriggerProgress {
        ticks: 600,
        sampled: true,
    };
    sim.world_mut().entity_mut(agent).insert(StatusEffects {
        active: BTreeMap::new(),
        progress: [
            ("cold".to_owned(), progress),
            ("exhaustion".to_owned(), progress),
        ]
        .into(),
    });
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.4));
    assert!(end_status(sim.world_mut(), agent, "cold"));
    let effects = sim.world().get::<StatusEffects>(agent).unwrap();
    assert!(effects.active.is_empty());
    assert_eq!(
        effects.progress,
        [("exhaustion".to_owned(), progress)].into()
    );
}

/// Wer beim Beginn schläft, beginnt mit der Stichprobe „schläft“.
#[test]
fn start_samples_sleep() {
    let (mut sim, agents) = world_with(1);
    let agent = agents[0];
    let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
    sim.start_interaction_with_duration(
        agent,
        bed,
        "bed.sleep",
        InteractionContext::npc(true, false),
        Some(HOUR),
    )
    .unwrap();
    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
    assert!(active(&sim, agent, "exhaustion").unwrap().asleep);
}

/// Jede Änderung an Status-Effekten, Zählern und Krankheitstagen ändert den
/// Hash; leere Komponenten und die Zeitleiste ändern ihn nicht.
#[test]
fn status_state_is_hashed() {
    let (mut sim, agents) = world_with(2);
    let agent = agents[0];
    let empty = sim.state_hash();
    sim.world_mut()
        .entity_mut(agent)
        .insert((StatusEffects::default(), SickLeave::default()));
    assert_eq!(sim.state_hash(), empty, "leer wie fehlend");

    let effects = StatusEffects {
        active: [(
            "cold".to_owned(),
            ActiveStatus {
                intensity: 0.4,
                remaining: 1000,
                since: SimTime(5),
                source: StatusSource::Cold(PlaceId(1)),
                sick_note: false,
                asleep: false,
            },
        )]
        .into(),
        progress: [(
            "exhaustion".to_owned(),
            TriggerProgress {
                ticks: 600,
                sampled: false,
            },
        )]
        .into(),
    };
    sim.world_mut()
        .entity_mut(agent)
        .insert((effects.clone(), SickLeave { days: [3].into() }));
    let base = sim.state_hash();
    assert_ne!(base, empty);

    type Change = fn(&mut StatusEffects);
    fn cold(e: &mut StatusEffects) -> &mut ActiveStatus {
        e.active.get_mut("cold").unwrap()
    }
    fn progress(e: &mut StatusEffects) -> &mut TriggerProgress {
        e.progress.get_mut("exhaustion").unwrap()
    }
    let changes: [(&str, Change); 14] = [
        ("Intensität", |e| cold(e).intensity = 0.5),
        ("Restdauer", |e| cold(e).remaining -= 1),
        ("Beginn", |e| cold(e).since = SimTime(6)),
        ("Raum der Quelle", |e| {
            cold(e).source = StatusSource::Cold(PlaceId(2));
        }),
        ("Quelle Bedürfnis", |e| {
            cold(e).source = StatusSource::LowNeed;
        }),
        ("Quelle Objekt", |e| {
            cold(e).source = StatusSource::Interaction(ObjectId(1));
        }),
        ("Krankmeldung", |e| cold(e).sick_note = true),
        ("Schlaf", |e| cold(e).asleep = true),
        ("Art", |e| {
            let a = e.active.remove("cold").unwrap();
            e.active.insert("exhaustion".into(), a);
        }),
        ("Effekt weg", |e| e.active.clear()),
        ("Zähler", |e| progress(e).ticks += 600),
        ("Stichprobe", |e| progress(e).sampled = true),
        ("Art des Zählers", |e| {
            let p = e.progress.remove("exhaustion").unwrap();
            e.progress.insert("cold".into(), p);
        }),
        ("Zähler weg", |e| e.progress.clear()),
    ];
    let mut seen = BTreeSet::from([base]);
    for (what, change) in changes {
        let mut changed = effects.clone();
        change(&mut changed);
        sim.world_mut().entity_mut(agent).insert(changed);
        assert!(seen.insert(sim.state_hash()), "{what}");
    }
    sim.world_mut().entity_mut(agent).insert(effects.clone());
    assert_eq!(sim.state_hash(), base);

    for days in [vec![], vec![4], vec![3, 4]] {
        sim.world_mut().entity_mut(agent).insert(SickLeave {
            days: days.iter().copied().collect(),
        });
        assert!(seen.insert(sim.state_hash()), "Krankheitstage {days:?}");
    }
    // Derselbe Zustand bei einem anderen Agenten.
    sim.world_mut()
        .entity_mut(agent)
        .remove::<(StatusEffects, SickLeave)>();
    sim.world_mut()
        .entity_mut(agents[1])
        .insert((effects, SickLeave { days: [3].into() }));
    assert!(seen.insert(sim.state_hash()), "anderer Agent");

    let before = sim.state_hash();
    sim.world_mut().resource_mut::<StatusEvents>().push(
        SimTime(0),
        AgentId(1),
        StatusEventKind::SickNote {
            day: 3,
            intensity: 0.8,
        },
    );
    assert_eq!(sim.state_hash(), before, "Zeitleiste");
}

#[test]
fn event_buffer_is_capped() {
    let mut events = StatusEvents::default();
    for i in 0..STATUS_EVENTS_CAP as u64 + 3 {
        events.push(
            SimTime(i),
            AgentId(1),
            StatusEventKind::SickNote {
                day: i,
                intensity: 1.0,
            },
        );
    }
    assert_eq!(events.0.len(), STATUS_EVENTS_CAP);
    assert_eq!(events.0.front().unwrap().at, SimTime(3));
}

// ---------------------------------------------------------------------------
// Interaktionsvertrag: `HasStatus` und `SetStatus`
// ---------------------------------------------------------------------------

/// Test-Interaktion am Bett: nur mit Erschöpfung, danach Erkältung mit 0,6.
const REMEDY: &str = "test.remedy";

fn remedy_registry() -> Registry {
    let mut reg = registry_with_cold();
    reg.insert_interaction(Interaction {
        id: REMEDY.into(),
        name: "Hausmittel".into(),
        tags: vec!["eat".into()],
        actors: vec![Actor {
            slot: "sleep".into(),
            or_slots: Vec::new(),
            animation: "test".into(),
        }],
        conditions: vec![Condition::HasStatus("exhaustion".into())],
        duration: DurationSpec::Fixed(GameDuration::Minutes(30)),
        per_item: None,
        modes: vec![ExecutionMode::Npc],
        interruptible: Interruptibility::Priority(40),
        effects: vec![Effect::SetStatus {
            status: "cold".into(),
            intensity: 0.6,
        }],
        advertises: [("hunger".to_owned(), 80)].into(),
        ends_before_work: false,
        wake_below: BTreeMap::new(),
        autopilot_wakes_below: BTreeMap::new(),
    })
    .unwrap();
    let bed = reg.objects.get_mut("bed").unwrap();
    bed.interactions.push(REMEDY.into());
    reg.load_tasks_str(
        r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.remedy_task",
            name: "Hausmittel zu Hause",
            bind_at_start: { "home": Home },
            advertises: { "hunger": 80 },
            allowed_in: ["eat"],
            steps: [ Interact(id: "test.remedy", at: "$home") ],
            max_duration: Hours(1),
        ),
    ],
)
"#,
    )
    .unwrap();
    reg.validate().unwrap();
    reg
}

/// `HasStatus` sperrt den Start ohne den Effekt; `SetStatus` wirkt genau am
/// Ende, mit dem Objekt als Quelle, im vollen Lauf wie im Ereignissprung.
#[test]
fn has_status_gates_the_start_and_set_status_applies_at_the_end() {
    let reg = remedy_registry();
    let run = |fast_path: bool| {
        let mut sim = SimWorld::new(1, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let bed = sim.spawn_object(ObjectId(9), "bed", PlaceId(0)).unwrap();
        let ctx = InteractionContext::npc(true, false);
        assert!(sim.set_status_for_test(AgentId(1), "cold", 0.4));
        assert_eq!(
            sim.start_interaction(agent, bed, REMEDY, ctx),
            Err(InteractionError::ConditionFailed(Condition::HasStatus(
                "exhaustion".into()
            ))),
            "ein anderer Effekt genügt nicht"
        );
        assert!(end_status(sim.world_mut(), agent, "cold"));
        assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
        let ends_at = sim.start_interaction(agent, bed, REMEDY, ctx).unwrap();
        sim.run_until(ends_at, fast_path);
        assert_eq!(active(&sim, agent, "cold"), None, "nicht vor dem Ende");
        sim.run_until(ends_at + 1, fast_path);
        let cold = active(&sim, agent, "cold").unwrap();
        assert_eq!(
            (cold.intensity, cold.since, cold.source, cold.asleep),
            (0.6, ends_at, StatusSource::Interaction(ObjectId(9)), false)
        );
        assert!((48 * HOUR..=96 * HOUR).contains(&cold.remaining));
        assert!(active(&sim, agent, "exhaustion").is_some());
        sim.state_hash()
    };
    assert_eq!(run(true), run(false));
}

/// Eine abgebrochene Interaktion setzt keinen Effekt.
#[test]
fn cancelled_interaction_sets_no_status() {
    let mut sim = SimWorld::new(1, &remedy_registry());
    let agent = sim.spawn_agent(AgentId(1));
    let bed = sim.spawn_object(ObjectId(9), "bed", PlaceId(0)).unwrap();
    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
    let ctx = InteractionContext::npc(true, false);
    let ends_at = sim.start_interaction(agent, bed, REMEDY, ctx).unwrap();
    sim.run_until(SimTime(ends_at.ticks() - 10), true);
    crate::objects::cancel_interaction(sim.world_mut(), AgentId(1), agent);
    crate::queues::settle_queues(sim.world_mut());
    sim.run_until(ends_at + 10, true);
    assert_eq!(active(&sim, agent, "cold"), None);
}

/// Die Aktionswahl sieht die Effekte des Agenten: Eine Interaktion mit
/// `HasStatus` ist nur mit dem Effekt Kandidat, einzeln und als Schritt eines
/// Tasks.
#[test]
fn has_status_filters_candidates() {
    let mut sim = SimWorld::new(1, &remedy_registry());
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(9), "bed", living).unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("hunger", 10.0)]);
    let offered = |sim: &SimWorld| -> BTreeSet<String> {
        crate::ai::candidates_for_test(sim.world(), AgentId(1))
            .into_iter()
            .map(|c| c.task_id)
            .filter(|id| id.starts_with(REMEDY))
            .collect()
    };
    assert_eq!(offered(&sim), BTreeSet::new());
    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
    assert_eq!(
        offered(&sim),
        [REMEDY.to_owned(), "test.remedy_task".to_owned()].into()
    );
}

// ---------------------------------------------------------------------------
// Wirkung auf die Abbauraten
// ---------------------------------------------------------------------------

/// Raum mit fester Temperatur (Wärmeverlust 0, keine Heizung).
pub(super) fn fixed_room(sim: &mut SimWorld, key: &str, temp: f32) -> PlaceId {
    let p = place(sim, key);
    sim.world_mut()
        .resource_mut::<RoomClimate>()
        .set_temperature(
            p,
            PlaceClimate {
                indoor: true,
                heat_loss_per_hour: 0.0,
                temp,
            },
        );
    p
}

/// Agent ohne Rolle an `at`: Er entscheidet nichts, seine Bedürfnisse sinken
/// nur.
pub(super) fn idle_at(sim: &mut SimWorld, id: u32, at: PlaceId) -> Entity {
    let agent = sim.spawn_agent(AgentId(id));
    sim.place_agent(agent, at, crate::ai::KnownPlaces::default());
    agent
}

pub(super) fn need(sim: &SimWorld, agent: Entity, id: &str) -> f32 {
    sim.needs_now(agent).unwrap().values[id]
}

/// Agenten 1 bis `n` im Wohnraum mit der festen Temperatur `temp`.
pub(super) fn room_with(n: u32, temp: f32) -> (SimWorld, Vec<Entity>) {
    let mut sim = SimWorld::new(1, &registry_with_cold());
    let room = fixed_room(&mut sim, "apt_1_living", temp);
    let agents = (1..=n).map(|i| idle_at(&mut sim, i, room)).collect();
    (sim, agents)
}

/// Mit Erkältung sinkt die Energie um 4 · 1,5 = 6 je Stunde. Beginn und Ende
/// liegen auf krummen Ticks und ändern den Wert zu diesem Zeitpunkt nicht, auch
/// nicht zusammen mit dem Komfort-Abbau aus dem Raumklima. Zwei Effekte
/// multiplizieren sich.
#[test]
fn need_decay_changes_the_rate_exactly_at_start_and_end() {
    let mut reg = registry_with_cold();
    reg.status_effects
        .get_mut("exhaustion")
        .unwrap()
        .need_decay
        .insert("energy".into(), 2.0);
    let (start, both, end) = (
        SimTime::at(0, 1, 0) + 7,
        SimTime::at(0, 3, 2) + 11,
        SimTime::at(0, 5, 4) + 13,
    );
    let hours = |from: SimTime, to: SimTime| (to - from) as f32 / HOUR as f32;
    for temp in [21.0, 17.0] {
        let run = |step: Option<u64>, fast: bool| {
            let mut sim = SimWorld::new(1, &reg);
            let room = fixed_room(&mut sim, "apt_1_living", temp);
            let agent = idle_at(&mut sim, 1, room);
            set_needs(&mut sim, agent, &[("energy", 90.0), ("comfort", 70.0)]);
            // In einem Zug oder in vielen kurzen Läufen.
            let run_to = |sim: &mut SimWorld, to: SimTime| {
                while let Some(step) = step.filter(|s| sim.now() + *s < to) {
                    sim.run_until(sim.now() + step, fast);
                }
                sim.run_until(to, fast);
            };
            let mut change = |to: SimTime, change: &dyn Fn(&mut SimWorld)| {
                run_to(&mut sim, to);
                let before = sim.needs_now(agent).unwrap();
                change(&mut sim);
                let stored = sim.world().get::<Needs>(agent).unwrap().clone();
                assert_eq!(stored.updated_at, to, "bis zum Wechsel fortgeschrieben");
                assert_eq!(stored.values, before.values);
                assert_eq!(sim.needs_now(agent).unwrap().values, before.values);
                before.values
            };
            let id = AgentId(1);
            let at_start = change(start, &|sim| {
                assert!(sim.set_status_for_test(id, "cold", 0.4));
            });
            let at_both = change(both, &|sim| {
                assert!(sim.set_status_for_test(id, "exhaustion", 1.0));
            });
            let at_end = change(end, &|sim| {
                assert!(end_status(sim.world_mut(), agent, "cold"));
                assert!(end_status(sim.world_mut(), agent, "exhaustion"));
            });
            run_to(&mut sim, SimTime::at(0, 7, 0));
            let last = sim.needs_now(agent).unwrap().values;
            let (a, b, c) = (
                hours(SimTime(0), start),
                hours(start, both),
                hours(both, end),
            );
            let d = hours(end, SimTime::at(0, 7, 0));
            for (values, expected) in [
                (&at_start, 90.0 - 4.0 * a),
                (&at_both, 90.0 - 4.0 * a - 6.0 * b),
                (&at_end, 90.0 - 4.0 * a - 6.0 * b - 12.0 * c),
                (&last, 90.0 - 4.0 * a - 6.0 * b - 12.0 * c - 4.0 * d),
            ] {
                let energy = values["energy"];
                assert!(
                    (energy - expected).abs() < 1e-3,
                    "{energy} statt {expected}"
                );
            }
            // Das Raumklima wirkt daneben unverändert weiter.
            let cool = if temp < 18.0 {
                reg.balance.climate.comfort.cool_decay_per_hour
            } else {
                0.0
            };
            let comfort = last["comfort"];
            assert!((comfort - (70.0 - 7.0 * cool)).abs() < 1e-3, "{comfort}");
            let mods = &sim.world().get::<NeedModifiers>(agent).unwrap().0;
            assert_eq!(mods.contains_key(&ModifierSource::RoomClimate), temp < 18.0);
            assert!(!mods.contains_key(&ModifierSource::StatusEffects));
            sim.state_hash()
        };
        let once = run(None, true);
        assert_eq!(run(None, false), once, "voller Lauf");
        assert_eq!(run(Some(SimTime::NEEDS_PERIOD), true), once, "in Schritten");
        assert_eq!(run(Some(101), true), once, "in krummen Schritten");
    }
}

/// `SetStatus` am Ende einer Interaktion setzt die Abbaurate sofort, nicht
/// erst im nächsten Takt; ein Effekt mitten in einer laufenden Interaktion
/// verliert deren Gewinne nicht.
#[test]
fn status_changes_apply_between_two_samples() {
    let mut sim = SimWorld::new(1, &remedy_registry());
    let agent = sim.spawn_agent(AgentId(1));
    set_needs(&mut sim, agent, &[("energy", 50.0)]);
    let bed = sim.spawn_object(ObjectId(9), "bed", PlaceId(0)).unwrap();
    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
    sim.run_until(SimTime(7), true);
    let ctx = InteractionContext::npc(true, false);
    let ends_at = sim.start_interaction(agent, bed, REMEDY, ctx).unwrap();
    assert!(!ends_at.is_aligned(SimTime::NEEDS_PERIOD));
    sim.run_until(ends_at + 1, true);
    let at_end = sim.world().get::<Needs>(agent).unwrap().clone();
    assert_eq!(at_end.updated_at, ends_at);
    let modifiers = sim.world().get::<NeedModifiers>(agent).unwrap();
    assert_eq!(
        modifiers.0[&ModifierSource::StatusEffects],
        [("energy".to_owned(), RateModifier::factor(1.5))].into()
    );
    let to = ends_at + 100;
    sim.run_until(to, true);
    let expected = at_end.values["energy"] - 6.0 * 100.0 / HOUR as f32;
    assert!((need(&sim, agent, "energy") - expected).abs() < 1e-4);

    // Im Schlaf: +12 −6 je Stunde mit Erkältung, danach +12 −4.
    let before = need(&sim, agent, "energy");
    sim.start_interaction_with_duration(agent, bed, "bed.sleep", ctx, Some(4 * HOUR))
        .unwrap();
    sim.run_until(to + HOUR, true);
    let asleep = need(&sim, agent, "energy");
    assert!((asleep - before - 6.0).abs() < 1e-3, "{before} → {asleep}");
    assert!(end_status(sim.world_mut(), agent, "cold"));
    assert_eq!(need(&sim, agent, "energy"), asleep);
    sim.run_until(to + 2 * HOUR, true);
    let healthy = need(&sim, agent, "energy");
    assert!(
        (healthy - asleep - 8.0).abs() < 1e-3,
        "{asleep} → {healthy}"
    );
}

// ---------------------------------------------------------------------------
// Wirkung auf die Aktionswahl
// ---------------------------------------------------------------------------

/// Abnahme: Mit Erschöpfung zählt der Bedürfnisanteil von Schlaf doppelt. Der
/// Zuschlag steht im `DecisionLog` als eigener Teilscore, nur bei `sleep`; alle
/// übrigen Teilscores und Kandidaten bleiben gleich.
#[test]
fn exhaustion_doubles_the_need_score_of_sleep_only() {
    use crate::ai::CandidateScore;
    let is_sleep = |c: &CandidateScore| c.interaction_id == "bed.sleep";
    let mut sim = SimWorld::new(1, &registry_with_cold());
    sim.set_decision_logging(true);
    let living = place(&sim, "apt_1_living");
    for (id, ty) in [(1, "bed"), (2, "sofa"), (3, "tv"), (4, "faucet")] {
        sim.spawn_object(ObjectId(id), ty, living).unwrap();
    }
    let agent = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(agent, living, known);
    let tired = [("energy", 30.0), ("fun", 20.0), ("thirst", 30.0)];
    set_needs(&mut sim, agent, &tired);
    let candidates = |sim: &SimWorld| crate::ai::candidates_for_test(sim.world(), AgentId(1));
    let by_task = |list: Vec<CandidateScore>| -> BTreeMap<(String, ObjectId), CandidateScore> {
        list.into_iter()
            .map(|c| ((c.task_id.clone(), c.object_id), c))
            .collect()
    };

    let healthy = by_task(candidates(&sim));
    assert!(healthy.values().all(|c| c.status_bonus == 0.0));
    assert!(healthy.values().any(is_sleep));
    assert!(healthy.values().filter(|c| !is_sleep(c)).count() >= 2);
    // Eine Erkältung hat keinen Einfluss auf die Bewertung.
    assert!(sim.set_status_for_test(AgentId(1), "cold", 0.9));
    assert_eq!(by_task(candidates(&sim)), healthy);

    assert!(sim.set_status_for_test(AgentId(1), "exhaustion", 1.0));
    let exhausted = by_task(candidates(&sim));
    assert_eq!(
        exhausted.keys().collect::<Vec<_>>(),
        healthy.keys().collect::<Vec<_>>()
    );
    for (key, c) in &exhausted {
        let before = &healthy[key];
        let need_score: f32 = c.need_terms.iter().map(|t| t.score).sum();
        let expected = if is_sleep(c) { need_score } else { 0.0 };
        assert_eq!(c.status_bonus, expected, "{key:?}");
        assert_eq!(c.status_bonus > 0.0, is_sleep(c), "{key:?}");
        assert!((c.total - before.total - expected).abs() < 1e-3, "{key:?}");
        assert_eq!(
            CandidateScore {
                status_bonus: 0.0,
                total: before.total,
                ..c.clone()
            },
            *before,
            "{key:?}: nur Zuschlag und Summe ändern sich"
        );
    }

    // Dieselben Werte im Protokoll der Entscheidung.
    crate::test_support::decide_now(&mut sim, agent);
    let decision = sim.decision_log(agent).unwrap().latest().unwrap();
    let logged: Vec<_> = decision
        .candidates
        .iter()
        .map(|c| (is_sleep(c), c.status_bonus > 0.0))
        .collect();
    assert!(logged.contains(&(true, true)), "{logged:?}");
    assert!(logged.contains(&(false, false)), "{logged:?}");
    assert!(
        logged.iter().all(|&(sleep, bonus)| sleep == bonus),
        "{logged:?}"
    );
}

/// Bei mehreren Effekten multiplizieren sich die Faktoren je Tag; unter den
/// Tags eines Kandidaten zählt der größte.
#[test]
fn utility_factors_multiply_per_tag_and_the_largest_applies() {
    let mut reg = registry_with_cold();
    // `bed.sleep` hat die Tags `sleep` und `rest`.
    reg.status_effects.get_mut("cold").unwrap().utility_by_tag =
        [("sleep".to_owned(), 1.5), ("rest".to_owned(), 0.5)].into();
    let mut sim = SimWorld::new(1, &reg);
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(ObjectId(1), "bed", living).unwrap();
    let agent = sim.spawn_agent(AgentId(1));
    let known = home_known(&sim);
    sim.place_agent(agent, living, known);
    set_needs(&mut sim, agent, &[("energy", 30.0)]);
    assert_eq!(utility_factors(sim.world(), agent), BTreeMap::new());
    for status in ["cold", "exhaustion"] {
        assert!(sim.set_status_for_test(AgentId(1), status, 1.0));
    }
    assert_eq!(
        utility_factors(sim.world(), agent),
        [("sleep".to_owned(), 3.0), ("rest".to_owned(), 0.5)].into()
    );
    let candidates = crate::ai::candidates_for_test(sim.world(), AgentId(1));
    let sleep = candidates
        .iter()
        .find(|c| c.interaction_id == "bed.sleep")
        .unwrap();
    let need_score: f32 = sleep.need_terms.iter().map(|t| t.score).sum();
    assert_eq!(sleep.status_bonus, 2.0 * need_score);
}
