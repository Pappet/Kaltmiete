//! Räumung, Karton, Tafel ohne Wohnung und Wiedereinzug, meist von Hand. Der ganze Rückweg
//! im Autopilot: `city_headless/tests/raeumung.rs`.

use super::*;
use crate::execution::{AbortReason, CurrentTask, TaskEventKind};
use crate::goods::world_invariant_violations;
use crate::household::HouseholdChores;
use crate::objects::InteractionError;
use crate::player::tests::{START, registry, stand_in};
use crate::player::{MessageKind, PlayerEventKind, PlayerOption};
use crate::population::object_id;
use crate::rent::{Contract, ContractStatus, DunningStage};
use crate::test_support::place;
use city_content::{PlayerStartDef, StartDunning};
use city_core::Intent;

/// Sonntag vor der Räumung und die Räumung am Montag.
const SUNDAY: SimTime = SimTime::at(27, 10, 0);
const EVICTION: SimTime = SimTime::at(28, 8, 0);
/// Drei Wochen zu 124,25 € und 6,21 € Gebühr.
const ARREARS: Money = Money(37_896);
const RENT: Money = Money(12_425);
const DEPOSIT: Money = Money(21_300);
const FEE: Money = Money(1_000);
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

struct Tenant {
    sim: SimWorld,
    id: AgentId,
    entity: Entity,
}

/// Am Sonntag um 10:00 mit `cents` in der Kasse und drei Portionen im Kühlschrank. Er ist
/// gekündigt.
fn tenant(cents: i64) -> Tenant {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let start = PlayerStartDef {
        balance: Some(Money(cents)),
        arrears: Some(ARREARS),
        dunning: Some(StartDunning::Terminated),
        ..START
    };
    let id = sim
        .run_to_entry(&registry, "mini", &start, SUNDAY, |_| {})
        .unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    sim.drain_player_events();
    Tenant { sim, id, entity }
}

fn reload(sim: &SimWorld) -> SimWorld {
    SimWorld::restore(sim.snapshot(), &registry(), None)
        .unwrap()
        .0
}

/// Eben geräumt.
fn evicted(cents: i64) -> Tenant {
    let mut t = tenant(cents);
    t.until(EVICTION + 1);
    assert!(t.sim.player_homeless());
    t
}

impl Tenant {
    fn until(&mut self, at: SimTime) {
        self.sim.run_until(at, true);
    }

    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
    }

    fn funds(&self) -> Money {
        self.sim.player_funds().unwrap()
    }

    /// Bringt die Kasse von außen auf `wanted`.
    fn set_funds(&mut self, wanted: Money) {
        let account = Party::Account(AccountId::Household(self.sim.player_household().unwrap()));
        let outside = Party::OutsideWorld(FlowCategory::OddJobs);
        let missing = wanted - self.funds();
        let (from, to, amount) = if missing.is_positive() {
            (outside, account, missing)
        } else {
            (account, outside, Money::ZERO - missing)
        };
        let now = self.sim.now();
        self.sim
            .world_mut()
            .resource_scope(|world, mut ledger: Mut<Ledger>| {
                let mut log = world.resource_mut::<Bookings>();
                let purpose = BookingPurpose::Gig;
                post(&mut ledger, &mut log, now, from, to, amount, purpose).unwrap();
            });
        assert_eq!(self.funds(), wanted);
    }

    fn here(&self) -> PlaceId {
        self.sim.world().get::<Location>(self.entity).unwrap().place
    }

    fn is_in(&self, room: &str) -> bool {
        self.here() == place(&self.sim, room)
    }

    fn contract(&self) -> Option<&Contract> {
        let household = self.sim.player_household()?;
        self.sim.contracts().of_tenant(household)
    }

    fn option(&self, object: &str, interaction: &str) -> Option<PlayerOption> {
        let options = self.sim.player_options(object_id("mini", object));
        options.into_iter().find(|o| o.interaction == interaction)
    }

    /// Stellt sich in den Raum und beginnt.
    fn begin(&mut self, room: &str, object: &str, interaction: &str) {
        stand_in(&mut self.sim, room);
        self.sim.step();
        let option = self.option(object, interaction);
        let option = option.unwrap_or_else(|| panic!("{interaction} fehlt"));
        assert_eq!(option.blocked, None, "{interaction}");
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", object),
            interaction: interaction.into(),
        });
        self.sim.step();
        assert!(self.busy(), "{interaction} beginnt nicht");
    }

    fn act(&mut self, room: &str, object: &str, interaction: &str) {
        self.begin(room, object, interaction);
        while self.busy() {
            self.sim.step();
        }
    }

    fn busy(&self) -> bool {
        self.sim.world().get::<CurrentTask>(self.entity).is_some()
    }

    fn carried(&self, good: &str) -> u32 {
        let carried = self.sim.player_carried();
        carried
            .iter()
            .filter(|c| c.good == good)
            .map(|c| c.qty)
            .sum()
    }

    fn answers(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    /// Geld, Ware und Haushalt sind in Ordnung.
    fn check(&self) {
        assert_eq!(self.sim.ledger().conservation_gap(), Money::ZERO);
        let items = self.sim.world().resource::<Items>();
        for (good, _) in items.counters().created.keys() {
            assert_eq!(items.conservation_gap(good), 0, "{good}");
        }
        assert_eq!(world_invariant_violations(self.sim.world()), [""; 0]);
    }
}

/// Zu Hause geräumt: Er behält Haushalt und Kasse und steht im Schlafsaal. Der Vorrat liegt im
/// Karton, Getragenes hat er noch. Seine alte Pose holt ihn nicht zurück, andere gelten.
#[test]
fn geraeumt_kommt_er_in_die_notunterkunft() {
    let mut t = tenant(4_000);
    t.act("a_flat_2_room", "a_flat_2_fridge", "pantry.take");
    t.answers();
    t.until(EVICTION);
    assert!(t.is_in("a_flat_2_room"));
    t.until(EVICTION + 1);
    t.check();

    assert_eq!(t.sim.player(), Some(t.id));
    // Der Grundbedarf kommt um 08:00 wie immer, die Kaution deckt den Rückstand nicht.
    assert_eq!(t.funds(), Money(19_000));
    assert!(t.contract().is_none());
    assert!(t.is_in("shelter_dorm"));
    let to = place(&t.sim, "shelter_dorm");
    assert_eq!(t.answers(), [PlayerEventKind::Evicted { to }]);
    assert_eq!(t.carried("groceries"), 1);
    let stored = vec![("groceries".to_owned(), 2)];
    assert_eq!(t.sim.player_belongings(), (stored, FEE));
    let mail: Vec<_> = t.sim.player_messages().map(|m| m.kind.clone()).collect();
    assert!(matches!(
        mail[..],
        [
            ..,
            MessageKind::Eviction {
                arrears: ARREARS,
                ..
            },
            MessageKind::Stored { count: 2, fee: FEE }
        ]
    ));

    stand_in(&mut t.sim, "a_flat_2_room");
    t.sim.step();
    assert!(t.is_in("shelter_dorm"), "die alte Wohnung ist zu");
    stand_in(&mut t.sim, "community_hall");
    t.sim.step();
    assert!(t.is_in("community_hall"));
    stand_in(&mut t.sim, "a_stairs_0");
    t.sim.step();
    assert!(t.is_in("a_stairs_0"));
    // Der Grundbedarf läuft weiter, Miete gibt es keine.
    t.until(EVICTION + SimTime::TICKS_PER_WEEK + 1);
    assert_eq!(t.funds(), Money(34_000));
    t.check();
}

/// Mitten im Schlaf: Er wacht auf, das Bett ist frei, und der Rückblick enthält alles.
#[test]
fn raeumung_im_schlaf() {
    let mut t = tenant(4_000);
    t.until(SimTime::at(28, 1, 0));
    t.begin("a_flat_2_room", "a_flat_2_bed", "bed.sleep");
    t.until(EVICTION);
    assert!(t.busy());
    t.answers();
    t.until(EVICTION + 1);
    assert!(!t.busy() && t.is_in("shelter_dorm"));
    let to = place(&t.sim, "shelter_dorm");
    let moved_out = PlayerEventKind::Aborted(AbortReason::MovedOut);
    assert_eq!(t.answers(), [moved_out, PlayerEventKind::Evicted { to }]);
    let recap = t.sim.player_recap().unwrap();
    let last = recap.last.as_ref().unwrap();
    assert_eq!((last.until, last.closing), (EVICTION, Money(19_000)));
    t.check();
    t.act("shelter_dorm", "shelter_bed_1", "bed.sleep");
}

/// Außer Haus bleibt er, wo er ist. Was er unbezahlt an der Kasse trägt, geht einmal zurück.
#[test]
fn raeumung_ausser_haus() {
    for paying in [false, true] {
        let mut t = tenant(4_000);
        t.until(SimTime::at(28, 7, 58));
        // An einer der beiden Auslagen ist Platz.
        stand_in(&mut t.sim, "bakery_shop");
        t.sim.step();
        let free = ["bakery_display_2", "bakery_display_1"]
            .into_iter()
            .find(|shelf| {
                let option = t.option(shelf, "goods.take_bread");
                option.is_some_and(|o| o.blocked.is_none())
            });
        t.act("bakery_shop", free.unwrap(), "goods.take_bread");
        if paying {
            t.begin("bakery_shop", "bakery_counter_1", "checkout.pay");
        }
        assert_eq!(t.carried("bread"), 1);
        t.answers();
        t.until(EVICTION);
        // Bedient ihn schon jemand, kann er in diesem Augenblick bezahlt haben.
        let busy = t.busy();
        t.until(EVICTION + 1);
        assert!(t.is_in("bakery_shop"), "{paying}");
        assert_eq!(t.carried("bread"), u32::from(!busy), "{paying}");
        let answers = t.answers();
        let moved = |k: &PlayerEventKind| matches!(k, PlayerEventKind::Evicted { .. });
        assert!(!answers.iter().any(moved), "{answers:?}");
        let returned = |k: &&PlayerEventKind| matches!(k, PlayerEventKind::GoodsReturned { .. });
        assert_eq!(answers.iter().filter(returned).count(), usize::from(busy));
        t.check();
    }
}

/// Schonfrist: Wer am Tag vor der Räumung alles zahlt, auch aus dem Rest von 150 €, behält die
/// Wohnung. Eine Teilzahlung reicht nicht. Auch im letzten Tick geht es noch.
#[test]
fn schonfrist() {
    for at in [SUNDAY, EVICTION] {
        let mut t = tenant(40_000);
        t.until(at);
        t.send(Intent::PayArrears {
            amount: Money(100_000),
        });
        t.sim.step();
        // Um 08:00 kommt der Grundbedarf, und die neue Woche wird fällig.
        let monday = at == EVICTION;
        let due = if monday { RENT } else { Money::ZERO };
        let paid = PlayerEventKind::ArrearsPaid {
            paid: ARREARS,
            arrears: Money::ZERO,
        };
        assert_eq!(t.answers(), [paid]);
        let contract = t.contract().unwrap();
        assert_eq!(contract.status, ContractStatus::Active);
        assert_eq!(contract.dunning, DunningStage::None);
        assert_eq!(
            contract.arrears,
            if monday { RENT - Money(2_104) } else { due }
        );
        let is_news = |m: &crate::player::Message| matches!(m.kind, MessageKind::Reinstated { .. });
        assert!(t.sim.player_messages().any(is_news));
        t.until(EVICTION + SimTime::TICKS_PER_DAY);
        assert!(!t.sim.player_homeless());
        t.check();
    }

    let mut t = tenant(ARREARS.cents() - 1);
    t.send(Intent::PayArrears { amount: ARREARS });
    t.sim.step();
    assert_eq!(t.contract().unwrap().arrears, Money(1));
    assert_eq!(t.funds(), Money::ZERO);
    // Montag um 08:00 läge der Cent im Rest, den die Abbuchung ihm lässt.
    t.until(EVICTION + 1);
    assert!(t.sim.player_homeless());
    t.check();
}

/// Kommt das Geld erst am Morgen der Räumung, zieht der Vermieter zuerst alles ein.
#[test]
fn grundbedarf_rettet_am_letzten_morgen() {
    for (cents, homeless) in [(ARREARS.cents(), false), (ARREARS.cents() - 1, true)] {
        let mut t = tenant(cents);
        t.until(EVICTION + 1);
        assert_eq!(t.sim.player_homeless(), homeless, "{cents}");
        if homeless {
            // Behält er die Wohnung nicht, behält er sein Geld.
            assert_eq!(t.funds(), Money(cents + 15_000));
        }
        t.check();
    }
}

/// Zahlen kann nur, wer etwas schuldet und etwas hat; ein unsinniger Betrag bucht nichts.
#[test]
fn zahlen_ohne_wirkung() {
    let nothing = |arrears| PlayerEventKind::ArrearsPaid {
        paid: Money::ZERO,
        arrears,
    };
    let mut t = tenant(4_000);
    for amount in [Money::ZERO, Money(-5)] {
        t.send(Intent::PayArrears { amount });
        t.sim.step();
        assert_eq!(t.answers(), [nothing(ARREARS)]);
    }
    let mut t = tenant(0);
    t.send(Intent::PayArrears { amount: ARREARS });
    t.sim.step();
    assert_eq!(t.answers(), [nothing(ARREARS)]);
    let mut t = evicted(4_000);
    t.answers();
    t.send(Intent::PayArrears { amount: ARREARS });
    t.sim.step();
    assert!(t.answers().is_empty(), "ohne Vertrag");
    t.check();
}

/// Der Karton: Die Gebühr zahlt er einmal, und was nicht in Tasche und Hände passt, bleibt
/// darin. Fremde und leere Kartons bieten nichts an.
#[test]
fn karton_gegen_einmalige_gebuehr() {
    const BOX: &str = "community_belongings";
    let mut t = tenant(4_000);
    let owner = AccountId::Household(t.sim.player_household().unwrap());
    let fridge = object_id("mini", "a_flat_2_fridge");
    let bread = ItemChange::Create {
        good: "bread".into(),
        qty: 9,
        owner: Some(owner.clone()),
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: fridge },
        reason: crate::goods::CreateReason::Initial,
    };
    t.sim
        .world_mut()
        .resource_mut::<Items>()
        .apply(&[bread])
        .unwrap();
    let room = place(&t.sim, "a_flat_2_room");
    t.sim
        .place_loose_for_test("beer", Some(owner), room, SUNDAY);
    stand_in(&mut t.sim, "community_hall");
    t.sim.step();
    assert!(t.option(BOX, "belongings.fetch").is_none(), "noch leer");
    t.until(EVICTION + 1);
    assert!(t.is_in("community_hall"), "er war nicht zu Hause");
    assert_eq!(t.sim.player_belongings().0.len(), 3);

    let option = t.option(BOX, "belongings.fetch").unwrap();
    assert_eq!((option.price, option.blocked), (FEE, None));
    t.act("community_hall", BOX, "belongings.fetch");
    assert_eq!(t.funds(), Money(19_000) - FEE);
    // Tasche 6: drei Brote zu 2; dazu eins je Hand. Portionen haben kein Volumen.
    assert_eq!((t.carried("groceries"), t.carried("bread")), (3, 5));
    let left = PlayerEventKind::BelongingsFetched { left: 5 };
    assert!(t.answers().contains(&left));
    let option = t.option(BOX, "belongings.fetch").unwrap();
    assert_eq!(option.price, Money::ZERO);
    assert!(matches!(
        option.blocked,
        Some(InteractionError::Goods(GoodsError::NoCarrySpace { .. }))
    ));
    t.check();

    // Ohne Geld für die Gebühr bleibt alles darin.
    let mut t = evicted(0);
    t.set_funds(Money(999));
    stand_in(&mut t.sim, "community_hall");
    t.sim.step();
    let option = t.option(BOX, "belongings.fetch").unwrap();
    let needed = InteractionError::TooExpensive { needed: FEE };
    assert_eq!(option.blocked, Some(needed));
}

/// Wieder mieten: Kaution und erste Woche sofort, auf den Cent, mit neuer Vertragsnummer. Die
/// nächste Miete kommt am ersten Montag nach einer vollen Woche.
#[test]
fn wieder_mieten() {
    const BOARD: &str = "community_board";
    let mut t = tenant(4_000);
    stand_in(&mut t.sim, "community_hall");
    t.sim.step();
    assert!(
        t.option(BOARD, "home.rent").is_none(),
        "er hat eine Wohnung"
    );
    t.until(EVICTION + 1);
    let needed = DEPOSIT + RENT;
    assert_eq!(needed, Money(33_725));
    let option = t.option(BOARD, "home.rent").unwrap();
    assert_eq!(option.price, needed);
    assert_eq!(
        option.blocked,
        Some(InteractionError::TooExpensive { needed })
    );

    // Am Mittwoch hat er genau so viel.
    t.until(SimTime::at(30, 12, 0));
    t.set_funds(needed);
    let landlord = AccountId::owner("mini", "landlord_a");
    let before = t.sim.ledger().balance(&landlord).unwrap();
    t.answers();
    t.act("community_hall", BOARD, "home.rent");
    assert!(t.answers().contains(&PlayerEventKind::MovedIn));
    assert_eq!(t.funds(), Money::ZERO);
    let contract = t.contract().unwrap().clone();
    assert_eq!(contract.unit.0, "mini/a_flat_2");
    assert_eq!(contract.id, city_core::ContractId(1));
    let ledger = t.sim.ledger();
    assert_eq!(ledger.balance(&contract.deposit_account()), Some(DEPOSIT));
    // Die Nebenkosten der Woche führt er gleich ab.
    let rent = ledger.balance(&landlord).unwrap() - before;
    assert_eq!(rent, RENT - contract.utilities);
    assert_eq!((contract.stats.charges, contract.stats.on_time), (1, 1));
    let next = t.sim.player_rent().unwrap().next.unwrap();
    assert_eq!(next.due, SimTime::at(42, 8, 0));
    assert!(t.option(BOARD, "home.rent").is_none());

    // Die Wohnung gehört wieder ihm.
    stand_in(&mut t.sim, "a_flat_2_room");
    t.sim.step();
    assert!(t.is_in("a_flat_2_room"));
    let bed = t.option("a_flat_2_bed", "bed.sleep").unwrap();
    assert_eq!(bed.blocked, None);
    t.until(SimTime::at(35, 8, 0) + 1);
    assert_eq!(t.contract().unwrap().stats.charges, 1);
    t.until(SimTime::at(42, 8, 0) + 1);
    assert_eq!(t.contract().unwrap().stats.charges, 2);
    t.check();

    // Noch einmal geräumt: Die Kaution kommt zurück, und es gibt einen dritten Vertrag.
    let last = SimTime::at(49, 8, 0);
    t.set_funds(Money::ZERO);
    assert!(t.sim.force_eviction_for_test(contract.id, last));
    t.until(last + 1);
    assert!(t.sim.player_homeless() && t.is_in("shelter_dorm"));
    t.set_funds(needed);
    t.act("community_hall", BOARD, "home.rent");
    assert_eq!(t.contract().unwrap().id, city_core::ContractId(2));
    t.check();
}

/// Die Tafel gibt ohne Wohnung essfertige Portionen, bis zur nächsten Ausgabe und auch mit
/// Geld. Er isst sie auf dem Sofa im Saal. Mit Wohnung bekommt er wie jeder nur bei wenig
/// Geld, und Zutaten.
#[test]
fn tafel_mit_und_ohne_wohnung() {
    const COUNTER: &str = "food_bank_counter_1";
    let mut t = evicted(4_000);
    t.set_funds(Money(60_000));
    // Dienstag: bis Donnerstag zwei Tage zu drei Portionen und zwei in Reserve.
    t.until(SimTime::at(29, 11, 0));
    stand_in(&mut t.sim, "food_bank");
    t.sim.step();
    assert!(t.option(COUNTER, "foodbank.take").is_none());
    t.act("food_bank", COUNTER, "foodbank.take_meals");
    assert_eq!(t.carried("ready_meal"), 8);
    let option = t.option(COUNTER, "foodbank.take_meals").unwrap();
    let full = InteractionError::Goods(GoodsError::NothingNeeded);
    assert_eq!(option.blocked, Some(full));
    let given = |sim: &SimWorld| {
        let household = sim.player_household().unwrap();
        let chores = sim.world().resource::<HouseholdChores>();
        chores.counters.food_bank_portions.get(&household).copied()
    };
    assert_eq!(given(&t.sim), Some(8));

    let hunger = |t: &Tenant| t.sim.player_needs().unwrap().values["hunger"];
    let before = hunger(&t);
    t.act("community_hall", "community_sofa", "meal.eat");
    assert!(hunger(&t) > before + 40.0, "{before} → {}", hunger(&t));
    assert_eq!(t.carried("ready_meal"), 7);
    // Samstag bis Dienstag sind drei Tage.
    t.until(SimTime::at(33, 11, 0));
    t.act("food_bank", COUNTER, "foodbank.take_meals");
    assert_eq!(t.carried("ready_meal"), 11);
    t.check();

    // Mit Wohnung am selben Ort: nur unter 50 €.
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let start = PlayerStartDef {
        balance: Some(Money(4_999)),
        ..START
    };
    let tuesday = SimTime::at(1, 11, 0);
    let id = sim
        .run_to_entry(&registry, "mini", &start, tuesday, |_| {})
        .unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let mut t = Tenant { sim, id, entity };
    t.act("food_bank", COUNTER, "foodbank.take");
    // Ziel 8, drei Portionen liegen im Kühlschrank.
    assert_eq!(t.carried("food_parcel"), 5);
    assert!(t.option(COUNTER, "foodbank.take_meals").is_none());
    assert!(t.option("community_sofa", "meal.eat").is_none());
    t.set_funds(Money(5_000));
    let option = t.option(COUNTER, "foodbank.take").unwrap();
    assert!(matches!(
        option.blocked,
        Some(InteractionError::ConditionFailed(_))
    ));
    t.check();
}

/// Ein Stand mitten in der Zeit ohne Wohnung lädt und rechnet gleich weiter, auch mit Sachen im
/// Karton und nach dem Wiedereinzug.
#[test]
fn speicherstand_ohne_wohnung() {
    let mut t = evicted(33_725);
    let mut loaded = reload(&t.sim);
    let later = SimTime::at(29, 11, 0);
    loaded.run_until(later, true);
    t.until(later);
    assert_eq!(loaded.state_hash(), t.sim.state_hash());
    assert_eq!(loaded.player_belongings(), t.sim.player_belongings());

    t.act("community_hall", "community_board", "home.rent");
    let mut loaded = reload(&t.sim);
    let later = SimTime::at(43, 0, 0);
    loaded.run_until(later, true);
    t.until(later);
    assert_eq!(loaded.state_hash(), t.sim.state_hash());
}

/// Jedes Feld steht im Hash, ohne Räumung nichts.
#[test]
fn hash_der_raeumung() {
    let hash = |lodging: Lodging| {
        let mut h = StateHasher::default();
        lodging.hash_into(&mut h);
        h.finish()
    };
    assert_eq!(hash(Lodging::default()), StateHasher::default().finish());
    let base = Lodging {
        last_home: Some(PlaceId(1)),
        fee_due: false,
    };
    let other_home = Lodging {
        last_home: Some(PlaceId(2)),
        ..base.clone()
    };
    let fee = Lodging {
        fee_due: true,
        ..base.clone()
    };
    let hashes = [Lodging::default(), base, other_home, fee].map(hash);
    let distinct: std::collections::BTreeSet<u64> = hashes.into_iter().collect();
    assert_eq!(distinct.len(), 4);
}

/// Im Autopilot aus dem Schlaf geräumt: Er schläft danach in der Notunterkunft, holt Essen
/// an der Tafel und mietet, sobald das Geld reicht. Die Gebühr zahlt er nie von selbst.
///
/// Die Tafel hat am Dienstag auf (Tag 29). Hat er bis dahin eine Stelle, isst er auch am
/// Personaltisch und die Portionen erst später: Auf den Seeds 1–8 ist die erste spätestens am
/// Donnerstagmorgen dran.
#[test]
fn autopilot_ohne_wohnung() {
    let mut t = tenant(4_000);
    t.send(Intent::SetAutopilot(true));
    t.until(EVICTION + 1);
    assert!(t.sim.player_homeless());
    let flat = place(&t.sim, "a_flat_2_room");
    let (mut slept, mut fetched, mut ate) = (false, false, false);
    while t.sim.now() < SimTime::at(31, 12, 0) {
        t.until(t.sim.now() + 5 * MINUTE);
        assert_ne!(t.here(), flat);
        let active = t.sim.world().get::<ActiveInteraction>(t.entity);
        let doing = active.map(|a| a.interaction_id.clone());
        slept |= doing.as_deref() == Some("bed.sleep") && t.is_in("shelter_dorm");
        ate |= doing.as_deref() == Some("meal.eat");
        fetched |= t.sim.drain_task_events().iter().any(|e| {
            let taken = e.interaction_id.as_deref() == Some("foodbank.take_meals");
            e.agent == t.id && taken && matches!(e.kind, TaskEventKind::Arrived { .. })
        });
    }
    assert!(
        slept && fetched && ate,
        "geschlafen {slept}, geholt {fetched}, gegessen {ate}"
    );
    assert!(t.sim.player_homeless());
    assert!(t.sim.player_belongings().1 == FEE);
    t.check();
    t.set_funds(DEPOSIT + RENT);
    t.until(SimTime::at(32, 12, 0));
    assert!(!t.sim.player_homeless(), "er mietet am selben Tag");
    t.check();
}
