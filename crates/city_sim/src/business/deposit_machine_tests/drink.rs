//! Die ausgelieferten Aufgaben rund ums Getränk (Issue #79): kaufen und vor dem
//! Kiosk trinken, nach einem Abbruch austrinken, Leergut wegbringen.

use super::*;
use crate::ai::{begin_candidate_for_test, candidates_for_test};
use crate::choice::RETURN_EMPTIES_TASK;
use crate::execution::{CurrentTask, TaskEvent, TaskEventKind};
use crate::goods::empties::{Buyer, EmptiesFate};
use crate::goods::{ItemRules, world_invariant_violations};
use crate::test_support::{aborted, credit, debit, run_until_event, set_needs};

const BUY: &str = "kiosk.buy_drink";
const FINISH: &str = "kiosk.finish_drink";
const COOLER: ObjectId = ObjectId(41);
const BIN: ObjectId = ObjectId(43);
const DRINKS: [&str; 3] = ["beer", "lemonade", "water"];

/// Montag 10:00 im offenen Kiosk, mit Kühlschrank, Schlange und Mülleimer vor
/// der Tür. Dem Gast fehlt nur Spaß, in der Kasse liegen genau 50 €.
fn yard(seed: u64) -> Yard {
    let mut yard = Yard::new(seed);
    let floor = place(&yard.sim, "kiosk_floor");
    let street = place(&yard.sim, "street_main");
    for (id, ty, at) in [
        (COOLER, "drink_cooler", floor),
        (ObjectId(42), "queue", floor),
        (BIN, "trash_bin", street),
    ] {
        yard.sim.spawn_object(id, ty, at).unwrap();
    }
    for good in DRINKS {
        crate::test_support::stock(&mut yard.sim, COOLER, good, 5);
    }
    yard.sim.run_until(SimTime::at(0, 10, 0), true);
    yard.stand("kiosk_floor");
    credit(&mut yard.sim, &household(), Money::from_euros(45));
    set_needs(&mut yard.sim, yard.guest, &[("fun", 20.0)]);
    yard.sim.drain_task_events();
    yard.sim.drain_empties_events();
    yard
}

impl Yard {
    fn offers(&self, task: &str) -> bool {
        let all = candidates_for_test(self.sim.world(), GUEST);
        all.iter().any(|c| c.task_id == task)
    }

    fn begin_task(&mut self, task: &str) {
        begin_candidate_for_test(self.sim.world_mut(), GUEST, task).unwrap();
    }

    /// Bis der Gast keine Aufgabe mehr hat; seine Ereignisse.
    fn until_done(&mut self) -> Vec<TaskEvent> {
        let limit = self.sim.now() + SimTime::TICKS_PER_HOUR;
        while self.sim.world().get::<CurrentTask>(self.guest).is_some() {
            assert!(self.sim.now() < limit, "endet nicht");
            self.sim.step();
        }
        assert_eq!(world_invariant_violations(self.sim.world()), [""; 0]);
        let mut events = self.sim.drain_task_events();
        events.retain(|e| e.agent == GUEST);
        events
    }

    fn fates(&mut self) -> Vec<EmptiesFate> {
        let events = self.sim.drain_empties_events().into_iter();
        events
            .filter_map(|e| match e.kind {
                EmptiesEventKind::Fate(fate) => Some(fate),
                _ => None,
            })
            .collect()
    }
}

fn arrivals(events: &[TaskEvent]) -> Vec<&str> {
    let arrived = |e: &&TaskEvent| matches!(e.kind, TaskEventKind::Arrived { .. });
    let ids = events.iter().filter(arrived);
    ids.filter_map(|e| e.interaction_id.as_deref()).collect()
}

/// Der ganze Weg: altes Leergut zurück, nehmen, zahlen, vor der Tür trinken.
/// Preis und Pfand gehen in einer Buchung an den Kiosk, das alte Pfand kommt
/// zurück, und das neue Leergut entsteht draußen.
#[test]
fn buying_a_drink_returns_old_empties_first() {
    let mut yard = yard(6);
    yard.hold("beer_empty", 2, Bag);
    let before = (yard.cash(), yard.deposit(&kiosk()).collected);
    yard.begin_task(BUY);
    let events = yard.until_done();
    assert_eq!(aborted(&events), None, "{events:?}");
    let steps = arrivals(&events);
    let (good, take) = DRINKS
        .iter()
        .map(|good| (*good, format!("goods.take_{good}")))
        .find(|(_, take)| steps.contains(&take.as_str()))
        .unwrap();
    assert_eq!(steps[..4], [RETURN, &take, "checkout.pay", "item.consume"]);
    let catalog = yard.sim.world().resource::<GoodsCatalog>();
    let deposit = catalog.unit_deposit(good);
    let gross = crate::goods::gross_price(catalog, good).unwrap();
    assert_eq!(before.0 - yard.cash(), gross - Money(2 * 8));
    assert_eq!(yard.deposit(&kiosk()).collected - before.1, deposit);
    let street = place(&yard.sim, "street_main");
    let events: Vec<_> = yard.sim.drain_empties_events();
    let new = EmptiesEventKind::New {
        good: format!("{good}_empty"),
        place: street,
        buyer: Buyer::Resident,
    };
    let count = |kind: &EmptiesEventKind| events.iter().filter(|e| e.kind == *kind).count();
    assert_eq!(count(&new), 1, "{events:?}");
    let fates =
        |e: &&crate::goods::empties::EmptiesEvent| matches!(e.kind, EmptiesEventKind::Fate(_));
    assert_eq!(events.iter().filter(fates).count(), 1);
}

/// Durst gibt nie den Anlass, nur fehlender Spaß: Gegen Durst ist der Wasserhahn
/// da (Notiz 0046).
#[test]
fn thirst_alone_offers_no_drink() {
    let mut yard = yard(6);
    yard.hold("beer", 1, Bag);
    assert!(yard.offers(BUY) && yard.offers(FINISH));
    set_needs(
        &mut yard.sim,
        yard.guest,
        &[("fun", 100.0), ("thirst", 5.0)],
    );
    assert!(!yard.offers(BUY) && !yard.offers(FINISH));
}

/// Mit weniger als 50 € in der Kasse kauft niemand. Der eigene Gang mit dem
/// Leergut hängt nicht am Geld.
#[test]
fn a_poor_household_buys_no_drink() {
    let mut yard = yard(6);
    yard.hold("beer_empty", 3, Bag);
    assert!(yard.offers(BUY) && yard.offers(RETURN_EMPTIES_TASK));
    debit(&mut yard.sim, &household(), Money(1));
    assert!(!yard.offers(BUY));
    assert!(yard.offers(RETURN_EMPTIES_TASK));
}

/// Ab Volumen 3 bringt der Bewohner sein Leergut eigens weg, darunter nicht.
/// Die Schwelle ist der einzige Grund: Mit 1 reicht eine Flasche.
#[test]
fn own_trip_with_empties_from_volume_three() {
    for (empties, offered) in [
        (vec![("beer_empty", 2)], false),
        (vec![("water_empty", 1)], false),
        (vec![("beer_empty", 3)], true),
        (vec![("water_empty", 1), ("lemonade_empty", 1)], true),
    ] {
        let mut yard = yard(6);
        for (good, qty) in &empties {
            yard.hold(good, *qty, Bag);
        }
        assert_eq!(yard.offers(RETURN_EMPTIES_TASK), offered, "{empties:?}");
        if !offered {
            let mut rules = yard.sim.world_mut().resource_mut::<ItemRules>();
            rules.0.return_empties_from = 1;
            assert!(yard.offers(RETURN_EMPTIES_TASK), "{empties:?}");
            continue;
        }
        let worth = {
            let catalog = yard.sim.world().resource::<GoodsCatalog>();
            let worth = |(good, n): &(&str, u32)| catalog.unit_deposit(good).0 * i64::from(*n);
            Money(empties.iter().map(worth).sum())
        };
        let before = yard.cash();
        yard.begin_task(RETURN_EMPTIES_TASK);
        let events = yard.until_done();
        assert_eq!(aborted(&events), None, "{events:?}");
        assert_eq!(yard.cash() - before, worth);
        assert_eq!(yard.held(), []);
    }
    // Der Kasten passt in keine Tasche und zählt immer.
    let mut yard = yard(6);
    yard.hold("beer_crate_empty", 1, BothHands);
    assert!(yard.offers(RETURN_EMPTIES_TASK));
}

/// Bricht der Kauf nach der Kasse ab, bleibt die bezahlte Flasche in der Tasche
/// und wird später ausgetrunken, aber nur bei offenem Kiosk.
#[test]
fn a_paid_drink_is_finished_later() {
    let paid = || {
        let mut yard = yard(6);
        assert!(!yard.offers(FINISH));
        yard.begin_task(BUY);
        let mut events = Vec::new();
        run_until_event(&mut yard.sim, &mut events, |e| {
            e.agent == GUEST && matches!(e.kind, TaskEventKind::GoodsPaid { .. })
        });
        yard.stand("street_main");
        let held = yard.held();
        assert!(DRINKS.contains(&held[0].0.as_str()), "{held:?}");
        (yard, held)
    };
    let (mut evening, held) = paid();
    evening.sim.run_until(SimTime::at(0, 19, 0), true);
    assert_eq!(evening.held(), held);
    assert!(!evening.offers(FINISH));

    let (mut yard, _) = paid();
    assert!(yard.offers(FINISH));
    yard.sim.drain_task_events();
    yard.begin_task(FINISH);
    let events = yard.until_done();
    assert_eq!(aborted(&events), None, "{events:?}");
    assert_eq!(arrivals(&events)[0], "item.consume");
    assert!(yard.held().iter().all(|(good, _)| good.ends_with("_empty")));
    assert!(!yard.offers(FINISH));
}

/// Die Leergut-Regel mit ausgelieferten Gewichten: gleicher Seed, gleiche Wahl
/// und gleicher Hash; ein voller Mülleimer fällt aus der Wahl.
#[test]
fn shipped_empties_rule_is_deterministic_and_avoids_a_full_bin() {
    let run = |seed, full: bool| {
        let mut yard = yard(seed);
        if full {
            let inside = ItemChange::Create {
                good: "beer_empty".into(),
                qty: 40,
                owner: None,
                status: ItemStatus::Owned,
                at: ItemLocation::InObject { object: BIN },
                reason: CreateReason::Remains,
            };
            let mut items = yard.sim.world_mut().resource_mut::<Items>();
            items.apply(&[inside]).unwrap();
        }
        yard.hold("beer", 1, Bag);
        yard.begin_task(FINISH);
        let events = yard.until_done();
        assert_eq!(aborted(&events), None, "{events:?}");
        (yard.fates(), yard.sim.state_hash())
    };
    let mut binned = 0;
    for seed in 0..12 {
        let (fates, hash) = run(seed, false);
        assert_eq!(fates.len(), 1);
        assert_eq!(run(seed, false), (fates.clone(), hash));
        binned += usize::from(fates == [EmptiesFate::Bin]);
        let (fates, _) = run(seed, true);
        assert_eq!(fates.len(), 1);
        assert_ne!(fates, [EmptiesFate::Bin], "Seed {seed}");
    }
    assert!(binned > 0);
}
