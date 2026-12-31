//! Zeitraffer des Spielers (Notiz 0059): Wann er von selbst endet, und dass Halt und
//! Zustand mit und ohne Ereignissprung, in jedem Tempo und nachgespielt gleich sind.
//!
//! Läufe über Wochen sind mit `debug_assertions` ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test zeitraffer

use city_content::{ObjectOverride, PlayerStartDef, Registry, ScenarioDef};
use city_core::geom::mm_to_world;
use city_core::{Intent, LapseGoal, Money, SimTime, TimeScale, Vec3};
use city_headless::replay::replay;
use city_headless::{NavMode, RunConfig, build_world};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayWriter};
use city_sim::SimWorld;
use city_sim::player::{Halt, HaltReason, MessageKind, PlayerPhase, Stop};
use city_sim::population::object_id;
use std::path::Path;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const BED: &str = "a_flat_2_bed";
const RADIATOR: &str = "a_flat_2_radiator";

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn scenario() -> ScenarioDef {
    ScenarioDef {
        player: Some(PlayerStartDef::default()),
        ..ScenarioDef::ad_hoc("mini", 1, 1)
    }
}

fn world(registry: &Registry, scenario: &ScenarioDef, nav: NavMode) -> SimWorld {
    let config = RunConfig {
        nav,
        ..RunConfig::from_scenario(scenario)
    };
    build_world(&config, registry).unwrap().0
}

fn begin(until: Option<SimTime>) -> Intent {
    Intent::SetLapse(Some(LapseGoal { until }))
}

fn sleep() -> Intent {
    Intent::ChooseInteraction {
        object: object_id("mini", BED),
        interaction: "bed.sleep".into(),
    }
}

/// Alle Bedürfnisse voll, dann die angegebenen Werte.
fn set_needs(sim: &mut SimWorld, registry: &Registry, values: &[(&str, f32)]) {
    let player = sim.player().unwrap();
    for need in registry.needs.keys() {
        assert!(sim.set_need_for_test(player, need, 100.0));
    }
    for (need, value) in values {
        assert!(sim.set_need_for_test(player, need, *value));
    }
}

/// Wie gerechnet wird: Tempo, Ticks je Bild und Ereignissprung.
#[derive(Clone, Copy, Debug)]
struct Pace {
    scale: Option<TimeScale>,
    ticks: u64,
    jump: bool,
}

/// 5×, 20× und 120× mit ihren Ticks je Bild und in einem Zug, je mit und ohne Sprung.
fn paces() -> impl Iterator<Item = Pace> {
    let at = [
        (Some(TimeScale::X5), 1),
        (Some(TimeScale::X20), 1),
        (Some(TimeScale::X120), 4),
        (Some(TimeScale::X120), 7),
        (None, u64::MAX / 2),
    ];
    at.into_iter()
        .flat_map(|(scale, ticks)| [true, false].map(|jump| Pace { scale, ticks, jump }))
}

/// Was mitten im Lauf von außen geschieht.
type Event<'a> = Option<(SimTime, &'a dyn Fn(&mut SimWorld))>;

/// Rechnet bis `target` oder zum Halt.
fn run(sim: &mut SimWorld, pace: Pace, mut event: Event, target: SimTime) -> Stop {
    while sim.now() < target {
        if let Some((_, act)) = event.take_if(|(at, _)| *at == sim.now()) {
            act(sim);
        }
        let stop = target.min(sim.now() + pace.ticks);
        let stop = event.map_or(stop, |(at, _)| stop.min(at));
        if sim.run_until_halt(stop, pace.jump) == Stop::Halt {
            return Stop::Halt;
        }
    }
    Stop::Reached
}

/// Ein Zeitraffer ab Mitternacht mit den Eingaben `intents` in jedem [`Pace`], danach ein
/// Tick bei 1×. Überall derselbe Halt und derselbe Hash.
fn everywhere(values: &[(&str, f32)], intents: &[Intent], event: Event, target: SimTime) -> Halt {
    let registry = registry();
    let start = world(&registry, &scenario(), NavMode::Off).snapshot();
    let mut first = None;
    for pace in paces() {
        let (mut sim, _) = SimWorld::restore(start.clone(), &registry, None).unwrap();
        set_needs(&mut sim, &registry, values);
        let scale = pace.scale.map(Intent::SetTimeScale);
        for intent in intents.iter().cloned().chain(scale) {
            sim.push_intent(sim.now(), intent).unwrap();
        }
        assert_eq!(run(&mut sim, pace, event, target), Stop::Halt, "{pace:?}");
        let halt = sim.last_halt().unwrap().clone();
        assert_eq!(halt.at, sim.now(), "{pace:?}");
        assert_eq!(sim.lapse(), None);
        let slow = Intent::SetTimeScale(TimeScale::X1);
        sim.push_intent(sim.now(), slow).unwrap();
        sim.step();
        let result = (halt, sim.state_hash());
        assert_eq!(*first.get_or_insert(result.clone()), result, "{pace:?}");
    }
    first.unwrap().0
}

fn time(at: SimTime) -> Halt {
    let reason = HaltReason::Time;
    Halt { at, reason }
}

/// Der Schlaf hält genau zur gestellten Zeit, früher wie später als das gezogene Ende,
/// auch zu ungeraden Ticks. Einen Tick danach ist er fertig.
#[test]
fn wecker_haelt_auf_den_tick() {
    let registry = registry();
    let natural = {
        let mut sim = world(&registry, &scenario(), NavMode::Off);
        sim.push_intent(sim.now(), sleep()).unwrap();
        sim.step();
        let ends = |sim: &SimWorld| sim.player_task().is_some();
        while ends(&sim) {
            sim.run_until(sim.now() + MINUTE, true);
        }
        sim.now().ticks()
    };
    assert!((7 * HOUR..8 * HOUR).contains(&natural));
    for until in [
        30 * MINUTE,
        2 * HOUR + 1,
        5 * HOUR + 777,
        8 * HOUR - 1,
        8 * HOUR,
    ] {
        for jump in [true, false] {
            let mut sim = world(&registry, &scenario(), NavMode::Off);
            set_needs(&mut sim, &registry, &[]);
            let until = SimTime(until);
            sim.push_intent(sim.now(), sleep()).unwrap();
            sim.push_intent(sim.now(), begin(Some(until))).unwrap();
            assert_eq!(sim.run_until_halt(until + HOUR, jump), Stop::Halt);
            assert_eq!(sim.last_halt(), Some(&time(until)));
            assert_eq!(sim.now(), until);
            assert!(sim.player_task().is_some());
            sim.step();
            assert_eq!(sim.player_task(), None, "{until:?}");
        }
    }
}

/// Endet der Zeitraffer vor dem Wecker, klingelt der trotzdem: Der Schlaf endet zur
/// gestellten Zeit, auch wenn der Ereignissprung darüber hinwegrechnet.
#[test]
fn wecker_gilt_ohne_zeitraffer() {
    let registry = registry();
    let alarm = SimTime(2 * HOUR + 777);
    let hashes = [true, false].map(|jump| {
        let mut sim = world(&registry, &scenario(), NavMode::Off);
        set_needs(&mut sim, &registry, &[]);
        for intent in [sleep(), begin(Some(alarm))] {
            sim.push_intent(sim.now(), intent).unwrap();
        }
        sim.run_until(SimTime(HOUR), jump);
        sim.push_intent(sim.now(), Intent::SetLapse(None)).unwrap();
        sim.run_until(alarm, jump);
        assert!(sim.lapse().is_none() && sim.player_task().is_some());
        sim.run_until(SimTime(3 * HOUR), jump);
        assert_eq!((sim.player_task(), sim.last_halt()), (None, None));
        sim.state_hash()
    });
    assert_eq!(hashes[0], hashes[1]);
}

/// Weiter als acht Stunden reicht der Schlaf nicht: Der Wecker klingelt an seinem Ende,
/// und das Ziel ist noch nicht erreicht.
#[test]
fn wecker_hoechstens_nach_acht_stunden() {
    let halt = everywhere(
        &[],
        &[sleep(), begin(Some(SimTime(9 * HOUR)))],
        None,
        SimTime(10 * HOUR),
    );
    // Im Tick des Endes wird der Task entfernt, danach sieht man es.
    let reason = HaltReason::InteractionEnded;
    let at = SimTime(8 * HOUR + 1);
    assert_eq!(halt, Halt { at, reason });
}

/// Schlaf mit Ziel in jedem Tempo.
#[test]
fn ziel() {
    let until = SimTime(3 * HOUR + 3);
    let intents = [sleep(), begin(Some(until))];
    let halt = everywhere(&[], &intents, None, SimTime(4 * HOUR));
    assert_eq!(halt, time(until));
}

/// Ein Bedürfnis beendet Warten und Schlafen; dort sinkt es langsamer.
#[test]
fn beduerfnis() {
    let need = |intents: &[Intent]| {
        let halt = everywhere(&[("bladder", 25.0)], intents, None, SimTime(7 * HOUR));
        let need = "bladder".to_owned();
        assert_eq!(halt.reason, HaltReason::Need { need });
        halt.at
    };
    let awake = need(&[begin(None)]);
    let asleep = need(&[sleep(), begin(Some(SimTime(7 * HOUR)))]);
    assert!(
        HOUR / 4 < awake.ticks() && awake < asleep,
        "{awake:?} {asleep:?}"
    );
}

/// Was beim Beginn schon kritisch ist, hält nicht, auch nicht bei null. Ein weiteres
/// schon.
#[test]
fn kritischer_beginn() {
    let until = SimTime(5 * HOUR);
    let goal = begin(Some(until));
    let hungry = ("hunger", 10.0);
    for intents in [vec![goal.clone()], vec![sleep(), goal.clone()]] {
        let halt = everywhere(&[hungry], &intents, None, until + 1);
        assert_eq!(halt, time(until));
    }
    let halt = everywhere(&[hungry, ("thirst", 40.0)], &[goal], None, until + 1);
    let need = "thirst".to_owned();
    assert_eq!(halt.reason, HaltReason::Need { need });
}

/// Zwischen zwei Ticks geändert, hält ein Bedürfnis im nächsten: Auch der Sprung prüft
/// den Stand von jetzt.
#[test]
fn beduerfnis_von_aussen() {
    let at = SimTime(HOUR + 11);
    let drop = |sim: &mut SimWorld| {
        let player = sim.player().unwrap();
        assert!(sim.set_need_for_test(player, "energy", 19.0));
    };
    // Im Schlaf steigt Energie und ist bald nicht mehr kritisch.
    let intents = [sleep(), begin(None)];
    let halt = everywhere(&[], &intents, Some((at, &drop)), at + HOUR);
    let need = "energy".to_owned();
    let reason = HaltReason::Need { need };
    assert_eq!(halt, Halt { at: at + 1, reason });
}

/// Ende und Abbruch der Interaktion halten, der Beginn einer neuen nicht.
#[test]
fn interaktion_zu_ende() {
    let halt = everywhere(&[], &[sleep(), begin(None)], None, SimTime(9 * HOUR));
    assert_eq!(halt.reason, HaltReason::InteractionEnded);
    assert!((7 * HOUR..=8 * HOUR + 1).contains(&halt.at.ticks()));

    let at = SimTime(HOUR + 5);
    let abort = |sim: &mut SimWorld| {
        let intent = Intent::AbortInteraction;
        sim.push_intent(sim.now(), intent).unwrap();
    };
    let halt = everywhere(&[], &[sleep(), begin(None)], Some((at, &abort)), at + HOUR);
    let reason = HaltReason::InteractionEnded;
    assert_eq!(halt, Halt { at: at + 1, reason });

    let until = SimTime(2 * HOUR);
    let start = |sim: &mut SimWorld| sim.push_intent(sim.now(), sleep()).unwrap();
    let intents = [begin(Some(until))];
    let halt = everywhere(&[], &intents, Some((at, &start)), until + 1);
    assert_eq!(halt, time(until));

    // Beim Warten eingeschlafen, endet er mit dem Schlaf.
    let halt = everywhere(&[], &[begin(None)], Some((at, &start)), SimTime(12 * HOUR));
    assert_eq!(halt.reason, HaltReason::InteractionEnded);
    let slept = halt.at.ticks() - at.ticks();
    assert!((7 * HOUR..=8 * HOUR + 1).contains(&slept), "{slept}");
}

/// Der Autopilot versorgt sich selbst: Weder das Ende einer Tätigkeit noch ein Bedürfnis
/// halten an, das Ziel schon.
#[test]
fn autopilot_haelt_am_ziel() {
    let until = SimTime(5 * HOUR + 3);
    let intents = [Intent::SetAutopilot(true), begin(Some(until))];
    let low = [("thirst", 25.0), ("bladder", 25.0), ("hunger", 25.0)];
    let halt = everywhere(&low, &intents, None, SimTime(6 * HOUR));
    assert_eq!(halt, time(until));
}

/// Auch im Autopilot hält ein Defekt in der Wohnung an.
#[test]
fn autopilot_haelt_beim_defekt() {
    let intents = [Intent::SetAutopilot(true), begin(None)];
    let at = SimTime(9 * HOUR + 5);
    let fail = |sim: &mut SimWorld| {
        assert!(sim.fail_object_for_test(object_id("mini", RADIATOR)));
    };
    let halt = everywhere(&[], &intents, Some((at, &fail)), SimTime(12 * HOUR));
    assert!(matches!(halt.reason, HaltReason::Defect { .. }), "{halt:?}");
}

/// Umschalten mitten in einer Tätigkeit beendet den Zeitraffer nicht, in beide Richtungen.
/// Von Hand gelten danach wieder alle Halte.
#[test]
fn umschalten_haelt_nicht() {
    let registry = registry();
    let mut sim = world(&registry, &scenario(), NavMode::Off);
    let mut busy = 0;
    for intent in [Intent::SetAutopilot(true), begin(None)] {
        sim.push_intent(sim.now(), intent).unwrap();
    }
    for hour in 1..20 {
        for on in [false, true] {
            let next = SimTime(hour * HOUR + if on { 1 } else { 0 });
            assert_eq!(sim.run_until_halt(next, true), Stop::Reached);
            set_needs(&mut sim, &registry, &[]);
            busy += u32::from(sim.player_task().is_some());
            sim.push_intent(next, Intent::SetAutopilot(on)).unwrap();
        }
    }
    assert!(busy >= 10, "{busy}");
    let last = sim.now();
    assert_eq!(sim.run_until_halt(last + 1, true), Stop::Reached);
    assert!(sim.lapse().is_some());

    sim.push_intent(sim.now(), Intent::SetAutopilot(false))
        .unwrap();
    assert_eq!(sim.run_until_halt(last + 24 * HOUR, true), Stop::Halt);
    let reason = &sim.last_halt().unwrap().reason;
    let own = matches!(
        reason,
        HaltReason::Need { .. } | HaltReason::InteractionEnded
    );
    assert!(own, "{reason:?}");
}

/// Unterwegs bricht das Ausschalten ab, was der Autopilot vorhatte. Auch das hält nicht an.
#[test]
fn umschalten_unterwegs_haelt_nicht() {
    let registry = registry();
    let mut sim = world(&registry, &scenario(), NavMode::Off);
    for intent in [Intent::SetAutopilot(true), begin(None)] {
        sim.push_intent(sim.now(), intent).unwrap();
    }
    let mut on_the_way = 0;
    while sim.now() < SimTime(20 * HOUR) {
        assert_eq!(sim.run_until_halt(sim.now() + 20, true), Stop::Reached);
        let task = sim.player_task();
        if task.is_none_or(|t| matches!(t.phase, PlayerPhase::Running { .. })) {
            continue;
        }
        on_the_way += 1;
        // Bedürfnisse sollen von Hand nicht dazwischenkommen.
        set_needs(&mut sim, &registry, &[]);
        for on in [false, true] {
            sim.push_intent(sim.now(), Intent::SetAutopilot(on))
                .unwrap();
            let next = sim.now() + 1;
            assert_eq!(sim.run_until_halt(next, true), Stop::Reached);
        }
    }
    assert!(on_the_way >= 5, "{on_the_way}");
}

/// Im Autopilot ist ein Ziel kein Wecker: Der Schlaf läuft bis zu seinem Ende weiter.
#[test]
fn autopilot_stellt_keinen_wecker() {
    let registry = registry();
    let mut sim = world(&registry, &scenario(), NavMode::Off);
    sim.push_intent(sim.now(), Intent::SetAutopilot(true))
        .unwrap();
    let sleeps = |sim: &SimWorld| {
        let task = sim.player_task().filter(|t| t.interaction == "bed.sleep");
        task.map(|t| t.phase)
            .filter(|p| matches!(p, PlayerPhase::Running { .. }))
    };
    while sleeps(&sim).is_none() {
        assert!(sim.now() < SimTime(24 * HOUR), "schläft nie");
        sim.run_until(sim.now() + MINUTE, true);
    }
    let before = sleeps(&sim);
    let until = sim.now() + 20 * MINUTE;
    sim.push_intent(sim.now(), begin(Some(until))).unwrap();
    assert_eq!(sim.run_until_halt(until + 1, true), Stop::Halt);
    assert_eq!(sim.last_halt(), Some(&time(until)));
    sim.run_until(until + 1, true);
    assert_eq!(sleeps(&sim), before, "derselbe Schlaf mit demselben Ende");
}

/// Während eines Zeitraffers springt die Simulation weiter, auch nach einer Nachricht, die
/// ihn nicht beendet.
#[test]
fn sprung_springt_weiter() {
    let registry = registry();
    let mut sim = world(&registry, &scenario(), NavMode::Off);
    // Alles schon beim Beginn kritisch, damit nur Post halten könnte.
    let player = sim.player().unwrap();
    for need in registry.needs.keys() {
        assert!(sim.set_need_for_test(player, need, 0.0));
    }
    sim.push_intent(sim.now(), begin(None)).unwrap();
    // Montag um 08:00 ist Zahltag.
    let paid = SimTime::at(7, 8, 0) + 1;
    assert_eq!(sim.run_until_halt(paid, true), Stop::Reached);
    assert!(sim.player_messages().next().is_some(), "keine Post");
    let before = sim.schedule_runs();
    assert_eq!(sim.run_until_halt(paid + 2 * HOUR, true), Stop::Reached);
    assert!(sim.lapse().is_some());
    let runs = sim.schedule_runs() - before;
    assert!(runs < HOUR / 4, "{runs} von {} Ticks", 2 * HOUR);
}

/// Ein Defekt in seiner Wohnung hält mitten im Zeitraffer, einer beim Nachbarn nicht.
#[test]
fn defekt() {
    let at = SimTime(HOUR + 11);
    let until = SimTime(3 * HOUR);
    let intents = [sleep(), begin(Some(until))];
    let fail = |key: &'static str| {
        move |sim: &mut SimWorld| assert!(sim.fail_object_for_test(object_id("mini", key)))
    };
    let (own, foreign) = (fail(RADIATOR), fail("a_flat_1_radiator"));
    let halt = everywhere(&[], &intents, Some((at, &own)), until + 1);
    let reason = HaltReason::Defect { id: 0 };
    assert_eq!(halt, Halt { at: at + 1, reason });
    let halt = everywhere(&[], &intents, Some((at, &foreign)), until + 1);
    assert_eq!(halt, time(until));
}

/// Eine Woche nach der anderen mit unbezahlter Miete: Mahnung, zweite Mahnung, Kündigung
/// und Räumung halten in dem Tick, in dem sie kommen, Geldnachrichten nie. Danach lebt
/// er ohne Wohnung weiter, und der nächste läuft wieder (Issue #171).
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn post_haelt() {
    let mut registry = registry();
    let mut def = registry.district("mini").unwrap().clone();
    def.id = "teure_bruchbude".into();
    let mut units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.find(|u| u.id == "a_flat_2").unwrap();
    flat.rent = Some(Money::from_euros(200));
    drop(units);
    registry.insert_district(def).unwrap();
    let scenario = ScenarioDef {
        player: Some(PlayerStartDef {
            balance: Some(Money::ZERO),
            ..PlayerStartDef::default()
        }),
        ..ScenarioDef::ad_hoc("teure_bruchbude", 1, 30)
    };
    let end = SimTime::at(29, 0, 0);
    let run = |jump: bool| {
        let mut sim = world(&registry, &scenario, NavMode::Off);
        // Bis dahin ist jedes Bedürfnis leer und beendet nichts mehr.
        sim.run_until(SimTime::at(6, 0, 0), true);
        let mut halts = Vec::new();
        let mut quiet = 0;
        loop {
            sim.push_intent(sim.now(), begin(None)).unwrap();
            let from = sim.player_messages().last().map(|m| m.id);
            if sim.run_until_halt(end, jump) == Stop::Reached {
                break;
            }
            let halt = sim.last_halt().unwrap().clone();
            assert_eq!(halt.at, sim.now());
            let id = match halt.reason {
                HaltReason::Message { id } => id,
                // In vier Wochen geht auch etwas kaputt.
                HaltReason::Defect { .. } => continue,
                _ => panic!("{halt:?}"),
            };
            let new = |m: &&city_sim::player::Message| from.is_none_or(|from| m.id > from);
            for message in sim.player_messages().filter(new) {
                if message.id == id {
                    assert_eq!(message.at + 1, halt.at);
                    halts.push((halt.at, message.kind.clone()));
                } else if message.at + 1 < halt.at {
                    quiet += 1;
                }
            }
        }
        assert!(sim.player_homeless() && sim.lapse().is_some());
        (halts, quiet, sim.state_hash())
    };
    let fast = run(true);
    assert_eq!(fast, run(false));
    let (halts, quiet, _) = fast;
    println!("{halts:#?}, {quiet} ohne Halt");
    assert!(quiet > 0);
    assert!(
        matches!(
            halts.iter().map(|h| &h.1).collect::<Vec<_>>()[..],
            [
                MessageKind::Reminder { .. },
                MessageKind::SecondReminder { .. },
                MessageKind::Termination { .. },
                MessageKind::Eviction { .. },
            ]
        ),
        "{halts:?}"
    );
    assert_eq!(halts[3].0, SimTime::at(28, 8, 0) + 1);
}

/// Miete, Sozialleistung und eine Reparatur halten nicht.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn gute_post_haelt_nicht() {
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    let mut scenario = scenario();
    scenario.objects.insert(RADIATOR.into(), broken);
    let mut registry = registry();
    scenario.apply(&mut registry).unwrap();
    let mut sim = world(&registry, &scenario, NavMode::Off);
    let report = Intent::ReportDefect {
        object: object_id("mini", RADIATOR),
    };
    sim.push_intent(SimTime(9 * HOUR), report).unwrap();
    // Ohne Bedürfnisse: alle leer, bevor er beginnt.
    let player = sim.player().unwrap();
    for need in registry.needs.keys() {
        assert!(sim.set_need_for_test(player, need, 0.0));
    }
    let end = SimTime::at(8, 0, 0);
    sim.push_intent(sim.now(), begin(Some(end))).unwrap();
    assert_eq!(sim.run_until_halt(end + 1, true), Stop::Halt);
    assert_eq!(sim.last_halt(), Some(&time(end)));
    let count = |want: fn(&MessageKind) -> bool| {
        let kinds = sim.player_messages().map(|m| &m.kind);
        kinds.filter(|k| want(k)).count()
    };
    assert_eq!(count(|k| matches!(k, MessageKind::Rent { .. })), 1);
    assert_eq!(count(|k| matches!(k, MessageKind::SocialBenefit { .. })), 1);
    assert_eq!(count(|k| matches!(k, MessageKind::Repair { .. })), 1);
}

/// `run_until` rechnet über den Halt hinweg: dieselbe Zeit, derselbe Zustand.
#[test]
fn run_until_haelt_nicht() {
    let registry = registry();
    let end = SimTime(4 * HOUR);
    let [mut halting, mut passing] = [(); 2].map(|()| {
        let mut sim = world(&registry, &scenario(), NavMode::Off);
        sim.push_intent(sim.now(), begin(Some(SimTime(HOUR))))
            .unwrap();
        sim
    });
    passing.run_until(end, true);
    assert_eq!(passing.now(), end);
    assert_eq!(halting.run_until_halt(end, true), Stop::Halt);
    assert_eq!(halting.now(), SimTime(HOUR));
    assert_eq!(halting.run_until_halt(end, true), Stop::Reached);
    assert_eq!(halting.state_hash(), passing.state_hash());
    assert_eq!(halting.last_halt(), passing.last_halt());
}

/// Eine Nacht, die ein Bedürfnis beendet, danach ein neuer Beginn und die Rückkehr zu 1×:
/// Das Protokoll ergibt nachgespielt jeden Hash. Vom Halt steht darin nichts.
#[test]
fn nacht_nachgespielt() {
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    let mut scenario = scenario();
    scenario.objects.insert(RADIATOR.into(), broken);
    let mut content = registry();
    scenario.apply(&mut content).unwrap();
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(&scenario).unwrap(),
        content_checksum: 7,
        load_agents: 0,
        nav: "off".into(),
        start_tick: 0,
        save: None,
    };
    let mut sim = world(&content, &scenario, NavMode::Off);
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    let mut send = |sim: &mut SimWorld, intents: &[Intent]| {
        writer.hash(sim.now(), sim.state_hash()).unwrap();
        for intent in intents {
            sim.push_intent(sim.now(), intent.clone()).unwrap();
            writer.intent(sim.now(), intent).unwrap();
        }
    };
    let scale = Intent::SetTimeScale;
    // Nach fünf Stunden ohne Trinken reicht es nicht bis zum Morgen.
    sim.run_until(SimTime(5 * HOUR), true);
    let wake = SimTime(12 * HOUR);
    let lapse = [sleep(), begin(Some(wake)), scale(TimeScale::X120)];
    send(&mut sim, &lapse);
    assert_eq!(sim.run_until_halt(wake + 1, true), Stop::Halt);
    let early = sim.last_halt().unwrap().clone();
    assert!(matches!(early.reason, HaltReason::Need { .. }), "{early:?}");
    assert!(early.at < wake);
    send(&mut sim, &[scale(TimeScale::X1)]);
    let _ = sim.run_until_halt(sim.now() + MINUTE, false);
    send(&mut sim, &[begin(None), scale(TimeScale::X20)]);
    let _ = sim.run_until_halt(sim.now() + MINUTE, true);
    assert!(sim.lapse().is_some());
    send(&mut sim, &[Intent::SetLapse(None), scale(TimeScale::X1)]);
    let _ = sim.run_until_halt(sim.now() + 5, true);
    send(&mut sim, &[]);
    let file = writer.finish().unwrap();
    let text = String::from_utf8(file).unwrap();
    assert!(text.contains(r#""lapse":{"until":86400}"#), "{text}");
    let report = replay(text.as_bytes(), registry(), 7).unwrap();
    assert_eq!(report.divergence, None);
    assert_eq!((report.intents, report.hashes), (8, 5));
}

/// Mit Navigation, Pose und Fokus: Vor und nach dem Zeitraffer rechnet LOD 0, und in
/// jedem Tempo steht nach dem Halt jeder Körper gleich, ob das Ziel ihn brachte oder ein
/// Defekt.
#[test]
fn gleicher_lod_verlauf() {
    let registry = registry();
    let geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
    let place = |key: &str| {
        let id = registry.district_layout("mini").unwrap().place_id(key);
        let place = geometry.places.iter().find(|p| Some(p.place) == id);
        let place = place.unwrap();
        let [x0, z0, x1, z1] = place.rect_mm;
        mm_to_world([(x0 + x1) / 2, place.floor_mm + 1_650, (z0 + z1) / 2])
    };
    let pose = |position: Vec3| Intent::PlayerPose {
        position,
        yaw: 0.0,
        pitch: 0.0,
    };
    let (room, street) = (place("a_flat_2_room"), place("sidewalk_a"));
    let until = SimTime::at(1, 6, 31) + 3;
    let broken_at = SimTime::at(1, 6, 5) + 7;
    let fail = |sim: &mut SimWorld| assert!(sim.fail_object_for_test(object_id("mini", RADIATOR)));
    let events: [(Event, SimTime); 2] = [(None, until), (Some((broken_at, &fail)), broken_at + 1)];
    for (event, halts_at) in events {
        let mut first = None;
        for pace in paces().filter(|p| p.scale.is_some()) {
            let mut sim = world(&registry, &scenario(), NavMode::Grid);
            // Morgens sind die Bewohner unterwegs.
            sim.run_until(SimTime::at(1, 5, 40), true);
            set_needs(&mut sim, &registry, &[]);
            let now = sim.now();
            let slow = Intent::SetTimeScale(TimeScale::X1);
            let focus = Intent::SetFocus { position: street };
            for intent in [pose(room), focus.clone(), slow.clone(), sleep()] {
                sim.push_intent(now, intent).unwrap();
            }
            sim.run_until(now + 40, pace.jump);
            assert!(sim.lod_stats().promotions > 0, "LOD 0 vor dem Zeitraffer");
            let fast = Intent::SetTimeScale(pace.scale.unwrap());
            for intent in [begin(Some(until)), fast] {
                sim.push_intent(sim.now(), intent).unwrap();
            }
            assert_eq!(run(&mut sim, pace, event, until + 1), Stop::Halt);
            assert_eq!(sim.now(), halts_at, "{pace:?}");
            let before = sim.lod_stats().promotions;
            for intent in [focus, slow] {
                sim.push_intent(sim.now(), intent).unwrap();
            }
            let hashes: Vec<_> = (0..40)
                .map(|_| {
                    sim.step();
                    sim.state_hash()
                })
                .collect();
            assert!(sim.lod_stats().promotions > before, "LOD 0 nach dem Halt");
            assert_eq!(*first.get_or_insert(hashes.clone()), hashes, "{pace:?}");
        }
    }
}
