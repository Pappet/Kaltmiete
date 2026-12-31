//! Gate „Einkaufen mit Kasse mit Abbruch in jedem Schritt“ (Issue #49,
//! Entwurf 4.4 und 10.1): der echte Task `shop.buy_bread` aus dem Content im
//! Testviertel. Die Bäckerei hat eine Auslage, die Theke mit Kasse und eine
//! Schlange; in der Wohnung steht ein Kühlschrank. Ein Bäcker ist im Dienst
//! im Laden, wählt nicht selbst und kommt nur auf „Kunde wartet“ an die Kasse.
//!
//! Die Tests starten den Task ohne Bewertung ([`begin_buy`]), damit eine
//! präparierte Lage den Start nicht verhindert, und brechen ihn an jeder
//! Stelle ab. Danach gilt jedes Mal [`assert_clean`]: unbezahlte Ware ist
//! genau einmal zurück, bezahlte nie, und niemand hält mehr Reservierung,
//! Warteplatz, Joint oder Ruf.

use super::*;
use crate::ai::{agent_access, candidates_for_test};
use crate::economy::{AccountDirectory, BookingPurpose, Bookings, Ledger};
use crate::events::Calls;
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, TaskChoice, TaskEvent, TaskEventKind, TaskPhase,
    abort_for_test, begin_task, schedule_wake,
};
use crate::joint::Joints;
use crate::objects::{ActiveInteraction, InteractionContext, ObjectIndex};
use crate::population::{Household, HouseholdMember, Households};
use crate::queues::{Queues, settle_queues};
use crate::reservations::Reservations;
use crate::scheduler::AgentIndex;
use crate::tasks::{Binding, TaskPenalties};
use crate::test_support::*;
use crate::world::SimWorld;
use city_core::{HouseholdId, SimTime};
use proptest::prelude::*;
use std::sync::OnceLock;

const BUY: &str = "shop.buy_bread";
const CUSTOMER: AgentId = AgentId(1);
const BAKER: AgentId = AgentId(2);
/// Mitbewohner der Kundin ([`add_eater_at_fridge`]).
const MATE: AgentId = AgentId(3);
const DISPLAY: ObjectId = ObjectId(1);
const COUNTER: ObjectId = ObjectId(2);
const QUEUE: ObjectId = ObjectId(3);
const FRIDGE: ObjectId = ObjectId(4);
const BREAD_PRICE: Money = Money::from_cents(350);
const START_BALANCE: Money = Money::from_euros(50);
/// Startbestand Brot in der Auslage (Issue #51) und sein Posten.
const STOCK: u32 = 50;
const STOCK_ITEM: ItemId = ItemId(1);
/// Das genommene Brot: vom Bestand abgeteilt, eigener Posten in der Tasche.
const TAKEN: ItemId = ItemId(2);

/// Content plus Testviertel, einmal geladen.
fn base_registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(registry)
}

/// Content mit einer kurzen Ungeduldsgrenze (eine Minute) und den
/// Testaufgaben in [`TEST_TASKS`].
fn test_registry() -> Registry {
    let mut reg = registry();
    let queues = &mut reg.balance.queues;
    queues.patience_base_minutes = 1;
    queues.patience_min_minutes = 1;
    queues.patience_max_minutes = 1;
    reg.load_tasks_str(TEST_TASKS).unwrap();
    reg
}

/// Testaufgaben:
/// - `test.wait_at_checkout`: an der Kasse anstehen und bezahlen (füllt die
///   Schlange in Gate 2);
/// - `test.pay_without_queue`: nehmen und ohne Schlange an die gebundene
///   Kasse (Gate 4d: Wartefrist auf das Personal am Slot).
const TEST_TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.wait_at_checkout",
            name: "An der Kasse anstehen",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            allowed_in: ["shop"],
            steps: [
                Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
                Interact(id: "checkout.pay", at: "$counter"),
            ],
            max_duration: Minutes(120),
        ),
        Task(
            id: "test.pay_without_queue",
            name: "Nehmen und direkt an die Kasse",
            bind_at_start: { "shop": BestPlaceOfType("bakery") },
            allowed_in: ["shop"],
            steps: [
                Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                         compensate: ReturnGoods("$goods")),
                Interact(id: "checkout.pay", at: "$till"),
            ],
            max_duration: Minutes(120),
        ),
    ],
)
"#;

/// Testviertel für einen Einkauf mit Kasse (Entwurf 10.3,
/// `buy_bread_world`): Montag 07:30, Bäckerei offen.
struct Shop {
    sim: SimWorld,
    customer: Entity,
    baker: Entity,
    household: AccountId,
    business: AccountId,
    /// Alle Ereignisse seit dem Aufbau.
    events: Vec<TaskEvent>,
}

/// Kein eigener Entscheid bis zum Abend.
fn quiet(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(0, 23, 0));
}

fn buy_bread_world(seed: u64) -> Shop {
    buy_bread_world_with(base_registry(), seed, START_BALANCE)
}

/// Auslage mit [`STOCK`] Brot, Theke und Schlange in der Bäckerei,
/// Kühlschrank im Wohnraum; Betriebskonto der Bäckerei; der Bäcker im Dienst im Laden (er kommt erst
/// auf einen Ruf an die Kasse; Rufe gehen nur an Anwesende); die Kundin zu Hause mit Hunger 30 und `balance` in der
/// Haushaltskasse.
fn buy_bread_world_with(reg: &Registry, seed: u64, balance: Money) -> Shop {
    let mut sim = SimWorld::new(seed, reg);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let living = place(&sim, "apt_1_living");
    let bakery = place(&sim, "bakery_floor");
    for (id, ty, at) in [
        (DISPLAY, "bakery_display", bakery),
        (COUNTER, "bakery_counter", bakery),
        (QUEUE, "queue", bakery),
        (FRIDGE, "fridge", living),
    ] {
        sim.spawn_object(id, ty, at).unwrap();
    }
    let business = AccountId::business("ai_test", "shop_bakery");
    {
        let world = sim.world_mut();
        world
            .resource_mut::<AccountDirectory>()
            .business_by_place
            .insert(bakery, business.clone());
        world
            .resource_mut::<Ledger>()
            .open_account(business.clone(), Money::ZERO, false)
            .unwrap();
    }
    // Bestand statt Nachfüllen (Issue #51): großzügig, damit kein Test
    // zufällig an den Ausverkauf stößt (Entwurf M12).
    assert_eq!(stock(&mut sim, DISPLAY, "bread", STOCK), STOCK_ITEM);
    let baker = spawn_role_agent(&mut sim, BAKER.raw(), "baker", Some(bakery), bakery);
    set_needs(&mut sim, baker, &[]);
    quiet(&mut sim, BAKER, baker);

    let customer = sim.spawn_agent(CUSTOMER);
    let mut known = home_known(&sim);
    known.remember(bakery);
    sim.place_agent(customer, living, known);
    set_needs(&mut sim, customer, &[("hunger", 30.0)]);
    quiet(&mut sim, CUSTOMER, customer);
    let household = add_household(&mut sim, customer, CUSTOMER, 1, balance);
    let events = sim.drain_task_events();
    Shop {
        sim,
        customer,
        baker,
        household,
        business,
        events,
    }
}

/// Haushalt `n` mit `agent` als einzigem Mitglied und Kasse `balance`.
fn add_household(
    sim: &mut SimWorld,
    entity: Entity,
    agent: AgentId,
    n: u32,
    balance: Money,
) -> AccountId {
    let home = place(sim, "apt_1_living");
    let id = HouseholdId(n);
    let account = AccountId::Household(id);
    let world = sim.world_mut();
    world.entity_mut(entity).insert(HouseholdMember(id));
    world
        .resource_mut::<Ledger>()
        .open_account(account.clone(), balance, false)
        .unwrap();
    world.resource_mut::<Households>().0.insert(
        id,
        Household {
            id,
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(home),
            members: vec![agent],
        },
    );
    account
}

impl Shop {
    fn step(&mut self) {
        self.sim.step();
        self.events.extend(self.sim.drain_task_events());
    }

    /// Läuft Tick für Tick, bis `pred` gilt (höchstens drei Stunden).
    fn run_until(&mut self, what: &str, pred: impl Fn(&Shop) -> bool) {
        let limit = self.sim.now() + 3 * SimTime::TICKS_PER_HOUR;
        while !pred(self) {
            assert!(
                self.sim.now() < limit,
                "{what} bleibt aus: {:#?}",
                self.events
            );
            self.step();
        }
    }

    /// Läuft, bis der Einkauf der Kundin vorbei ist.
    fn run_until_done(&mut self) {
        self.run_until("Ende des Einkaufs", |s| !s.buying());
    }

    fn task(&self) -> Option<&CurrentTask> {
        self.sim.world().get::<CurrentTask>(self.customer)
    }

    /// Die Kundin kauft gerade ein (`shop.buy_bread` oder ein Testeinkauf).
    fn buying(&self) -> bool {
        self.task()
            .is_some_and(|t| t.task_id.starts_with("shop.") || t.task_id.starts_with("test."))
    }

    /// Die Kundin führt gerade `interaction` aus.
    fn doing(&self, interaction: &str) -> bool {
        self.sim
            .world()
            .get::<ActiveInteraction>(self.customer)
            .is_some_and(|a| a.interaction_id == interaction)
    }

    fn baker_doing(&self, interaction: &str) -> bool {
        self.sim
            .world()
            .get::<ActiveInteraction>(self.baker)
            .is_some_and(|a| a.interaction_id == interaction)
    }

    fn queued(&self) -> bool {
        self.sim
            .world()
            .resource::<Queues>()
            .queue_of(CUSTOMER)
            .is_some()
            && self
                .of(CUSTOMER)
                .any(|e| matches!(e.kind, TaskEventKind::QueueJoined { .. }))
    }

    fn paid(&self) -> bool {
        self.of(CUSTOMER)
            .any(|e| matches!(e.kind, TaskEventKind::GoodsPaid { .. }))
    }

    /// Bricht den Task der Kundin ab, wie es ein Ereignis täte, und schließt
    /// die Schlangen ab.
    fn abort(&mut self, reason: AbortReason) {
        abort_for_test(self.sim.world_mut(), self.customer, reason);
        settle_queues(self.sim.world_mut());
        self.events.extend(self.sim.drain_task_events());
    }

    fn of(&self, agent: AgentId) -> impl Iterator<Item = &TaskEvent> {
        self.events.iter().filter(move |e| e.agent == agent)
    }

    /// Abbrüche des Agenten.
    fn aborts(&self, agent: AgentId) -> Vec<AbortReason> {
        self.of(agent)
            .filter_map(|e| match e.kind {
                TaskEventKind::Aborted(reason) => Some(reason),
                _ => None,
            })
            .collect()
    }

    /// Rückgaben der Kundin: `(Posten, Grund)`.
    fn returned(&self) -> Vec<(ItemId, ReturnCause)> {
        let own: Vec<TaskEvent> = self.of(CUSTOMER).cloned().collect();
        returns(&own)
    }

    fn items(&self) -> &Items {
        self.sim.world().resource::<Items>()
    }

    fn balance(&self, account: &AccountId) -> Money {
        self.sim
            .world()
            .resource::<Ledger>()
            .balance(account)
            .unwrap()
    }

    /// Erfolgreiche `Purchase`-Buchungen.
    fn purchases(&self) -> Vec<String> {
        self.sim
            .world()
            .resource::<Bookings>()
            .iter()
            .filter(|b| b.result.is_ok())
            .filter_map(|b| match &b.purpose {
                BookingPurpose::Purchase { interaction } => Some(interaction.clone()),
                _ => None,
            })
            .collect()
    }

    fn penalized(&self, entity: Entity, task: &str) -> bool {
        self.sim
            .world()
            .get::<TaskPenalties>(entity)
            .is_some_and(|p| p.active(task, self.sim.now()))
    }
}

/// Beginnt `task_id` mit Laden und Wohnung als Bindings (dazu `extra`),
/// ohne Bewertung, und schließt die Schlangen ab.
fn begin_with(shop: &mut Shop, task_id: &str, extra: &[(&str, Binding)]) -> BeginOutcome {
    let living = place(&shop.sim, "apt_1_living");
    let bakery = place(&shop.sim, "bakery_floor");
    let mut bindings = BTreeMap::from([
        ("shop".to_owned(), Binding::Place(bakery)),
        ("home".to_owned(), Binding::Place(living)),
    ]);
    for (k, b) in extra {
        bindings.insert((*k).to_owned(), *b);
    }
    let access = agent_access(shop.sim.world(), shop.customer);
    let choice = TaskChoice {
        task_id: task_id.to_owned(),
        bindings,
        first_target: None,
    };
    let outcome = begin_task(
        shop.sim.world_mut(),
        CUSTOMER,
        shop.customer,
        choice,
        &access,
    );
    settle_queues(shop.sim.world_mut());
    shop.events.extend(shop.sim.drain_task_events());
    outcome
}

fn begin_buy(shop: &mut Shop) -> BeginOutcome {
    begin_with(shop, BUY, &[])
}

/// Nach jedem Abbruch (Entwurf 10.1, `assert_clean_after_abort`): je Posten
/// höchstens eine Rückgabe, keine unbezahlte Ware bei der Kundin, keine
/// Reservierung, kein Warteplatz, kein Joint und kein Ruf mit ihr oder für
/// eine leere Schlange; Erhaltung je Warentyp und beim Geld; die
/// Welt-Invarianten halten.
fn assert_clean(shop: &Shop) {
    let world = shop.sim.world();
    let mut seen = BTreeSet::new();
    for (item, cause) in shop.returned() {
        assert!(seen.insert(item), "{item} zweimal zurück ({cause:?})");
    }
    assert!(
        shop.items()
            .carried_by(CUSTOMER)
            .all(|(_, i)| !matches!(i.status, ItemStatus::Unpaid { .. })),
        "unbezahlte Ware in der Tasche"
    );
    assert!(world.resource::<Reservations>().of(CUSTOMER).is_none());
    assert!(world.resource::<Queues>().queue_of(CUSTOMER).is_none());
    assert!(world.resource::<Queues>().is_settled());
    assert!(!world.resource::<Joints>().contains(CUSTOMER));
    let queue_empty = world.resource::<Queues>().len(QUEUE) == 0;
    for (key, call) in world.resource::<Calls>().iter() {
        assert_ne!(call.recipient, Some(CUSTOMER), "{key:?}");
        assert!(
            !(queue_empty && call.queue == Some(QUEUE)),
            "Ruf für die leere Schlange: {key:?} {call:?}"
        );
    }
    for good in world.resource::<GoodsCatalog>().goods.keys() {
        assert_eq!(shop.items().conservation_gap(good), 0, "{good}");
    }
    assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    assert_eq!(world_invariant_violations(world), Vec::<String>::new());
}

/// Das Brot liegt wieder als Bestand des Betriebs in der Auslage: ein
/// Posten (zusammengefasst mit dem Startbestand) mit dem vollen
/// Startbestand, nichts in der Tasche.
fn assert_back_on_display(shop: &Shop) {
    let stock: Vec<_> = shop.items().in_object(DISPLAY).collect();
    assert_eq!(stock.len(), 1, "{stock:?}");
    let (id, item) = stock[0];
    assert_eq!(
        (
            id,
            item.good.as_str(),
            item.qty,
            item.owner.as_ref(),
            item.status
        ),
        (
            STOCK_ITEM,
            "bread",
            STOCK,
            Some(&shop.business),
            ItemStatus::Owned
        )
    );
    assert_eq!(shop.items().carried_by(CUSTOMER).count(), 0);
}

/// Nichts erzeugt und nichts entnommen: Der Zähler kennt nur den
/// Startbestand, und der liegt unverändert in der Auslage (Entwurf 13.0).
fn assert_stock_untouched(shop: &Shop) {
    assert_eq!(
        shop.items().counters().created,
        BTreeMap::from([(
            ("bread".to_owned(), CreateReason::Initial),
            u64::from(STOCK)
        )]),
        "nichts erzeugt"
    );
    assert_back_on_display(shop);
}

/// Das bezahlte Brot ist eigene Ware in der Tasche, nichts ging zurück.
fn assert_paid_bread_in_bag(shop: &Shop) {
    let bag: Vec<_> = shop.items().carried_by(CUSTOMER).collect();
    assert_eq!(bag.len(), 1, "{bag:?}");
    let (_, item) = bag[0];
    assert_eq!(
        (item.good.as_str(), item.owner.as_ref(), item.status),
        ("bread", Some(&shop.household), ItemStatus::Owned)
    );
    assert!(shop.returned().is_empty(), "{:?}", shop.returned());
    assert_eq!(shop.items().counters().consumed.get("bread"), None);
}

// ---------------------------------------------------------------------------
// Vollständiger Einkauf und Kandidat
// ---------------------------------------------------------------------------

/// Vollständiger Einkauf (Abnahme): Der Bäcker kommt auf den Ruf, die
/// Zahlung bucht 3,50 € in **einer** `Purchase`-Buchung vom Haushalt auf den
/// Betrieb, das Brot wird eigene Ware (Tag `paid_goods`). Mit Hunger 30 isst
/// die Kundin es zu Hause, mit Hunger 70 kommt es in den Kühlschrank. Der
/// Task endet mit `Finished`; nichts geht zurück. Das prüft zugleich die
/// Warensicht in `applicable`/`resolve_target` (Entwurf 3.2).
#[test]
fn full_purchase_books_and_transfers() {
    for (hunger, eats) in [(30.0, true), (70.0, false)] {
        let mut shop = buy_bread_world(1);
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
        begin_buy(&mut shop);
        shop.run_until("Bezahlung", Shop::paid);
        // Direkt nach dem Bezahlen: eigene Ware, `paid_goods` erfüllt.
        {
            let world = shop.sim.world();
            let actor = ActorInWorld::of(world, customer, &[]).unwrap();
            let view = actor.view();
            let object = ObjectGoods {
                object: FRIDGE,
                business: None,
                stock: &[],
                production: None,
                container: None,
                locks: None,
            };
            let catalog = world.resource::<GoodsCatalog>();
            assert!(inventory_has_tag(&view, &object, PAID_GOODS_TAG, catalog));
            assert!(!inventory_has_tag(
                &view,
                &object,
                UNPAID_GOODS_TAG,
                catalog
            ));
        }
        assert_eq!(shop.balance(&shop.household), START_BALANCE - BREAD_PRICE);
        assert_eq!(shop.balance(&shop.business), BREAD_PRICE);
        assert_eq!(shop.purchases(), vec!["checkout.pay".to_owned()]);
        shop.run_until_done();
        assert_eq!(
            shop.of(CUSTOMER).last().map(|e| e.kind.clone()),
            Some(TaskEventKind::Finished),
            "Hunger {hunger}: {:#?}",
            shop.events
        );
        assert!(shop.returned().is_empty());
        let items = shop.items();
        let consumed = items.counters().consumed.get("bread").copied();
        let in_fridge: Vec<_> = items.in_object(FRIDGE).collect();
        if eats {
            assert_eq!(consumed, Some(1));
            assert!(in_fridge.is_empty());
        } else {
            assert_eq!(consumed, None);
            assert_eq!(in_fridge.len(), 1);
            let (_, bread) = in_fridge[0];
            assert_eq!(bread.owner.as_ref(), Some(&shop.household));
            assert_eq!(bread.status, ItemStatus::Owned);
        }
        assert_eq!(items.carried_by(CUSTOMER).count(), 0);
        // Das Personal hat seine Seite regulär beendet.
        assert!(
            shop.of(BAKER).any(|e| e.kind == TaskEventKind::Finished),
            "{:#?}",
            shop.events
        );
        assert_eq!(
            shop.sim.world().resource::<Ledger>().conservation_gap(),
            Money::ZERO
        );
        assert_eq!(items.conservation_gap("bread"), 0);
    }
}

/// Der Ausweichzweig von `shop.buy_bread` (Notiz 0025, E4): Wer satt
/// (Hunger 70) mit dem Brot heimkommt, nimmt im `FirstOf` den zweiten Zweig
/// und lagert es per `pantry.store` im Kühlschrank ein; das Brot ist danach
/// eigene Ware des Haushalts im Kühlschrank, nicht in der Tasche, nicht
/// gegessen. Gegenprobe: Mit Hunger 30 greift der erste Zweig
/// (`food.eat_now`), die Kundin isst das Brot per `food.eat`, der Kühlschrank
/// bleibt leer. Gezählt wird wie im Wochen-Test (Ankunft an der
/// Interaktion). Der Wochen-Test verlangt `pantry.store` seit E4 nur noch auf
/// einem der Seeds 1–3; dieser Test sichert den Zweig je Lauf.
#[test]
fn satiated_buyer_stores_bread_hungry_buyer_eats() {
    for (hunger, used, unused) in [
        (70.0, "pantry.store", "food.eat"),
        (30.0, "food.eat", "pantry.store"),
    ] {
        let mut shop = buy_bread_world(1);
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
        assert!(matches!(
            begin_buy(&mut shop),
            BeginOutcome::Travelling { .. }
        ));
        shop.run_until_done();
        let arrived: Vec<&str> = shop
            .of(CUSTOMER)
            .filter(|e| matches!(e.kind, TaskEventKind::Arrived { .. }))
            .filter_map(|e| e.interaction_id.as_deref())
            .collect();
        assert_eq!(
            arrived,
            vec!["goods.take_bread", "checkout.pay", used],
            "Hunger {hunger}: {:#?}",
            shop.events
        );
        assert!(!arrived.contains(&unused));
        assert_eq!(
            shop.of(CUSTOMER).last().map(|e| e.kind.clone()),
            Some(TaskEventKind::Finished),
            "Hunger {hunger}"
        );
        let items = shop.items();
        assert_eq!(items.carried_by(CUSTOMER).count(), 0, "Tasche leer");
        let in_fridge: Vec<_> = items
            .in_object(FRIDGE)
            .map(|(_, i)| (i.good.as_str(), i.qty, i.owner.clone(), i.status))
            .collect();
        let consumed = items.counters().consumed.get("bread").copied();
        if used == "pantry.store" {
            assert_eq!(
                in_fridge,
                vec![("bread", 1, Some(shop.household.clone()), ItemStatus::Owned)]
            );
            assert_eq!(consumed, None, "nicht gegessen");
        } else {
            assert!(in_fridge.is_empty(), "{in_fridge:?}");
            assert_eq!(consumed, Some(1));
        }
        assert_eq!(items.conservation_gap("bread"), 0);
        assert_clean(&shop);
    }
}

/// Mitglied `MATE` im Haushalt der Kundin, das zu Hause am Kühlschrank Brot
/// isst, länger als jeder Einkauf dauert.
fn add_eater_at_fridge(shop: &mut Shop) {
    let living = place(&shop.sim, "apt_1_living");
    let mate = shop.sim.spawn_agent(MATE);
    let known = home_known(&shop.sim);
    shop.sim.place_agent(mate, living, known);
    set_needs(&mut shop.sim, mate, &[("hunger", 30.0)]);
    quiet(&mut shop.sim, MATE, mate);
    let household = HouseholdId(1);
    let world = shop.sim.world_mut();
    world.entity_mut(mate).insert(HouseholdMember(household));
    world
        .resource_mut::<Households>()
        .0
        .get_mut(&household)
        .unwrap()
        .members
        .push(MATE);
    world
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: "bread".into(),
            qty: 1,
            owner: Some(AccountId::Household(household)),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: MATE,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    let fridge = world.resource::<ObjectIndex>().0[&FRIDGE];
    shop.sim
        .start_interaction_with_duration(
            mate,
            fridge,
            "food.eat",
            InteractionContext::npc(true, false),
            Some(6 * SimTime::TICKS_PER_HOUR),
        )
        .unwrap();
}

/// Abnahme #94: Isst ein Mitglied am Kühlschrank, endet der Brotkauf eines
/// anderen trotzdem ohne Abbruch. Satt räumt die Kundin das Brot ein; hungrig
/// auch, weil der Essplatz belegt ist (der zweite Zweig im `FirstOf`). Das
/// Brot liegt danach im Kühlschrank, das Mitglied isst weiter.
#[test]
fn buyer_stores_bread_while_a_member_eats_at_the_fridge() {
    for hunger in [30.0, 70.0] {
        let mut shop = buy_bread_world(1);
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
        add_eater_at_fridge(&mut shop);
        begin_buy(&mut shop);
        shop.run_until_done();
        assert_eq!(shop.aborts(CUSTOMER), vec![], "Hunger {hunger}");
        assert_eq!(
            shop.of(CUSTOMER).last().map(|e| e.kind.clone()),
            Some(TaskEventKind::Finished),
            "Hunger {hunger}"
        );
        assert!(!shop.penalized(customer, BUY));
        let in_fridge: Vec<_> = shop
            .items()
            .in_object(FRIDGE)
            .map(|(_, i)| (i.good.as_str(), i.qty, i.owner.clone()))
            .collect();
        assert_eq!(
            in_fridge,
            vec![("bread", 1, Some(shop.household.clone()))],
            "Hunger {hunger}"
        );
        let mate = shop.sim.world().resource::<AgentIndex>().0[&MATE];
        assert!(
            shop.sim
                .world()
                .get::<ActiveInteraction>(mate)
                .is_some_and(|a| a.interaction_id == "food.eat"),
            "das Mitglied isst noch"
        );
        assert_clean(&shop);
    }
}

/// Abnahme „zu wenig Geld“: Mit 2 € in der Kasse ist `shop.buy_bread` kein
/// Kandidat (`MoneyCoversGoods` an der Kasse gegen die erwartete Kasse),
/// mit 10 € schon.
#[test]
fn no_buy_bread_candidate_without_money() {
    let candidate = |balance: Money| {
        let shop = buy_bread_world_with(base_registry(), 1, balance);
        candidates_for_test(shop.sim.world(), CUSTOMER)
            .into_iter()
            .any(|c| c.task_id == BUY)
    };
    assert!(!candidate(Money::from_euros(2)), "2 € reichen nicht");
    assert!(candidate(Money::from_euros(10)), "10 € reichen");
}

// ---------------------------------------------------------------------------
// Gate: Abbruch an jeder Stelle (Entwurf 4.4)
// ---------------------------------------------------------------------------

/// Gate 1: unterwegs zum Laden. Der erste Schritt reserviert den Slot der
/// Auslage für die Reise. Ein Abbruch gibt die Reservierung frei, es gibt
/// nichts zurückzugeben. Zweiter Fall: Die Reservierung verfällt unterwegs.
#[test]
fn gate_1_abort_on_way_to_shop() {
    let mut shop = buy_bread_world(1);
    let outcome = begin_buy(&mut shop);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    let reservation = shop
        .sim
        .world()
        .resource::<Reservations>()
        .of(CUSTOMER)
        .cloned()
        .expect("Regal-Slot reserviert");
    assert_eq!(reservation.key.object(), Some(DISPLAY));
    shop.step();
    assert!(shop.task().is_some_and(CurrentTask::is_travelling));
    shop.abort(AbortReason::Interrupted);
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Interrupted]);
    assert!(shop.returned().is_empty());
    assert_stock_untouched(&shop);
    assert_clean(&shop);

    let mut shop = buy_bread_world(1);
    begin_buy(&mut shop);
    let expiry = shop.sim.now() + 2;
    shop.sim
        .world_mut()
        .resource_mut::<Reservations>()
        .set_expiry(CUSTOMER, expiry);
    shop.run_until_done();
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::ReservationExpired]);
    assert!(shop.returned().is_empty());
    assert_stock_untouched(&shop);
    assert_clean(&shop);
}

/// Gate 1b: während des Nehmens. Die Kompensation wird erst beim Abschluss
/// registriert; ein Abbruch vorher entnimmt nichts (der Bestand bleibt
/// unverändert) und gibt nichts zurück.
#[test]
fn gate_1b_abort_during_take() {
    let mut shop = buy_bread_world(1);
    begin_buy(&mut shop);
    shop.run_until("Nehmen", |s| s.doing("goods.take_bread"));
    assert!(shop.task().unwrap().compensations.is_empty());
    shop.abort(AbortReason::Interrupted);
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Interrupted]);
    assert_stock_untouched(&shop);
    assert!(shop.returned().is_empty());
    assert!(
        !shop
            .of(CUSTOMER)
            .any(|e| matches!(e.kind, TaskEventKind::CompensationRan { .. }))
    );
    assert!(
        shop.sim
            .world()
            .get::<ActiveInteraction>(shop.customer)
            .is_none()
    );
    assert_clean(&shop);
}

/// Gate 2: nach dem Nehmen, vor dem Einreihen. Regal und Schlange liegen im
/// selben Raum, also reiht sich die Kundin im Tick des Nehmens ein. Ist die
/// Schlange dann voll (hier sechs Wartende ohne Personal, eingereiht
/// **während** des Nehmens), scheitert `Queue` im selben Tick, und das Brot
/// geht genau einmal zurück.
#[test]
fn gate_2_abort_after_take_queue_full() {
    let reg = test_registry();
    let mut shop = buy_bread_world_with(&reg, 1, START_BALANCE);
    let baker = shop.baker;
    off_duty(&mut shop.sim, baker);
    begin_buy(&mut shop);
    shop.run_until("Nehmen", |s| s.doing("goods.take_bread"));
    // Sechs Wartende mit eigenem unbezahlten Brot und Geld stellen sich an.
    let bakery = place(&shop.sim, "bakery_floor");
    let capacity = crate::queues::capacity(shop.sim.world(), QUEUE);
    for i in 0..capacity as u32 {
        let id = AgentId(10 + i);
        let entity = shop.sim.spawn_agent(id);
        let known = home_known(&shop.sim);
        shop.sim.place_agent(entity, bakery, known);
        set_needs(&mut shop.sim, entity, &[]);
        quiet(&mut shop.sim, id, entity);
        add_household(&mut shop.sim, entity, id, 10 + i, START_BALANCE);
        let business = shop.business.clone();
        shop.sim
            .world_mut()
            .resource_mut::<Items>()
            .apply(&[ItemChange::Create {
                good: "bread".into(),
                qty: 1,
                owner: Some(business),
                status: ItemStatus::Unpaid { display: DISPLAY },
                at: ItemLocation::Carried {
                    agent: id,
                    slot: CarrySlot::Bag,
                },
                reason: CreateReason::Initial,
            }])
            .unwrap();
        let access = agent_access(shop.sim.world(), entity);
        let choice = TaskChoice {
            task_id: "test.wait_at_checkout".into(),
            bindings: BTreeMap::from([("shop".to_owned(), Binding::Place(bakery))]),
            first_target: None,
        };
        begin_task(shop.sim.world_mut(), id, entity, choice, &access);
    }
    settle_queues(shop.sim.world_mut());
    assert_eq!(
        shop.sim.world().resource::<Queues>().len(QUEUE),
        capacity,
        "Schlange voll"
    );
    shop.run_until_done();
    // Die Posten der Wartenden entstehen vor dem Nehmen der Kundin.
    let (taken_at, item) = shop
        .of(CUSTOMER)
        .find_map(|e| match e.kind {
            TaskEventKind::GoodsTaken { item, .. } => Some((e.at, item)),
            _ => None,
        })
        .expect("genommen");
    let aborted_at = shop
        .of(CUSTOMER)
        .find(|e| matches!(e.kind, TaskEventKind::Aborted(_)))
        .expect("abgebrochen")
        .at;
    assert_eq!(aborted_at, taken_at, "im Tick des Nehmens");
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::ContractFailed]);
    assert_eq!(
        shop.returned(),
        vec![(item, ReturnCause::Aborted(AbortReason::ContractFailed))]
    );
    assert_back_on_display(&shop);
    assert_clean(&shop);
}

/// Gate 3: in der Schlange (Ungeduld). Die Kundin steht vorn, der Bäcker
/// ist gerufen; er zieht weg, bevor er die Kasse erreicht. Nach der
/// Ungeduldsgrenze bricht sie ab, das Brot geht genau einmal zurück, die
/// Schlange ist leer und kein Ruf bleibt stehen.
#[test]
fn gate_3_abort_in_queue_impatience() {
    let reg = test_registry();
    let mut shop = buy_bread_world_with(&reg, 1, START_BALANCE);
    begin_buy(&mut shop);
    shop.run_until("Einreihen", Shop::queued);
    assert!(
        !shop.sim.world().resource::<Calls>().is_empty(),
        "der Bäcker ist gerufen"
    );
    assert!(shop.sim.despawn_agent(BAKER));
    shop.run_until_done();
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Impatience]);
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::Impatience))]
    );
    assert_back_on_display(&shop);
    assert!(shop.sim.world().resource::<Queues>().is_empty());
    assert!(shop.sim.world().resource::<Calls>().is_empty());
    assert_clean(&shop);
}

/// Läuft bis beide an der Kasse sind (Joint gestartet).
fn run_until_paying(shop: &mut Shop) {
    begin_buy(shop);
    shop.run_until("Kasse", |s| {
        s.doing("checkout.pay") && s.baker_doing("checkout.pay")
    });
    assert!(shop.sim.world().resource::<Joints>().contains(BAKER));
}

/// Gate 4a: Abbruch mitten in `checkout.pay`. Brot zurück, keine Buchung;
/// der Bäcker bricht mit „Mitakteur fehlt“ ab (ohne Malus), kein Joint
/// bleibt.
#[test]
fn gate_4a_abort_during_checkout() {
    let mut shop = buy_bread_world(1);
    run_until_paying(&mut shop);
    shop.abort(AbortReason::Interrupted);
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Interrupted]);
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::Interrupted))]
    );
    assert_back_on_display(&shop);
    assert!(shop.purchases().is_empty());
    assert_eq!(shop.balance(&shop.household), START_BALANCE);
    assert_eq!(shop.aborts(BAKER), vec![AbortReason::PartnerMissing]);
    assert!(!shop.penalized(shop.baker, "checkout.pay"));
    assert!(shop.sim.world().resource::<Joints>().is_empty());
    assert_clean(&shop);
}

/// Gate 4b: Die Kasse wird während `checkout.pay` geleert. Der Abschluss
/// scheitert mit „Geld reicht nicht“, das Brot geht zurück, es gibt keine
/// erfolgreiche Buchung, der Betrieb bekommt nichts. Das Personal schließt
/// regulär ab.
#[test]
fn gate_4b_money_gone_at_checkout() {
    let mut shop = buy_bread_world(1);
    run_until_paying(&mut shop);
    let household = shop.household.clone();
    drain_household(&mut shop.sim, &household);
    shop.run_until_done();
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::InsufficientFunds]);
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::InsufficientFunds))]
    );
    assert_eq!(AbortReason::InsufficientFunds.as_str(), "Geld reicht nicht");
    assert_back_on_display(&shop);
    assert!(shop.purchases().is_empty());
    assert_eq!(shop.balance(&shop.business), Money::ZERO);
    assert!(shop.aborts(BAKER).is_empty(), "{:#?}", shop.events);
    assert!(shop.of(BAKER).any(|e| e.kind == TaskEventKind::Finished));
    assert!(
        shop.penalized(shop.customer, BUY),
        "Malus für „Geld reicht nicht“"
    );
    assert_clean(&shop);
}

/// Pfand an der Kasse (Issue #79): Der Haushalt zahlt Preis und Pfand in einer
/// Buchung, der Umsatz bleibt ohne Pfand. Deckt die Kasse nur den Preis, wird
/// nichts gebucht, und die Ware geht zurück.
#[test]
fn deposit_is_paid_but_not_revenue() {
    const DEPOSIT: Money = Money::from_cents(25);
    let mut reg = registry();
    reg.goods.get_mut("bread").unwrap().remains = Some("water_empty".into());
    let gross = BREAD_PRICE + DEPOSIT;
    for (balance, buys) in [(gross, true), (gross - Money(1), false)] {
        let mut shop = buy_bread_world_with(&reg, 1, balance);
        // Der Laden dieser Tests ist sonst nur ein Konto.
        let state = crate::business::BusinessState::default();
        let world = shop.sim.world_mut();
        let mut businesses = world.resource_mut::<crate::business::Businesses>();
        businesses.by_account.insert(shop.business.clone(), state);
        begin_buy(&mut shop);
        shop.run_until_done();
        let world = shop.sim.world();
        let businesses = world.resource::<crate::business::Businesses>();
        let counters = &businesses.by_account[&shop.business].counters.deposit;
        let revenue = shop.items().counters().revenue.get(&shop.business).copied();
        let paid = shop.of(CUSTOMER).find_map(|e| match &e.kind {
            TaskEventKind::GoodsPaid { amount, .. } => Some(*amount),
            _ => None,
        });
        if buys {
            assert_eq!(shop.balance(&shop.household), Money::ZERO);
            assert_eq!(shop.balance(&shop.business), gross);
            assert_eq!(shop.purchases().len(), 1);
            assert_eq!((revenue, paid), (Some(BREAD_PRICE), Some(gross)));
            assert_eq!(counters.collected, DEPOSIT);
        } else {
            assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::InsufficientFunds]);
            assert_eq!(shop.balance(&shop.household), balance);
            assert_eq!(shop.balance(&shop.business), Money::ZERO);
            assert_eq!((revenue, paid), (None, None));
            assert_eq!(counters.collected, Money::ZERO);
            assert_back_on_display(&shop);
        }
        assert_clean(&shop);
    }
}

/// Gate 4c: Das Personal zieht während `checkout.pay` weg. Die Kundin
/// bricht mit „Mitakteur fehlt“ ab (in der Interaktion, ohne Malus), das
/// Brot geht zurück, nichts wird gebucht.
#[test]
fn gate_4c_staff_removed_during_checkout() {
    let mut shop = buy_bread_world(1);
    run_until_paying(&mut shop);
    assert!(shop.sim.despawn_agent(BAKER));
    shop.events.extend(shop.sim.drain_task_events());
    shop.run_until_done();
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::PartnerMissing]);
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::PartnerMissing))]
    );
    assert!(!shop.penalized(shop.customer, BUY));
    assert_back_on_display(&shop);
    assert!(shop.purchases().is_empty());
    assert_clean(&shop);
}

/// Gate 4d: Die Kundin steht am Kunden-Slot der Kasse und wartet auf das
/// Personal (`AwaitingPartners`), das nicht kommt. Nach der Wartefrist
/// bricht sie mit „Mitakteur fehlt“ ab (mit Malus), das Brot geht zurück.
///
/// Über die Schlange ist das nicht erreichbar: Sie bedient erst, wenn das
/// Personal schon im offenen Joint steht. Der Testeinkauf geht deshalb ohne
/// Schlange direkt an die gebundene Kasse.
#[test]
fn gate_4d_staff_never_comes() {
    const TASK: &str = "test.pay_without_queue";
    let reg = test_registry();
    let mut shop = buy_bread_world_with(&reg, 1, START_BALANCE);
    let baker = shop.baker;
    off_duty(&mut shop.sim, baker);
    begin_with(&mut shop, TASK, &[("till", Binding::Object(COUNTER))]);
    shop.run_until("Warten am Slot", |s| {
        s.task()
            .is_some_and(|t| matches!(t.phase, TaskPhase::AwaitingPartners { .. }))
    });
    let Some(TaskPhase::AwaitingPartners { until }) = shop.task().map(|t| t.phase.clone()) else {
        unreachable!()
    };
    let wait = shop
        .sim
        .world()
        .resource::<crate::joint::QueueRules>()
        .partner_wait_ticks();
    assert_eq!(until, SimTime(shop.sim.now().ticks() + wait - 1));
    shop.run_until_done();
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::PartnerMissing]);
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::PartnerMissing))]
    );
    assert!(
        shop.penalized(shop.customer, TASK),
        "Malus beim Warten am Slot"
    );
    assert_back_on_display(&shop);
    assert_clean(&shop);
}

/// Gate 5: auf dem Heimweg nach dem Bezahlen. Die Rückgabe ist entlastet;
/// das Brot bleibt eigene Ware in der Tasche.
#[test]
fn gate_5_abort_on_way_home() {
    let mut shop = buy_bread_world(1);
    begin_buy(&mut shop);
    shop.run_until("Heimweg", |s| {
        s.paid() && s.task().is_some_and(CurrentTask::is_travelling)
    });
    let task = shop.task().unwrap();
    assert!(task.compensations.iter().all(|c| c.discharged));
    shop.abort(AbortReason::Interrupted);
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Interrupted]);
    assert_paid_bread_in_bag(&shop);
    assert_eq!(shop.purchases(), vec!["checkout.pay".to_owned()]);
    assert_clean(&shop);
}

/// Gate 6: im letzten Schritt, beim Essen (Hunger 30) bzw. Einräumen
/// (Hunger 70). Nichts geht zurück, das Brot ist weder gegessen noch
/// eingeräumt.
#[test]
fn gate_6_abort_during_eat_or_store() {
    for (hunger, interaction) in [(30.0, "food.eat"), (70.0, "pantry.store")] {
        let mut shop = buy_bread_world(1);
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
        begin_buy(&mut shop);
        shop.run_until(interaction, |s| s.doing(interaction));
        shop.abort(AbortReason::Interrupted);
        assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::Interrupted]);
        assert_paid_bread_in_bag(&shop);
        assert_eq!(shop.items().in_object(FRIDGE).count(), 0, "{interaction}");
        assert_clean(&shop);
    }
}

/// Genau einmal bei Doppelpfad: Abbruch in der Schlange und Wegzug im selben
/// Tick geben das Brot einmal zurück.
#[test]
fn abort_then_despawn_returns_once() {
    let mut shop = buy_bread_world(1);
    begin_buy(&mut shop);
    shop.run_until("Einreihen", Shop::queued);
    shop.abort(AbortReason::Interrupted);
    assert!(shop.sim.despawn_agent(CUSTOMER));
    shop.events.extend(shop.sim.drain_task_events());
    assert_eq!(
        shop.returned(),
        vec![(TAKEN, ReturnCause::Aborted(AbortReason::Interrupted))]
    );
    let counters = shop.items().counters();
    assert_eq!(counters.returned.values().sum::<u64>(), 1);
    assert_back_on_display(&shop);
    assert_clean(&shop);
}

/// Laden wie [`buy_bread_world`], die Tasche der Kundin mit eigenen
/// Ersatzteilen gefüllt (Volumen 6): Das Brot muss in die Hand (Issue #79).
fn full_bag_world() -> Shop {
    let mut reg = registry();
    for good in ["bread", "spare_parts"] {
        reg.goods.get_mut(good).unwrap().size = Some(ItemSize::Medium);
    }
    let mut shop = buy_bread_world_with(&reg, 1, START_BALANCE);
    let owner = Some(shop.household.clone());
    let mut items = shop.sim.world_mut().resource_mut::<Items>();
    items
        .apply(&[ItemChange::Create {
            good: "spare_parts".into(),
            qty: 3,
            owner,
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: CUSTOMER,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Initial,
        }])
        .unwrap();
    shop
}

/// Das Brot der Kundin: Posten, Status und Platz.
fn carried_bread(shop: &Shop) -> Option<(ItemId, ItemStatus, CarrySlot)> {
    shop.items().carried_by(CUSTOMER).find_map(|(id, i)| {
        let ItemLocation::Carried { slot, .. } = i.location else {
            unreachable!()
        };
        (i.good == "bread").then_some((id, i.status, slot))
    })
}

/// Abnahme #79: Unbezahlte Ware geht auch aus der Hand genau einmal zurück,
/// ob der Einkauf abbricht oder die Kundin wegzieht; die Tasche bleibt.
#[test]
fn unpaid_goods_return_from_hand_once() {
    for removed in [false, true] {
        let mut shop = full_bag_world();
        begin_buy(&mut shop);
        shop.run_until("Einreihen", Shop::queued);
        let (bread, status, slot) = carried_bread(&shop).unwrap();
        assert_eq!(status, ItemStatus::Unpaid { display: DISPLAY });
        assert_eq!(slot, CarrySlot::RightHand);
        let cause = if removed {
            assert!(shop.sim.despawn_agent(CUSTOMER));
            shop.events.extend(shop.sim.drain_task_events());
            ReturnCause::AgentRemoved
        } else {
            shop.abort(AbortReason::Interrupted);
            assert_eq!(shop.items().carried_by(CUSTOMER).count(), 1);
            // Der Wegzug danach gibt nichts ein zweites Mal zurück.
            assert!(shop.sim.despawn_agent(CUSTOMER));
            ReturnCause::Aborted(AbortReason::Interrupted)
        };
        let counters = shop.items().counters();
        assert_eq!(
            counters.returned,
            BTreeMap::from([(("bread".to_owned(), cause), 1)])
        );
        assert_ne!(bread, STOCK_ITEM);
        assert_back_on_display(&shop);
        assert_clean(&shop);
    }
}

/// Bezahlen lässt das Brot in der Hand; von dort wird es zu Hause gegessen
/// oder eingelagert.
#[test]
fn paid_goods_stay_in_hand_until_used() {
    for (hunger, eaten) in [(30.0, 1), (70.0, 0)] {
        let mut shop = full_bag_world();
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
        begin_buy(&mut shop);
        shop.run_until("Einreihen", Shop::queued);
        let (bread, ..) = carried_bread(&shop).unwrap();
        shop.run_until("Bezahlung", Shop::paid);
        assert_eq!(
            carried_bread(&shop),
            Some((bread, ItemStatus::Owned, CarrySlot::RightHand))
        );
        shop.run_until_done();
        assert!(shop.aborts(CUSTOMER).is_empty());
        assert_eq!(carried_bread(&shop), None);
        let consumed = shop.items().counters().consumed.get("bread");
        assert_eq!(consumed.copied().unwrap_or(0), eaten);
        let stored = shop.items().in_object(FRIDGE).count() as u64;
        assert_eq!(stored, 1 - eaten);
        assert_clean(&shop);
    }
}

/// Geld sinkt, während die Kundin vorn steht und das Personal fehlt
/// (Entwurf 6.3): im Folgetick „Geld reicht nicht“, das Brot geht zurück,
/// und es bleibt kein Ruf für die Schlange.
#[test]
fn money_drops_at_queue_front() {
    let mut shop = buy_bread_world(1);
    let baker = shop.baker;
    off_duty(&mut shop.sim, baker);
    begin_buy(&mut shop);
    shop.run_until("Einreihen", Shop::queued);
    shop.step();
    assert!(shop.aborts(CUSTOMER).is_empty());
    let household = shop.household.clone();
    let drained_at = shop.sim.now();
    drain_household(&mut shop.sim, &household);
    shop.run_until_done();
    let aborted_at = shop
        .of(CUSTOMER)
        .find(|e| matches!(e.kind, TaskEventKind::Aborted(_)))
        .unwrap()
        .at;
    assert_eq!(aborted_at, drained_at + 1, "im Folgetick");
    assert_eq!(shop.aborts(CUSTOMER), vec![AbortReason::InsufficientFunds]);
    assert_back_on_display(&shop);
    assert!(shop.sim.world().resource::<Calls>().is_empty());
    assert_clean(&shop);
}

/// Ereignissprung (Entwurf 10.1): ein Einkauf, der in der Schlange mit „Geld
/// reicht nicht“ abbricht (`funds_changed`, Weckung im Folgetick), ergibt
/// mit und ohne Ereignissprung dieselben Ereignisse und denselben Hash.
#[test]
fn fast_path_matches_with_purchase_abort() {
    // Zeitpunkt in der Schlange aus einem ersten Lauf.
    let joined = {
        let mut shop = buy_bread_world(3);
        let baker = shop.baker;
        off_duty(&mut shop.sim, baker);
        begin_buy(&mut shop);
        shop.run_until("Einreihen", Shop::queued);
        shop.sim.now()
    };
    let drain_at = joined + SimTime::TICKS_PER_MINUTE / 2;
    let run = |fast: bool| {
        let mut shop = buy_bread_world(3);
        let baker = shop.baker;
        off_duty(&mut shop.sim, baker);
        begin_buy(&mut shop);
        shop.sim.run_until(drain_at, fast);
        let household = shop.household.clone();
        drain_household(&mut shop.sim, &household);
        shop.sim.run_until(drain_at + SimTime::TICKS_PER_HOUR, fast);
        shop.events.extend(shop.sim.drain_task_events());
        let hash = shop.sim.state_hash();
        (shop, hash)
    };
    let (full, full_hash) = run(false);
    let (fast, fast_hash) = run(true);
    assert_eq!(full.aborts(CUSTOMER), vec![AbortReason::InsufficientFunds]);
    assert_eq!(full.returned().len(), 1);
    assert_eq!(full.events, fast.events);
    assert_eq!(full_hash, fast_hash);
}

/// Ereignissprung gleich vollem Lauf über einen ganzen Einkauf mit Kasse,
/// Ruf an den Bäcker, Heimweg und Kühlschrank (Hunger 70).
#[test]
fn fast_path_matches_with_full_purchase() {
    let run = |fast: bool| {
        let mut shop = buy_bread_world(5);
        let customer = shop.customer;
        set_needs(&mut shop.sim, customer, &[("hunger", 70.0)]);
        begin_buy(&mut shop);
        let end = shop.sim.now() + SimTime::TICKS_PER_HOUR;
        shop.sim.run_until(end, fast);
        shop.events.extend(shop.sim.drain_task_events());
        let hash = shop.sim.state_hash();
        (shop, hash)
    };
    let (full, full_hash) = run(false);
    let (fast, fast_hash) = run(true);
    assert!(full.paid() && full.aborts(CUSTOMER).is_empty());
    assert_eq!(full.events, fast.events);
    assert_eq!(full_hash, fast_hash);
}

// ---------------------------------------------------------------------------
// proptest: Abbruch an zufälliger Stelle aus zufälligem Grund
// ---------------------------------------------------------------------------

/// Störung am Abbruch-Tick (Entwurf 10.1, `prop_abort_anywhere`).
#[derive(Clone, Copy, Debug)]
enum Cause {
    /// Unterbrechung des Tasks.
    Interrupted,
    /// Laden schließt (Testereignis, #51 löst es in der Sim aus).
    ShopClosing,
    /// Kasse geleert: an der Schlange, beim Start oder beim Abschluss „Geld
    /// reicht nicht“.
    DrainMoney,
    /// Personal zieht weg: in der Kasse „Mitakteur fehlt“, in der Schlange
    /// Ungeduld (kurze Grenze).
    StaffRemoved,
    /// Personal außer Dienst: kein Ruf mehr, in der Schlange Ungeduld.
    StaffOffDuty,
    /// Personal bricht seine Seite ab: in der Kasse „Mitakteur fehlt“.
    StaffAborts,
}

fn cause() -> impl Strategy<Value = Cause> {
    prop_oneof![
        Just(Cause::Interrupted),
        Just(Cause::ShopClosing),
        Just(Cause::DrainMoney),
        Just(Cause::StaffRemoved),
        Just(Cause::StaffOffDuty),
        Just(Cause::StaffAborts),
    ]
}

/// Dauer eines ungestörten Einkaufs mit `seed` und Hunger `hunger` in
/// Ticks, vom Beginn bis zum Ende des Tasks.
fn purchase_ticks(seed: u64, hunger: f32) -> u64 {
    let mut shop = buy_bread_world_with(short_patience_registry(), seed, START_BALANCE);
    let customer = shop.customer;
    set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
    begin_buy(&mut shop);
    let start = shop.sim.now();
    shop.run_until_done();
    assert!(shop.paid(), "der ungestörte Einkauf bezahlt");
    shop.sim.now() - start
}

fn short_patience_registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(test_registry)
}

/// Ein Einkauf mit Störung `cause` am Tick `per_mille`/1000 der Dauer des
/// ungestörten Einkaufs (gleicher Seed, also gleicher Verlauf bis zur
/// Störung). Prüft alles, was `prop_abort_anywhere` verlangt, und gibt die
/// Abbruchgründe der Kundin zurück.
fn abort_anywhere(
    seed: u64,
    hunger: f32,
    per_mille: u64,
    cause: Cause,
) -> Result<Vec<AbortReason>, TestCaseError> {
    let duration = purchase_ticks(seed, hunger);
    let mut shop = buy_bread_world_with(short_patience_registry(), seed, START_BALANCE);
    let customer = shop.customer;
    set_needs(&mut shop.sim, customer, &[("hunger", hunger)]);
    begin_buy(&mut shop);
    let at = shop.sim.now() + duration * per_mille / 1000;
    while shop.sim.now() < at && shop.buying() {
        shop.step();
    }
    match cause {
        Cause::Interrupted => shop.abort(AbortReason::Interrupted),
        Cause::ShopClosing => shop.abort(AbortReason::ShopClosing),
        Cause::DrainMoney => {
            let household = shop.household.clone();
            drain_household(&mut shop.sim, &household);
        }
        Cause::StaffRemoved => {
            shop.sim.despawn_agent(BAKER);
            shop.events.extend(shop.sim.drain_task_events());
        }
        Cause::StaffOffDuty => {
            let baker = shop.baker;
            off_duty(&mut shop.sim, baker);
        }
        Cause::StaffAborts => {
            let baker = shop.baker;
            if shop.sim.world().get::<CurrentTask>(baker).is_some() {
                abort_for_test(shop.sim.world_mut(), baker, AbortReason::Interrupted);
                settle_queues(shop.sim.world_mut());
                shop.events.extend(shop.sim.drain_task_events());
            }
        }
    }
    shop.run_until_done();
    let reasons = shop.aborts(CUSTOMER);
    // Der erste Einkauf ist vorbei: Genommenes ist bezahlt oder genau
    // einmal zurück.
    let taken: Vec<ItemId> = shop
        .of(CUSTOMER)
        .filter_map(|e| match e.kind {
            TaskEventKind::GoodsTaken { item, .. } => Some(item),
            _ => None,
        })
        .collect();
    let paid = shop.paid();
    let returned = shop.returned();
    prop_assert!(taken.len() <= 1, "{:?}", taken);
    if paid {
        prop_assert!(returned.is_empty(), "bezahlt und zurück: {:?}", returned);
    } else {
        let back: Vec<ItemId> = returned.iter().map(|(i, _)| *i).collect();
        prop_assert_eq!(back, taken.clone());
    }
    prop_assert!(
        returned
            .iter()
            .all(|(_, c)| !matches!(c, ReturnCause::TaskEnded | ReturnCause::AgentRemoved))
    );
    assert_clean(&shop);
    // 30 Minuten weiter: Die Invarianten halten auch danach.
    let until = shop.sim.now() + 30 * SimTime::TICKS_PER_MINUTE;
    while shop.sim.now() < until {
        shop.step();
    }
    let world = shop.sim.world();
    for good in world.resource::<GoodsCatalog>().goods.keys() {
        prop_assert_eq!(shop.items().conservation_gap(good), 0);
    }
    prop_assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    prop_assert_eq!(world_invariant_violations(world), Vec::<String>::new());
    prop_assert_eq!(shop.items().ownerless_count(), 0);
    Ok(reasons)
}

/// Die Störungen von `prop_abort_anywhere` erreichen jeden Abbruchgrund des
/// Issues, auch Ungeduld (über die kurze Geduldsgrenze) und „Mitakteur
/// fehlt“. Der Zufall des proptest trifft bei 24 Fällen nicht jedes Mal
/// alle; hier läuft jede Störung an festen Ticks. Gewählt wird alles, was
/// `abort_anywhere` prüft.
#[test]
fn abort_anywhere_reaches_every_reason() {
    let mut seen: BTreeMap<AbortReason, usize> = BTreeMap::new();
    for cause in [
        Cause::Interrupted,
        Cause::ShopClosing,
        Cause::DrainMoney,
        Cause::StaffRemoved,
        Cause::StaffOffDuty,
        Cause::StaffAborts,
    ] {
        for per_mille in [100, 300, 500, 700, 900] {
            for reason in abort_anywhere(1, 70.0, per_mille, cause).unwrap() {
                *seen.entry(reason).or_default() += 1;
            }
        }
    }
    for reason in [
        AbortReason::Interrupted,
        AbortReason::ShopClosing,
        AbortReason::InsufficientFunds,
        AbortReason::Impatience,
        AbortReason::PartnerMissing,
    ] {
        assert!(seen.contains_key(&reason), "{reason:?} fehlt: {seen:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Abnahme: Bei einem Abbruch an zufälligem Tick und aus zufälligem
    /// Grund gilt die Erhaltung der Ware je Warentyp und die
    /// Geld-Erhaltung; jedes genommene, unbezahlte Brot geht genau einmal
    /// zurück, bezahltes nie; die Welt-Invarianten halten (im Debug-Build
    /// prüft `SimWorld::step` sie zudem nach jedem Tick). Dass die Störungen
    /// alle Abbruchgründe erreichen, sichert `abort_anywhere_reaches_every_reason`.
    #[test]
    fn prop_abort_anywhere(
        seed in 0u64..1000,
        hunger in prop_oneof![Just(30.0f32), Just(70.0f32)],
        per_mille in 0u64..1000,
        cause in cause(),
    ) {
        abort_anywhere(seed, hunger, per_mille, cause)?;
    }
}

// ---------------------------------------------------------------------------
// Auszug mitten im Einkauf (Issue #55)
// ---------------------------------------------------------------------------

/// Mietvertrag der Kundin über `apt_1`, wie ihn `populate_district` anlegt.
fn let_flat(shop: &mut Shop, reg: &Registry) -> city_core::ContractId {
    let terms = crate::rent::contract_terms(reg, "ai_test", "apt_1").unwrap();
    let now = shop.sim.now();
    let world = shop.sim.world_mut();
    world
        .resource_mut::<Ledger>()
        .open_account(terms.landlord.clone(), Money::ZERO, false)
        .unwrap();
    crate::rent::open_contract(world, terms, HouseholdId(1), false, now).unwrap()
}

/// Mitbewohner im Laden, mit eigenem unbezahltem Brot für die Kasse.
fn add_mate_in_shop(shop: &mut Shop) -> Entity {
    let bakery = place(&shop.sim, "bakery_floor");
    let mate = shop.sim.spawn_agent(MATE);
    let known = home_known(&shop.sim);
    shop.sim.place_agent(mate, bakery, known);
    set_needs(&mut shop.sim, mate, &[]);
    quiet(&mut shop.sim, MATE, mate);
    let world = shop.sim.world_mut();
    world
        .entity_mut(mate)
        .insert(HouseholdMember(HouseholdId(1)));
    let mut households = world.resource_mut::<Households>();
    let household = households.0.get_mut(&HouseholdId(1)).unwrap();
    household.members.push(MATE);
    let bread = ItemChange::Create {
        good: "bread".into(),
        qty: 1,
        owner: Some(shop.business.clone()),
        status: ItemStatus::Unpaid { display: DISPLAY },
        at: ItemLocation::Carried {
            agent: MATE,
            slot: CarrySlot::Bag,
        },
        reason: CreateReason::Initial,
    };
    world.resource_mut::<Items>().apply(&[bread]).unwrap();
    mate
}

/// Räumung um 08:00, während die Kundin mit unbezahltem Brot an der Kasse steht
/// und ihr Mitbewohner in der Schlange: Beide Brote liegen wieder in der Auslage,
/// der Bäcker bricht ohne Malus mit „Mitakteur fehlt“ ab, und von beiden bleibt
/// nichts. Voller Lauf und Ereignissprung sind bis 10:00 gleich.
#[test]
fn move_out_leaves_no_trace() {
    let reg = test_registry();
    let eight = SimTime::at(0, 8, 0);
    // Startet den Einkauf um `start`, lässt den Mitbewohner anstehen, sobald die
    // Kundin zahlt, und meldet den Tick, in dem beide so weit sind.
    let set_up = |start: SimTime| {
        let mut shop = buy_bread_world_with(&reg, 1, START_BALANCE);
        let contract = let_flat(&mut shop, &reg);
        shop.sim.run_until(start, true);
        begin_buy(&mut shop);
        shop.run_until("Kasse", |s| {
            s.doing("checkout.pay") && s.baker_doing("checkout.pay")
        });
        let mate = add_mate_in_shop(&mut shop);
        let bakery = Binding::Place(place(&shop.sim, "bakery_floor"));
        let choice = TaskChoice {
            task_id: "test.wait_at_checkout".into(),
            bindings: BTreeMap::from([("shop".to_owned(), bakery)]),
            first_target: None,
        };
        let access = agent_access(shop.sim.world(), mate);
        begin_task(shop.sim.world_mut(), MATE, mate, choice, &access);
        settle_queues(shop.sim.world_mut());
        (shop, contract)
    };
    // Der Weg zur Kasse dauert zu jeder Startzeit gleich lang.
    let early = SimTime::at(0, 7, 40);
    let lead = set_up(early).0.sim.now() - early;
    let run = |fast: bool| {
        let (mut shop, contract) = set_up(SimTime(eight.ticks() - lead - 10));
        assert!(shop.sim.now() < eight, "{:?}", shop.sim.now());
        assert!(shop.sim.force_eviction_for_test(contract, eight));
        shop.sim.run_until(eight, fast);
        // Unmittelbar vor dem Takt ist die Lage so, wie der Test sie meint.
        let world = shop.sim.world();
        assert!(shop.doing("checkout.pay") && shop.baker_doing("checkout.pay"));
        assert_eq!(world.resource::<Joints>().len(), 1);
        assert_eq!(world.resource::<Queues>().queue_of(MATE), Some(QUEUE));
        let bag: Vec<_> = shop.items().carried_by(CUSTOMER).collect();
        assert!(matches!(bag[0].1.status, ItemStatus::Unpaid { .. }));

        shop.sim.run_until(eight + 1, fast);
        shop.events.extend(shop.sim.drain_task_events());
        assert_moved_out(&mut shop.sim, HouseholdId(1), &[CUSTOMER, MATE]);
        let display: Vec<_> = shop.items().in_object(DISPLAY).collect();
        assert!(display.iter().all(|(_, i)| i.status == ItemStatus::Owned));
        let bread: u32 = display.iter().map(|(_, i)| i.qty).sum();
        assert_eq!(bread, STOCK + 1);
        for agent in [CUSTOMER, MATE] {
            assert_eq!(shop.aborts(agent), [AbortReason::MovedOut]);
        }
        assert_eq!(
            shop.returned(),
            [(TAKEN, ReturnCause::Aborted(AbortReason::MovedOut))]
        );
        assert!(
            shop.of(CUSTOMER)
                .any(|e| matches!(e.kind, TaskEventKind::CompensationRan { .. }))
        );
        assert_eq!(shop.aborts(BAKER), [AbortReason::PartnerMissing]);
        assert!(!shop.penalized(shop.baker, "checkout.pay"));
        assert!(shop.purchases().is_empty());

        let mut hashes = vec![shop.sim.state_hash()];
        for step in 1..=24 {
            let at = eight + step * 5 * SimTime::TICKS_PER_MINUTE;
            shop.sim.run_until(at, fast);
            hashes.push(shop.sim.state_hash());
        }
        (hashes, shop.sim.drain_task_events())
    };
    assert_eq!(run(true), run(false));
}
