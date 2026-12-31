//! Regeln im Kleinen. Läufe über Tage mit und ohne Ereignissprung stehen in
//! `city_headless/tests/rueckblick.rs`.

use super::super::tests::{START, registry, with_player};
use super::*;
use crate::economy::{BookingError, Bookings, post};
use crate::player::{MessageKind, Stop};
use crate::population::object_id;
use crate::test_support::{credit, set_needs};
use city_content::PlayerStartDef;
use city_core::{ContractId, FlowCategory, Intent, LapseGoal};
use std::collections::BTreeSet;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;

fn sated() -> (SimWorld, Entity) {
    let (mut sim, player) = with_player(&registry(), &START);
    set_needs(&mut sim, player, &[]);
    (sim, player)
}

/// Schlaf ab jetzt, mit Wecker, wenn `alarm` gesetzt ist.
fn sleep(sim: &mut SimWorld, alarm: Option<SimTime>) {
    let choose = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
    if alarm.is_some() {
        let goal = Some(LapseGoal { until: alarm });
        sim.push_intent(sim.now(), Intent::SetLapse(goal)).unwrap();
    }
}

fn recap(sim: &SimWorld) -> &Recap {
    sim.player_recap().unwrap()
}

fn last(sim: &SimWorld) -> Option<&ClosedPeriod> {
    recap(sim).last.as_ref()
}

fn account(sim: &SimWorld) -> AccountId {
    AccountId::Household(sim.player_household().unwrap())
}

/// Ab vier Stunden Schlaf schließt der Zeitraum, auch bei Abbruch mit F. Einen Tick
/// weniger läuft er weiter, mit allem, was schon drinsteht.
#[test]
fn vier_stunden_schlaf() {
    for (slept, closes) in [(4 * HOUR, true), (4 * HOUR - 1, false)] {
        for abort in [true, false] {
            let (mut sim, _) = sated();
            let home = account(&sim);
            credit(&mut sim, &home, Money(77));
            let end = SimTime(slept);
            sleep(&mut sim, (!abort).then_some(end));
            sim.run_until(end, true);
            assert!(sim.player_task().is_some());
            assert_eq!(last(&sim), None);
            if abort {
                sim.push_intent(end, Intent::AbortInteraction).unwrap();
            }
            sim.step();
            assert_eq!(sim.player_task(), None);
            let recap = recap(&sim);
            let counted = match &recap.last {
                Some(last) => {
                    assert_eq!((last.until, recap.open.since), (end, end));
                    assert_eq!(recap.open.opening, last.closing);
                    assert_eq!(recap.open.change(), Money::ZERO);
                    &last.period
                }
                None => &recap.open,
            };
            assert_eq!(recap.last.is_some(), closes, "{slept} {abort}");
            assert_eq!(counted.since, SimTime(0));
            assert_eq!(counted.opening, Money::from_euros(250));
            assert_eq!(counted.change(), Money(77));
        }
    }
}

/// Schläft von `from` bis `until`, der Wecker klingelt dann.
fn nap(sim: &mut SimWorld, player: Entity, from: SimTime, until: SimTime) {
    sim.run_until(from, true);
    set_needs(sim, player, &[]);
    sleep(sim, Some(until));
    sim.run_until(until + 1, true);
    assert_eq!(sim.player_task(), None);
}

/// Aus dem Spieltest: Er schläft bis 00:40, wacht auf und schläft bis 05:50 weiter. Der
/// Rückblick kommt einmal, am Morgen, und umfasst den ganzen Tag davor.
#[test]
fn einmal_je_nacht_am_morgen() {
    let (mut sim, player) = sated();
    let home = account(&sim);
    let first = SimTime::at(0, 7, 0);
    nap(&mut sim, player, SimTime(0), first);
    assert_eq!(last(&sim).unwrap().until, first);
    credit(&mut sim, &home, Money(11));
    nap(
        &mut sim,
        player,
        SimTime::at(0, 20, 0),
        SimTime::at(1, 0, 40),
    );
    assert_eq!(last(&sim).unwrap().until, first, "noch Nacht");
    credit(&mut sim, &home, Money(22));
    // Auch ein kurzer Rest genügt, die Nacht zählt zusammen.
    let morning = SimTime::at(1, 5, 50);
    nap(&mut sim, player, SimTime::at(1, 2, 0), morning);
    let closed = last(&sim).unwrap();
    assert_eq!((closed.period.since, closed.until), (first, morning));
    assert_eq!(closed.period.income.values().sum::<Money>(), Money(33));
    // Legt er sich noch einmal hin, kommt am selben Tag keiner mehr.
    nap(
        &mut sim,
        player,
        SimTime::at(1, 6, 0),
        SimTime::at(1, 11, 0),
    );
    assert_eq!(last(&sim).unwrap().until, morning);
}

/// Wer nachts aufwacht und wach bleibt, bekommt ihn um 04:00. Bleibt er zu kurz liegen, erst
/// nach dem nächsten Schlaf.
#[test]
fn wach_bis_zum_morgen() {
    for (slept, closes) in [(4 * HOUR, true), (4 * HOUR - 1, false)] {
        for jump in [true, false] {
            let (mut sim, player) = sated();
            let from = SimTime::at(0, 21, 0);
            nap(&mut sim, player, from, from + slept);
            let dawn = SimTime::at(1, 4, 0);
            sim.run_until(dawn, jump);
            assert_eq!(last(&sim), None);
            // Ein Stand von genau hier schließt nicht schon beim Laden.
            let mut loaded = SimWorld::restore(sim.snapshot(), &registry(), None)
                .unwrap()
                .0;
            assert_eq!(last(&loaded), None);
            for sim in [&mut sim, &mut loaded] {
                sim.step();
                assert_eq!(last(sim).map(|l| l.until), closes.then_some(dawn));
            }
            assert_eq!(sim.state_hash(), loaded.state_hash());
        }
    }
}

/// Wer nachts arbeitet und am Tag schläft, bekommt seinen Rückblick beim Aufwachen, jeden
/// Tag einen.
#[test]
fn schlaf_am_tag() {
    let (mut sim, player) = sated();
    for day in 0..3 {
        let until = SimTime::at(day, 15, 0);
        nap(&mut sim, player, SimTime::at(day, 8, 0), until);
        assert_eq!(last(&sim).unwrap().until, until);
    }
}

/// Andere Tätigkeiten schließen nichts, auch nicht, wenn sie so lange dauern.
#[test]
fn nur_schlaf_zaehlt() {
    let (mut sim, player) = sated();
    sleep(&mut sim, None);
    sim.step();
    let mut active = sim
        .world()
        .get::<ActiveInteraction>(player)
        .unwrap()
        .clone();
    active.interaction_id = "faucet.drink".into();
    let now = SimTime(6 * HOUR);
    interaction_ended(sim.world_mut(), player, &active, now);
    assert!(!recap(&sim).due);
    active.interaction_id = "bed.sleep".into();
    // Der Schlaf eines anderen auch nicht.
    let agents = &sim.world().resource::<crate::scheduler::AgentIndex>().0;
    let other = *agents.values().find(|&&e| e != player).unwrap();
    interaction_ended(sim.world_mut(), other, &active, now);
    assert!(!recap(&sim).due);
    interaction_ended(sim.world_mut(), player, &active, now);
    assert!(recap(&sim).due && last(&sim).is_none());
    sim.step();
    assert!(!recap(&sim).due && last(&sim).is_some());
}

/// Hält der Zeitraffer, etwa bei einem roten Bedürfnis, schläft er weiter. Der Rückblick
/// kommt erst mit dem Ende des Schlafs.
#[test]
fn halt_ist_kein_aufwachen() {
    let (mut sim, player) = sated();
    sleep(&mut sim, Some(SimTime(7 * HOUR)));
    sim.run_until(SimTime(5 * HOUR), true);
    assert!(sim.set_need_for_test(sim.player().unwrap(), "bladder", 5.0));
    assert_eq!(sim.run_until_halt(SimTime(6 * HOUR), true), Stop::Halt);
    assert!(is_player(sim.world(), player) && sim.player_task().is_some());
    assert_eq!(last(&sim), None);
    sim.run_until(SimTime(8 * HOUR), true);
    assert_eq!(last(&sim).unwrap().until, SimTime(7 * HOUR));
}

/// Wacht er im Tick des Zahltags auf, stehen Miete und Sozialleistung schon darin, samt
/// ihren Nachrichten; der nächste Zeitraum beginnt leer.
#[test]
fn aufwachen_am_zahltag() {
    let (mut sim, player) = sated();
    sim.run_until(SimTime::at(7, 1, 0), true);
    set_needs(&mut sim, player, &[]);
    let payday = SimTime::at(7, 8, 0);
    sleep(&mut sim, Some(payday));
    sim.run_until(payday, true);
    assert_eq!(last(&sim), None);
    sim.step();
    let recap = recap(&sim);
    let last = recap.last.as_ref().unwrap();
    assert_eq!(last.until, payday);
    let (income, expenses) = (&last.period.income, &last.period.expenses);
    assert!(expenses.keys().eq(&[RecapKind::Rent]), "{expenses:?}");
    assert!(income.keys().eq(&[RecapKind::SocialBenefit]), "{income:?}");
    assert_eq!(sim.ledger().balance(&account(&sim)), Some(last.closing));
    let open = RecapPeriod::new(payday, last.closing, last.end_message);
    assert_eq!((&recap.open, recap.due), (&open, false));
    let end = sim.player_messages().next_back().unwrap().id + 1;
    assert_eq!(last.end_message, end);
    assert!(end - last.period.first_message >= 2);
}

/// Räumung im Schlaf oder im Tick des Weckers: Der letzte Zeitraum endet nach Kaution und
/// Wegzug, mit der Nachricht, und nur einmal.
#[test]
fn raeumung_im_schlaf() {
    raeumung(None);
    raeumung(Some(SimTime::at(28, 8, 0)));
}

fn raeumung(alarm: Option<SimTime>) {
    let mut reg = registry();
    let mut def = reg.district("mini").unwrap().clone();
    def.id = "teuer".into();
    let mut units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.find(|u| u.id == "a_flat_2").unwrap();
    flat.rent = Some(Money::from_euros(200));
    drop(units);
    reg.insert_district(def).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "teuer").unwrap();
    let broke = PlayerStartDef {
        balance: Some(Money(1_234)),
        ..PlayerStartDef::default()
    };
    sim.spawn_player(&reg, "teuer", &broke).unwrap();
    let home = account(&sim);
    let eviction = SimTime::at(28, 8, 0);
    sim.run_until(SimTime::at(28, 2, 0), true);
    let choose = Intent::ChooseInteraction {
        object: object_id("teuer", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
    if alarm.is_some() {
        let goal = Some(LapseGoal { until: alarm });
        sim.push_intent(sim.now(), Intent::SetLapse(goal)).unwrap();
        sim.step();
        let entity = sim.world().resource::<super::super::Player>().entity;
        let active = sim.world().get::<ActiveInteraction>(entity).unwrap();
        assert_eq!(Some(active.ends_at), alarm);
    }
    sim.run_until(eviction, true);
    assert!(sim.player_task().is_some() && last(&sim).is_none());
    sim.step();
    assert!(sim.player_homeless());
    let last = last(&sim).unwrap().clone();
    assert_eq!(last.until, eviction);
    assert!(last.closing.is_positive());
    assert_eq!(
        (last.period.since, last.period.opening),
        (SimTime(0), Money(1_234))
    );
    assert!(!last.period.expenses.contains_key(&RecapKind::MovingAway));
    let mut news = sim.player_messages().rev().map(|m| (m.id, &m.kind));
    let (stored, kind) = news.next().unwrap();
    assert!(matches!(kind, MessageKind::Stored { .. }));
    assert!(matches!(
        news.next(),
        Some((_, MessageKind::Eviction { .. }))
    ));
    assert_eq!(stored + 1, last.end_message);
    assert_eq!(sim.ledger().balance(&home), Some(last.closing));
    // Der nächste Zeitraum läuft.
    assert_eq!(recap(&sim).open.since, eviction);
}

/// Nur was gebucht ist, zählt, und nur an der eigenen Kasse.
#[test]
fn nur_gelungene_buchungen() {
    let (mut sim, _) = sated();
    let own = Party::Account(account(&sim));
    let shop = Party::OutsideWorld(FlowCategory::MovingAway);
    let accounts = sim.ledger().accounts().map(|(id, _)| id.clone());
    let other = accounts.filter(|id| Party::Account(id.clone()) != own);
    let other = Party::Account(other.last().unwrap());
    let mut book = |from: &Party, to: &Party, cents| {
        let purpose = BookingPurpose::Rent {
            contract: ContractId::new(1),
            late: true,
        };
        sim.world_mut()
            .resource_scope(|world, mut ledger: Mut<Ledger>| {
                let log = &mut world.resource_mut::<Bookings>();
                let (from, to) = (from.clone(), to.clone());
                post(
                    &mut ledger,
                    log,
                    SimTime(0),
                    from,
                    to,
                    Money(cents),
                    purpose,
                )
            })
    };
    let error = book(&own, &shop, 99_999_999).unwrap_err();
    assert!(matches!(error, BookingError::InsufficientFunds { .. }));
    let incoming = Party::OutsideWorld(FlowCategory::Pension);
    book(&incoming, &other, 500).unwrap();
    book(&own, &shop, 30).unwrap();
    book(&own, &shop, 12).unwrap();
    book(&incoming, &own, 5).unwrap();
    let open = &recap(&sim).open;
    let one = |cents| RecapSums::from([(RecapKind::RentArrears, Money(cents))]);
    assert_eq!((&open.expenses, &open.income), (&one(42), &one(5)));
}

type Change = Box<dyn Fn(&mut Recap)>;

/// Jedes Feld steht im Hash, und ohne Rückblick nichts.
#[test]
fn jedes_feld_im_hash() {
    let (mut sim, _) = sated();
    sleep(&mut sim, Some(SimTime(5 * HOUR)));
    sim.run_until(SimTime(6 * HOUR), true);
    let base = sim.player_recap().unwrap().clone();
    let sums = |cents| RecapSums::from([(RecapKind::Wage, Money(cents))]);
    let kind = RecapSums::from([(RecapKind::Rent, Money(1))]);
    let changes: Vec<Change> = vec![
        Box::new(|_| ()),
        Box::new(|r| r.household = HouseholdId::new(1)),
        Box::new(|r| r.open.since = SimTime(9)),
        Box::new(|r| r.open.opening = Money(9)),
        Box::new(move |r| r.open.income = sums(1)),
        Box::new(move |r| r.open.income = sums(2)),
        Box::new(move |r| r.open.income = kind.clone()),
        Box::new(move |r| r.open.expenses = sums(1)),
        Box::new(|r| r.open.first_message = 9),
        Box::new(|r| r.last = None),
        Box::new(|r| r.last.as_mut().unwrap().period.since = SimTime(9)),
        Box::new(|r| r.last.as_mut().unwrap().period.opening = Money(9)),
        Box::new(move |r| r.last.as_mut().unwrap().period.income = sums(1)),
        Box::new(move |r| r.last.as_mut().unwrap().period.expenses = sums(1)),
        Box::new(|r| r.last.as_mut().unwrap().period.first_message = 9),
        Box::new(|r| r.last.as_mut().unwrap().until = SimTime(9)),
        Box::new(|r| r.last.as_mut().unwrap().closing = Money(9)),
        Box::new(|r| r.last.as_mut().unwrap().end_message = 9),
        Box::new(|r| r.slept = 9),
    ];
    let count = changes.len();
    let hashes = changes.iter().map(|change| {
        let mut recap = base.clone();
        change(&mut recap);
        sim.world_mut().resource_mut::<Ledger>().recap = Some(recap);
        sim.state_hash()
    });
    let mut hashes: BTreeSet<u64> = hashes.collect();
    assert_eq!(hashes.len(), count);
    sim.world_mut().resource_mut::<Ledger>().recap = None;
    assert!(hashes.insert(sim.state_hash()), "ohne Rückblick");
    // Ohne ihn kommt nichts in den Hash, nicht einmal eine Null: Das leere Kontenbuch hat
    // nur seine drei Längen.
    let (mut empty, mut want) = (StateHasher::default(), StateHasher::default());
    Ledger::default().hash_into(&mut empty);
    for _ in 0..3 {
        want.write_u64(0);
    }
    assert_eq!(empty.finish(), want.finish());
}

/// Bricht das Laden den Schlaf ab, weil sich das Bett geändert hat, ist auch das ein
/// Aufwachen, und es wartet nicht auf den nächsten Tick.
#[test]
fn abbruch_beim_laden() {
    let (mut sim, _) = sated();
    sleep(&mut sim, None);
    let now = SimTime(5 * HOUR);
    sim.run_until(now, true);
    let mut reg = registry();
    let mut bed = reg.interactions["bed.sleep"].clone();
    bed.effects.clear();
    reg.interactions.insert(bed.id.clone(), bed);
    let (loaded, report) = SimWorld::restore(sim.snapshot(), &reg, None).unwrap();
    assert_eq!(loaded.player_task(), None, "{report:?}");
    let recap = recap(&loaded);
    assert_eq!(recap.last.as_ref().unwrap().until, now);
    assert!(!recap.due);
}
