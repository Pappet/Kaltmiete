//! Was nur hier geht: Schichten, Rangfolge, Grenzwerte. Die Läufe mit und ohne
//! Ereignissprung stehen in `city_headless/tests/zeitraffer.rs`.

use super::*;
use crate::day_plan::{BlockHardness, BlockKind, DayPlan, PlanBlock, Role};
use crate::objects::WAKE_BUFFER_TICKS;
use crate::player::tests::{START, registry, with_player};
use crate::population::object_id;
use crate::test_support::{place, set_needs};
use city_core::LapseGoal;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

/// Spieler mit vollen Bedürfnissen.
fn sated(registry: &Registry) -> (SimWorld, Entity) {
    let (mut sim, player) = with_player(registry, &START);
    set_needs(&mut sim, player, &[]);
    (sim, player)
}

fn begin(sim: &mut SimWorld, until: Option<SimTime>) {
    let goal = Some(LapseGoal { until });
    sim.push_intent(sim.now(), Intent::SetLapse(goal)).unwrap();
}

fn go_to_bed(sim: &mut SimWorld) {
    let choose = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
}

/// Eine Schicht ab `start`, drei Stunden lang.
fn shift(sim: &mut SimWorld, player: Entity, start: SimTime) {
    let minute = (start.tick_of_day() / MINUTE) as u16;
    let work = PlanBlock {
        kind: BlockKind::Work,
        hardness: BlockHardness::Hard,
        start_minute: minute,
        end_minute: minute + 180,
        allowed_tags: Vec::new(),
    };
    let current = DayPlan {
        day: Some(start.day()),
        weekday: Some(start.weekday()),
        blocks: vec![work],
    };
    let next = DayPlan::default();
    let plans = DayPlans { current, next };
    sim.world_mut().entity_mut(player).insert(plans);
}

/// Der Halt mit und ohne Sprung; der Zustand ist derselbe.
fn halts(registry: &Registry, prepare: impl Fn(&mut SimWorld, Entity)) -> Option<Halt> {
    let [fast, full] = [true, false].map(|fast| {
        let (mut sim, player) = sated(registry);
        prepare(&mut sim, player);
        let stop = sim.run_until_halt(SimTime(9 * HOUR), fast);
        assert_eq!(stop == Stop::Halt, sim.last_halt().is_some());
        assert_eq!(stop == Stop::Halt, sim.lapse().is_none());
        (sim.last_halt().cloned(), sim.now(), sim.state_hash())
    });
    assert_eq!(fast, full);
    if let Some(halt) = &fast.0 {
        assert_eq!(halt.at, fast.1);
    }
    fast.0
}

/// Vor der Schicht endet er: mit dem Vorlauf, mit Arbeitsweg so früh wie der Wecker der
/// Bewohner. Wer im Vorlauf beginnt, dem hält er zum Beginn, und danach erst zur nächsten.
#[test]
fn schicht() {
    let reg = registry();
    let start = SimTime(6 * HOUR);
    let lead = LapseRules::from_registry(&reg).shift_lead;
    assert_eq!(lead, HOUR);
    let near = halts(&reg, |sim, player| {
        shift(sim, player, start);
        begin(sim, None);
    });
    let reason = HaltReason::Shift { start };
    let at = |at| {
        let reason = reason.clone();
        Some(Halt { at, reason })
    };
    assert_eq!(near, at(SimTime(start.ticks() - lead)));

    let far = halts(&reg, |sim, player| {
        shift(sim, player, start);
        let role = Role {
            role_id: "baker".into(),
            workplace: Some(place(sim, "bakery_shop")),
        };
        sim.world_mut().entity_mut(player).insert(role);
        begin(sim, None);
    });
    let far = far.unwrap();
    assert_eq!(far.reason, reason);
    assert!(far.at.ticks() < start.ticks() - WAKE_BUFFER_TICKS);

    let late = halts(&reg, |sim, player| {
        shift(sim, player, start);
        sim.run_until(SimTime(start.ticks() - lead), true);
        set_needs(sim, player, &[]);
        begin(sim, Some(start + HOUR));
    });
    assert_eq!(late, at(start));

    let working = halts(&reg, |sim, player| {
        shift(sim, player, start);
        sim.run_until(start, true);
        set_needs(sim, player, &[]);
        begin(sim, Some(start + HOUR));
    });
    let goal = Halt {
        at: start + HOUR,
        reason: HaltReason::Time,
    };
    assert_eq!(working, Some(goal));
}

/// Zwei Gründe im selben Tick: Es gilt der erste in der Rangfolge, und einer genügt.
#[test]
fn rangfolge() {
    let reg = registry();
    let goal = SimTime(5 * HOUR);
    let mut order = Vec::new();
    // Je Zeile fällt der wichtigste Grund weg.
    for skip in 0..=5 {
        let (mut sim, player) = sated(&reg);
        if skip < 5 {
            go_to_bed(&mut sim);
        }
        begin(&mut sim, (skip < 3).then_some(goal));
        if skip < 4 {
            shift(&mut sim, player, goal + HOUR);
        }
        sim.run_until(SimTime(goal.ticks() - 1), true);
        assert_eq!(sim.last_halt(), None, "{skip}");
        if skip < 2 {
            let radiator = object_id("mini", "a_flat_2_radiator");
            assert!(sim.fail_object_for_test(radiator));
        }
        if skip < 1 {
            let mut mailbox = sim.world_mut().resource_mut::<Mailbox>();
            let id = mailbox.next_id;
            let contract = crate::population::contract_id("mini", "a_flat_2");
            mailbox.messages.push_back(crate::player::Message {
                id,
                at: SimTime(goal.ticks() - 1),
                read: false,
                kind: MessageKind::Eviction {
                    contract,
                    arrears: city_core::Money::ZERO,
                    refund: city_core::Money::ZERO,
                },
            });
            mailbox.next_id += 1;
        }
        if skip < 5 {
            sim.push_intent(sim.now(), Intent::AbortInteraction)
                .unwrap();
        }
        let id = sim.player().unwrap();
        assert!(sim.set_need_for_test(id, "bladder", 1.0));
        assert_eq!(sim.run_until_halt(goal + 1, true), Stop::Halt, "{skip}");
        assert_eq!(sim.now(), goal, "{skip}");
        order.push(sim.last_halt().unwrap().reason.clone());
    }
    let need = "bladder".to_owned();
    assert!(
        matches!(
            &order[..],
            [
                HaltReason::Message { .. },
                HaltReason::Defect { .. },
                HaltReason::Time,
                HaltReason::Shift { .. },
                HaltReason::InteractionEnded,
                HaltReason::Need { need: n },
            ] if *n == need
        ),
        "{order:?}"
    );
}

/// Kritisch heißt für Halt und Anzeige dasselbe, und die Dringlichkeit fällt mit dem
/// Wert: Darauf verlässt sich der Ereignissprung.
#[test]
fn kritisch() {
    let reg = registry();
    let (sim, _) = sated(&reg);
    let from = LapseRules::from_registry(&reg).critical_urgency;
    for (id, need) in &reg.needs {
        let mut before = f32::INFINITY;
        for tenth in 0..=1_000 {
            let value = tenth as f32 / 10.0;
            let urgency = need.urgency_at(value);
            assert!(urgency <= before, "{id} bei {value}");
            before = urgency;
            assert_eq!(sim.need_is_critical(id, value), urgency >= from);
        }
    }
    assert!(sim.need_is_critical("hygiene", 0.0) && !sim.need_is_critical("hygiene", 0.1));
    assert!(!sim.need_is_critical("mond", 0.0));
}

/// Tempo und Weckzeiten im Wachen, im Schlaf und ohne Spieler.
#[test]
fn tempo_und_vorschlag() {
    let reg = registry();
    let (mut sim, player) = sated(&reg);
    let wake = SimTime(7 * HOUR);
    assert_eq!(sim.max_scale(), TimeScale::X20);
    assert_eq!(sim.latest_alarm("bed.sleep"), Some(SimTime(8 * HOUR)));
    assert_eq!(sim.latest_alarm("toilet.use"), None);
    assert_eq!(sim.suggested_alarm("toilet.use"), None);
    assert_eq!(sim.suggested_alarm("bed.sleep"), Some(wake));
    shift(&mut sim, player, SimTime(6 * HOUR));
    let before_shift = Some(SimTime(5 * HOUR));
    assert_eq!(sim.suggested_alarm("bed.sleep"), before_shift);
    shift(&mut sim, player, SimTime(HOUR + MINUTE));
    let earliest = Some(SimTime(SHORTEST_LAPSE));
    assert_eq!(sim.suggested_alarm("bed.sleep"), earliest);
    sim.world_mut()
        .entity_mut(player)
        .insert(DayPlans::default());

    // 06:30 ist noch heute, danach erst morgen und damit höchstens acht Stunden.
    sim.run_until(SimTime(wake.ticks() - SHORTEST_LAPSE), true);
    assert_eq!(sim.suggested_alarm("bed.sleep"), Some(wake));
    sim.run_until(sim.now() + 1, true);
    let latest = Some(sim.now() + 8 * HOUR);
    assert_eq!(sim.suggested_alarm("bed.sleep"), latest);

    let started = sim.now();
    go_to_bed(&mut sim);
    sim.run_until(started + HOUR, true);
    assert_eq!(sim.max_scale(), TimeScale::X120);
    assert_eq!(sim.latest_alarm("bed.sleep"), Some(started + 8 * HOUR));

    let empty = SimWorld::new(1, &reg);
    assert_eq!(empty.max_scale(), TimeScale::Headless);
    assert_eq!(empty.suggested_alarm("bed.sleep"), None);
}

/// Beginn und Ende gelten in der Reihenfolge der Eingaben, und 1× beendet. Ohne Spieler
/// beginnt keiner.
#[test]
fn eingaben() {
    let reg = registry();
    let begin = Intent::SetLapse(Some(LapseGoal::default()));
    let slow = Intent::SetTimeScale(TimeScale::X1);
    let fast = Intent::SetTimeScale(TimeScale::X20);
    let off = Intent::SetLapse(None);
    for (intents, runs) in [
        (vec![&begin], true),
        (vec![&slow, &begin], true),
        (vec![&begin, &fast], true),
        (vec![&begin, &slow], false),
        (vec![&begin, &off], false),
        (vec![&begin, &off, &begin], true),
    ] {
        let (mut sim, _) = sated(&reg);
        for intent in &intents {
            sim.push_intent(sim.now(), (*intent).clone()).unwrap();
        }
        sim.step();
        assert_eq!(sim.lapse().is_some(), runs, "{intents:?}");
        assert_eq!(sim.last_halt(), None);
    }
    let mut empty = SimWorld::new(1, &reg);
    empty.push_intent(empty.now(), begin).unwrap();
    empty.step();
    assert_eq!(empty.lapse(), None);
}

/// Eine zweite Eingabe ersetzt die erste, auch das Ende des Schlafs, und der letzte Halt
/// bleibt bis zum nächsten Beginn.
#[test]
fn neuer_beginn_ersetzt() {
    let reg = registry();
    let (mut sim, _) = sated(&reg);
    go_to_bed(&mut sim);
    begin(&mut sim, Some(SimTime(2 * HOUR)));
    sim.run_until(SimTime(HOUR), true);
    begin(&mut sim, Some(SimTime(3 * HOUR)));
    sim.step();
    // Jedes Feld zählt im Hash, ohne Zeitraffer steht dort nichts.
    let lapse = sim.lapse().unwrap().clone();
    assert!(lapse.until.is_some() && lapse.task.is_some());
    let changed = |change: &dyn Fn(&mut ActiveLapse)| {
        let mut lapse = lapse.clone();
        change(&mut lapse);
        Some(lapse)
    };
    let states = [
        None,
        Some(lapse.clone()),
        changed(&|l| l.since = l.since + 1),
        changed(&|l| l.until = None),
        changed(&|l| l.next_message += 1),
        changed(&|l| assert!(l.critical.insert("thirst".into()))),
        changed(&|l| l.task = None),
    ];
    let count = states.len();
    let hashes = states.map(|state| {
        sim.world_mut().resource_mut::<Lapse>().0 = state;
        sim.state_hash()
    });
    assert_eq!(BTreeSet::from(hashes).len(), count);
    sim.world_mut().resource_mut::<Lapse>().0 = Some(lapse);
    assert_eq!(sim.run_until_halt(SimTime(4 * HOUR), true), Stop::Halt);
    assert_eq!(sim.now(), SimTime(3 * HOUR));
    assert!(sim.player_task().is_some());
    sim.step();
    assert_eq!(sim.player_task(), None);
    // Ohne Zeitraffer hält nichts mehr, der Grund bleibt.
    assert_eq!(sim.run_until_halt(SimTime(4 * HOUR), true), Stop::Reached);
    assert!(sim.last_halt().is_some());
    begin(&mut sim, None);
    sim.step();
    assert_eq!(sim.last_halt(), None);
}
