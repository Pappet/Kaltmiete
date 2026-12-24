//! Mülleimer durchsuchen (Issue #79): was der Plan nimmt, und der Anspruch auf
//! das Leergut, solange die Interaktion läuft.

use super::*;
use crate::ai::agent_access;
use crate::economy::AccountDirectory;
use crate::execution::{
    BeginOutcome, CurrentTask, TaskChoice, TaskEvent, TaskEventKind, abort_for_test, begin_task,
};
use crate::goods::{Claim, ItemClaims, extra_ticks, plan_in_world as plan_goods};
use crate::objects::{InteractionContext, cancel_interaction};
use crate::reservations::Reservations;
use crate::tasks::Binding;
use crate::test_support::{aborted, set_needs};
use city_content::GameDuration;

const SEARCH: &str = "trash_bin.search";
/// Der Mülleimer aus dem Content, auf der Straße.
const TRASH: ObjectId = ObjectId(911);
/// Testtyp mit zwei Slots, je Slot eine Interaktion: So sammeln zwei zugleich
/// aus demselben Bestand.
const WIDE: ObjectId = ObjectId(912);
const SEARCH_LEFT: &str = "test.search_left";
/// Sammeln und dabei unbezahlte Ware bezahlen.
const SEARCH_PAY: &str = "test.search_pay";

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
        let mut left = reg.interactions[SEARCH].clone();
        left.id = SEARCH_LEFT.into();
        left.tags = vec![SEARCH_LEFT.into()];
        left.actors[0].slot = "left".into();
        // Die Ladeprüfung lässt das Bezahlen daneben nicht zu; ein Abschluss,
        // der scheitert, obwohl der Plan aufgeht, braucht es.
        let mut pay = reg.interactions[SEARCH].clone();
        pay.id = SEARCH_PAY.into();
        pay.tags = vec![SEARCH_PAY.into()];
        pay.effects.push(Effect::PayForGoods);
        let mut wide = reg.objects["trash_bin"].clone();
        wide.id = "test_wide_bin".into();
        let mut slot = wide.slots[0].clone();
        slot.id = "left".into();
        slot.offset.0 = 1.0;
        wide.slots.push(slot);
        for interaction in [left, pay] {
            wide.interactions.push(interaction.id.clone());
            reg.insert_interaction(interaction).unwrap();
        }
        reg.objects.insert(wide.id.clone(), wide);
        reg.load_tasks_str(TASKS).unwrap();
        reg
    })
}

/// Je Interaktion ein Task mit dem Behälter als Eingabe.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.go_search",
            inputs: ["bin"],
            steps: [ Interact(id: "trash_bin.search", at: "$bin") ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.go_search_left",
            inputs: ["bin"],
            steps: [ Interact(id: "test.search_left", at: "$bin") ],
            max_duration: Hours(1),
        ),
        Task(
            id: "test.go_search_pay",
            inputs: ["bin"],
            steps: [ Interact(id: "test.search_pay", at: "$bin") ],
            max_duration: Hours(1),
        ),
    ],
)
"#;

impl Town {
    fn with_bins() -> Self {
        let mut town = Self::with(search_registry(), 7);
        let street = town.places[STREET];
        for (id, ty) in [(TRASH, "trash_bin"), (WIDE, "test_wide_bin")] {
            town.sim.spawn_object(id, ty, street).unwrap();
        }
        for entity in town.entities.values() {
            set_needs(&mut town.sim, *entity, &[]);
        }
        town
    }

    /// `n` einzelne leere Dosen, herrenlos.
    fn litter(&mut self, n: usize, object: ObjectId) -> Vec<ItemId> {
        (0..n).map(|_| self.put("empty", 1, None, object)).collect()
    }

    fn object(&self, id: ObjectId) -> Entity {
        self.sim.world().resource::<ObjectIndex>().0[&id]
    }

    /// Beginnt ohne Task für genau `ticks`.
    fn search_for(&mut self, agent: u32, object: ObjectId, ticks: u64) {
        let (entity, object) = (self.entities[&agent], self.object(object));
        let ctx = InteractionContext::npc(true, false);
        self.sim
            .start_interaction_with_duration(entity, object, SEARCH, ctx, Some(ticks))
            .unwrap();
    }

    fn active_until(&self, agent: u32) -> SimTime {
        let active = self
            .sim
            .world()
            .get::<ActiveInteraction>(self.entities[&agent]);
        active.unwrap().ends_at
    }

    /// Beginnt `task` mit `binding`, ohne Bewertung.
    fn send(&mut self, agent: u32, task: &str, name: &str, binding: Binding) -> BeginOutcome {
        let entity = self.entities[&agent];
        let access = agent_access(self.sim.world(), entity);
        let choice = TaskChoice {
            task_id: task.to_owned(),
            bindings: BTreeMap::from([(name.to_owned(), binding)]),
            first_target: None,
        };
        begin_task(
            self.sim.world_mut(),
            AgentId(agent),
            entity,
            choice,
            &access,
        )
    }

    fn fetch(&mut self, agent: u32, item: ItemId) -> BeginOutcome {
        self.send(agent, PICK_UP, "object", Binding::Item(item))
    }

    fn claim(&self, agent: u32) -> Option<&Claim> {
        self.sim.world().resource::<ItemClaims>().of(AgentId(agent))
    }

    fn claimed(&self, agent: u32) -> Vec<ItemId> {
        self.claim(agent)
            .map(|c| c.items.clone())
            .unwrap_or_default()
    }

    /// Posten bei `agent`, die seinem Haushalt gehören.
    fn owned_by(&self, agent: u32) -> Vec<ItemId> {
        let home = household(AGENTS[agent as usize - 1].1.unwrap());
        let held = self.items().carried_by(AgentId(agent));
        held.filter(|(_, i)| i.owner == Some(home.clone()))
            .map(|(id, _)| id)
            .collect()
    }

    /// Herrenlose Posten im Objekt.
    fn left_in(&self, object: ObjectId) -> Vec<ItemId> {
        let inside = self.items().in_object(object);
        inside
            .filter(|(_, i)| i.owner.is_none())
            .map(|(id, _)| id)
            .collect()
    }

    /// Ein Tick, danach gelten alle Invarianten.
    fn tick(&mut self) -> Vec<TaskEvent> {
        self.sim.step();
        self.assert_sound();
        self.sim.drain_task_events()
    }

    /// Bis niemand aus `agents` mehr einen Task hat.
    fn until_idle(&mut self, agents: &[u32]) -> Vec<TaskEvent> {
        let mut events = self.sim.drain_task_events();
        let limit = self.sim.now() + SimTime::TICKS_PER_HOUR;
        while agents.iter().any(|a| {
            self.sim
                .world()
                .get::<CurrentTask>(self.entities[a])
                .is_some()
        }) {
            assert!(self.sim.now() < limit, "endet nicht: {events:?}");
            events.extend(self.tick());
        }
        events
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

// ---------------------------------------------------------------------------
// Anspruch
// ---------------------------------------------------------------------------

/// Zwei kommen im selben Tick am Behälter mit zwei Slots an. Die kleinere
/// `AgentId` beansprucht, was sie tragen kann, die andere den Rest; niemand
/// bekommt etwas doppelt, egal wer zuerst aufbrach.
#[test]
fn two_searchers_share_the_bin_by_agent_id() {
    for order in [[1, 3], [3, 1]] {
        let mut town = Town::with_bins();
        let all = town.litter(10, WIDE);
        let bin = Binding::Object(WIDE);
        for agent in order {
            town.go(agent, LIVING);
            let task = if agent == 1 {
                "test.go_search"
            } else {
                "test.go_search_left"
            };
            let begun = town.send(agent, task, "bin", bin);
            assert!(matches!(begun, BeginOutcome::Travelling { .. }));
        }
        assert_eq!(town.claimed(1), []);
        let mut arrived = None;
        while arrived.is_none() {
            town.tick();
            let both = [1, 3].map(|a| town.claim(a).map(|c| c.from));
            assert_eq!(both[0], both[1], "gleiche Ankunft");
            arrived = both[0];
        }
        assert_eq!(town.claimed(1), all[..8]);
        assert_eq!(town.claimed(3), all[8..]);
        let holder = |item| locked_by(town.sim.world(), item);
        assert_eq!(holder(all[7]), Some(AgentId(1)));
        assert_eq!(holder(all[8]), Some(AgentId(3)));
        town.until_idle(&[1, 3]);
        assert_eq!(town.left_in(WIDE), []);
        assert_eq!(count(&town, 1), 8);
        assert_eq!(count(&town, 3), 2);
        assert!(town.sim.world().resource::<ItemClaims>().0.is_empty());
    }
}

/// Eigene Stück bei `agent`; in der Tasche fallen gleiche zusammen.
fn count(town: &Town, agent: u32) -> u32 {
    let owned = town.owned_by(agent);
    owned.iter().map(|&id| town.item(id).qty).sum()
}

/// Der Mülleimer aus dem Content hat einen Slot.
#[test]
fn second_searcher_finds_no_slot() {
    let mut town = Town::with_bins();
    let all = town.litter(10, TRASH);
    let bin = Binding::Object(TRASH);
    let begun = town.send(1, "test.go_search", "bin", bin);
    assert!(matches!(begun, BeginOutcome::Interacting { .. }));
    let second = town.send(3, "test.go_search", "bin", bin);
    assert_eq!(second, BeginOutcome::SlotTaken);
    assert_eq!(town.claimed(3), []);
    town.until_idle(&[1]);
    assert_eq!(town.left_in(TRASH), all[8..]);
}

/// Ein Abbruch bringt den Anteil der verstrichenen Zeit, abgerundet und die
/// kleinsten IDs zuerst. Der Rest liegt herrenlos da und ist wieder frei.
#[test]
fn abort_takes_the_share_of_the_time() {
    for (passed, taken) in [(0, 0), (24, 0), (25, 1), (50, 2), (99, 3), (100, 4)] {
        let mut town = Town::with_bins();
        let all = town.litter(4, TRASH);
        town.search_for(1, TRASH, 100);
        assert_eq!(town.claimed(1), all);
        let entity = town.entities[&1];
        let start = town.sim.now();
        let world = town.sim.world_mut();
        world.resource_mut::<Clock>().now = start + passed;
        cancel_interaction(world, AgentId(1), entity);
        assert_eq!(town.left_in(TRASH), all[taken..], "nach {passed}");
        assert_eq!(count(&town, 1) as usize, taken);
        assert_eq!(town.claim(1), None);
        assert_eq!(locked_by(town.sim.world(), all[3]), None);
        town.assert_sound();
    }
    // Endet die Interaktion früher, zählt das neue Ende; ohne Dauer nichts.
    for (length, taken) in [(50, 2), (0, 0)] {
        let mut town = Town::with_bins();
        let all = town.litter(4, TRASH);
        town.search_for(1, TRASH, 100);
        let (entity, start) = (town.entities[&1], town.sim.now());
        let world = town.sim.world_mut();
        let mut active = world.get_mut::<ActiveInteraction>(entity).unwrap();
        active.ends_at = start + length;
        world.resource_mut::<Clock>().now = start + 25;
        cancel_interaction(world, AgentId(1), entity);
        assert_eq!(town.left_in(TRASH), all[taken..], "Dauer {length}");
    }
}

/// Derselbe Anteil, wenn ein Task mitten im Durchsuchen abbricht.
#[test]
fn aborted_task_keeps_its_share() {
    let mut town = Town::with_bins();
    let all = town.litter(8, TRASH);
    let begun = town.send(1, "test.go_search", "bin", Binding::Object(TRASH));
    let BeginOutcome::Interacting { ends_at } = begun else {
        panic!("{begun:?}");
    };
    let start = town.sim.now();
    let half = (ends_at.ticks() - start.ticks()).div_ceil(2);
    for _ in 0..half {
        town.tick();
    }
    assert_eq!(town.claimed(1), all);
    let entity = town.entities[&1];
    abort_for_test(town.sim.world_mut(), entity, AbortReason::Interrupted);
    assert_eq!((count(&town, 1), town.left_in(TRASH).len()), (4, 4));
    assert_eq!(town.claim(1), None);
    town.tick();
}

/// Ein gescheiterter Abschluss nimmt nichts, obwohl der Anteil dann alles wäre:
/// Die Ware ist teurer als die Kasse.
#[test]
fn failed_completion_takes_nothing() {
    let mut town = Town::with_bins();
    let all = town.litter(4, WIDE);
    let ware = unpaid(&mut town, 1, "portion", 100, Bag);
    let (street, bakery) = (town.places[STREET], town.item(ware).owner.clone());
    let bakery = bakery.unwrap();
    let world = town.sim.world_mut();
    // Der Task sichert die Ware nicht ab, sie bleibt nach dem Abbruch liegen.
    world.insert_resource(crate::goods::CraftedGoodsForTest);
    let mut ledger = world.resource_mut::<Ledger>();
    ledger
        .open_account(bakery.clone(), Money::ZERO, true)
        .unwrap();
    let mut directory = world.resource_mut::<AccountDirectory>();
    directory.business_by_place.insert(street, bakery);

    town.send(1, "test.go_search_pay", "bin", Binding::Object(WIDE));
    assert_eq!(town.claimed(1), all);
    let end = town.active_until(1);
    town.sim.run_until(end + 1, false);
    let events = town.sim.drain_task_events();
    let reason = aborted(&events).map(|(_, reason)| reason);
    assert_eq!(reason, Some(AbortReason::InsufficientFunds), "{events:?}");
    assert_eq!(town.left_in(WIDE), all);
    assert_eq!(town.owned_by(1), []);
    assert_eq!(town.claim(1), None);
}

/// Beanspruchtes hebt niemand auf: nicht, wer daneben steht, und nicht, wer im
/// selben Tick erst dorthin aufbräche.
#[test]
fn claimed_items_cannot_be_picked_up() {
    let mut town = Town::with_bins();
    let all = town.litter(2, TRASH);
    let begun = town.send(1, "test.go_search", "bin", Binding::Object(TRASH));
    assert!(matches!(begun, BeginOutcome::Interacting { .. }));

    // Daneben: der Start selbst.
    assert_eq!(town.fetch(3, all[0]), BeginOutcome::SlotTaken);
    let entity = town.entities[&3];
    let matcher = InteractionMatch::Id(PICK_UP);
    let (target, _) = target_at_item(town.sim.world(), entity, all[0], matcher, None).unwrap();
    let npc = ExecutionMode::Npc;
    let refused = start(town.sim.world_mut(), entity, &target, all[0], npc);
    let by = AgentId(1);
    let reserved = InteractionError::ItemReserved { item: all[0], by };
    assert_eq!(refused, Err(reserved));

    // Von anderswo: der Aufbruch, ohne dass eine Reservierung entsteht.
    town.go(3, LIVING);
    assert_eq!(town.fetch(3, all[1]), BeginOutcome::SlotTaken);
    assert!(town.sim.world().resource::<Reservations>().is_empty());
    let home = Binding::Place(town.places[LIVING]);
    let choice = TaskChoice {
        task_id: "test.go_then_pick".into(),
        bindings: BTreeMap::from([
            ("place".to_owned(), home),
            ("item".to_owned(), Binding::Item(all[1])),
        ]),
        first_target: None,
    };
    let access = agent_access(town.sim.world(), entity);
    let world = town.sim.world_mut();
    let begun = begin_task(world, AgentId(3), entity, choice, &access);
    assert_eq!(begun, BeginOutcome::Aborted(AbortReason::ItemGone));
    town.assert_sound();

    town.until_idle(&[1]);
    assert_eq!(count(&town, 1), 2);
}

/// Wer schon unterwegs ist, um ein Stück zu holen, bekommt es auch: Der
/// Anspruch lässt es aus, und das Aufheben geht auf, obwohl daneben gesucht
/// wird.
#[test]
fn reserved_items_stay_out_of_the_claim() {
    for from in [LIVING, STREET] {
        let mut town = Town::with_bins();
        let all = town.litter(3, TRASH);
        town.go(3, from);
        town.fetch(3, all[1]);
        assert_eq!(locked_by(town.sim.world(), all[1]), Some(AgentId(3)));
        town.send(1, "test.go_search", "bin", Binding::Object(TRASH));
        assert_eq!(town.claimed(1), [all[0], all[2]]);
        let events = town.until_idle(&[1, 3]);
        assert_eq!(aborted(&events), None);
        let finished = |e: &&TaskEvent| e.kind == TaskEventKind::Finished;
        assert_eq!(events.iter().filter(finished).count(), 2);
        assert_eq!((count(&town, 1), count(&town, 3)), (2, 1));
        assert_eq!(town.left_in(TRASH), []);
    }
    // Ist alles reserviert, gibt es nichts zu nehmen.
    let mut town = Town::with_bins();
    let only = town.litter(1, TRASH)[0];
    town.go(3, LIVING);
    town.fetch(3, only);
    let refused = town.search_plan(1, TRASH);
    assert_eq!(refused, Err(GoodsError::NothingToCollect));
    assert!(town.search_plan(3, TRASH).is_ok());
}

/// Verschwindet der Suchende, bleibt alles liegen und ist wieder frei.
#[test]
fn despawn_releases_the_claim() {
    let mut town = Town::with_bins();
    let all = town.litter(3, TRASH);
    town.send(1, "test.go_search", "bin", Binding::Object(TRASH));
    for _ in 0..30 {
        town.tick();
    }
    assert_eq!(town.claimed(1), all);
    assert!(town.sim.despawn_agent(AgentId(1)));
    assert_eq!(town.claim(1), None);
    assert_eq!(town.left_in(TRASH), all);
    town.tick();
    let begun = town.send(3, "test.go_search", "bin", Binding::Object(TRASH));
    assert!(matches!(begun, BeginOutcome::Interacting { .. }));
    assert_eq!(town.claimed(3), all);
}

/// Inhalt, beanspruchte Posten und Beginn stehen im Hash.
#[test]
fn claim_and_contents_are_in_the_hash() {
    let world = |posts: usize, claim: &[u32], from: u64| {
        let mut town = Town::with_bins();
        let all = town.litter(posts, TRASH);
        let mut claims = town.sim.world_mut().resource_mut::<ItemClaims>();
        if !claim.is_empty() {
            let items = claim.iter().map(|&i| all[i as usize]).collect();
            claims.claim(AgentId(1), items, SimTime(from));
        }
        town.sim.state_hash()
    };
    let hashes = BTreeSet::from([
        world(2, &[], 0),
        world(3, &[], 0),
        world(3, &[0], 0),
        world(3, &[1], 0),
        world(3, &[0, 1], 0),
        world(3, &[1, 0], 0),
        world(3, &[0], 1),
    ]);
    assert_eq!(hashes.len(), 7);
    assert_eq!(world(3, &[0], 1), world(3, &[0], 1));
}

/// Jeder Widerspruch eines Anspruchs ist ein Verstoß.
#[test]
fn broken_claims_are_reported() {
    let found = |break_it: fn(&mut Town, &[ItemId])| {
        let mut town = Town::with_bins();
        let all = town.litter(2, TRASH);
        town.search_for(1, TRASH, 100);
        town.assert_sound();
        break_it(&mut town, &all);
        world_invariant_violations(town.sim.world()).join("; ")
    };
    fn claims(town: &mut Town) -> bevy_ecs::change_detection::Mut<'_, ItemClaims> {
        town.sim.world_mut().resource_mut::<ItemClaims>()
    }
    type Case = (fn(&mut Town, &[ItemId]), &'static str);
    let cases: [Case; 7] = [
        (|t, _| drop(claims(t).release(AgentId(1))), "ohne Anspruch"),
        (
            |t, _| claims(t).0.get_mut(&AgentId(1)).unwrap().items.clear(),
            "ohne Posten",
        ),
        (
            |t, all| {
                let claim = claims(t).0[&AgentId(1)].clone();
                claims(t).0.insert(AgentId(2), claim);
                assert_eq!(all.len(), 2);
            },
            "mehrfach gesperrt",
        ),
        (
            |t, _| {
                let from = SimTime(0);
                let items = vec![ItemId(999)];
                claims(t).0.insert(AgentId(1), Claim { items, from });
            },
            "den es nicht gibt",
        ),
        (
            |t, _| {
                let mine = t.put("empty", 1, Some(household(1)), TRASH);
                claims(t).0.get_mut(&AgentId(1)).unwrap().items.push(mine);
            },
            "mit Eigentümer",
        ),
        (
            |t, _| {
                let other = t.litter(1, TRASH);
                claims(t).claim(AgentId(2), other, SimTime(0));
            },
            "der nichts tut",
        ),
        (
            |t, all| {
                let mut reservations = t.sim.world_mut().resource_mut::<Reservations>();
                reservations
                    .reserve(AgentId(3), all[0], SimTime(9))
                    .unwrap();
            },
            "mehrfach gesperrt",
        ),
    ];
    for (break_it, text) in cases {
        let found = found(break_it);
        assert!(found.contains(text), "{text}: {found}");
    }
}
