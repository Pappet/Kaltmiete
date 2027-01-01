//! Pfandautomat und Abholung des Leerguts (Issue #79) im Testviertel der
//! Bestandstests: Kiosk und Bäckerei haben je einen Automaten.

use super::deposit_tests::{DEPOSIT, deposit_bookings, drinks_registry};
use super::stock_tests::{
    KIOSK_COUNTER, KIOSK_DISPLAY_1, assert_conserved, consume, kiosk, shop_world_with, state, stock,
};
use super::*;
use crate::economy::Booking;
use crate::goods::CarrySlot::{Bag, BothHands, LeftHand, RightHand};
use crate::goods::empties::EmptiesEventKind;
use crate::goods::{CarrySlot, GoodsError, HeldGoods};
use crate::item_actions;
use crate::objects::{InteractionContext, InteractionError};
use crate::population::{Household, HouseholdMember, Households};
use crate::test_support::{home_known, place};
use crate::world::SimWorld;
use city_content::ExecutionMode;
use city_core::HouseholdId;
use city_core::rules::Condition;

const RETURN: &str = "deposit.return";
const RETURN_TASK: &str = "test.return_empties";
const KIOSK_MACHINE: ObjectId = ObjectId(31);
const BAKERY_MACHINE: ObjectId = ObjectId(32);
const GUEST: AgentId = AgentId(9);
/// Volumen des Automaten im Content.
const VOLUME: u32 = 200;

/// Als Kandidat dauert die Rückgabe erwartet 11,5 s und 4 s je Stück: Drei
/// Stück passen in das Zeitlimit, vier nicht.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.return_empties",
            bind_at_start: { "shop": BestPlaceOfType("kiosk") },
            advertises: { "fun": 40 },
            steps: [ Interact(id: "deposit.return", at: "$shop") ],
            max_duration: Seconds(26),
        ),
    ],
)
"#;

struct Yard {
    sim: SimWorld,
    guest: Entity,
}

fn household() -> AccountId {
    AccountId::Household(HouseholdId(1))
}

fn bakery() -> AccountId {
    AccountId::business("ai_test", "shop_bakery")
}

impl Yard {
    fn new(seed: u64) -> Self {
        Self::with(drinks_registry(), seed)
    }

    fn with(mut reg: Registry, seed: u64) -> Self {
        // Auch die Bäckerei bekommt Ware geliefert.
        let bakery = reg.businesses.get_mut("bakery").unwrap();
        bakery.assortment[1].supply = Supply::Delivery {
            every_hours: 1,
            lead_minutes: 7,
        };
        reg.load_tasks_str(TASKS).unwrap();
        let mut sim = shop_world_with(&reg, seed, true);
        for (id, key) in [
            (KIOSK_MACHINE, "kiosk_floor"),
            (BAKERY_MACHINE, "bakery_floor"),
        ] {
            let at = place(&sim, key);
            sim.spawn_object(id, "deposit_machine", at).unwrap();
        }
        let guest = sim.spawn_agent(GUEST);
        let mut known = home_known(&sim);
        known.remember(place(&sim, "kiosk_floor"));
        let home = place(&sim, "apt_1_living");
        sim.place_agent(guest, home, known);
        let world = sim.world_mut();
        world
            .entity_mut(guest)
            .insert(HouseholdMember(HouseholdId(1)));
        world
            .resource_mut::<Ledger>()
            .open_account(household(), Money::from_euros(5), false)
            .unwrap();
        world.resource_mut::<Households>().0.insert(
            HouseholdId(1),
            Household {
                id: HouseholdId(1),
                district: "ai_test".into(),
                unit: "apt_1".into(),
                home: Some(home),
                members: vec![GUEST],
            },
        );
        let mut yard = Self { sim, guest };
        yard.stand("kiosk_floor");
        yard
    }

    /// Stellt den Gast untätig an den Ort `key`.
    fn stand(&mut self, key: &str) {
        let at = place(&self.sim, key);
        let until = SimTime::at(9, 0, 0);
        assert!(self.sim.park_agent_for_test(GUEST, at, until));
    }

    fn create(&mut self, good: &str, qty: u32, owner: AccountId, at: ItemLocation) -> ItemId {
        let create = ItemChange::Create {
            good: good.into(),
            qty,
            owner: Some(owner),
            status: ItemStatus::Owned,
            at,
            reason: CreateReason::Remains,
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&[create]).unwrap().ids[0]
    }

    fn hold(&mut self, good: &str, qty: u32, slot: CarrySlot) -> ItemId {
        let at = ItemLocation::Carried { agent: GUEST, slot };
        self.create(good, qty, household(), at)
    }

    /// Der Gast beginnt die Rückgabe; Dauer aus dem Content.
    fn begin(&mut self, machine: ObjectId) -> Result<SimTime, InteractionError> {
        let machine = self.entity(machine);
        let ctx = InteractionContext::npc(true, false);
        self.sim.start_interaction(self.guest, machine, RETURN, ctx)
    }

    /// Rückgabe bis zum Ende. Liefert, was sie auf die Kasse brachte.
    fn give_back(&mut self, machine: ObjectId) -> Result<Money, InteractionError> {
        let before = self.cash();
        let end = self.begin(machine)?;
        self.sim.run_until(end + 1, true);
        let at = self.sim.world().get::<Location>(self.guest).unwrap().place;
        self.sim
            .park_agent_for_test(GUEST, at, SimTime::at(9, 0, 0));
        Ok(self.cash() - before)
    }

    fn cash(&self) -> Money {
        self.sim.ledger().balance(&household()).unwrap()
    }

    fn entity(&self, object: ObjectId) -> Entity {
        self.sim.world().resource::<ObjectIndex>().0[&object]
    }

    fn flag(&self, object: ObjectId, flag: &str) -> bool {
        let state = self.sim.world().get::<ObjectState>(self.entity(object));
        state.unwrap().flag(flag)
    }

    fn set_flag(&mut self, object: ObjectId, flag: &str, on: bool) {
        let machine = self.entity(object);
        let mut state = self.sim.world_mut().get_mut::<ObjectState>(machine);
        state.as_mut().unwrap().set_flag(flag, on);
    }

    /// (Ware, Stück) im Objekt, nach `ItemId`; alles gehört `owner`.
    fn inside(&self, object: ObjectId, owner: &AccountId) -> Vec<(String, u32)> {
        let items = self.sim.world().resource::<Items>();
        items
            .in_object(object)
            .map(|(_, i)| {
                assert_eq!(i.owner.as_ref(), Some(owner));
                (i.good.clone(), i.qty)
            })
            .collect()
    }

    /// Stück beim Gast, gleich auf welchem Platz.
    fn held(&self) -> Vec<(String, u32)> {
        let items = self.sim.world().resource::<Items>();
        let held = items.carried_by(GUEST);
        held.map(|(_, i)| (i.good.clone(), i.qty)).collect()
    }

    fn deposit(&self, business: &AccountId) -> DepositCounters {
        state(&self.sim, business).counters.deposit.clone()
    }

    fn is_candidate(&self) -> bool {
        crate::ai::candidates_for_test(self.sim.world(), GUEST)
            .iter()
            .any(|c| c.task_id == RETURN_TASK)
    }

    /// Alle Buchungen eines Zwecks.
    fn booked(&self, purpose: &BookingPurpose) -> Vec<Booking> {
        let all = self.sim.bookings().iter();
        all.filter(|b| b.purpose == *purpose).cloned().collect()
    }
}

fn row(good: &str, qty: u32) -> (String, u32) {
    (good.into(), qty)
}

/// Alles Leergut auf einmal: eine Buchung vom Kiosk an die Haushaltskasse, die
/// Ware gehört danach dem Kiosk, und die Zähler nennen beides.
#[test]
fn return_moves_the_empties_and_pays_once() {
    let mut yard = Yard::new(1);
    let k = kiosk();
    yard.hold("water_empty", 1, LeftHand);
    yard.hold("beer_empty", 3, Bag);
    yard.hold("lemonade_empty", 1, RightHand);
    yard.hold("bread", 1, Bag);
    let paid = Money(2 * 25 + 3 * 8);
    let shop = yard.sim.ledger().balance(&k).unwrap();
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(paid));
    assert_eq!(yard.held(), [row("bread", 1)]);
    let want = [
        row("water_empty", 1),
        row("beer_empty", 3),
        row("lemonade_empty", 1),
    ];
    let mut inside = yard.inside(KIOSK_MACHINE, &k);
    inside.sort_unstable();
    let mut sorted = want.to_vec();
    sorted.sort_unstable();
    assert_eq!(inside, sorted);
    let booked = yard.booked(&BookingPurpose::DepositPayout);
    assert_eq!(booked.len(), 1, "{booked:?}");
    let parties = (booked[0].from.clone(), booked[0].to.clone());
    let want = (
        Party::Account(k.clone()),
        Party::Account(AccountId::Household(HouseholdId(1))),
    );
    assert_eq!((parties, booked[0].amount), (want, paid));
    let told = yard.sim.drain_empties_events();
    let want = EmptiesEventKind::PaidOut {
        agent: yard
            .sim
            .world()
            .get::<crate::components::Agent>(yard.guest)
            .unwrap()
            .id,
        household: household(),
        amount: paid,
        value: paid,
        units: 5,
    };
    assert_eq!(told.into_iter().map(|e| e.kind).collect::<Vec<_>>(), [want]);
    assert_eq!(yard.sim.ledger().balance(&k), Some(shop - paid));
    let d = yard.deposit(&k);
    assert_eq!((d.accepted, d.paid_out), (paid, paid));
    let units: Vec<_> = d.returned_units.into_iter().collect();
    let units: Vec<_> = units.iter().map(|(g, n)| (g.as_str(), *n)).collect();
    let want = [("beer_empty", 3), ("lemonade_empty", 1), ("water_empty", 1)];
    assert_eq!(units, want);
    assert!(!yard.flag(KIOSK_MACHINE, FULL_FLAG));
    // Mit dem Umsatz hat Pfand nichts zu tun.
    let revenue = &yard.sim.world().resource::<Items>().counters().revenue;
    assert_eq!(revenue.get(&k), None);
    assert_conserved(&yard.sim);
}

/// Der Kasten belegt beide Hände: Kein zweites Handstück geht mehr, und der
/// Automat nimmt ihn für 1,50 €.
#[test]
fn crate_fills_both_hands_and_brings_its_deposit() {
    let mut yard = Yard::new(2);
    let here = place(&yard.sim, "kiosk_floor");
    let now = yard.sim.now();
    let loose = yard
        .sim
        .place_loose_for_test("beer_crate_empty", None, here, now);
    yard.hold("beer_crate_empty", 1, BothHands);
    let world = yard.sim.world();
    let pick_up = &world.resource::<ObjectCatalog>().interactions["item.pick_up"];
    let npc = ExecutionMode::Npc;
    let more = item_actions::plan_in_world(world, yard.guest, pick_up, npc, loose, None);
    let no_hand = InteractionError::ConditionFailed(Condition::CarryFree { volume: 0 });
    assert_eq!(more.map(|p| p.changes), Err(no_hand));
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(Money(150)));
    assert_eq!(yard.held(), []);
    let world = yard.sim.world();
    let pick_up = &world.resource::<ObjectCatalog>().interactions["item.pick_up"];
    let more = item_actions::plan_in_world(world, yard.guest, pick_up, npc, loose, None);
    assert!(more.is_ok(), "{more:?}");
}

/// Der Automat nimmt, was noch passt, und ist dann voll. Die nächste Lieferung
/// leert ihn, auch wenn zwei Waren zugleich kommen, in einer Buchung.
#[test]
fn full_machine_takes_a_part_and_the_next_delivery_empties_it() {
    let mut yard = Yard::new(3);
    let k = kiosk();
    let size = |yard: &Yard, good: &str| {
        let catalog = yard.sim.world().resource::<GoodsCatalog>();
        crate::goods::carry::container_volume(catalog.size(good).unwrap())
    };
    assert_eq!(
        (size(&yard, "water_empty"), size(&yard, "beer_empty")),
        (2, 1)
    );
    let inside = ItemLocation::InObject {
        object: KIOSK_MACHINE,
    };
    yard.create("beer_empty", VOLUME - 3, k.clone(), inside);
    // Zwei Wasserflaschen brauchen 4, frei sind 3: eine geht, dahinter passt
    // noch eine Bierflasche.
    let water = yard.hold("water_empty", 2, Bag);
    yard.hold("beer_empty", 2, Bag);
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(Money(25 + 8)));
    assert_eq!(yard.held(), [row("water_empty", 1), row("beer_empty", 1)]);
    let items = yard.sim.world().resource::<Items>();
    assert_eq!(items.get(water).unwrap().qty, 1);
    assert!(yard.flag(KIOSK_MACHINE, FULL_FLAG));
    let full = InteractionError::ConditionFailed(Condition::NotObjectFlag("full".into()));
    assert_eq!(yard.begin(KIOSK_MACHINE), Err(full.clone()));
    assert_eq!(full.to_string(), "Automat voll");

    consume(&mut yard.sim, KIOSK_DISPLAY_1, "water", 5);
    consume(&mut yard.sim, KIOSK_DISPLAY_1, "snack", 2);
    yard.sim.run_until(SimTime::at(0, 1, 8), true);
    assert_eq!(yard.inside(KIOSK_MACHINE, &k), []);
    assert!(!yard.flag(KIOSK_MACHINE, FULL_FLAG));
    let refund = Money::from_cents(8 * i64::from(VOLUME - 2) + 25);
    let booked = yard.booked(&BookingPurpose::DepositRefund);
    assert_eq!(booked.len(), 1, "{booked:?}");
    let outside = Party::OutsideWorld(FlowCategory::Deposit);
    assert_eq!(
        (&booked[0].from, &booked[0].to, booked[0].amount),
        (&outside, &Party::Account(k.clone()), refund)
    );
    let d = yard.deposit(&k);
    assert_eq!((d.picked_up, d.refunded), (refund, refund));
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(Money(25 + 8)));
    assert_conserved(&yard.sim);
}

/// Passt kein einziges Stück, nennt der Automat denselben Grund, ohne schon
/// voll zu sein; Kleineres geht noch.
#[test]
fn piece_that_does_not_fit_is_refused_as_full() {
    let mut yard = Yard::new(4);
    let inside = ItemLocation::InObject {
        object: KIOSK_MACHINE,
    };
    yard.create("beer_empty", VOLUME - 1, kiosk(), inside);
    let bottle = yard.hold("water_empty", 1, Bag);
    let refused = yard.begin(KIOSK_MACHINE).unwrap_err();
    assert_eq!(refused, InteractionError::Goods(GoodsError::MachineFull));
    assert_eq!(refused.to_string(), "Ware: Automat voll");
    assert!(!yard.flag(KIOSK_MACHINE, FULL_FLAG));
    yard.hold("beer_empty", 1, Bag);
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(Money(8)));
    assert!(yard.sim.world().resource::<Items>().get(bottle).is_some());
    assert!(yard.flag(KIOSK_MACHINE, FULL_FLAG));
}

/// Fremdes Leergut bringt nichts, auch nicht neben eigenem.
#[test]
fn only_own_empties_count() {
    let mut yard = Yard::new(5);
    let nothing = Err(InteractionError::ConditionFailed(
        Condition::InventoryHasTag("deposit".into()),
    ));
    assert_eq!(yard.begin(KIOSK_MACHINE), nothing);
    let bag = ItemLocation::Carried {
        agent: GUEST,
        slot: Bag,
    };
    let other = AccountId::Household(HouseholdId(2));
    let foreign = yard.create("beer_empty", 1, other.clone(), bag);
    assert_eq!(yard.begin(KIOSK_MACHINE), nothing);
    // Neben eigenem bleibt fremdes liegen, wo es ist.
    yard.hold("beer_empty", 1, LeftHand);
    assert_eq!(yard.give_back(KIOSK_MACHINE), Ok(Money(8)));
    assert_eq!(yard.held(), [row("beer_empty", 1)]);
    let items = yard.sim.world().resource::<Items>();
    assert_eq!(items.get(foreign).unwrap().owner, Some(other));
}

/// Dauer: `per_item` je angenommenes Stück, im Start wie in der Schätzung.
/// Gesperrt ist die Rückgabe auch kein Kandidat.
#[test]
fn candidate_only_while_the_machine_takes_something() {
    let mut yard = Yard::new(6);
    yard.sim.run_until(SimTime::at(0, 10, 0), true);
    yard.stand("kiosk_floor");
    assert!(!yard.is_candidate(), "ohne Leergut");
    yard.hold("beer_empty", 3, Bag);
    assert!(yard.is_candidate());
    for flag in ["full", "broken"] {
        yard.set_flag(KIOSK_MACHINE, flag, true);
        assert!(!yard.is_candidate(), "{flag}");
        let locked = Condition::NotObjectFlag(flag.into());
        let refused = yard.begin(KIOSK_MACHINE);
        assert_eq!(refused, Err(InteractionError::ConditionFailed(locked)));
        yard.set_flag(KIOSK_MACHINE, flag, false);
    }
    let extra = yard.hold("beer_empty", 1, LeftHand);
    assert!(!yard.is_candidate(), "vier Stück dauern zu lang");
    // Was nicht mehr hineinpasst, kostet auch keine Zeit.
    let inside = ItemLocation::InObject {
        object: KIOSK_MACHINE,
    };
    let load = yard.create("beer_empty", VOLUME - 3, kiosk(), inside);
    assert!(yard.is_candidate(), "nur drei passen noch");
    let duration = |yard: &mut Yard| {
        let now = yard.sim.now();
        yard.begin(KIOSK_MACHINE).unwrap().ticks() - now.ticks()
    };
    let limits = |pieces: u64| 16 + 8 * pieces..=30 + 8 * pieces;
    let mut other = Yard::new(6);
    other.hold("beer_empty", 4, Bag);
    let four = duration(&mut other);
    assert!(limits(4).contains(&four), "{four}");
    let three = duration(&mut yard);
    assert!(limits(3).contains(&three), "{three}");
    let items = yard.sim.world().resource::<Items>();
    assert!(items.get(load).is_some() && items.get(extra).is_some());

    // Mit derselben Stelle und demselben Weg: offen ja, nach Ladenschluss nein.
    let mut yard = Yard::new(6);
    yard.hold("beer_empty", 1, Bag);
    for (hour, open) in [(10, true), (19, false)] {
        yard.sim.run_until(SimTime::at(0, hour, 0), true);
        yard.stand("kiosk_floor");
        assert_eq!(yard.is_candidate(), open, "{hour} Uhr");
    }
}

/// `full_minutes` zählt die Öffnungszeit, in der der Automat voll ist.
#[test]
fn full_minutes_count_open_time_only() {
    let mut yard = Yard::new(7);
    for good in ["snack", "groceries", "water", "tools", "spare_parts"] {
        let world = yard.sim.world_mut();
        let mut businesses = world.resource_mut::<Businesses>();
        businesses.suspend_deliveries_for_test(&kiosk(), good, true);
    }
    yard.set_flag(KIOSK_MACHINE, FULL_FLAG, true);
    yard.sim.run_until(SimTime::at(0, 10, 0) + 1, true);
    let c = state(&yard.sim, &kiosk()).counters.clone();
    assert!(c.open_minutes >= 60, "{c:?}");
    assert_eq!(c.deposit.full_minutes, c.open_minutes);
    assert_eq!(yard.deposit(&bakery()).full_minutes, 0);
    yard.set_flag(KIOSK_MACHINE, FULL_FLAG, false);
    yard.sim.run_until(SimTime::at(0, 11, 0) + 1, true);
    let later = state(&yard.sim, &kiosk()).counters.clone();
    assert!(later.open_minutes > c.open_minutes);
    assert_eq!(later.deposit.full_minutes, c.deposit.full_minutes);
}

/// Was im Automaten liegt, ist kein Bestand: Der Kiosk bestellt trotzdem nach.
#[test]
fn contents_do_not_replace_an_order() {
    let mut yard = Yard::new(8);
    let k = kiosk();
    let inside = ItemLocation::InObject {
        object: KIOSK_MACHINE,
    };
    yard.create("water", 12, k.clone(), inside);
    consume(&mut yard.sim, KIOSK_DISPLAY_1, "water", 5);
    yard.sim.run_until(SimTime::at(0, 0, 8), true);
    let delivered = &state(&yard.sim, &k).counters.delivered;
    assert_eq!(delivered.get("water"), Some(&5));
    assert_eq!(stock(&yard.sim, KIOSK_DISPLAY_1, &k, "water"), 6);
}

/// Pfand des einen Ladens, zurückgegeben im anderen: Dort holt der Großhandel
/// mehr Pfandwert ab, als mit Ware kam. Je Betrieb stimmen Pfandwert und
/// Buchung, und über alle Betriebe ist jede Erstattung gedeckt
/// (`DepositBacked`).
#[test]
fn empties_may_go_back_at_another_shop() {
    let mut yard = Yard::new(9);
    let (a, b) = (kiosk(), bakery());
    consume(&mut yard.sim, KIOSK_DISPLAY_1, "water", 3);
    yard.hold("water_empty", 3, Bag);
    yard.stand("bakery_floor");
    assert_eq!(yard.give_back(BAKERY_MACHINE), Ok(DEPOSIT.times(3)));
    let display = displays(
        yard.sim.world(),
        &yard.sim.world().resource::<BusinessCatalog>().0[&b],
        "breakfast",
    )[0];
    consume(&mut yard.sim, display, "breakfast", 1);
    yard.sim.run_until(SimTime::at(0, 1, 8), true);
    assert_eq!(yard.inside(BAKERY_MACHINE, &b), []);
    let (da, db) = (yard.deposit(&a), yard.deposit(&b));
    let value = DEPOSIT.times(3);
    assert_eq!((db.accepted, db.paid_out), (value, value));
    assert_eq!((db.picked_up, db.refunded), (value, value));
    assert_eq!(db.paid + db.initial, Money::ZERO);
    assert_eq!((da.paid_out, da.refunded), (Money::ZERO, Money::ZERO));
    assert!(da.refunded + db.refunded <= da.initial + da.paid + db.initial + db.paid);
    // Der leere Automat am Kiosk bucht bei dessen Lieferung nichts.
    let flows = deposit_bookings(&yard.sim);
    let refunds = flows
        .iter()
        .filter(|b| b.amount == value && b.to == Party::Account(bakery()));
    assert_eq!(refunds.count(), 1, "{flows:?}");
    assert_eq!(yard.booked(&BookingPurpose::DepositRefund).len(), 1);
    assert_conserved(&yard.sim);
}

/// `item.put_into` in den Automaten gibt es nicht: weder gewählt noch genannt.
#[test]
fn putting_into_the_machine_is_refused() {
    let mut yard = Yard::new(10);
    let item = yard.hold("beer_empty", 1, RightHand);
    let world = yard.sim.world();
    let put_into = &world.resource::<ObjectCatalog>().interactions["item.put_into"];
    let mode = ExecutionMode::Npc;
    let into = Some(KIOSK_MACHINE);
    let plan = item_actions::plan_in_world(world, yard.guest, put_into, mode, item, into);
    let refused = InteractionError::Goods(GoodsError::ContainerRejects {
        good: "beer_empty".into(),
    });
    assert_eq!(plan.map(|p| p.changes), Err(refused));
}

/// Kommt das Leergut in der Schätzung erst noch (ohne ID), rechnet der Plan
/// gleich, ändert aber nichts.
#[test]
fn estimate_without_ids_plans_the_same() {
    let mut yard = Yard::new(11);
    yard.hold("water_empty", 2, Bag);
    let world = yard.sim.world();
    let interaction = &world.resource::<ObjectCatalog>().interactions[RETURN];
    let machine = yard.entity(KIOSK_MACHINE);
    let object = crate::goods::ObjectInWorld::of(world, machine, interaction).unwrap();
    let actor = crate::goods::ActorInWorld::of(world, yard.guest, &[]).unwrap();
    let catalog = world.resource::<GoodsCatalog>();
    let plan = |held: &[HeldGoods]| {
        let mut view = actor.view();
        view.held = held;
        crate::goods::plan_effects(interaction, &view, &object.view(), catalog).unwrap()
    };
    let real = plan(&actor.held);
    let expected: Vec<HeldGoods> = actor
        .held
        .iter()
        .map(|h| HeldGoods {
            item: None,
            ..h.clone()
        })
        .collect();
    let guess = plan(&expected);
    assert_eq!(real.changes.len(), 1);
    assert_eq!(guess.changes, []);
    assert_eq!((guess.bind_change, real.bind_change), (None, None));
    assert_eq!((&guess.payout, &guess.held_after), (&real.payout, &vec![]));
    let extra = |plan| crate::goods::extra_ticks(interaction, plan);
    assert_eq!((extra(&guess), extra(&real)), (16, 16));
}

mod cycle;
mod drink;
