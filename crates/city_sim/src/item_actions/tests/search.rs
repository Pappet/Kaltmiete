//! Mülleimer durchsuchen (Issue #79): was der Plan nimmt.

use super::*;
use crate::goods::{extra_ticks, plan_in_world as plan_goods};
use city_content::GameDuration;

const SEARCH: &str = "trash_bin.search";
/// Der Mülleimer aus dem Content, auf der Straße.
const TRASH: ObjectId = ObjectId(911);

/// Zuschlag je Stück im Test, 4 s in Ticks.
const EACH: u64 = 4 * SimTime::TICKS_PER_MINUTE / 60;

/// Pfand gibt es auf `empty` (klein), `spare` (eine Hand) und `keg_empty`
/// (beide Hände).
fn search_registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = build_registry();
        for (good, cents) in [("empty", 25), ("spare", 8), ("keg_empty", 150)] {
            let def = reg.goods.get_mut(good).unwrap();
            def.deposit = Money(cents);
            def.tags.push("deposit".into());
        }
        reg
    })
}

impl Town {
    fn with_bins() -> Self {
        let mut town = Self::with(search_registry(), 7);
        let street = town.places[STREET];
        town.sim.spawn_object(TRASH, "trash_bin", street).unwrap();
        town
    }

    /// `qty` Stück als ein Posten im Objekt.
    fn put(&mut self, good: &str, qty: u32, owner: Option<AccountId>, object: ObjectId) -> ItemId {
        self.create(good, qty, owner, in_object(object))
    }

    /// Plan fürs Durchsuchen von `object` und der Zuschlag bei 4 s je Stück.
    fn search_plan(&self, agent: u32, object: ObjectId) -> Result<(GoodsPlan, u64), GoodsError> {
        let world = self.sim.world();
        let mut interaction = search_registry().interactions[SEARCH].clone();
        interaction.per_item = Some(GameDuration::Seconds(4));
        let object = world.resource::<ObjectIndex>().0[&object];
        let plan = plan_goods(world, self.entities[&agent], object, &interaction)?;
        let extra = extra_ticks(&interaction, &plan);
        Ok((plan, extra))
    }
}

/// (Posten, Stück, Platz) je Änderung; alles wird Eigentum von `owner`.
fn moves(plan: &GoodsPlan, owner: u32) -> Vec<(ItemId, u32, CarrySlot)> {
    let row = |change: &ItemChange| match change {
        ItemChange::Move {
            item,
            qty,
            to: ItemLocation::Carried { slot, .. },
            owner: Some(to),
            status: ItemStatus::Owned,
        } if *to == household(owner) => (*item, *qty, *slot),
        other => panic!("{other:?}"),
    };
    plan.changes.iter().map(row).collect()
}

/// Nur Herrenloses mit Pfand; es gehört danach dem Haushalt.
#[test]
fn search_takes_only_ownerless_empties() {
    let mut town = Town::with_bins();
    let first = town.put("empty", 1, None, TRASH);
    town.put("apple", 1, None, TRASH);
    town.put("empty", 1, Some(household(2)), TRASH);
    let second = town.put("empty", 1, None, TRASH);
    let (plan, extra) = town.search_plan(1, TRASH).unwrap();
    assert_eq!(moves(&plan, 1), [(first, 1, Bag), (second, 1, Bag)]);
    let taken: Vec<_> = plan.collected.iter().map(|h| (h.item, h.qty)).collect();
    assert_eq!(taken, [(Some(first), 1), (Some(second), 1)]);
    assert_eq!(
        (plan.bind_change, plan.payout, extra),
        (None, None, 2 * EACH)
    );
    // Ohne Haushalt gehörte es niemandem.
    assert_eq!(town.search_plan(4, TRASH), Err(GoodsError::NoHousehold));
}

/// Tasche, dann Hände; der Kasten braucht beide und bleibt sonst liegen.
#[test]
fn search_respects_what_can_be_carried() {
    let mut town = Town::with_bins();
    let crate_ = town.put("keg_empty", 1, None, TRASH);
    let pile = town.put("empty", 8, None, TRASH);
    town.give(1, "apple", 1, LeftHand);
    let (plan, extra) = town.search_plan(1, TRASH).unwrap();
    // Sechs in die Tasche, eins in die rechte Hand, das achte bleibt.
    assert_eq!(moves(&plan, 1), [(pile, 6, Bag), (pile, 1, RightHand)]);
    assert_eq!((plan.collected[0].qty, extra), (7, 7 * EACH));
    let mut items = town.items().clone();
    items.apply(&plan.changes).unwrap();
    assert_eq!(items.get(pile).unwrap().qty, 1);
    assert_eq!(items.get(pile).unwrap().owner, None);
    assert_eq!(items.carried_by(AgentId(1)).count(), 3);

    // Mit freien Händen kommt der Kasten zuerst, das übrige in die Tasche.
    let (plan, _) = town.search_plan(2, TRASH).unwrap();
    assert_eq!(moves(&plan, 1), [(crate_, 1, BothHands), (pile, 6, Bag)]);
}

/// Leer, nur anderes oder kein Platz: drei Fälle, zwei Gründe.
#[test]
fn search_names_why_it_takes_nothing() {
    let mut town = Town::with_bins();
    let nothing = Err(GoodsError::NothingToCollect);
    assert_eq!(town.search_plan(1, TRASH), nothing);
    town.put("apple", 1, None, TRASH);
    assert_eq!(town.search_plan(1, TRASH), nothing);
    assert_eq!(GoodsError::NothingToCollect.to_string(), "kein Pfand darin");
    town.put("keg_empty", 1, None, TRASH);
    town.give(1, "apple", 1, RightHand);
    let good = "keg_empty".to_owned();
    assert_eq!(
        town.search_plan(1, TRASH),
        Err(GoodsError::NoCarrySpace { good })
    );
}
