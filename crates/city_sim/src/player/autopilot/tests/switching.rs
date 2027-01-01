//! Umschalten mitten im Tun: Was bleibt, was bricht ab, und nichts geht verloren.

use super::*;
use crate::execution::{TaskChoice, begin_task};
use crate::goods::{ItemStatus, ReturnCause};
use crate::joint::Joints;
use crate::needs::{ModifierSource, RateModifier, set_rate_modifier};
use crate::tasks::Binding;
use crate::test_support::set_needs;
use city_content::{GameDuration, Registry, StepDef, WaitCondition};
use proptest::prelude::*;
use std::sync::LazyLock;

/// Ohne offene Stelle: Eine Zusage unterwegs gäbe ihm Rolle und Plan, und darum geht es hier
/// nicht (`job::tests::umschalten_waehrend_der_bewerbung`).
static CONTENT: LazyLock<Registry> = LazyLock::new(without_job);

fn without_job() -> Registry {
    let mut reg = registry();
    crate::test_support::without_openings(&mut reg);
    reg
}

const PAY: &str = "checkout.pay";
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const HOUR: u64 = SimTime::TICKS_PER_HOUR;

fn start(balance: Option<Money>, pantry: u32) -> (SimWorld, Entity) {
    let start = PlayerStartDef {
        balance,
        pantry: Some(pantry),
        ..PlayerStartDef::default()
    };
    let (mut sim, player) = with_player(&CONTENT, &start);
    sim.set_decision_logging(true);
    (sim, player)
}

/// Dieselbe Welt, über den Speicherstand.
fn copy(sim: &SimWorld) -> SimWorld {
    let (mut copy, report) = SimWorld::restore(sim.snapshot(), &CONTENT, None).unwrap();
    assert_eq!(report, crate::save::LoadReport::default());
    copy.set_decision_logging(true);
    copy
}

fn player_of(sim: &SimWorld) -> Entity {
    let id = sim.player().unwrap();
    sim.world().resource::<AgentIndex>().0[&id]
}

fn task(sim: &SimWorld) -> Option<&CurrentTask> {
    sim.world().get::<CurrentTask>(player_of(sim))
}

/// Schritt und Phase, die Interaktion mit Namen.
type Phase = (u16, String);

fn phase(sim: &SimWorld) -> Option<Phase> {
    let task = task(sim)?;
    let what = match &task.phase {
        TaskPhase::Travelling { .. } => "unterwegs",
        TaskPhase::Waiting { .. } => "wartet",
        TaskPhase::Queued { .. } => "steht an",
        TaskPhase::AwaitingPartners { .. } => "wartet auf Personal",
        TaskPhase::Interacting { .. } => task.interaction_id().unwrap(),
    };
    Some((task.step, what.to_owned()))
}

/// Unbezahlte und eigene Stücke in der Tasche.
fn carried(sim: &SimWorld) -> [u32; 2] {
    let items = sim.world().resource::<Items>();
    let mut sum = [0; 2];
    for (_, item) in items.carried_by(sim.player().unwrap()) {
        sum[usize::from(item.status == ItemStatus::Owned)] += item.qty;
    }
    sum
}

/// Leergut in der Tasche, in [`carried`] mitgezählt.
fn empties(sim: &SimWorld) -> u32 {
    let items = sim.world().resource::<Items>();
    let carried = items.carried_by(sim.player().unwrap());
    let empty = carried.filter(|(_, i)| CONTENT.goods[&i.good].deposit > Money::ZERO);
    empty.map(|(_, i)| i.qty).sum()
}

/// Geld und Ware stimmen, kein Netz musste einspringen, und an jedem Slot, jedem Platz
/// in der Schlange und jeder Aufgabe in Arbeit hängt, wer sie hält.
fn assert_sound(sim: &SimWorld) {
    let (world, now) = (sim.world(), sim.now());
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO, "{now}");
    let items = world.resource::<Items>();
    for good in CONTENT.goods.keys() {
        assert_eq!(items.conservation_gap(good), 0, "{good}, {now}");
    }
    let mut returned = items.counters().returned.keys();
    assert!(
        returned.all(|(_, cause)| *cause != ReturnCause::TaskEnded),
        "{now}"
    );
    assert_eq!(unpaid_without_task(world), 0, "{now}");
    assert!(chores(sim).counters.duplicate.is_empty(), "{now}");
    assert_chore_has_task(sim);

    let agents = &world.resource::<AgentIndex>().0;
    let joints = world.resource::<Joints>();
    for (&object, &entity) in &world.resource::<crate::objects::ObjectIndex>().0 {
        let Some(state) = world.get::<ObjectState>(entity) else {
            continue;
        };
        for (slot, agent) in &state.occupied_slots {
            let active = world.get::<ActiveInteraction>(agents[agent]);
            let uses = active.is_some_and(|a| a.object_id == object && a.slot == *slot);
            let waits = joints
                .of_agent(*agent)
                .is_some_and(|(key, _)| key.object == object);
            assert!(uses || waits, "{object:?} {slot} {agent:?}, {now}");
        }
    }
    for (queue, state) in world.resource::<Queues>().iter() {
        for member in &state.members {
            let task = world.get::<CurrentTask>(agents[&member.agent]).unwrap();
            let until = member.patience_until;
            assert_eq!(task.phase, TaskPhase::Queued { queue, until }, "{now}");
            assert_eq!(task.expected_end, until);
        }
    }
}

/// Rechnet `ticks` weiter und prüft alle fünf Minuten.
fn run_checked(sim: &mut SimWorld, ticks: u64, fast: bool) {
    let end = sim.now() + ticks;
    while sim.now() < end {
        let next = end.min(sim.now() + 5 * MINUTE);
        sim.run_until(next, fast);
        assert_sound(sim);
    }
}

/// Gibt vor jedem Tick ein, was der Spieler von Hand tut; `false`, wenn der Lauf endet.
type Drive = fn(&mut SimWorld) -> bool;

/// Phasenwechsel eines Laufs: ab welchem Tick welche Phase gilt.
fn changes(mut sim: SimWorld, drive: Drive) -> Vec<(SimTime, Phase)> {
    let mut found: Vec<(SimTime, Phase)> = Vec::new();
    loop {
        let now = phase(&sim).unwrap_or((0, "nichts".into()));
        if found.last().is_none_or(|(_, last)| *last != now) {
            found.push((sim.now(), now));
        }
        if !drive(&mut sim) {
            return found;
        }
        sim.step();
    }
}

/// Kopien von `sim` um jeden Phasenwechsel und in der Mitte jeder Phase, in jeder wird
/// nach jeder Folge aus `switches` umgeschaltet (Ticks nach der vorigen, an oder aus).
fn switch_everywhere(
    mut sim: SimWorld,
    drive: Drive,
    changes: &[(SimTime, Phase)],
    switches: &[&[(u64, bool)]],
) {
    let mut ticks: Vec<SimTime> = Vec::new();
    for pair in changes.windows(2) {
        let (from, to) = (pair[0].0, pair[1].0);
        ticks.extend([from, SimTime(from.ticks().midpoint(to.ticks()))]);
        ticks.extend([SimTime(to.ticks() - 1), to, to + 1]);
    }
    ticks.sort_unstable();
    ticks.dedup();
    let mut ticks = ticks.into_iter().peekable();
    while let Some(&at) = ticks.peek() {
        if sim.now() < at {
            if !drive(&mut sim) {
                assert_eq!(Some(sim.now()), changes.last().map(|c| c.0));
                break;
            }
            sim.step();
            continue;
        }
        ticks.next();
        for (i, folge) in switches.iter().enumerate() {
            let results = [true, false].map(|fast| {
                // Jeden Tick rechnet nur die erste Folge.
                if !fast && i > 0 {
                    return None;
                }
                let mut copy = self::copy(&sim);
                for &(after, on) in *folge {
                    copy.run_until(copy.now() + after, fast);
                    switch(&mut copy, on);
                }
                copy.step();
                // Einmal rechnet der gerade umgeschaltete Stand geladen weiter.
                if fast {
                    copy = self::copy(&copy);
                }
                run_checked(&mut copy, 2 * HOUR, fast);
                Some(copy.state_hash())
            });
            assert!(
                results[1].is_none_or(|full| Some(full) == results[0]),
                "{at}"
            );
        }
    }
}

fn is_shopping(sim: &mut SimWorld) -> bool {
    task(sim).is_some_and(|t| t.task_id == GROCERIES)
}

/// Der Autopilot hat eben den Einkauf für den Haushalt begonnen.
fn sets_out() -> SimWorld {
    let (mut sim, _) = start(None, 0);
    switch(&mut sim, true);
    while !is_shopping(&mut sim) {
        assert!(sim.now() < SimTime::at(3, 0, 0), "er geht nicht einkaufen");
        sim.step();
        sim.run_until(sim.next_event_tick(sim.now()), true);
    }
    sim
}

/// [`carried`] ohne Leergut: Das sammelt er nebenher (Notiz 0081).
fn goods(sim: &SimWorld) -> [u32; 2] {
    let [unpaid, owned] = carried(sim);
    [unpaid, owned - empties(sim)]
}

fn names(changes: &[(SimTime, Phase)]) -> Vec<(u16, &str)> {
    changes.iter().map(|(_, (s, n))| (*s, n.as_str())).collect()
}

/// Umschalten in jedem Schritt des Haushaltseinkaufs, auch gleich wieder zurück.
#[test]
fn jeder_schritt_des_haushaltseinkaufs() {
    let sim = sets_out();
    let changes = changes(copy(&sim), is_shopping);
    assert_eq!(
        names(&changes),
        [
            (0, "unterwegs"),
            (0, "goods.take_groceries"),
            (1, "steht an"),
            (2, PAY),
            (3, "unterwegs"),
            (4, "pantry.store"),
            (0, "nichts"),
        ]
    );
    let switches: [&[(u64, bool)]; 4] = [
        &[(0, false)],
        &[(0, false), (1, true)],
        &[(0, false), (45, true)],
        &[(0, false), (1, true), (1, false)],
    ];
    switch_everywhere(sim, is_shopping, &changes, &switches);
}

/// Nimmt von Hand Lebensmittel und bezahlt sie.
fn buys_by_hand(sim: &mut SimWorld) -> bool {
    if task(sim).is_none() {
        match carried(sim) {
            [0, 0] => send(sim, choose("kiosk_display_1", "goods.take_groceries")),
            [_, 0] => send(sim, choose("kiosk_counter_1", PAY)),
            _ => return false,
        }
    }
    true
}

/// Mittags im Kiosk, von Hand.
fn at_kiosk() -> SimWorld {
    let (mut sim, _) = start(None, 0);
    sim.run_until(NOON, true);
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    sim
}

/// Einschalten in jedem Schritt eines Einkaufs von Hand, auch gleich wieder zurück.
#[test]
fn jeder_schritt_eines_einkaufs_von_hand() {
    let sim = at_kiosk();
    let changes = changes(copy(&sim), buys_by_hand);
    let phases = names(&changes);
    for want in [
        (0, "nichts"),
        (0, "goods.take_groceries"),
        (0, "steht an"),
        (1, PAY),
    ] {
        assert!(phases.contains(&want), "{want:?} fehlt: {phases:?}");
    }
    let switches: [&[(u64, bool)]; 3] = [
        &[(0, true)],
        &[(0, true), (1, false)],
        &[(0, true), (45, false)],
    ];
    switch_everywhere(sim, buys_by_hand, &changes, &switches);
}

/// Was der Einkauf nach dem Ausschalten in jedem Schritt hinterlässt: unbezahlte Ware
/// beim Nehmen, bezahlte an der Kasse, die Aufgabe erledigt oder verfallen.
#[test]
fn ausschalten_beim_einkaufen() {
    let mut sim = sets_out();
    let household = sim.player_household().unwrap();
    let changes = changes(copy(&sim), is_shopping);
    let mut seen = 0;
    for (at, (step, name)) in &changes[..changes.len() - 1] {
        sim.run_until(*at, true);
        let mut off = copy(&sim);
        let before = goods(&off);
        switch(&mut off, false);
        off.step();
        let day = &chores(&off).days[&household];
        let status = day.current.as_ref().unwrap().status;
        let expired = |s: ChoreStatus| matches!(s, ChoreStatus::Expired { .. });
        let paid = *step > 2;
        if name == "unterwegs" {
            assert!(task(&off).is_none());
            assert_eq!((expired(status), goods(&off)), (!paid, before));
            assert!(kinds(&mut off).is_empty());
            continue;
        }
        seen += 1;
        // Der Schritt läuft weiter, die Aufgabe mit ihm.
        let running = matches!(status, ChoreStatus::InProgress { .. });
        assert_eq!(running, !paid, "{name}");
        // An der Reihe ist er auch von Hand.
        let served = u16::from(name == "steht an" && phase(&off).unwrap().1 == PAY);
        assert_eq!(phase(&off).unwrap().0, step + served, "{name}");
        assert!(off.player_task().is_some());
        let mut last = Vec::new();
        while task(&off).is_some() {
            off.step();
            assert_sound(&off);
            last.extend(kinds(&mut off));
        }
        assert_eq!(last.last(), Some(&PlayerEventKind::Finished), "{name}");
        let day = &chores(&off).days[&household];
        let status = day.current.as_ref().unwrap().status;
        match name.as_str() {
            // Von Hand ist es ein Stück; er darf damit zur Kasse gehen.
            "goods.take_groceries" => {
                assert_eq!(goods(&off), [1, 0]);
                assert!(expired(status));
            }
            "steht an" | PAY => {
                assert_eq!(goods(&off), [0, before[0]]);
                assert!(before[0] > 1);
                assert!(matches!(status, ChoreStatus::Done { .. }));
            }
            _ => assert_eq!(goods(&off), [0, 0]),
        }
        // Danach beginnt nichts mehr von allein.
        let player = player_of(&off);
        assert_idle(&mut off, player);
    }
    assert_eq!(seen, 4);
}

/// Der Vorderste mit bereitem Dienst ist für den nächsten Tick geweckt. Umschalten in
/// genau diesem Tick darf die Bedienung nicht verlieren.
#[test]
fn umschalten_verliert_die_bedienung_nicht() {
    let hand = at_kiosk();
    for (sim, drive, on) in [
        (sets_out(), is_shopping as Drive, false),
        (hand, buys_by_hand, true),
    ] {
        let all = changes(copy(&sim), drive);
        let queued = all.iter().position(|(_, (_, n))| n == "steht an").unwrap();
        let (served, next) = &all[queued + 1];
        let mut sim = sim;
        while sim.now() + 1 < *served {
            assert!(drive(&mut sim));
            sim.step();
        }
        assert_eq!(phase(&sim).unwrap().1, "steht an");
        switch(&mut sim, on);
        sim.step();
        assert_eq!(sim.autopilot_since().is_some(), on);
        assert_eq!(phase(&sim).as_ref(), Some(next));
    }
}

/// Schickt das Personal des Kiosks nach Hause: Niemand wird bedient.
fn send_staff_away(sim: &mut SimWorld) {
    let [shop, home] = ["kiosk_shop", "a_flat_1_living"].map(|key| place(sim, key));
    let agents = sim.world().resource::<AgentIndex>().0.clone();
    let until = sim.now() + 6 * HOUR;
    let mut sent = 0;
    for (id, entity) in agents {
        if crate::ai::agent_is_staff_at(sim.world(), entity, shop) {
            assert!(sim.park_agent_for_test(id, home, until));
            sent += 1;
        }
    }
    assert!(sent > 0);
}

/// Einschalten in der Schlange: Ab jetzt läuft die Geduld eines Bewohners und endet auf
/// den Tick genau, ohne weiteres Ereignis. Ausschalten: Es gilt wieder die Untätigkeit.
#[test]
fn geduld_laeuft_puenktlich_ab() {
    let mut sim = at_kiosk();
    while carried(&sim)[0] == 0 {
        buys_by_hand(&mut sim);
        sim.step();
    }
    send_staff_away(&mut sim);
    buys_by_hand(&mut sim);
    sim.run_until(sim.now() + 100, true);
    let by_hand = task(&sim).unwrap();
    assert_eq!(Some(by_hand.expected_end), by_hand.deadline, "{by_hand:?}");
    let place = |sim: &SimWorld| {
        let queues = sim.world().resource::<Queues>();
        queues.position(sim.player().unwrap())
    };
    let before = place(&sim);
    assert!(before.is_some());
    switch(&mut sim, true);
    sim.step();
    assert_eq!(place(&sim), before);
    let t = task(&sim).unwrap();
    let TaskPhase::Queued { queue, until } = t.phase else {
        panic!("{:?}", t.phase);
    };
    assert_eq!(t.expected_end, until);
    assert!(until < t.deadline.unwrap());
    let member = |sim: &SimWorld| {
        let id = sim.player().unwrap();
        let queues = sim.world().resource::<Queues>();
        let all = queues.members(queue).iter();
        all.clone()
            .find(|m| m.agent == id)
            .map(|m| m.patience_until)
    };
    assert_eq!(member(&sim), Some(until));

    let mut off = copy(&sim);
    let hashes = [true, false].map(|fast| {
        let mut sim = copy(&sim);
        sim.run_until(until, fast);
        assert!(task(&sim).is_some_and(|t| t.expected_end == until));
        assert_eq!(carried(&sim)[0], 1);
        sim.drain_task_events();
        sim.step();
        let id = sim.player().unwrap();
        let events = sim.drain_task_events();
        assert!(events.iter().any(|e| e.agent == id
            && e.at == until
            && e.kind == TaskEventKind::Aborted(AbortReason::Impatience)));
        assert_eq!(carried(&sim), [0, 0]);
        // Alles kam mit dem Abbruch zurück, nicht erst über das Netz danach.
        assert_sound(&sim);
        sim.state_hash()
    });
    assert_eq!(hashes[0], hashes[1]);

    off.run_until(off.now() + 50, true);
    let switched = off.now();
    switch(&mut off, false);
    off.step();
    let t = task(&off).unwrap();
    assert_eq!(Some(t.expected_end), t.deadline);
    assert_eq!(member(&off), t.deadline);
    let idle = switched + shop::idle_ticks();
    off.run_until(idle, true);
    assert!(task(&off).is_some());
    kinds(&mut off);
    off.step();
    assert!(kinds(&mut off).contains(&PlayerEventKind::Aborted(AbortReason::PlayerIdle)));
}

/// Einschalten, während er von Hand Ware nimmt: Die einzelne Wahl bricht ab, was er
/// schon trug, geht mit zurück. Steht er mit Ware an, behält er sie. Eine andere Wahl im
/// Laden läuft weiter, die Ware geht trotzdem zurück.
#[test]
fn einschalten_mit_ware() {
    let mut sim = at_kiosk();
    while carried(&sim)[0] == 0 {
        buys_by_hand(&mut sim);
        sim.step();
    }
    kinds(&mut sim);
    let reason = AbortReason::PlayerAborted;
    let back = PlayerEventKind::GoodsReturned {
        good: "groceries".into(),
        qty: 1,
        reason,
    };
    let mut taking = copy(&sim);
    while task(&taking).is_none() {
        send(&mut taking, choose("kiosk_display_1", "goods.take_snack"));
        taking.step();
    }
    kinds(&mut taking);
    switch(&mut taking, true);
    taking.step();
    assert_eq!(
        kinds(&mut taking),
        [PlayerEventKind::Aborted(reason), back.clone()]
    );
    assert!(task(&taking).is_none());

    let mut queued = copy(&sim);
    send_staff_away(&mut queued);
    buys_by_hand(&mut queued);
    queued.step();
    kinds(&mut queued);
    switch(&mut queued, true);
    queued.step();
    assert!(kinds(&mut queued).is_empty());
    assert_eq!(carried(&queued), [1, 0]);

    // Einen Snack kaufen, Lebensmittel nehmen und dann erst am Stehtisch essen.
    let mut sim = at_kiosk();
    for (choice, want) in [
        (choose("kiosk_display_1", "goods.take_snack"), [1, 0]),
        (choose("kiosk_counter_1", PAY), [0, 1]),
        (choose("kiosk_display_1", "goods.take_groceries"), [1, 1]),
    ] {
        while carried(&sim) != want {
            assert!(sim.now() < NOON + HOUR, "{want:?} kommt nicht");
            if task(&sim).is_none() {
                send(&mut sim, choice.clone());
            }
            sim.step();
        }
    }
    let eating = (0, "food.eat_out".to_owned());
    kinds(&mut sim);
    while phase(&sim).as_ref() != Some(&eating) {
        let table = ["kiosk_table_1", "kiosk_table_2"][(sim.now().ticks() % 2) as usize];
        send(&mut sim, choose(table, &eating.1));
        sim.step();
        assert!(sim.now() < NOON + HOUR);
    }
    kinds(&mut sim);
    switch(&mut sim, true);
    sim.step();
    assert_eq!(kinds(&mut sim), [back]);
    assert_eq!(phase(&sim), Some(eating));
    assert_eq!(carried(&sim), [0, 1]);
}

/// Führt die Schlange zu etwas, das es von Hand nicht gibt, bricht Ausschalten ab: Der
/// Platz ist weg, die Ware einmal zurück, die Aufgabe verfallen.
#[test]
fn ausschalten_in_einer_schlange_nur_fuer_bewohner() {
    let mut reg = without_job();
    let pay = reg.interactions.get_mut(PAY).unwrap();
    pay.modes = vec![city_content::ExecutionMode::Npc];
    let empty = PlayerStartDef {
        pantry: Some(0),
        ..PlayerStartDef::default()
    };
    let (mut sim, player) = with_player(&reg, &empty);
    switch(&mut sim, true);
    while !is_shopping(&mut sim) {
        assert!(sim.now() < SimTime::at(3, 0, 0), "er geht nicht einkaufen");
        sim.step();
        sim.run_until(sim.next_event_tick(sim.now()), true);
    }
    until_doing(&mut sim, "steht an", SimTime::at(3, 0, 0));
    let taken = goods(&sim)[0];
    assert!(is_shopping(&mut sim) && taken > 1);
    let household = sim.player_household().unwrap();
    switch(&mut sim, false);
    sim.step();
    assert!(task(&sim).is_none());
    let world = sim.world();
    assert_eq!(
        world.resource::<Queues>().queue_of(sim.player().unwrap()),
        None
    );
    let cause = ReturnCause::Aborted(AbortReason::PlayerAborted);
    let returned = &world.resource::<Items>().counters().returned;
    assert_eq!(returned[&("groceries".to_owned(), cause)], u64::from(taken));
    assert_eq!(goods(&sim), [0, 0]);
    let status = chores(&sim).days[&household]
        .current
        .as_ref()
        .unwrap()
        .status;
    assert!(matches!(status, ChoreStatus::Expired { .. }));
    assert!(kinds(&mut sim).is_empty());
    assert_sound(&sim);
    sim.set_decision_logging(true);
    assert_idle(&mut sim, player);
}

/// Ausgeschaltet an der Kasse schließt er die Zahlung selbst ab. Der Kassierer ist danach
/// frei, bezahlt ist einmal.
#[test]
fn ausschalten_an_der_kasse_und_selbst_zahlen() {
    let mut sim = sets_out();
    let shortest = CONTENT.interactions[PAY].duration.min_ticks();
    let ends_at = loop {
        until_doing(&mut sim, PAY, SimTime::at(14, 0, 0));
        let world = sim.world();
        let active = world.get::<ActiveInteraction>(player_of(&sim)).unwrap();
        // Nur an einer Zahlung klar über der Mindestdauer kann er etwas verkürzen.
        let ends_at = active.ends_at;
        if ends_at > active.started_at + shortest + 5 && is_shopping(&mut sim) {
            break ends_at;
        }
        sim.run_until(ends_at + 1, true);
    };
    let before_paying = carried(&sim);
    let taken = before_paying[0];
    let id = sim.player().unwrap();
    let account = crate::economy::AccountId::Household(sim.player_household().unwrap());
    let before = sim.ledger().balance(&account).unwrap();
    switch(&mut sim, false);
    sim.step();
    assert!(sim.world().resource::<Joints>().contains(id));
    let done = Intent::CompleteInteraction {
        quality: 1.0,
        elapsed: 1,
    };
    send(&mut sim, done);
    while task(&sim).is_some() {
        sim.step();
    }
    assert!(sim.now() < ends_at, "sein Abschluss wirkt nicht");
    assert_eq!(kinds(&mut sim), [PlayerEventKind::Finished]);
    assert!(!sim.world().resource::<Joints>().contains(id));
    assert_eq!(carried(&sim), [0, before_paying[1] + taken]);
    let price = city_core::Money(CONTENT.goods["groceries"].price.0 * i64::from(taken));
    assert_eq!(before - sim.ledger().balance(&account).unwrap(), price);
    assert_sound(&sim);
}

/// `[Pose in einem anderen Raum, an]`: Er hat den Raum verlassen, die Interaktion endet
/// wie von Hand.
#[test]
fn einschalten_nach_dem_hinausgehen() {
    let (mut sim, _, player) = at_noon();
    stand_in(&mut sim, "a_flat_2_room");
    send(&mut sim, choose("a_flat_2_bed", "bed.sleep"));
    sim.step();
    assert!(task(&sim).is_some());
    kinds(&mut sim);
    stand_in(&mut sim, "a_flat_2_bath");
    switch(&mut sim, true);
    sim.step();
    assert_eq!(
        kinds(&mut sim),
        [PlayerEventKind::Aborted(AbortReason::PlayerAborted)]
    );
    let bath = place(&sim, "a_flat_2_bath");
    assert_eq!(place_of(sim.world(), player), Some(bath));
    assert_sound(&sim);
}

/// Wer von Hand schläft, wacht im Autopilot vom Hunger auf, nicht erst am Ende.
#[test]
fn einschalten_weckt_hungrige() {
    let (mut sim, _, player) = at_noon();
    send(&mut sim, choose("a_flat_2_bed", "bed.sleep"));
    sim.step();
    set_needs(&mut sim, player, &[("hunger", 1.0), ("thirst", 1.0)]);
    let end = |sim: &SimWorld| {
        sim.world()
            .get::<ActiveInteraction>(player)
            .map(|a| a.ends_at)
    };
    assert!(end(&sim).unwrap() > sim.now() + HOUR);
    switch(&mut sim, true);
    sim.step();
    assert_eq!(end(&sim), Some(sim.now()));
}

/// Beim ersten Vorkommen jedes Schritts jedes Tasks in 14 Tagen ausgeschaltet: Der
/// Schritt endet oder bricht ab, es folgt keiner mehr, und nichts geht verloren.
#[test]
fn ausschalten_in_jedem_task() {
    let (mut sim, _) = start(None, 3);
    switch(&mut sim, true);
    let mut seen = std::collections::BTreeSet::new();
    while sim.now() < SimTime::at(14, 0, 0) {
        sim.run_until(sim.next_event_tick(sim.now()), true);
        sim.step();
        let Some((task_id, step)) = task(&sim).map(|t| (t.task_id.clone(), t.step)) else {
            continue;
        };
        let (_, what) = phase(&sim).unwrap();
        if !seen.insert((task_id.clone(), step, what)) {
            continue;
        }
        let mut off = copy(&sim);
        switch(&mut off, false);
        let until = off.now() + 12 * HOUR;
        off.step();
        while task(&off).is_some() {
            assert!(off.now() < until, "{task_id} {step} endet nicht");
            off.run_until(off.now() + MINUTE, true);
            assert_sound(&off);
        }
        off.drain_task_events();
        run_checked(&mut off, HOUR, true);
        let id = off.player().unwrap();
        assert!(off.drain_task_events().iter().all(|e| e.agent != id));
    }
    assert_sound(&sim);
    let tasks: std::collections::BTreeSet<&str> = seen.iter().map(|(t, ..)| t.as_str()).collect();
    for want in [GROCERIES, "food.cook", "bed.sleep"] {
        assert!(tasks.contains(want), "{want} fehlt: {seen:?}");
    }
    assert!(seen.iter().any(|(_, _, what)| what == "steht an"));
    assert!(seen.len() >= 25, "nur {}: {seen:?}", seen.len());
}

/// Rechnet im Autopilot, bis er `interaction` ausführt.
fn until_doing(sim: &mut SimWorld, interaction: &str, limit: SimTime) {
    while phase(sim).is_none_or(|(_, what)| what != interaction) {
        assert!(sim.now() < limit, "{interaction} kommt nicht");
        sim.run_until(sim.next_event_tick(sim.now()), true);
        sim.step();
    }
}

/// Im Autopilot am ersten Abend, hungrig in seiner Wohnung: Die Läden haben zu, er isst aus
/// dem Vorrat.
fn hungry_at_home(sim: &mut SimWorld) {
    sim.run_until(SimTime::at(0, 22, 0), true);
    let player = player_of(sim);
    set_needs(sim, player, &[("hunger", 5.0), ("energy", 90.0)]);
    switch(sim, true);
}

/// Eine Wahl schaltet aus, aber was er gerade tut, läuft weiter: Sie wird abgelehnt.
/// Abbrechen kann er es danach.
#[test]
fn wahl_waehrend_der_interaktion() {
    let (mut sim, _) = start(None, 3);
    hungry_at_home(&mut sim);
    until_doing(&mut sim, "stove.cook", SimTime::at(1, 0, 0));
    let id = sim.player().unwrap();
    let running = phase(&sim);
    send(&mut sim, choose("a_flat_2_bed", "bed.sleep"));
    sim.step();
    assert_eq!(sim.autopilot_since(), None);
    let busy = PlayerEventKind::Rejected(InteractionError::AgentBusy(id));
    assert_eq!(kinds(&mut sim), [busy]);
    assert_eq!(phase(&sim), running);
    send(&mut sim, Intent::AbortInteraction);
    sim.step();
    let aborted = PlayerEventKind::Aborted(AbortReason::PlayerAborted);
    assert_eq!(kinds(&mut sim), [aborted]);
    assert_sound(&sim);
    let player = player_of(&sim);
    assert_idle(&mut sim, player);
}

/// Beginnt im Autopilot den Task `task_id` mit diesen Bindungen, egal was er gerade tut.
fn begin(sim: &mut SimWorld, task_id: &str, bindings: BTreeMap<String, Binding>) {
    let id = sim.player().unwrap();
    let (here, until) = (
        place_of(sim.world(), player_of(sim)).unwrap(),
        sim.now() + HOUR,
    );
    assert!(sim.park_agent_for_test(id, here, until));
    let player = player_of(sim);
    let choice = TaskChoice {
        task_id: task_id.into(),
        bindings,
        first_target: None,
    };
    let world = sim.world_mut();
    let access = crate::ai::agent_access(world, player);
    begin_task(world, id, player, choice, &access);
    crate::queues::settle_queues(world);
}

/// Im Autopilot am Mittag im Kiosk, er nimmt gerade ein Bier. Das wählt er selten, deshalb
/// beginnt der Test den Kauf.
fn takes_beer() -> SimWorld {
    let mut sim = at_kiosk();
    switch(&mut sim, true);
    sim.step();
    let [shop, front] = ["kiosk_shop", "sidewalk_b"].map(|key| Binding::Place(place(&sim, key)));
    let bindings = [("shop", shop), ("front", front)].map(|(name, at)| (name.to_owned(), at));
    loop {
        begin(&mut sim, "kiosk.buy_drink", bindings.clone().into());
        if phase(&sim).is_some_and(|(_, what)| what == "goods.take_beer") {
            return sim;
        }
        assert!(sim.now() < NOON + HOUR);
        sim.step();
    }
}

/// Wählt von Hand `interaction`, bis sie beginnt, und wartet ihr Ende ab.
fn does_by_hand(sim: &mut SimWorld, object: &str, interaction: &str) {
    let until = sim.now() + HOUR;
    kinds(sim);
    let mut got = Vec::new();
    while !got.contains(&PlayerEventKind::Finished) {
        assert!(sim.now() < until, "{interaction}: {got:?}");
        if task(sim).is_none() {
            send(sim, choose(object, interaction));
        }
        sim.step();
        got = kinds(sim);
    }
}

/// Ausgeschaltet zwischen der Kasse und dem letzten Schluck, mit `O` oder mit `F`: Das
/// bezahlte Getränk bleibt ihm. Er trinkt es zu Hause aus, auch wenn der Kiosk zu hat, und
/// gibt das Leergut ab. Danach ist seine Tasche leer.
#[test]
fn getraenk_wird_er_von_hand_los() {
    const FINISH: &str = "drink.finish";
    const FRIDGE: &str = "a_flat_2_fridge";
    let offers = |sim: &SimWorld| {
        let all = sim.player_options(object_id("mini", FRIDGE));
        all.into_iter().find(|o| o.interaction == FINISH)
    };
    let bought = takes_beer();
    for (at, abort) in [
        (PAY, false),
        ("unterwegs", false),
        ("unterwegs", true),
        ("item.consume", false),
        ("item.consume", true),
    ] {
        let mut sim = copy(&bought);
        until_doing(&mut sim, PAY, NOON + 2 * HOUR);
        until_doing(&mut sim, at, NOON + 2 * HOUR);
        assert_eq!(task(&sim).unwrap().task_id, "kiosk.buy_drink");
        switch(&mut sim, false);
        if abort {
            send(&mut sim, Intent::AbortInteraction);
        }
        sim.step();
        while task(&sim).is_some() {
            sim.step();
        }
        let what = format!("{at}, abgebrochen: {abort}");
        assert_eq!(carried(&sim), [0, 1], "{what}");
        let full = 1 - empties(&sim);
        assert_eq!(full == 0, at == "item.consume" && !abort, "{what}");

        // Um Mitternacht hat der Kiosk zu.
        sim.run_until(SimTime::at(2, 0, 0), true);
        stand_in(&mut sim, "a_flat_2_room");
        sim.step();
        assert_eq!(
            offers(&sim).map(|o| o.blocked),
            (full == 1).then_some(None),
            "{what}"
        );
        if full == 1 {
            let player = player_of(&sim);
            let fun = |sim: &SimWorld| sim.needs_now(player).unwrap().values["fun"];
            let before = fun(&sim);
            does_by_hand(&mut sim, FRIDGE, FINISH);
            assert!(fun(&sim) > before + 10.0, "{what}");
        }
        assert_eq!((carried(&sim), empties(&sim)), ([0, 1], 1), "{what}");
        assert_eq!(offers(&sim), None, "{what}");

        sim.run_until(SimTime::at(2, 12, 0), true);
        stand_in(&mut sim, "kiosk_shop");
        does_by_hand(&mut sim, "kiosk_deposit_machine", "deposit.return");
        assert_eq!(carried(&sim), [0, 0], "{what}");
        assert_sound(&sim);
    }
}

/// Wartet er am Objekt auf Personal, wartet er nach dem Ausschalten weiter und hört, dass
/// niemand kam. Wartet er auf ein Objekt, bricht der Task gleich ab, ohne Antwort.
#[test]
fn ausschalten_beim_warten() {
    let mut reg = registry();
    let wait = StepDef::Wait {
        until: WaitCondition::ObjectFlag("$tap".into(), "broken".into(), true),
        timeout: GameDuration::Minutes(20),
    };
    let handover = StepDef::Interact {
        id: Some("counter.handover".into()),
        tag: None,
        at: "$shop".into(),
        item: None,
        bind: None,
        compensate: None,
        discharges: Vec::new(),
    };
    for (id, input, step) in [
        ("test.wait", "tap", wait),
        ("test.handover", "shop", handover),
    ] {
        let mut def = reg.tasks["shop.checkout"].clone();
        (def.id, def.inputs, def.steps) = (id.into(), vec![input.into()], vec![step]);
        reg.tasks.insert(id.into(), def);
    }
    let engaged = |name: &str, binding: fn(&SimWorld) -> Binding, id: &str| {
        let (mut sim, _) = with_player(&reg, &START);
        sim.run_until(NOON, true);
        stand_in(&mut sim, "kiosk_shop");
        sim.step();
        send_staff_away(&mut sim);
        switch(&mut sim, true);
        sim.step();
        let bindings = BTreeMap::from([(name.to_owned(), binding(&sim))]);
        begin(&mut sim, id, bindings);
        kinds(&mut sim);
        sim
    };

    let shop = |sim: &SimWorld| Binding::Place(place(sim, "kiosk_shop"));
    let mut sim = engaged("shop", shop, "test.handover");
    let Some(TaskPhase::AwaitingPartners { until }) = task(&sim).map(|t| t.phase.clone()) else {
        panic!("{:?}", task(&sim));
    };
    switch(&mut sim, false);
    sim.run_until(until, true);
    assert_eq!(sim.autopilot_since(), None);
    assert!(kinds(&mut sim).is_empty() && task(&sim).is_some());
    sim.run_until(until + 2, true);
    let missing = PlayerEventKind::Aborted(AbortReason::PartnerMissing);
    assert_eq!(kinds(&mut sim), [missing]);
    assert_sound(&sim);

    let tap = |_: &SimWorld| Binding::Object(object_id("mini", "a_flat_2_faucet"));
    let mut sim = engaged("tap", tap, "test.wait");
    let waiting = task(&sim).map(|t| t.phase.clone());
    assert!(
        matches!(waiting, Some(TaskPhase::Waiting { .. })),
        "{waiting:?}"
    );
    switch(&mut sim, false);
    sim.step();
    assert!(task(&sim).is_none() && kinds(&mut sim).is_empty());
    assert_sound(&sim);
}

/// Im Schlaf wird es kalt: Im Autopilot rechnet die Simulation den Weckreiz neu und weckt
/// ihn früher, von Hand schläft er weiter.
#[test]
fn neue_raten_wecken_nur_im_autopilot() {
    for on in [false, true] {
        let (mut sim, _, player) = at_noon();
        let calm = [
            ("hunger", 90.0),
            ("thirst", 90.0),
            ("bladder", 90.0),
            ("hygiene", 90.0),
        ];
        set_needs(&mut sim, player, &calm);
        send(&mut sim, choose("a_flat_2_bed", "bed.sleep"));
        sim.step();
        switch(&mut sim, on);
        sim.step();
        let end = |sim: &SimWorld| {
            let active = sim.world().get::<ActiveInteraction>(player);
            active.map(|a| a.ends_at).unwrap()
        };
        let before = end(&sim);
        assert!(before > sim.now() + HOUR);
        let thirsty = BTreeMap::from([("thirst".to_owned(), RateModifier::extra(150.0))]);
        let source = ModifierSource::RoomClimate;
        assert!(set_rate_modifier(sim.world_mut(), player, source, thirsty));
        assert_eq!(end(&sim) < before, on);
    }
}

/// Interaktionen, die es von Hand nicht gibt, enden nach dem Ausschalten wie sonst.
#[test]
fn ausschalten_ohne_modus_von_hand() {
    // Kalt essen: Herd kaputt, Zutaten da.
    let (mut cold, _) = start(None, 6);
    assert!(cold.fail_object_for_test(object_id("mini", "a_flat_2_stove")));
    hungry_at_home(&mut cold);
    until_doing(&mut cold, "stove.eat_cold", SimTime::at(1, 0, 0));
    // Tafel: kein Geld, kein Vorrat. Er bekommt, was er auch von Hand bekäme (Notiz 0070).
    // Ohne Pfand, sonst kaufte er vorher etwas.
    let mut reg = without_job();
    without_foraging(&mut reg);
    let broke = PlayerStartDef {
        balance: Some(Money::ZERO),
        pantry: Some(0),
        ..PlayerStartDef::default()
    };
    let (mut bank, _) = with_player(&reg, &broke);
    switch(&mut bank, true);
    until_doing(&mut bank, "foodbank.take", SimTime::at(5, 0, 0));
    // Getränk: Er hat es erst in der Hand.
    let beer = takes_beer();

    for (mut sim, name, want) in [
        (cold, "stove.eat_cold", None),
        (bank, "foodbank.take", Some([0, 6])),
        (beer, "goods.take_beer", Some([1, 0])),
    ] {
        // Leergut kann er daneben noch tragen.
        let carried = goods;
        let before = carried(&sim);
        let player = player_of(&sim);
        let hunger = |sim: &SimWorld| sim.needs_now(player).unwrap().values["hunger"];
        let ends_at = sim
            .world()
            .get::<ActiveInteraction>(player)
            .unwrap()
            .ends_at;
        kinds(&mut sim);
        switch(&mut sim, false);
        sim.run_until(ends_at, true);
        assert_eq!(phase(&sim).unwrap().1, name);
        let hungry = hunger(&sim);
        sim.step();
        assert!(task(&sim).is_none(), "{name}");
        assert_eq!(kinds(&mut sim), [PlayerEventKind::Finished], "{name}");
        assert_sound(&sim);
        match want {
            Some(want) => assert_eq!(carried(&sim), want, "{name}"),
            None => {
                assert_eq!(before, [0, 1]);
                assert_eq!(carried(&sim), [0, 0]);
                assert!(hunger(&sim) > hungry + 20.0);
            }
        }
        // Unbezahltes geht zurück, sobald er den Laden verlässt.
        stand_in(&mut sim, "main_street");
        sim.step();
        assert_eq!(carried(&sim)[0], 0, "{name}");
        assert_sound(&sim);
        assert_idle(&mut sim, player);
    }
}

/// Eingeschaltet, wo er nicht hingehört, geht er binnen 30 Minuten hinaus: aus fremden
/// Wohnungen, Lagern, Personalräumen und geschlossenen Läden, zu jeder Tageszeit.
#[test]
fn einschalten_an_fremden_orten() {
    for at in [
        SimTime::at(1, 3, 0),
        NOON,
        SimTime::at(1, 21, 0),
        SimTime::at(6, 12, 0),
    ] {
        let (mut base, _) = start(None, 3);
        base.run_until(at, true);
        for key in [
            "a_cellar",
            "a_flat_1_living",
            "a_flat_3_bedroom",
            "a_flat_6_bath",
            "agency_office",
            "b_flat_4_bath",
            "b_flat_6_bedroom",
            "c_flat_1_living",
            "bakery_shop",
            "bakehouse",
            "bakery_staff_room",
            "kiosk_shop",
            "kiosk_storage",
            "food_bank",
            "shelter_dorm",
        ] {
            let mut sim = copy(&base);
            let player = player_of(&sim);
            stand_in(&mut sim, key);
            sim.step();
            let here = place(&sim, key);
            assert_eq!(place_of(sim.world(), player), Some(here));
            let unit = sim.world().resource::<PlaceIndex>().places_in_unit(here);
            switch(&mut sim, true);
            let until = sim.now() + 30 * MINUTE;
            // Saal und Waschraum sind für alle da, dort darf er auch bleiben (Issue #246).
            let public = ["community_hall", "community_washroom"].map(|key| place(&sim, key));
            let unit: Vec<_> = (unit.into_iter()).filter(|p| !public.contains(p)).collect();
            let open = ["bakery_shop", "kiosk_shop", "food_bank"].map(|key| place(&sim, key));
            while unit.contains(&place_of(sim.world(), player).unwrap()) {
                assert!(sim.now() < until, "{key} um {at}: {:?}", phase(&sim));
                sim.run_until(sim.now() + MINUTE, true);
                assert_sound(&sim);
                // Wo keine Kundschaft hindarf, tut er unterwegs hinaus auch nichts.
                let interacts = |t: &&CurrentTask| matches!(t.phase, TaskPhase::Interacting { .. });
                let doing = task(&sim).filter(interacts);
                let here = doing.map(|t| t.place).filter(|at| unit.contains(at));
                assert!(
                    here.is_none_or(|at| open.contains(&at)),
                    "{key} um {at}: {:?}",
                    phase(&sim)
                );
            }
        }
    }
}

/// Die Räumung trifft ihn mitten im Einkauf: Er bricht ab, bleibt im Autopilot und kommt
/// ohne Wohnung zurecht.
#[test]
fn zwangsraeumung_im_autopilot() {
    let base = sets_out();
    let all = changes(copy(&base), is_shopping);
    for (at, (_, name)) in &all {
        let mut sim = copy(&base);
        sim.run_until(*at, true);
        let household = sim.player_household().unwrap();
        let now = sim.now();
        let cause = crate::rent::EndCause::Eviction;
        crate::rent::move_out(sim.world_mut(), household, cause, now);
        assert!(sim.player_homeless() && sim.autopilot(), "{name}");
        assert!(sim.autopilot_since().is_some() && task(&sim).is_none());
        assert_eq!(carried(&sim)[0], 0, "{name}: nichts Unbezahltes");
        assert!(!chores(&sim).days.contains_key(&household));
        run_checked(&mut sim, 2 * HOUR, true);
        switch(&mut sim, false);
        run_checked(&mut sim, HOUR, true);
    }
}

/// Offene Mängel meldet er bei der ersten Wahl in seiner Wohnung, auch einen vom Start,
/// mit der Frist eines Mieters. Von Hand meldet er nichts.
#[test]
fn meldet_maengel_bei_der_ersten_wahl() {
    let mut reg = registry();
    let broken = city_content::ObjectOverride {
        broken: Some(true),
        ..city_content::ObjectOverride::default()
    };
    reg.override_placed_object("mini", "a_flat_2_radiator", &broken)
        .unwrap();
    let (mut sim, _) = with_player(&reg, &START);
    sim.set_decision_logging(true);
    let reported = |sim: &SimWorld| {
        let all = sim.player_defects();
        all.iter().map(|d| d.reported_at).collect::<Vec<_>>()
    };
    sim.run_until(NOON, true);
    assert_eq!(reported(&sim), [None]);
    // Unterwegs merkt er nichts.
    stand_in(&mut sim, "main_street");
    switch(&mut sim, true);
    sim.step();
    assert_eq!(reported(&sim), [None]);
    switch(&mut sim, false);
    stand_in(&mut sim, "a_flat_2_room");
    sim.run_until(NOON + HOUR, true);
    assert_eq!(reported(&sim), [None]);

    let at = sim.now();
    switch(&mut sim, true);
    sim.step();
    assert_eq!(reported(&sim), [Some(at)]);
    assert!(sim.player_defects()[0].deadline.is_some());

    // Ein späterer Ausfall, während er zu Hause untätig oder beschäftigt ist.
    let faucet = object_id("mini", "a_flat_2_faucet");
    assert!(sim.fail_object_for_test(faucet));
    let player = player_of(&sim);
    let home = sim.world().resource::<PlaceIndex>();
    let home = home.places_in_unit(place(&sim, "a_flat_2_room"));
    let last = |sim: &SimWorld| decisions(sim, player).last().unwrap().at;
    loop {
        let report = |sim: &SimWorld| {
            let all = sim.world().resource::<crate::maintenance::Defects>();
            let defect = all.open_at(faucet).unwrap();
            defect.report.as_ref().map(|r| r.reported_at)
        };
        assert_eq!(report(&sim), None);
        sim.run_until(sim.next_event_tick(sim.now()), true);
        let at_home = home.contains(&place_of(sim.world(), player).unwrap());
        let at = sim.now();
        sim.step();
        if last(&sim) == at && at_home {
            assert_eq!(report(&sim), Some(at));
            break;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    /// Beliebige Folgen aus Umschalten, Pose, Wahl und Abbruch.
    #[test]
    fn beliebig_umschalten(
        shopping in any::<bool>(),
        steps in prop::collection::vec((0u8..12, 1u64..600), 1..24),
    ) {
        static BASES: LazyLock<[crate::save::SimState; 2]> =
            LazyLock::new(|| [at_kiosk(), sets_out()].map(|sim| sim.snapshot()));
        let base = BASES[usize::from(shopping)].clone();
        let (base, _) = SimWorld::restore(base, &CONTENT, None).unwrap();
        let hashes = [true, false].map(|fast| {
            let mut sim = copy(&base);
            for &(what, wait) in &steps {
                match what {
                    0..=2 => switch(&mut sim, true),
                    3 | 4 => switch(&mut sim, false),
                    5 => stand_in(&mut sim, "main_street"),
                    6 => stand_in(&mut sim, "kiosk_shop"),
                    7 => send(&mut sim, choose("kiosk_display_1", "goods.take_groceries")),
                    8 => send(&mut sim, choose("kiosk_display_1", "goods.take_snack")),
                    9 | 10 => send(&mut sim, choose("kiosk_counter_1", PAY)),
                    _ => send(&mut sim, Intent::AbortInteraction),
                }
                sim.run_until(sim.now() + wait, fast);
                assert_sound(&sim);
            }
            sim.state_hash()
        });
        prop_assert_eq!(hashes[0], hashes[1]);
    }
}
