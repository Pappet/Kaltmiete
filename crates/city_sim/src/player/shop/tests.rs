//! Einkaufen im Kiosk von `mini`.

use super::super::interact::PlayerOption;
use super::super::tests::{START, pose, registry, stand_in, with_player};
use super::super::{Carried, PlayerPhase};
use super::*;
use crate::ai::agent_is_staff_at;
use crate::economy::Ledger;
use crate::objects::{ActiveInteraction, ObjectState, SmartObject};
use crate::population::object_id;
use crate::queues::Queues;
use crate::scheduler::AgentIndex;
use crate::world::SimWorld;
use city_content::{PlayerStartDef, Registry};
use city_core::rules::{Condition, Effect};
use city_core::{Intent, SimTime, TimeScale, Vec3};
use proptest::prelude::*;

use PlayerEventKind::{Aborted, DepositPaid, Finished, GoodsReturned, Queued, Rejected, Started};

const NOON: SimTime = SimTime::at(1, 12, 0);
const PAY: &str = "checkout.pay";

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

fn object_in(sim: &SimWorld, key: &str, type_id: &str) -> ObjectId {
    let at = place(sim, key);
    let world = sim.world();
    let mut all = world.resource::<ObjectIndex>().0.values();
    all.find_map(|&e| {
        let o = world.get::<SmartObject>(e)?;
        (o.place == at && o.type_id == type_id).then_some(o.id)
    })
    .unwrap()
}

struct Shop {
    sim: SimWorld,
    id: AgentId,
    player: Entity,
    display: ObjectId,
    counter: ObjectId,
}

/// Dienstagmittag im Kiosk.
fn kiosk_with(start: &PlayerStartDef) -> Shop {
    kiosk_from(&registry(), start)
}

fn kiosk_from(registry: &Registry, start: &PlayerStartDef) -> Shop {
    let (mut sim, player) = with_player(registry, start);
    sim.run_until(NOON, true);
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    Shop {
        id: sim.player().unwrap(),
        player,
        display: object_in(&sim, "kiosk_shop", "kiosk_display"),
        counter: object_id("mini", "kiosk_counter_1"),
        sim,
    }
}

fn kiosk() -> Shop {
    kiosk_with(&START)
}

impl Shop {
    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
    }

    fn choose(&mut self, object: ObjectId, interaction: &str) {
        self.send(Intent::ChooseInteraction {
            object,
            interaction: interaction.into(),
        });
    }

    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    /// Wählt und liefert die erste Antwort.
    fn answer(&mut self, object: ObjectId, interaction: &str) -> PlayerEventKind {
        self.choose(object, interaction);
        self.sim.step();
        let mut kinds = self.kinds();
        assert_eq!(kinds.len(), 1, "{kinds:?}");
        kinds.remove(0)
    }

    /// Nimmt ein Stück und wartet, bis es in der Tasche ist.
    fn take(&mut self, good: &str) {
        let interaction = format!("goods.take_{good}");
        // An der Auslage steht manchmal gerade jemand.
        for _ in 0..2_000 {
            if self.options(self.display, &interaction).blocked.is_none() {
                break;
            }
            self.sim.step();
        }
        let got = self.answer(self.display, &interaction);
        let Started { ends_at } = got else {
            panic!("{good}: {got:?}");
        };
        self.sim.run_until(ends_at + 1, true);
        assert_eq!(self.kinds(), [Finished]);
        assert!(carries_unpaid(self.sim.world(), self.id));
    }

    fn options(&self, object: ObjectId, interaction: &str) -> PlayerOption {
        let all = self.sim.player_options(object);
        all.into_iter()
            .find(|o| o.interaction == interaction)
            .unwrap()
    }

    fn balance(&self) -> Money {
        let account = AccountId::Household(self.sim.player_household().unwrap());
        self.sim
            .world()
            .resource::<Ledger>()
            .balance(&account)
            .unwrap()
    }

    /// Stück in der Tasche: unbezahlt und eigen.
    fn carried(&self) -> [u32; 2] {
        let mut sum = [0; 2];
        for (_, item) in self.sim.world().resource::<Items>().carried_by(self.id) {
            sum[usize::from(item.status == ItemStatus::Owned)] += item.qty;
        }
        sum
    }

    fn returned(&self, reason: AbortReason) -> u64 {
        let counters = self.sim.world().resource::<Items>().counters();
        let cause = ReturnCause::Aborted(reason);
        let mine = counters.returned.iter().filter(|((_, c), _)| *c == cause);
        mine.map(|(_, n)| n).sum()
    }

    /// Kein Geld bewegt, die Ware einmal zurück, nichts hängt.
    fn assert_undone(&self, before: Money, taken: u32, reason: AbortReason) {
        assert_eq!(self.balance(), before);
        assert_eq!(self.carried(), [0, 0]);
        assert_eq!(self.returned(reason), u64::from(taken), "{reason:?}");
        let world = self.sim.world();
        for good in ["snack", "groceries", "tools"] {
            assert_eq!(world.resource::<Items>().conservation_gap(good), 0);
        }
        assert!(world.get::<CurrentTask>(self.player).is_none());
        assert_eq!(world.resource::<Queues>().queue_of(self.id), None);
        assert!(!is_shopping(world));
    }

    /// Schickt das Personal nach Hause; nach dem Plan bleibt es im Dienst.
    fn send_staff_away(&mut self) {
        let shop = place(&self.sim, "kiosk_shop");
        let home = place(&self.sim, "a_flat_1_living");
        let world = self.sim.world();
        let agents = &world.resource::<AgentIndex>().0;
        let staff: Vec<AgentId> = agents
            .iter()
            .filter(|&(_, &e)| agent_is_staff_at(world, e, shop))
            .map(|(&id, _)| id)
            .collect();
        assert!(!staff.is_empty());
        let until = self.sim.now() + 6 * SimTime::TICKS_PER_HOUR;
        for id in staff {
            assert!(self.sim.park_agent_for_test(id, home, until));
        }
    }

    /// Läuft, bis `want` unter den Antworten ist.
    fn wait_for(&mut self, want: fn(&PlayerEventKind) -> bool) -> Vec<PlayerEventKind> {
        let mut seen = Vec::new();
        for _ in 0..4_000 {
            // Umsehen hält ihn in der Schlange.
            let eye = self.sim.inputs().player_pose.unwrap().position;
            let turn = (self.sim.now().ticks() % 2) as f32 * 0.01;
            pose(&mut self.sim, Vec3::new(eye.x, eye.y, 18.0 + turn));
            self.sim.step();
            seen.extend(self.kinds());
            if seen.iter().any(want) {
                return seen;
            }
        }
        panic!("kam nicht: {seen:?}");
    }
}

/// Zwei Stück nehmen, anstehen, bezahlen: ein Kauf, eigene Ware, auch draußen.
#[test]
fn einkaufen_mit_kasse() {
    let mut s = kiosk();
    let before = s.balance();
    assert_eq!(s.options(s.display, "goods.take_snack").price, Money(300));
    s.take("snack");
    s.take("groceries");
    assert_eq!(s.carried(), [2, 0], "ein Stück je Wahl");
    let pay = s.options(s.counter, PAY);
    assert_eq!(pay.price, Money(550));
    assert_eq!(pay.ticks, (80, 180));
    assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
    let seen = s.wait_for(|k| matches!(k, Finished));
    assert!(matches!(seen[..], [Started { .. }, Finished]), "{seen:?}");
    assert_eq!(s.balance(), before - Money(550));
    assert_eq!(s.carried(), [0, 2]);
    stand_in(&mut s.sim, "main_street");
    s.sim.step();
    assert_eq!(s.kinds(), []);
    assert_eq!(s.carried(), [0, 2]);
}

/// Von der Wahl an der Kasse bis zum Ende zeigt die Ansicht in jedem Tick, was
/// läuft: anstehen, warten, bezahlen, mit den Zeiten der laufenden Interaktion.
#[test]
fn anzeige_an_der_kasse() {
    let mut s = kiosk();
    s.take("snack");
    let mut goods = Carried {
        good: "snack".into(),
        qty: 1,
        unpaid: true,
    };
    assert_eq!(s.sim.player_carried(), [goods.clone()]);
    let before = s.sim.player_funds().unwrap();
    let chosen_at = s.sim.now();
    assert!(matches!(s.answer(s.counter, PAY), Queued { ahead: 0 }));
    let (mut phases, mut seen) = (Vec::new(), Vec::new());
    while !seen.contains(&Finished) {
        assert!(s.sim.now() < chosen_at + SimTime::TICKS_PER_HOUR);
        let task = s.sim.player_task();
        let shown = task.expect("zwischen Anstehen und Bezahlen keine Lücke");
        assert_eq!(shown.interaction, PAY);
        let name = match shown.phase {
            PlayerPhase::Queued { ahead, idle_at } => {
                assert_eq!((ahead, idle_at), (0, chosen_at + idle_ticks()));
                "Schlange"
            }
            PlayerPhase::AwaitingPartners { until } => {
                assert!(until >= s.sim.now());
                "wartet"
            }
            PlayerPhase::Running {
                started_at,
                ends_at,
            } => {
                let active = s.sim.world().get::<ActiveInteraction>(s.player).unwrap();
                assert_eq!((started_at, ends_at), (active.started_at, active.ends_at));
                assert!(started_at > chosen_at, "nicht der Beginn des Tasks");
                "läuft"
            }
        };
        if phases.last() != Some(&name) {
            phases.push(name);
        }
        s.sim.step();
        seen.extend(s.kinds());
    }
    assert_eq!(phases.first(), Some(&"Schlange"));
    assert_eq!(phases.last(), Some(&"läuft"));
    assert_eq!(s.sim.player_task(), None);
    assert_eq!(s.sim.player_funds(), Some(before - Money(300)));
    goods.unpaid = false;
    assert_eq!(s.sim.player_carried(), [goods]);
}

/// Das Personal geht mitten im Bezahlen: Es endet sofort und einmal mit „Mitakteur fehlt“,
/// und die Ware geht zurück. Davor wartet er nur in der Schlange, denn dran ist er erst,
/// wenn jemand an der Theke steht. Die Frist ohne Schlange prüft `joint::tests`.
#[test]
fn personal_geht_beim_bezahlen() {
    let mut s = kiosk();
    let before = s.balance();
    s.take("snack");
    s.choose(s.counter, PAY);
    s.wait_for(|k| matches!(k, Started { .. }));
    // Nur wer ihn bedient: An der zweiten Theke bezahlt gerade jemand anderes.
    let joints = s.sim.world().resource::<crate::joint::Joints>();
    let both = joints.of_agent(s.id).unwrap().1.agents();
    let clerk = both.into_iter().find(|&a| a != s.id).unwrap();
    let home = place(&s.sim, "a_flat_1_living");
    let until = s.sim.now() + SimTime::TICKS_PER_HOUR;
    assert!(s.sim.park_agent_for_test(clerk, home, until));
    s.sim.run_until(until, true);
    let kinds = s.kinds();
    let aborts = kinds.iter().filter(|k| matches!(k, Aborted(_)));
    assert!(aborts.eq([&Aborted(AbortReason::PartnerMissing)]));
    let returns = kinds.iter().filter(|k| matches!(k, GoodsReturned { .. }));
    assert_eq!((returns.count(), kinds.len()), (1, 2), "{kinds:?}");
    s.assert_undone(before, 1, AbortReason::PartnerMissing);
}

/// Was nur Personal darf, ist als solches gekennzeichnet, gleich warum es gerade
/// nicht geht. Bezahlen und Wohnen gehören nicht dazu.
#[test]
fn nur_fuer_personal() {
    const SERVE: &str = "counter.serve";
    let mut s = kiosk();
    assert!(s.options(s.counter, SERVE).staff_only);
    assert!(!s.options(s.counter, PAY).staff_only);
    assert!(!s.options(s.display, "goods.take_snack").staff_only);
    stand_in(&mut s.sim, "a_flat_2_room");
    s.sim.step();
    let serve = s.options(s.counter, SERVE);
    assert_eq!(serve.blocked, Some(InteractionError::OutOfReach));
    assert!(serve.staff_only);
    for key in ["bed", "stove", "fridge", "faucet", "toilet"] {
        let options = s
            .sim
            .player_options(object_id("mini", &format!("a_flat_2_{key}")));
        assert!(!options.is_empty() && options.iter().all(|o| !o.staff_only));
    }
    // Die Tram bringt ihn noch nirgends hin.
    let stop = object_in(&s.sim, "tram_stop", "tram_stop");
    let board = s.sim.player_options(stop);
    assert!(board.iter().all(|o| o.interaction != "tram.board"));
}

/// Pfand (Issue #79): Anzeige, Deckung und Abbuchung enthalten es, der Umsatz
/// des Kiosks nicht.
#[test]
fn pfand_an_der_kasse() {
    let mut reg = registry();
    reg.goods.get_mut("snack").unwrap().remains = Some("lemonade_empty".into());
    let start = |balance| PlayerStartDef {
        balance: Some(Money(balance)),
        ..PlayerStartDef::default()
    };
    let mut s = kiosk_from(&reg, &start(324));
    assert_eq!(s.options(s.display, "goods.take_snack").price, Money(325));
    s.take("snack");
    let refused = InteractionError::ConditionFailed(Condition::MoneyCoversGoods);
    assert_eq!(s.options(s.counter, PAY).blocked, Some(refused.clone()));
    assert_eq!(s.answer(s.counter, PAY), Rejected(refused));
    assert_eq!(s.balance(), Money(324));

    let mut s = kiosk_from(&reg, &start(325));
    let shop = AccountId::business("mini", "kiosk");
    let sold = |s: &Shop| {
        let world = s.sim.world();
        let items = world.resource::<Items>().counters();
        let state = &world.resource::<crate::business::Businesses>().by_account[&shop];
        let revenue = items.revenue.get(&shop).copied().unwrap_or(Money::ZERO);
        let snacks = items.sold.get(&(shop.clone(), "snack".to_owned()));
        let deposit = state.counters.deposit.collected;
        (revenue, deposit, snacks.copied().unwrap_or(0))
    };
    s.take("snack");
    assert_eq!(s.options(s.counter, PAY).price, Money(325));
    s.choose(s.counter, PAY);
    let before = sold(&s);
    s.wait_for(|k| matches!(k, Finished));
    assert_eq!(s.balance(), Money::ZERO);
    let after = sold(&s);
    // Andere kaufen inzwischen auch; Pfand gibt es nur auf den Imbiss.
    let snacks = after.2 - before.2;
    assert!(snacks >= 1);
    let count = u32::try_from(snacks).unwrap();
    assert_eq!(after.1 - before.1, Money(25).times(count));
    let price = |g: &str| s.sim.world().resource::<GoodsCatalog>().goods[g].price;
    let sales = &s.sim.world().resource::<Items>().counters().sold;
    let net: Money = sales
        .iter()
        .filter(|((business, _), _)| *business == shop)
        .map(|((_, good), &n)| price(good).times(u32::try_from(n).unwrap()))
        .sum();
    assert_eq!(after.0, net);
}

/// Abbruch an jeder Stelle: Die Ware geht genau einmal zurück.
#[test]
fn abbruch_an_jeder_stelle() {
    use AbortReason::PlayerAborted;
    #[derive(Clone, Copy, Debug)]
    enum At {
        Taking,
        Carrying,
        Queue,
        Counter,
    }
    for at in [At::Taking, At::Carrying, At::Queue, At::Counter] {
        for leave in [false, true] {
            let mut s = kiosk();
            let before = s.balance();
            s.take("snack");
            match at {
                At::Taking => {
                    let got = s.answer(s.display, "goods.take_snack");
                    assert!(matches!(got, Started { .. }));
                }
                At::Carrying => {}
                At::Queue => {
                    s.send_staff_away();
                    assert!(matches!(s.answer(s.counter, PAY), Queued { ahead: 0 }));
                }
                At::Counter => {
                    s.choose(s.counter, PAY);
                    s.wait_for(|k| matches!(k, Started { .. }));
                }
            }
            if leave {
                stand_in(&mut s.sim, "main_street");
            } else {
                s.send(Intent::AbortInteraction);
            }
            s.sim.step();
            let kinds = s.kinds();
            let returns = kinds.iter().filter(|k| matches!(k, GoodsReturned { .. }));
            assert_eq!(returns.count(), 1, "{at:?} {leave}: {kinds:?}");
            let aborts = kinds.iter().filter(|k| matches!(k, Aborted(PlayerAborted)));
            let running = !matches!(at, At::Carrying);
            assert_eq!(aborts.count(), usize::from(running), "{at:?} {leave}");
            s.assert_undone(before, 1, PlayerAborted);
            s.sim.run_until(s.sim.now() + 50, true);
            assert_eq!(s.kinds(), []);
            s.assert_undone(before, 1, PlayerAborted);
        }
    }
}

/// Ablehnungen vor der Kasse lassen die Ware beim Spieler.
#[test]
fn bezahlen_braucht_ware_und_geld() {
    let mut s = kiosk();
    assert!(matches!(
        s.answer(s.counter, PAY),
        Rejected(InteractionError::ConditionFailed(
            Condition::InventoryHasTag(_)
        ))
    ));
    let mut s = kiosk_with(&PlayerStartDef {
        balance: Some(Money(299)),
        ..PlayerStartDef::default()
    });
    s.take("snack");
    let refused = InteractionError::ConditionFailed(Condition::MoneyCoversGoods);
    assert_eq!(s.options(s.counter, PAY).blocked, Some(refused.clone()));
    assert_eq!(s.answer(s.counter, PAY), Rejected(refused));
    assert_eq!(s.carried(), [1, 0]);
    // In der Schlange ist er beschäftigt.
    let mut s = kiosk();
    s.take("snack");
    s.send_staff_away();
    assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
    assert_eq!(
        s.answer(s.display, "goods.take_snack"),
        Rejected(InteractionError::AgentBusy(s.id))
    );
}

/// Ist die Theke gerade belegt und wartet niemand, zählen Ware und Geld trotzdem:
/// Sonst stellte er sich an und verlöre die Ware.
#[test]
fn belegte_theke_verdeckt_den_grund_nicht() {
    let occupy = |s: &mut Shop| {
        let entity = s.sim.world().resource::<ObjectIndex>().0[&s.counter];
        let mut state = s.sim.world_mut().get_mut::<ObjectState>(entity).unwrap();
        state.occupied_slots.insert("customer".into(), AgentId(7));
    };
    let mut s = kiosk();
    occupy(&mut s);
    assert!(matches!(
        s.answer(s.counter, PAY),
        Rejected(InteractionError::ConditionFailed(
            Condition::InventoryHasTag(_)
        ))
    ));

    let mut s = kiosk_with(&PlayerStartDef {
        balance: Some(Money(299)),
        ..PlayerStartDef::default()
    });
    s.take("snack");
    occupy(&mut s);
    let refused = InteractionError::ConditionFailed(Condition::MoneyCoversGoods);
    assert_eq!(s.options(s.counter, PAY).blocked, Some(refused.clone()));
    assert_eq!(s.answer(s.counter, PAY), Rejected(refused));
    assert_eq!(s.carried(), [1, 0]);

    // Mit Geld stellt er sich an.
    let mut s = kiosk();
    s.take("snack");
    occupy(&mut s);
    assert_eq!(s.options(s.counter, PAY).blocked, None);
    assert!(matches!(s.answer(s.counter, PAY), Queued { ahead: 0 }));
}

/// Volle Schlange: Auswahl und Antwort nennen sie, die Ware bleibt.
#[test]
fn volle_schlange() {
    let mut s = kiosk();
    s.take("snack");
    s.send_staff_away();
    let queue = object_in(&s.sim, "kiosk_shop", "queue");
    let at = s.sim.now();
    let shop = place(&s.sim, "kiosk_shop");
    for i in 0..6 {
        let arrival = crate::queues::Arrival {
            at,
            agent: AgentId(9_000 + i),
            queue,
            place: shop,
            serves: PAY.into(),
            patience_until: at + 10_000,
        };
        s.sim.world_mut().resource_mut::<Queues>().arrive(arrival);
    }
    crate::queues::settle_queues(s.sim.world_mut());
    assert_eq!(s.sim.world().resource::<Queues>().len(queue), 6);
    let full = InteractionError::QueueAhead { queue };
    assert_eq!(s.options(s.counter, PAY).blocked, Some(full.clone()));
    assert_eq!(s.answer(s.counter, PAY), Rejected(full));
    assert_eq!(s.carried(), [1, 0]);
}

/// Im Lager bleibt die Ware bei ihm: gleiche Einheit, und der Laden ist offen.
/// Direkt in einen anderen Betrieb geht sie zurück.
#[test]
fn ware_nur_in_der_einheit() {
    let mut s = kiosk();
    let before = s.balance();
    s.take("snack");
    stand_in(&mut s.sim, "kiosk_storage");
    s.sim.run_until(s.sim.now() + 50, true);
    assert_eq!(s.kinds(), []);
    assert_eq!(s.carried(), [1, 0]);
    // Auch dort endet es mit dem Ladenschluss.
    let close = closing(&s);
    s.sim.run_until(close + 5, true);
    s.assert_undone(before, 1, AbortReason::ShopClosing);

    let mut s = kiosk();
    let before = s.balance();
    s.take("snack");
    stand_in(&mut s.sim, "bakery_shop");
    s.sim.step();
    s.assert_undone(before, 1, AbortReason::PlayerAborted);
}

/// Lange nichts tun, in einem Stück: Der Ereignissprung verpasst die Frist nicht.
#[test]
fn untaetig_mit_ereignissprung() {
    let runs = [false, true].map(|fast| {
        let mut s = kiosk();
        s.take("snack");
        s.send_staff_away();
        assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
        s.sim.run_until(s.sim.now() + 5_000, fast);
        let events = s.sim.drain_player_events();
        assert!(
            events
                .iter()
                .any(|e| e.kind == Aborted(AbortReason::PlayerIdle))
        );
        (events, s.sim.state_hash())
    });
    assert_eq!(runs[0], runs[1]);
}

/// Letzte Handlung, Qualität und wartende Eingaben stehen im Hash.
#[test]
fn neuer_zustand_im_hash() {
    let idle_since = |first: u64| {
        let (mut sim, _) = with_player(&registry(), &START);
        let start = sim.now();
        sim.push_intent(start + first, Intent::AbortInteraction)
            .unwrap();
        sim.push_intent(start + 2, Intent::SetTimeScale(TimeScale::X1))
            .unwrap();
        sim.run_until(start + 3, false);
        sim.state_hash()
    };
    assert_ne!(idle_since(0), idle_since(1));

    let quality = |quality: f32| {
        let mut s = kiosk();
        s.take("snack");
        s.choose(s.counter, PAY);
        s.wait_for(|k| matches!(k, Started { .. }));
        s.send(Intent::CompleteInteraction {
            quality,
            elapsed: 100,
        });
        s.sim.step();
        s.sim.state_hash()
    };
    assert_ne!(quality(0.2), quality(0.9));

    // Ohne Spieler bleibt die Eingabe liegen.
    let pending = |quality: f32, elapsed: u64| {
        let mut sim = SimWorld::new(1, &registry());
        let done = Intent::CompleteInteraction { quality, elapsed };
        sim.push_intent(sim.now(), done).unwrap();
        sim.step();
        sim.state_hash()
    };
    assert_ne!(pending(0.2, 5), pending(0.9, 5));
    assert_ne!(pending(0.2, 5), pending(0.2, 6));
}

/// Die gemeldete Qualität bestimmt die Wirkung, nicht der Zufall.
#[test]
fn qualitaet_wirkt() {
    let mut reg = registry();
    let cook = reg.interactions.get_mut("stove.cook").unwrap();
    cook.effects = vec![Effect::SetCondition {
        min: 20,
        max: 80,
        by_quality: true,
    }];
    let stove = object_id("mini", "a_flat_2_stove");
    for (quality, want) in [(0.0, 20_000), (0.5, 50_000), (1.0, 80_000)] {
        let (mut sim, _) = with_player(&reg, &START);
        sim.run_until(NOON, true);
        let choose = Intent::ChooseInteraction {
            object: stove,
            interaction: "stove.cook".into(),
        };
        sim.push_intent(sim.now(), choose).unwrap();
        sim.step();
        let done = Intent::CompleteInteraction {
            quality,
            elapsed: 1,
        };
        sim.push_intent(sim.now(), done).unwrap();
        sim.run_until(sim.now() + 15 * SimTime::TICKS_PER_MINUTE + 2, true);
        let entity = sim.world().resource::<ObjectIndex>().0[&stove];
        let state = sim.world().get::<ObjectState>(entity).unwrap();
        assert_eq!(state.condition_milli, want, "{quality}");
    }
}

/// Untätig in der Schlange: genau nach der Frist ist der Platz weg. Umsehen zählt
/// als Tun.
#[test]
fn untaetig_in_der_schlange() {
    let mut s = kiosk();
    let before = s.balance();
    s.take("snack");
    s.send_staff_away();
    assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
    s.sim.run_until(s.sim.now() + (idle_ticks() - 10), true);
    let eye = s.sim.inputs().player_pose.unwrap().position;
    let turned = s.sim.now();
    let look = Intent::PlayerPose {
        position: eye,
        yaw: 45.0,
        pitch: 0.0,
    };
    s.send(look);
    s.sim.run_until(turned + idle_ticks(), true);
    assert_eq!(s.kinds(), []);
    s.sim.step();
    let events = s.sim.drain_player_events();
    let kinds: Vec<_> = events.iter().map(|e| (e.at, &e.kind)).collect();
    let end = turned + idle_ticks();
    assert_eq!(kinds.len(), 2, "{kinds:?}");
    assert!(kinds.contains(&(end, &Aborted(AbortReason::PlayerIdle))));
    s.assert_undone(before, 1, AbortReason::PlayerIdle);
}

/// Ladenschluss des Kiosks heute.
fn closing(s: &Shop) -> SimTime {
    let shop = place(&s.sim, "kiosk_shop");
    let day = s.sim.now().day();
    let all = s.sim.business_closings(day).into_iter();
    all.filter(|&(_, p, t)| p == shop && t > s.sim.now())
        .map(|(.., t)| t)
        .min()
        .unwrap()
}

/// Bei Ladenschluss geht getragene Ware zurück, der Spieler darf bleiben. Mit und
/// ohne Ereignissprung im selben Tick.
#[test]
fn ladenschluss_mit_ware() {
    let mut at = Vec::new();
    for fast in [false, true] {
        let mut s = kiosk();
        let close = closing(&s);
        s.sim.run_until(SimTime(close.ticks() - 200), true);
        let before = s.balance();
        s.take("snack");
        s.sim.run_until(close + 5, fast);
        let events = s.sim.drain_player_events();
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(matches!(
            events[0].kind,
            GoodsReturned {
                reason: AbortReason::ShopClosing,
                ..
            }
        ));
        s.assert_undone(before, 1, AbortReason::ShopClosing);
        assert_eq!(
            place_of(s.sim.world(), s.player),
            Some(place(&s.sim, "kiosk_shop"))
        );
        assert_eq!(
            s.answer(s.display, "goods.take_snack"),
            Rejected(InteractionError::RoomInaccessible)
        );
        at.push((events[0].at, s.sim.state_hash()));
    }
    assert_eq!(at[0], at[1]);
}

/// Wer beim Schluss ansteht, wird noch bedient, solange Personal da ist.
#[test]
fn ladenschluss_in_der_schlange() {
    let mut s = kiosk();
    let close = closing(&s);
    s.sim.run_until(SimTime(close.ticks() - 60), true);
    let before = s.balance();
    s.take("snack");
    s.sim.run_until(SimTime(close.ticks() - 2), true);
    s.choose(s.counter, PAY);
    let seen = s.wait_for(|k| matches!(k, Finished | Aborted(_)));
    assert!(seen.contains(&Finished), "{seen:?}");
    assert!(s.sim.now() > close);
    assert_eq!(s.balance(), before - Money(300));
    assert_eq!(s.carried(), [0, 1]);
}

/// Steht er nach dem Schluss an und niemand ist mehr im Dienst, geht die Ware
/// sofort zurück und nicht erst mit der Höchstdauer.
#[test]
fn ladenschluss_ohne_personal() {
    let mut s = kiosk();
    let close = closing(&s);
    s.sim.run_until(SimTime(close.ticks() - 60), true);
    let before = s.balance();
    s.take("snack");
    s.send_staff_away();
    s.sim.run_until(SimTime(close.ticks() - 2), true);
    assert!(matches!(s.answer(s.counter, PAY), Queued { .. }));
    let agents: Vec<_> = {
        let index = &s.sim.world().resource::<AgentIndex>().0;
        index.values().copied().filter(|&e| e != s.player).collect()
    };
    for entity in agents {
        if s.sim
            .world()
            .get::<crate::day_plan::DayPlans>(entity)
            .is_some()
        {
            crate::test_support::off_duty(&mut s.sim, entity);
        }
    }
    s.sim.run_until(close + 2, true);
    assert!(s.kinds().contains(&Aborted(AbortReason::ShopClosing)));
    s.assert_undone(before, 1, AbortReason::ShopClosing);
}

/// Aktive Ausführung: Dauer in den Grenzen des Vertrags, Qualität gemerkt; ohne
/// `PlayerActive` und ohne laufende Interaktion ohne Wirkung.
#[test]
fn aktiv_abschliessen() {
    let (mut sim, player) = with_player(&registry(), &START);
    sim.run_until(NOON, true);
    let fridge = object_id("mini", "a_flat_2_fridge");
    let bed = object_id("mini", "a_flat_2_bed");
    let send = |sim: &mut SimWorld, intent: Intent| {
        sim.push_intent(sim.now(), intent).unwrap();
        sim.step();
    };
    let choose = |object, interaction: &str| Intent::ChooseInteraction {
        object,
        interaction: interaction.into(),
    };
    let done = |quality, elapsed| Intent::CompleteInteraction { quality, elapsed };
    let active = |sim: &SimWorld| sim.world().get::<ActiveInteraction>(player).cloned();

    send(&mut sim, done(1.0, 10));
    assert!(active(&sim).is_none());
    send(&mut sim, choose(bed, "bed.sleep"));
    let before = active(&sim).unwrap();
    send(&mut sim, done(1.0, 10));
    let after = active(&sim).unwrap();
    assert_eq!((after.ends_at, after.quality), (before.ends_at, None));
    send(&mut sim, Intent::AbortInteraction);

    // Eine Zutat holen und kochen (15 bis 30 Minuten).
    send(&mut sim, choose(fridge, "pantry.take"));
    sim.run_until(sim.now() + 60, true);
    let stove = object_id("mini", "a_flat_2_stove");
    let (min, max) = (15 * 120, 30 * 120);
    for (elapsed, want) in [(1, min), (2_000, 2_000), (99_999, max)] {
        send(&mut sim, choose(stove, "stove.cook"));
        let started = active(&sim).unwrap().started_at;
        let plain = sim.state_hash();
        send(&mut sim, done(7.0, elapsed));
        let got = active(&sim).unwrap();
        assert_eq!((got.ends_at, got.quality), (started + want, Some(1000)));
        assert_ne!(sim.state_hash(), plain);
        send(&mut sim, Intent::AbortInteraction);
    }
    // Zu spät gemeldet: endet im nächsten Tick, und die Wirkung kommt.
    send(&mut sim, choose(stove, "stove.cook"));
    let started = active(&sim).unwrap().started_at;
    sim.run_until(started + min + 1, true);
    assert!(active(&sim).is_some());
    let now = sim.now();
    send(&mut sim, done(0.5, 1));
    assert_eq!(active(&sim).unwrap().ends_at, now + 1);
    sim.run_until(now + 2, true);
    assert!(active(&sim).is_none());
    let events = sim.drain_player_events();
    assert_eq!(events.last().unwrap().kind, Finished);
}

/// An der Kasse endet es für beide gemeinsam, nie später als vorgesehen.
#[test]
fn aktiv_an_der_kasse() {
    let mut s = kiosk();
    s.take("snack");
    s.choose(s.counter, PAY);
    s.wait_for(|k| matches!(k, Started { .. }));
    let get = |s: &Shop| s.sim.world().get::<ActiveInteraction>(s.player).cloned();
    let before = get(&s).unwrap();
    for (elapsed, latest) in [(9_999, before.ends_at), (1, before.started_at + 80)] {
        s.send(Intent::CompleteInteraction {
            quality: 1.0,
            elapsed,
        });
        s.sim.step();
        let ends_at = get(&s).unwrap().ends_at;
        assert_eq!(ends_at, latest);
        let world = s.sim.world();
        let agents = world.resource::<AgentIndex>().0.values();
        let mut both = agents.filter_map(|&e| world.get::<ActiveInteraction>(e));
        assert!(both.all(|a| a.object_id != before.object_id || a.ends_at == ends_at));
    }
    s.wait_for(|k| matches!(k, Finished));
    assert_eq!(s.carried(), [0, 1]);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Beliebige Eingaben: Jede Wahl bekommt genau eine erste Antwort, jedes genommene
    /// Stück ist bezahlt, zurück oder in der Hand, das Geld stimmt, und mit
    /// Ereignissprung kommt dasselbe heraus. Die Invarianten der Waren prüft jeder
    /// Tick selbst.
    #[test]
    fn beliebige_eingaben(steps in prop::collection::vec((0u8..9, 1u64..400), 1..40)) {
        let mut hashes = Vec::new();
        for fast in [false, true] {
            let mut s = kiosk();
            let before = s.balance();
            let mut taken = 0;
            let mut seen = Vec::new();
            let mut choices = Vec::new();
            for &(what, wait) in &steps {
                if what <= 4 {
                    choices.push(s.sim.now());
                }
                match what {
                    0 | 1 => s.choose(s.display, "goods.take_snack"),
                    2 => s.choose(s.display, "goods.take_groceries"),
                    3 | 4 => s.choose(s.counter, PAY),
                    5 => s.send(Intent::AbortInteraction),
                    6 => stand_in(&mut s.sim, "main_street"),
                    7 => stand_in(&mut s.sim, "kiosk_shop"),
                    _ => s.send(Intent::CompleteInteraction { quality: 0.5, elapsed: wait }),
                }
                s.sim.run_until(s.sim.now() + wait, fast);
                seen.extend(s.sim.drain_player_events());
            }
            // `Started` nach dem Anstehen ist keine erste Antwort. Zwischen zwei
            // Eingaben liegt mindestens ein Tick, „abgebrochen“ als einzige Antwort
            // kommt hier also nicht vor.
            let mut waiting = false;
            let mut answers = Vec::new();
            for e in &seen {
                match e.kind {
                    Rejected(_) => answers.push(e.at),
                    Queued { .. } | PlayerEventKind::AwaitingPartners { .. } if !waiting => {
                        answers.push(e.at);
                        waiting = true;
                    }
                    Started { .. } if !std::mem::take(&mut waiting) => answers.push(e.at),
                    Aborted(_) => waiting = false,
                    _ => {}
                }
            }
            prop_assert_eq!(answers, choices);
            let mut back = 0;
            let mut running = None;
            for e in &seen {
                match &e.kind {
                    Started { .. } => running = Some(e.interaction.starts_with("goods.take")),
                    Finished if running == Some(true) => taken += 1,
                    GoodsReturned { qty, .. } => back += qty,
                    _ => {}
                }
            }
            let [unpaid, owned] = s.carried();
            prop_assert_eq!(taken, unpaid + owned + back);
            prop_assert_eq!(s.balance() == before, owned == 0);
            for good in ["snack", "groceries"] {
                prop_assert_eq!(s.sim.world().resource::<Items>().conservation_gap(good), 0);
            }
            prop_assert_eq!(s.sim.ledger().conservation_gap(), Money::ZERO);
            hashes.push(s.sim.state_hash());
        }
        prop_assert_eq!(hashes[0], hashes[1]);
    }
}

mod deposit;
