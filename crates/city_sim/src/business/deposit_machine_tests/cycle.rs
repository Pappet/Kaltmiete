//! Zufällige Wege einer Pfandflasche (Issue #79): nehmen, zahlen, trinken,
//! zurückgeben, wegwerfen, herausholen, abbrechen, liefern.

use super::*;
use crate::goods::{DepartReason, GoodsPlan, plan_in_world, world_invariant_violations};
use crate::objects::cancel_interaction;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRng, TestRunner};
use std::cell::RefCell;

const TRASH: ObjectId = ObjectId(33);
const SEARCH: &str = "trash_bin.search";
const PAY: &str = "test.self_checkout";
const TICKS: u64 = 20;

#[derive(Clone, Copy, Debug)]
enum Op {
    Take,
    Pay,
    Drink,
    Return,
    Discard,
    Search,
    /// Eine Stunde weiter: Es wird bestellt, geliefert und abgeholt.
    Hour,
}

/// Dazu, nach wie vielen von [`TICKS`] abgebrochen wird; ab [`TICKS`] gar nicht.
fn arb_ops() -> impl Strategy<Value = Vec<(Op, u64)>> {
    let op = prop_oneof![
        4 => Just(Op::Take),
        6 => Just(Op::Pay),
        6 => Just(Op::Drink),
        3 => Just(Op::Return),
        3 => Just(Op::Discard),
        3 => Just(Op::Search),
        1 => Just(Op::Hour),
    ];
    prop::collection::vec((op, 0..3 * TICKS), 1..60)
}

/// Der Hof mit Mülleimer im Laden und einer Kasse ohne Personal.
fn yard() -> Yard {
    let mut reg = drinks_registry();
    // Billig genug für einige Flaschen, zu teuer für alle.
    reg.goods.get_mut("water").unwrap().price = Money(60);
    let mut pay = reg.interactions["checkout.pay"].clone();
    pay.id = PAY.into();
    pay.tags = vec![PAY.into()];
    pay.actors.retain(|a| a.slot == "customer");
    let counter = reg.objects.get_mut("kiosk_counter").unwrap();
    counter.interactions.push(PAY.into());
    reg.insert_interaction(pay).unwrap();
    let mut yard = Yard::with(reg, 21);
    let floor = place(&yard.sim, "kiosk_floor");
    yard.sim.spawn_object(TRASH, "trash_bin", floor).unwrap();
    // Der Gast trägt Unbezahltes ohne Task.
    let world = yard.sim.world_mut();
    world.insert_resource(crate::goods::CraftedGoodsForTest);
    yard
}

impl Yard {
    /// Ware und Kasse des Gasts.
    fn guest_holds(&self) -> (Vec<(String, u32)>, Money) {
        let ledger = self.sim.world().resource::<Ledger>();
        (self.held(), ledger.balance(&household()).unwrap())
    }

    fn park(&mut self) {
        let at = place(&self.sim, "kiosk_floor");
        let until = self.sim.now() + 2 * SimTime::TICKS_PER_HOUR;
        assert!(self.sim.park_agent_for_test(GUEST, at, until));
    }

    /// Interaktion am Objekt über [`TICKS`], abgebrochen nach `stop`.
    fn act(&mut self, id: &str, object: ObjectId, stop: u64) -> Result<(), InteractionError> {
        let entity = self.entity(object);
        let ctx = InteractionContext::npc(true, false);
        self.sim
            .start_interaction_with_duration(self.guest, entity, id, ctx, Some(TICKS))?;
        let now = self.sim.now();
        if stop < TICKS {
            self.sim.run_until(now + stop, true);
            cancel_interaction(self.sim.world_mut(), GUEST, self.guest);
        } else {
            self.sim.run_until(now + TICKS + 1, true);
        }
        self.park();
        Ok(())
    }

    /// Eine Flasche aus dem Regal, nur nach dem Plan: Am Ende jeder Interaktion
    /// ohne Task geht Unbezahltes zurück.
    fn take(&mut self) -> Result<(), InteractionError> {
        let display = self.entity(KIOSK_DISPLAY_1);
        let world = self.sim.world();
        let take = &world.resource::<ObjectCatalog>().interactions["test.take_water"];
        let plan =
            plan_in_world(world, self.guest, display, take).map_err(InteractionError::Goods)?;
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&plan.changes).unwrap();
        Ok(())
    }

    /// Interaktion am ersten getragenen Gegenstand, mit dem sie geht.
    fn use_item(&mut self, id: &str, into: Option<ObjectId>) -> Option<()> {
        let world = self.sim.world();
        let interaction = &world.resource::<ObjectCatalog>().interactions[id];
        let npc = ExecutionMode::Npc;
        let plan: GoodsPlan = {
            let mut held = world.resource::<Items>().carried_by(GUEST);
            held.find_map(|(item, _)| {
                item_actions::plan_in_world(world, self.guest, interaction, npc, item, into).ok()
            })?
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&plan.changes).unwrap();
        Some(())
    }

    /// Erhaltung von Ware und Geld, Tragregeln, und jede Flasche ist gedeckt:
    /// Was der Großhandel an Pfand bekam und nicht erstattet hat, steckt in den
    /// Flaschen, die es noch gibt oder die im Müll landeten.
    fn check(&self) {
        let world = self.sim.world();
        let items = world.resource::<Items>();
        assert!(items.check_invariants());
        let mut broken = world_invariant_violations(world);
        broken.retain(|text| !text.contains("unbezahlte Posten"));
        assert_eq!(broken, Vec::<String>::new());
        assert_conserved(&self.sim);
        for good in ["water", "water_empty"] {
            assert_eq!(items.conservation_gap(good), 0, "{good}");
        }
        let catalog = world.resource::<GoodsCatalog>();
        let value = |good: &str, qty: u64| Money(catalog.unit_deposit(good).cents() * qty as i64);
        let mut there: Money = items
            .iter()
            .map(|(_, i)| value(&i.good, u64::from(i.qty)))
            .sum();
        for ((good, reason), n) in &items.counters().departed {
            if *reason == DepartReason::Disposal {
                there += value(good, *n);
            }
        }
        let d = [kiosk(), bakery()].map(|b| self.deposit(&b));
        let covered: Money = d.iter().map(|d| d.initial + d.paid - d.refunded).sum();
        assert_eq!(covered, there);
        assert!(!covered.is_negative());
    }
}

/// Spielt die Folge und zählt, was etwas bewegte und was woran scheiterte.
fn play(ops: &[(Op, u64)], seen: &mut BTreeMap<String, u32>) {
    let mut yard = yard();
    yard.park();
    let mut note = |case: String| *seen.entry(case).or_default() += 1;
    for &(op, stop) in ops {
        let before = yard.guest_holds();
        let done = match op {
            Op::Take => yard.take(),
            Op::Pay => yard.act(PAY, KIOSK_COUNTER, stop),
            Op::Return => yard.act(RETURN, KIOSK_MACHINE, stop),
            Op::Search => yard.act(SEARCH, TRASH, stop),
            Op::Drink => {
                yard.use_item("item.consume", None);
                Ok(())
            }
            Op::Discard => {
                yard.use_item("item.put_into", Some(TRASH));
                Ok(())
            }
            Op::Hour => {
                let until = yard.sim.now() + SimTime::TICKS_PER_HOUR;
                yard.sim.run_until(until, true);
                yard.park();
                Ok(())
            }
        };
        let whole = stop >= TICKS || matches!(op, Op::Take | Op::Drink | Op::Discard | Op::Hour);
        let end = if whole { "Ende" } else { "Abbruch" };
        match done {
            Ok(()) if yard.guest_holds() != before => note(format!("{op:?} {end}")),
            Ok(()) => {}
            Err(err) => note(format!("{op:?} {err:?}")),
        }
        yard.check();
    }
    if yard.deposit(&kiosk()).refunded.is_positive() {
        note("erstattet".into());
    }
}

proptest! {
    #![proptest_config(Config::with_cases(24))]

    /// Abnahme #79: Keine Folge verliert oder verdoppelt eine Flasche oder ihr
    /// Pfand, auch wenn sie mitten im Durchsuchen abbricht.
    #[test]
    fn no_sequence_loses_a_deposit(ops in arb_ops()) {
        play(&ops, &mut BTreeMap::new());
    }
}

/// Die Folgen erreichen jeden Schritt, den Anteil beim Abbruch und die Gründe
/// dagegen; fester Zufall, damit das Ergebnis steht.
#[test]
fn sequences_reach_every_step() {
    let seen = RefCell::new(BTreeMap::new());
    let rng = TestRng::deterministic_rng(Default::default());
    let config = Config {
        cases: 48,
        failure_persistence: None,
        ..Config::default()
    };
    TestRunner::new_with_rng(config, rng)
        .run(&arb_ops(), |ops| {
            play(&ops, &mut seen.borrow_mut());
            Ok(())
        })
        .unwrap();
    let seen = seen.into_inner();
    for case in [
        "Take Ende",
        "Pay Ende",
        "Drink Ende",
        "Return Ende",
        "Search Ende",
        "Search Abbruch",
        "Search Goods(NothingToCollect)",
        "Pay ConditionFailed(MoneyCoversGoods)",
        "Take Goods(NoCarrySpace",
        "Discard Ende",
        "erstattet",
    ] {
        let hits = seen.iter().filter(|(k, _)| k.starts_with(case));
        let n: u32 = hits.map(|(_, n)| n).sum();
        assert!(n > 0, "{case} kommt nicht vor: {seen:#?}");
    }
}
