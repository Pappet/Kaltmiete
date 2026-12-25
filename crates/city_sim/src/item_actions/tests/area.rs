//! Einen Außenbereich absammeln (Issue #79): lose Stücke und Mülleimer eines
//! Raums zusammen, zwei Plätze, auch vergeblich.

use super::*;
use crate::economy::AccountDirectory;
use crate::goods::empties::EmptiesEventKind;
use crate::goods::{ItemClaims, plan_in_world as plan_goods};
use crate::objects::{
    InteractionContext, InteractionError, cancel_interaction, start_interaction_in_world,
};
use crate::test_support::set_needs;

const COLLECT: &str = "area.collect_deposit";
const SEARCH: &str = "trash_bin.search";
const AREA: ObjectId = ObjectId(921);
const TRASH: [ObjectId; 2] = [ObjectId(922), ObjectId(923)];
const MACHINE: ObjectId = ObjectId(924);
/// Dauer im Test, in Ticks.
const TICKS: u64 = 100;

fn area_registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = build_registry();
        for (good, cents) in [("empty", 25), ("spare", 8), ("keg_empty", 150)] {
            let def = reg.goods.get_mut(good).unwrap();
            def.deposit = Money(cents);
            def.tags.push("deposit".into());
        }
        // Mehr loses Leergut, als eine Tasche fasst.
        let limits = &mut reg.balance.items;
        limits.max_loose_public_room = 40;
        limits.max_loose_public_total = 40;
        reg
    })
}

/// Die Straße mit Sammelplatz und zwei Mülleimern, der Laden mit Pfandautomat.
fn street() -> Town {
    let mut town = Town::with(area_registry(), 7);
    let [street, shop, ..] = town.places;
    for (id, ty, at) in [
        (AREA, "outdoor_area", street),
        (TRASH[0], "trash_bin", street),
        (TRASH[1], "trash_bin", street),
        (MACHINE, "deposit_machine", shop),
    ] {
        town.sim.spawn_object(id, ty, at).unwrap();
    }
    for entity in town.entities.values() {
        set_needs(&mut town.sim, *entity, &[]);
    }
    town
}

impl Town {
    fn start_at(
        &mut self,
        agent: u32,
        object: ObjectId,
        interaction: &str,
    ) -> Result<SimTime, InteractionError> {
        let entity = self.entities[&agent];
        let object = self.sim.world().resource::<ObjectIndex>().0[&object];
        let ctx = InteractionContext::npc(true, false);
        let world = self.sim.world_mut();
        start_interaction_in_world(world, entity, object, interaction, None, ctx, Some(TICKS))
    }

    fn collect(&mut self, agent: u32) -> Result<SimTime, InteractionError> {
        self.start_at(agent, AREA, COLLECT)
    }

    fn slot_of(&self, agent: u32) -> &str {
        let entity = self.entities[&agent];
        &self
            .sim
            .world()
            .get::<ActiveInteraction>(entity)
            .unwrap()
            .slot
    }

    fn claim_of(&self, agent: u32) -> Option<Vec<ItemId>> {
        let claims = self.sim.world().resource::<ItemClaims>();
        claims.of(AgentId(agent)).map(|c| c.items.clone())
    }

    /// Bricht nach `passed` von [`TICKS`] ab.
    fn stop_after(&mut self, agent: u32, passed: u64) {
        let entity = self.entities[&agent];
        let start = self.sim.now();
        let world = self.sim.world_mut();
        world.resource_mut::<Clock>().now = start + passed;
        cancel_interaction(world, AgentId(agent), entity);
    }

    /// Seit dem letzten Aufruf beendete Runden: Agent, Ort und Stück.
    fn rounds(&mut self) -> Vec<(u32, PlaceId, u32)> {
        let events = self.sim.drain_empties_events().into_iter();
        let round = |kind| match kind {
            EmptiesEventKind::Collected {
                agent,
                place,
                units,
            } => Some((agent.raw(), place, units)),
            _ => None,
        };
        events.filter_map(|e| round(e.kind)).collect()
    }

    /// (Ware, Stück) bei `agent`, je Ware zusammen.
    fn holds(&self, agent: u32) -> BTreeMap<String, u32> {
        let mut held = BTreeMap::new();
        for (_, item) in self.items().carried_by(AgentId(agent)) {
            *held.entry(item.good.clone()).or_default() += item.qty;
        }
        held
    }

    /// Herrenloses auf der Straße: lose und in den Mülleimern.
    fn left_outside(&self) -> usize {
        let bins = TRASH.iter().flat_map(|&bin| self.items().in_object(bin));
        let loose = self.items().loose_in(self.places[STREET]);
        bins.chain(loose).filter(|(_, i)| i.owner.is_none()).count()
    }
}

/// Lose und in beiden Mülleimern, nach `ItemId`; Eigenes, Fremdes und Ware ohne
/// Pfand bleiben, ebenso Behälter, die nicht öffentlich sind, und der
/// Nachbarraum.
#[test]
fn collect_covers_loose_items_and_public_bins() {
    let mut town = street();
    let a = town.create("empty", 1, None, in_object(TRASH[1]));
    let b = town.drop("empty", None, STREET);
    let c = town.create("empty", 1, None, in_object(TRASH[0]));
    town.drop("apple", None, STREET);
    town.drop("empty", Some(household(1)), STREET);
    town.drop("empty", Some(household(2)), STREET);
    town.drop("empty", None, SHOP);
    let boxed = in_object(ObjectId(925));
    let street = town.places[STREET];
    town.sim
        .spawn_object(ObjectId(925), "test_box", street)
        .unwrap();
    town.create("empty", 1, None, boxed);

    let end = town.collect(1).unwrap();
    assert_eq!(town.claim_of(1), Some(vec![a, b, c]));
    town.assert_sound();
    // Was erst jetzt dazukommt, war nicht versprochen.
    let late = town.drop("empty", None, STREET);
    town.sim.run_until(end + 1, true);
    assert_eq!(town.holds(1), BTreeMap::from([("empty".into(), 3)]));
    assert_eq!(town.claim_of(1), None);
    assert_eq!(town.item(late).owner, None);
    town.assert_sound();
}

/// Der Zuschlag gilt je Stück, wie beim Mülleimer.
#[test]
fn collecting_takes_longer_with_more_items() {
    let mut town = street();
    let interaction = &area_registry().interactions[COLLECT];
    let extra = |town: &Town| {
        let world = town.sim.world();
        let area = world.resource::<ObjectIndex>().0[&AREA];
        let plan = plan_goods(world, town.entities[&1], area, interaction).unwrap();
        crate::goods::extra_ticks(interaction, &plan)
    };
    assert_eq!(extra(&town), 0);
    for _ in 0..3 {
        town.drop("empty", None, STREET);
    }
    assert_eq!(extra(&town), 3 * 5 * SimTime::TICKS_PER_SECOND);
}

/// Eine leere Zone lässt sich absuchen; was währenddessen hinfällt, bleibt
/// liegen. Ebenso, wenn nur ein Kasten daliegt, der nicht zu tragen ist. Ohne
/// freien Platz beginnt niemand.
#[test]
fn empty_area_can_be_searched_in_vain() {
    let mut town = street();
    let end = town.collect(1).unwrap();
    assert_eq!(town.claim_of(1), Some(vec![]));
    town.assert_sound();
    let late = town.drop("empty", None, STREET);
    town.sim.run_until(end + 1, true);
    assert_eq!(town.holds(1), BTreeMap::new());
    assert_eq!(town.item(late).owner, None);
    assert_eq!(town.rounds(), [(1, town.places[STREET], 0)]);
    town.assert_sound();

    let mut town = street();
    town.drop("keg_empty", None, STREET);
    town.give(1, "apple", 1, LeftHand);
    town.collect(1).unwrap();
    assert_eq!(town.claim_of(1), Some(vec![]));
    town.stop_after(1, TICKS / 2);
    assert_eq!(town.claim_of(1), None);
    assert_eq!(town.left_outside(), 1);
    assert_eq!(town.rounds(), [(1, town.places[STREET], 0)]);
    town.assert_sound();

    let mut town = street();
    town.give(1, "apple", 6, Bag);
    town.give(1, "apple", 1, LeftHand);
    town.give(1, "apple", 1, RightHand);
    let full = InteractionError::ConditionFailed(Condition::CarryFree { volume: 1 });
    assert_eq!(town.collect(1), Err(full));
}

/// Abnahme #79: Ein Abbruch nach der Hälfte bringt die Hälfte, abgerundet und
/// die kleinsten IDs zuerst; der Rest ist sofort für andere da.
#[test]
fn abort_takes_half_and_frees_the_rest() {
    let mut town = street();
    let mut all = Vec::new();
    for _ in 0..3 {
        all.push(town.drop("empty", None, STREET));
        all.push(town.create("empty", 1, None, in_object(TRASH[0])));
    }
    all.push(town.drop("empty", None, STREET));
    town.collect(1).unwrap();
    assert_eq!(town.claim_of(1).as_ref(), Some(&all));
    assert_eq!(locked_by(town.sim.world(), all[6]), Some(AgentId(1)));
    town.stop_after(1, TICKS / 2);
    assert_eq!(town.holds(1), BTreeMap::from([("empty".into(), 3)]));
    assert_eq!(town.left_outside(), 4);
    assert_eq!(town.rounds(), [(1, town.places[STREET], 3)]);
    assert_eq!(town.claim_of(1), None);
    town.assert_sound();
    town.collect(3).unwrap();
    assert_eq!(town.claim_of(3), Some(all[3..].to_vec()));
}

/// Abnahme #79: Zwei sammeln im selben Tick im selben Raum, ein dritter
/// durchsucht zugleich einen Mülleimer dort. Jede Flasche geht an genau einen,
/// und am Automaten kommt für alle zusammen genau ihr Pfandwert heraus, gleich
/// wer zuerst beginnt.
#[test]
fn simultaneous_collectors_never_share_a_bottle() {
    // Agent 1 und 3 sammeln, 2 (Haushalt von 1) durchsucht den Mülleimer.
    for order in [[1, 2, 3], [3, 2, 1], [2, 1, 3], [1, 3, 2]] {
        let mut town = street();
        let mut value = Money::ZERO;
        let mut all = BTreeSet::new();
        for n in 0..18 {
            let (good, cents) = [("empty", 25), ("spare", 8)][usize::from(n % 6 == 5)];
            let id = match n % 3 {
                0 => town.drop(good, None, STREET),
                i => town.create(good, 1, None, in_object(TRASH[i - 1])),
            };
            value += Money(cents);
            all.insert(id);
        }
        for agent in order {
            let begun = match agent {
                2 => town.start_at(2, TRASH[0], SEARCH),
                _ => town.collect(agent),
            };
            assert!(begun.is_ok(), "{order:?} {agent}: {begun:?}");
        }
        // Wer von beiden zuerst kam, hat den ersten Platz.
        let first = order.into_iter().find(|&a| a != 2).unwrap();
        for agent in [1, 3] {
            let want = if agent == first { "a" } else { "b" };
            assert_eq!(town.slot_of(agent), want);
        }
        town.assert_sound();
        let claims = [1, 2, 3].map(|a| town.claim_of(a).unwrap());
        let claimed: Vec<ItemId> = claims.concat();
        let unique: BTreeSet<ItemId> = claimed.iter().copied().collect();
        assert_eq!(unique.len(), claimed.len(), "doppelt: {claims:?}");
        assert!(unique.is_subset(&all));
        // Ein vierter findet keinen Platz mehr.
        assert!(matches!(
            town.collect(4),
            Err(InteractionError::SlotOccupied { .. })
        ));

        town.sim.run_until(town.sim.now() + TICKS + 1, true);
        town.assert_sound();
        let taken: u32 = (1..=3).flat_map(|a| town.holds(a).into_values()).sum();
        assert_eq!(taken as usize, claimed.len());
        // Der Mülleimer allein ist keine Runde.
        let mut rounds = town.rounds();
        rounds.sort_unstable();
        let place = town.places[STREET];
        let want = [1, 3].map(|a: u32| (a, place, claims[a as usize - 1].len() as u32));
        assert_eq!(rounds, want);
        assert_eq!(town.left_outside(), all.len() - claimed.len());

        // Was noch liegt, holt Agent 3 in weiteren Runden; alle geben zurück.
        let mut paid = Money::ZERO;
        paid += town.give_back(1) + town.give_back(2) + town.give_back(3);
        while town.left_outside() > 0 {
            town.go(3, STREET);
            let end = town.collect(3).unwrap();
            assert_ne!(town.claim_of(3), Some(vec![]));
            town.sim.run_until(end + 1, true);
            paid += town.give_back(3);
        }
        assert_eq!(paid, value, "{order:?}");
        let machine = town.items().in_object(MACHINE);
        let returned: u32 = machine.map(|(_, i)| i.qty).sum();
        assert_eq!(returned as usize, all.len());
        town.assert_sound();
    }
}

impl Town {
    /// Leergut am Automaten im Laden abgeben; liefert die Auszahlung.
    fn give_back(&mut self, agent: u32) -> Money {
        let shop = self.places[SHOP];
        let owner = AccountId::business("ai_test", "shop_bakery");
        let world = self.sim.world_mut();
        let mut ledger = world.resource_mut::<Ledger>();
        if ledger.balance(&owner).is_none() {
            ledger
                .open_account(owner.clone(), Money::ZERO, true)
                .unwrap();
            let mut directory = world.resource_mut::<AccountDirectory>();
            directory.business_by_place.insert(shop, owner);
        }
        let home = household(AGENTS[agent as usize - 1].1.unwrap());
        let cash = |town: &Self| town.sim.ledger().balance(&home).unwrap();
        let before = cash(self);
        self.go(agent, SHOP);
        let end = self.start_at(agent, MACHINE, "deposit.return").unwrap();
        self.sim.run_until(end + 1, true);
        cash(self) - before
    }
}

/// Verschwindet ein Mülleimer samt Inhalt (Laden mit geändertem Viertel), macht
/// der Sammler mit dem übrigen weiter, notfalls ohne einen Posten.
#[test]
fn forgotten_items_leave_the_claim() {
    let mut town = street();
    let binned = [0, 1].map(|bin| town.create("empty", 1, None, in_object(TRASH[bin])));
    let loose = town.drop("empty", None, STREET);
    town.collect(1).unwrap();
    let mut forget = |gone: &[ItemId]| {
        let mut claims = town.sim.world_mut().resource_mut::<ItemClaims>();
        claims.forget(gone);
        town.claim_of(1)
    };
    assert_eq!(forget(&binned[..1]), Some(vec![binned[1], loose]));
    assert_eq!(forget(&[binned[1], loose]), Some(vec![]));
    town.assert_sound();
}
