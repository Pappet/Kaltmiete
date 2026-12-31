//! Kassieren am Kiosk von `mini`, Samstag ab 07:58. Die Vorlage und zehn Kunden
//! hintereinander stehen in `city_headless/tests/kassieren.rs`.

use super::*;
use crate::ai::Location;
use crate::economy::Ledger;
use crate::execution::TaskEventKind;
use crate::player::tests::{START, pose, registry, stand_in};
use crate::player::{HaltReason, shop};
use crate::population::object_id;
use city_content::{PlayerStartDef, Registry};
use city_core::{Intent, LapseGoal, Vec3};

const PAY: &str = "checkout.pay";
const SHELF: &str = "kiosk_display_1";
const OPENS: SimTime = SimTime::at(5, 7, 58);
/// 40 bis 90 Spielsekunden.
const MIN: u64 = 80;
const MAX: u64 = 180;

struct Kiosk {
    sim: SimWorld,
    registry: Registry,
    id: AgentId,
    player: Entity,
    till: ObjectId,
    /// Ergebnis der letzten Bezahlung an `till`: Tick und Preis der Ware je Stück und Menge.
    paid: Vec<(SimTime, Vec<(String, u32)>)>,
    aborted: Vec<(AgentId, AbortReason)>,
}

fn kiosk_at(at: SimTime, key: Option<&str>) -> Kiosk {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(at, true);
    let start = PlayerStartDef {
        place: Some("kiosk_shop".into()),
        till: key.map(str::to_owned),
        ..START
    };
    let id = sim.spawn_player(&registry, "mini", &start).unwrap();
    sim.drain_task_events();
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    Kiosk {
        player: sim.world().resource::<AgentIndex>().0[&id],
        till: object_id("mini", "kiosk_counter_1"),
        id,
        sim,
        registry,
        paid: Vec::new(),
        aborted: Vec::new(),
    }
}

fn kiosk() -> Kiosk {
    kiosk_at(OPENS, Some("kiosk_counter_1"))
}

impl Kiosk {
    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
    }

    fn complete(&mut self, quality: f32, elapsed: u64) {
        self.send(Intent::CompleteInteraction { quality, elapsed });
    }

    fn step(&mut self) {
        self.sim.step();
        for event in self.sim.drain_task_events() {
            match event.kind {
                TaskEventKind::GoodsPaid { goods, .. } if event.object_id == Some(self.till) => {
                    self.paid.push((event.at, goods));
                }
                TaskEventKind::Aborted(reason) => {
                    self.aborted.push((event.agent, reason));
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step();
        }
    }

    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    fn take_over(&mut self) -> Vec<PlayerEventKind> {
        self.send(Intent::ChooseInteraction {
            object: self.till,
            interaction: PAY.into(),
        });
        self.step();
        self.kinds()
    }

    /// Fertigt den Kunden nach der kürzesten Zeit ab. Sonst wartet er ohne Frist vor ihm
    /// (Notiz 0066).
    fn serve(&mut self) {
        let now = self.sim.now();
        if self
            .customer()
            .is_some_and(|c| c.active && now == c.since + MIN)
        {
            self.complete(1.0, MIN);
        }
        self.step();
    }

    fn duty(&self) -> bool {
        self.sim.player_till().is_some()
    }

    fn customer(&self) -> Option<Customer> {
        self.sim.player_till()?.customer
    }

    /// Läuft bis zur nächsten Bezahlung, die er ausführt.
    fn next_customer(&mut self) -> Customer {
        for _ in 0..2 * SimTime::TICKS_PER_HOUR {
            if let Some(customer) = self.customer().filter(|c| c.active) {
                return customer;
            }
            self.step();
        }
        panic!("niemand kam");
    }

    fn at_work() -> (Self, Customer) {
        let mut k = kiosk();
        let took = k.take_over();
        assert!(
            matches!(took[..], [PlayerEventKind::AwaitingPartners { .. }]),
            "{took:?}"
        );
        let customer = k.next_customer();
        k.kinds();
        (k, customer)
    }

    /// Die andere Kasse fällt aus: Alle stehen bei ihm an.
    fn only_his_till(&mut self) {
        let world = self.sim.world_mut();
        let other = world.resource::<ObjectIndex>().0[&object_id("mini", "kiosk_counter_2")];
        let mut state = world.get_mut::<ObjectState>(other).unwrap();
        let broken = city_content::StateValue::Bool(true);
        state.values.insert("broken".into(), broken);
    }

    fn quality(&self) -> Option<u16> {
        let active = self.sim.world().get::<ActiveInteraction>(self.player);
        active.unwrap().quality
    }

    fn slot(&self, slot: &str) -> Option<AgentId> {
        let world = self.sim.world();
        let entity = world.resource::<ObjectIndex>().0[&self.till];
        let state = world.get::<ObjectState>(entity).unwrap();
        state.occupied_slots.get(slot).copied()
    }

    fn assert_conserved(&self) {
        let world = self.sim.world();
        assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
        for good in self.registry.goods.keys() {
            assert_eq!(
                world.resource::<Items>().conservation_gap(good),
                0,
                "{good}"
            );
        }
    }
}

/// Alle, die an seiner Kasse anstehen, vorn der Nächste.
fn queue(k: &Kiosk) -> Vec<AgentId> {
    let world = k.sim.world();
    let place = world.get::<Location>(k.player).unwrap().place;
    let queues = world.resource::<Queues>();
    let all = queues.at_place(place).into_iter();
    all.flat_map(|q| queues.members(q))
        .map(|m| m.agent)
        .collect()
}

/// Er kassiert ohne Zeitlimit: Die Kundin bleibt stehen, bis er fertig ist, die Schlange
/// wächst, und niemand darin gibt auf. Danach kommt einer nach dem anderen dran.
#[test]
fn ohne_zeitlimit() {
    let (mut k, customer) = Kiosk::at_work();
    assert_eq!(customer.ticks, (MIN, MAX));
    k.only_his_till();
    let mut waiting = Vec::new();
    for _ in 0..3 * SimTime::TICKS_PER_HOUR {
        k.step();
        let now = k.customer().unwrap();
        assert_eq!((now.agent, now.active), (customer.agent, true));
        assert!(now.ends_at > k.sim.now() && now.ends_at <= k.sim.now() + STEP);
        assert_eq!((k.quality(), &now.goods), (None, &customer.goods));
        let line = queue(&k);
        waiting.extend(
            line.into_iter()
                .filter(|a| !waiting.contains(a))
                .collect::<Vec<_>>(),
        );
    }
    assert!(waiting.len() >= 2, "{waiting:?}");
    let impatient = |k: &Kiosk| {
        let gave_up = [AbortReason::Impatience, AbortReason::TimeLimit];
        let mut all = k.aborted.iter();
        all.any(|(a, why)| (waiting.contains(a) || *a == customer.agent) && gave_up.contains(why))
    };
    assert!(!impatient(&k), "{:?}", k.aborted);
    let since = k.sim.now().ticks() - customer.since.ticks();
    k.complete(0.8, since);
    k.step();
    k.step();
    assert_eq!(k.paid.len(), 1, "sofort fertig");
    assert_eq!(k.slot("staff"), Some(k.id), "keine Lücke");
    for left in queue(&k) {
        let next = k.next_customer();
        let elapsed = k.sim.now().ticks() - next.since.ticks();
        k.complete(1.0, elapsed);
        k.run(MIN + 1);
        assert!(!queue(&k).contains(&next.agent), "{left:?}");
    }
    assert!(k.paid.len() > 1 && !impatient(&k), "{:?}", k.aborted);
    k.assert_conserved();
}

/// Nur solange er kassiert, steht die Zeit der Wartenden. Geht er weg oder gibt er ab, läuft
/// jede Frist weiter, und niemand bleibt hängen.
#[test]
fn danach_laufen_die_fristen_weiter() {
    for leave in [Intent::AbortInteraction, Intent::SetAutopilot(true)] {
        let (mut k, customer) = Kiosk::at_work();
        k.only_his_till();
        k.run(2 * SimTime::TICKS_PER_HOUR);
        let line = queue(&k);
        assert!(!line.is_empty());
        let deadline = |k: &Kiosk, agent: AgentId| {
            let entity = k.sim.world().resource::<AgentIndex>().0[&agent];
            let task = k.sim.world().get::<CurrentTask>(entity)?;
            let TaskPhase::Queued { until, .. } = task.phase else {
                return None;
            };
            Some((until, task.deadline))
        };
        k.send(leave);
        k.step();
        assert!(!k.duty());
        let before: Vec<_> = line.iter().map(|&a| deadline(&k, a)).collect();
        k.run(2 * STEP);
        for (agent, before) in line.iter().zip(before) {
            let now = deadline(&k, *agent);
            assert!(now.is_none() || now == before, "{before:?} {now:?}");
            // Fristen sind nah genug, dass er nicht den Rest des Tages dort steht.
            if let Some((until, _)) = now {
                assert!(until < k.sim.now() + SimTime::TICKS_PER_HOUR, "{until}");
            }
        }
        k.run(2 * SimTime::TICKS_PER_HOUR);
        let still = queue(&k);
        assert!(
            line.iter().all(|a| !still.contains(a)),
            "{line:?} {still:?}"
        );
        assert!(!still.contains(&customer.agent));
        k.assert_conserved();
    }
}

/// Verschwindet einer von beiden mittendrin, geht es für alle anderen weiter.
#[test]
fn wegzug_mitten_im_kunden() {
    for player_goes in [true, false] {
        let (mut k, customer) = Kiosk::at_work();
        k.only_his_till();
        k.run(SimTime::TICKS_PER_HOUR);
        let line = queue(&k);
        let gone = if player_goes { k.id } else { customer.agent };
        assert!(k.sim.despawn_agent(gone));
        let end = k.sim.now() + 2 * SimTime::TICKS_PER_HOUR;
        if player_goes {
            k.sim.run_until(end, true);
        } else {
            let next = k.next_customer();
            assert_ne!(next.agent, customer.agent);
            k.send(Intent::AbortInteraction);
            k.sim.run_until(end, true);
        }
        let world = k.sim.world();
        let queues = world.resource::<Queues>();
        assert!(line.iter().all(|&a| queues.queue_of(a).is_none()));
        k.assert_conserved();
    }
}

/// Wer schneller ist, wartet nur die Mindestdauer ab; wer länger braucht, ist sofort fertig.
#[test]
fn fertig() {
    for (after, ends) in [
        (10, MIN),
        (120, 120 + 1),
        (240, 240 + 1),
        (3_000, 3_000 + 1),
    ] {
        let (mut k, customer) = Kiosk::at_work();
        k.run(customer.since.ticks() + after - k.sim.now().ticks());
        k.complete(0.8, after);
        k.step();
        let now = k.customer();
        if ends > after + 1 {
            let now = now.unwrap();
            assert!(!now.active);
            assert_eq!(now.ends_at, customer.since + ends);
            assert_eq!(k.quality(), Some(800));
            // Ein zweiter Abschluss und die Automatik ändern nichts mehr.
            k.complete(0.1, 170);
            k.send(Intent::AutomateInteraction);
            k.step();
            assert_eq!(k.quality(), Some(800));
            assert_eq!(k.customer().unwrap().ends_at, customer.since + ends);
        }
        k.run(MIN);
        assert_eq!(k.paid.len(), 1, "{after}");
        assert_eq!(k.paid[0].0, customer.since + ends, "{after}");
    }
}

/// Die Automatik gibt den Rest ab: Es endet wie ohne ihn, ohne Qualität. Nach dem
/// gezogenen Ende ist sofort Schluss.
#[test]
fn automatik_mittendrin() {
    for after in [5, MAX + 40] {
        let (mut k, customer) = Kiosk::at_work();
        let drawn = {
            let till = k.sim.world().get::<Till>(k.player).unwrap();
            till.serving.unwrap().auto_end
        };
        assert!((MIN..=MAX).contains(&(drawn.ticks() - customer.since.ticks())));
        k.run(after);
        let now = k.sim.now();
        k.send(Intent::AutomateInteraction);
        k.step();
        let ends_at = drawn.max(now + 1);
        if let Some(rest) = k.customer() {
            assert_eq!((rest.ends_at, rest.active), (ends_at, false));
            assert_eq!(k.quality(), None);
            // Fertig ist er damit nicht mehr.
            k.complete(1.0, 0);
        }
        k.run(MAX);
        assert_eq!(k.paid[0].0, ends_at, "{after}");
        assert!(k.duty(), "die nächste Bezahlung führt er wieder aus");
        assert!(k.next_customer().active);
    }
}

/// Die Qualität ändert nichts an der Buchung: Konten und Waren sind danach gleich.
#[test]
fn gebucht_wird_immer_der_preis() {
    let [bad, good] = [0.0, 1.0].map(|quality| {
        let (mut k, customer) = Kiosk::at_work();
        let before = k.sim.world().resource::<Ledger>().clone();
        k.complete(quality, 100);
        k.run(MAX);
        let after = k.sim.world().resource::<Ledger>().clone();
        assert_ne!(format!("{before:?}"), format!("{after:?}"));
        assert_eq!(k.paid.len(), 1);
        k.assert_conserved();
        (customer, k.paid, format!("{after:?}"))
    });
    assert_eq!(bad, good);
}

/// Bricht er ab, geht die Ware zurück, und die Kundin trägt nichts nach. Der Dienst endet.
#[test]
fn abbruch_wie_bei_bewohnern() {
    for walks in [false, true] {
        let (mut k, customer) = Kiosk::at_work();
        k.aborted.clear();
        if walks {
            stand_in(&mut k.sim, "main_street");
        } else {
            k.send(Intent::AbortInteraction);
        }
        k.step();
        assert!(!k.duty());
        let theirs = k.aborted.iter().find(|(a, _)| *a == customer.agent);
        assert_eq!(theirs.unwrap().1, AbortReason::PartnerMissing);
        assert_eq!(k.slot("staff"), None);
        assert_eq!(k.paid, []);
        let world = k.sim.world();
        let mut held = world.resource::<Items>().carried_by(customer.agent);
        assert!(!held.any(|(_, i)| matches!(i.status, ItemStatus::Unpaid { .. })));
        k.assert_conserved();
    }
}

/// Im Dienst wartet er ohne Frist und ohne Rückruf, auch wenn lange niemand kommt.
/// Niemand sonst belegt die Kasse, und ihr Personal läuft nicht an.
#[test]
fn wartet_ohne_frist() {
    // Mittwochnachmittag ist es ruhig.
    let mut k = kiosk_at(SimTime::at(2, 14, 0), Some("kiosk_counter_1"));
    k.take_over();
    let (mut longest, mut since) = (0, k.sim.now());
    let end = k.sim.now() + 3 * SimTime::TICKS_PER_HOUR;
    while k.sim.now() < end {
        k.serve();
        assert!(k.duty());
        assert_eq!(k.slot("staff"), Some(k.id));
        // Wer hierher unterwegs wäre, hätte den Platz reserviert.
        let world = k.sim.world();
        let key = SlotKey::new(k.till, "staff".to_owned()).into();
        let holder = world.resource::<Reservations>().holder(&key);
        assert!(holder.is_none_or(|by| by == k.id), "{holder:?}");
        let called = world.resource::<AgentIndex>().0.iter().find(|&(&id, &e)| {
            let target = world.get::<CurrentTask>(e).and_then(|t| t.target.as_ref());
            id != k.id && target.is_some_and(|t| t.object_id == k.till && t.slot == "staff")
        });
        assert_eq!(called, None);
        if k.customer().is_some() {
            since = k.sim.now();
        }
        longest = longest.max(k.sim.now().ticks() - since.ticks());
    }
    let patience = k.sim.world().resource::<crate::QueueRules>();
    assert!(longest > patience.partner_wait_ticks(), "{longest}");
    // Auch kein Abbruch, nach dem er im selben Tick wieder dastünde.
    let own: Vec<_> = k.aborted.iter().filter(|(id, _)| *id == k.id).collect();
    assert!(own.is_empty(), "{own:?}");
}

/// Steht niemand mehr an, kehrt Personal um. Der Spieler bleibt.
#[test]
fn kein_rueckruf_bei_leerer_schlange() {
    let mut k = kiosk();
    k.take_over();
    let task = k.sim.player_task();
    assert!(task.is_some() && k.customer().is_none());
    let place = k.sim.world().get::<Location>(k.player).unwrap().place;
    crate::queues::recall_unneeded_staff(k.sim.world_mut(), place);
    assert_eq!(k.sim.player_task(), task);
}

/// Füllarbeit an der Theke weicht ihm ohne Malus, eine laufende Bezahlung nicht.
#[test]
fn abloesung() {
    let mut k = kiosk_at(SimTime::at(5, 8, 20), Some("kiosk_counter_1"));
    let doing = |k: &Kiosk, what: &str| {
        let world = k.sim.world();
        let by = k.slot("staff")?;
        let entity = world.resource::<AgentIndex>().0[&by];
        let active = world.get::<ActiveInteraction>(entity)?;
        (active.interaction_id == what).then_some((by, entity))
    };
    let find = |k: &mut Kiosk, what: &str| {
        for _ in 0..3 * SimTime::TICKS_PER_HOUR {
            if let Some(found) = doing(k, what) {
                return found;
            }
            k.step();
        }
        panic!("niemand an der Theke: {what}");
    };
    let (by, _) = find(&mut k, PAY);
    k.kinds();
    let answer = k.take_over();
    assert!(
        matches!(&answer[..], [PlayerEventKind::Rejected(InteractionError::SlotOccupied { by: b, .. })] if *b == by),
        "{answer:?}"
    );
    assert!(!k.duty());

    let (by, entity) = find(&mut k, "counter.serve");
    k.aborted.clear();
    let penalties = |k: &Kiosk| {
        let world = k.sim.world();
        world
            .get::<crate::TaskPenalties>(entity)
            .map(|p| p.0.clone())
    };
    let before = penalties(&k);
    let answer = k.take_over();
    assert!(
        matches!(answer[..], [PlayerEventKind::AwaitingPartners { .. }]),
        "{answer:?}"
    );
    assert!(k.duty());
    assert_eq!(k.aborted, [(by, AbortReason::Interrupted)]);
    assert_eq!(penalties(&k), before, "kein Malus");
}

/// Das Recht gilt nur mit dem Schalter, nur an dieser Kasse und nicht mit unbezahlter Ware.
#[test]
fn recht_nur_an_seiner_kasse() {
    let offers = |k: &Kiosk, object: ObjectId| {
        let mut all: Vec<_> = k
            .sim
            .player_options(object)
            .into_iter()
            .map(|o| (o.interaction, o.staff_only, o.price))
            .collect();
        all.sort();
        all
    };
    let mut k = kiosk();
    // Nichts zu bezahlen und für ihn frei.
    let pay = (PAY.to_owned(), false, Money::ZERO);
    assert!(works_at(
        k.sim.world(),
        k.player,
        k.sim.world().get::<Location>(k.player).unwrap().place
    ));
    let mine = offers(&k, k.till);
    assert_eq!(mine, [pay], "keine Füllarbeit");
    let other = object_id("mini", "kiosk_counter_2");
    k.till = other;
    let answer = k.take_over();
    assert!(
        !k.duty() && matches!(answer[..], [PlayerEventKind::Rejected(_)]),
        "{answer:?}"
    );

    let mut k = kiosk_at(OPENS, None);
    let answer = k.take_over();
    assert!(
        !k.duty() && matches!(answer[..], [PlayerEventKind::Rejected(_)]),
        "{answer:?}"
    );

    // Mit Ware in der Hand stellt er sich an wie alle.
    let mut k = kiosk_at(SimTime::at(5, 8, 5), Some("kiosk_counter_1"));
    let shop = k.sim.world().get::<Location>(k.player).unwrap().place;
    let display = {
        let world = k.sim.world();
        let mut all = world.resource::<ObjectIndex>().0.values();
        all.find_map(|&e| {
            let o = world.get::<SmartObject>(e)?;
            (o.place == shop && o.type_id == "kiosk_display").then_some(o.id)
        })
        .unwrap()
    };
    for _ in 0..2_000 {
        k.send(Intent::ChooseInteraction {
            object: display,
            interaction: "goods.take_snack".into(),
        });
        k.step();
        if k.kinds()
            .iter()
            .any(|e| matches!(e, PlayerEventKind::Started { .. }))
        {
            break;
        }
    }
    while !shop::carries_unpaid(k.sim.world(), k.id) {
        k.step();
    }
    k.kinds();
    assert!(!works_at(k.sim.world(), k.player, shop));
    let answer = k.take_over();
    assert!(
        !k.duty() && matches!(answer[..], [PlayerEventKind::Queued { .. }]),
        "{answer:?}"
    );
}

/// Kommt im Zeitraffer jemand an die Kasse, hält er, und der Spieler hat alle Zeit.
#[test]
fn zeitraffer_haelt_bei_kundschaft() {
    let halts = [true, false].map(|fast| {
        let mut k = kiosk();
        k.take_over();
        k.send(Intent::SetTimeScale(TimeScale::X20));
        k.send(Intent::SetLapse(Some(LapseGoal { until: None })));
        let end = k.sim.now() + SimTime::TICKS_PER_HOUR;
        assert_eq!(k.sim.run_until_halt(end, fast), crate::player::Stop::Halt);
        let halt = k.sim.last_halt().cloned().unwrap();
        assert_eq!(halt.reason, HaltReason::Customer);
        let customer = k.customer().unwrap();
        assert!(customer.active);
        assert_eq!(k.sim.now(), customer.since + 1);
        // Er stellt auf 1× und hat Zeit.
        k.send(Intent::SetTimeScale(TimeScale::X1));
        k.sim.run_until(k.sim.now() + SimTime::TICKS_PER_HOUR, fast);
        assert!(k.customer().unwrap().active);
        assert_eq!(k.customer().unwrap().since, customer.since);
        // Bei höherem Tempo gibt er ab, statt den Laden stundenlang aufzuhalten.
        k.send(Intent::SetTimeScale(TimeScale::X20));
        k.sim.run_until(k.sim.now() + STEP + 1, fast);
        assert!(k.customer().is_none_or(|c| c.since > customer.since));
        (halt, k.sim.state_hash())
    });
    assert_eq!(halts[0], halts[1]);

    // Schneller als 1× ohne Zeitraffer sieht er niemandem zu: Es läuft von selbst.
    let mut k = kiosk();
    k.send(Intent::SetTimeScale(TimeScale::X5));
    k.take_over();
    let customer = loop {
        k.step();
        if let Some(customer) = k.customer() {
            break customer;
        }
    };
    assert!(!customer.active && customer.ends_at <= customer.since + MAX);
    assert_eq!(k.quality(), None);
}

/// Voller Lauf und Ereignissprung rechnen dasselbe, auch über Stunden im Dienst.
#[test]
fn ereignissprung_ohne_abweichung() {
    let [fast, full] = [true, false].map(|fast| {
        let mut k = kiosk();
        k.take_over();
        let mut hashes = Vec::new();
        for part in 1..=8 {
            k.sim.run_until(OPENS + part * 1_800, fast);
            if part % 3 == 0 {
                // Bis zu einem Kunden, den er auch wirklich abschließt.
                while !k.customer().is_some_and(|c| c.active) {
                    k.sim.run_until(k.sim.now() + 20, fast);
                }
                k.complete(0.7, 100);
                k.sim.run_until(k.sim.now() + 1, fast);
                assert!(!k.customer().is_some_and(|c| c.active));
            }
            hashes.push(k.sim.state_hash());
        }
        assert!(k.duty());
        hashes
    });
    assert_eq!(fast, full);
}

/// Bricht der Kunde ab, steht der Spieler kurz ohne Task da. Der nächste Tick stellt ihn
/// wieder hin, auch im Ereignissprung.
#[test]
fn tritt_nach_einem_abbruch_wieder_an() {
    let [fast, full] = [true, false].map(|fast| {
        let (mut k, customer) = Kiosk::at_work();
        let world = k.sim.world_mut();
        let entity = world.resource::<AgentIndex>().0[&customer.agent];
        let task = world.get::<CurrentTask>(entity).unwrap().clone();
        abort_task(
            world,
            customer.agent,
            entity,
            &task,
            AbortReason::Interrupted,
        );
        let now = k.sim.now();
        assert!(k.sim.player_task().is_none() && k.duty());
        assert_eq!(k.sim.next_event_tick(now), now);
        k.sim.run_until(now + 2, fast);
        assert!(k.sim.player_task().is_some() && k.duty());
        k.sim.run_until(now + 1_800, fast);
        k.sim.state_hash()
    });
    assert_eq!(fast, full);
}

/// Der Autopilot übernimmt mitten im Kunden: Der endet, wie er ohne ihn geendet hätte.
/// Wartet der Spieler nur, bricht das Warten ab.
#[test]
fn autopilot_uebernimmt() {
    let (mut k, customer) = Kiosk::at_work();
    let drawn = k
        .sim
        .world()
        .get::<Till>(k.player)
        .unwrap()
        .serving
        .unwrap();
    k.send(Intent::SetAutopilot(true));
    k.step();
    assert!(k.sim.autopilot() && !k.duty());
    let active = k.sim.world().get::<ActiveInteraction>(k.player).unwrap();
    assert_eq!((active.ends_at, active.quality), (drawn.auto_end, None));
    k.run(MAX);
    assert_eq!(k.paid[0].0, drawn.auto_end);
    assert!(drawn.auto_end <= customer.since + MAX);
    assert_ne!(k.slot("staff"), Some(k.id));

    let mut k = kiosk();
    k.take_over();
    k.send(Intent::SetAutopilot(true));
    k.step();
    assert!(!k.duty());
    assert_ne!(k.slot("staff"), Some(k.id));
}

/// Ein Stand mitten im Kunden läuft bitgleich weiter.
#[test]
fn speichern_mitten_im_kunden() {
    let (mut k, customer) = Kiosk::at_work();
    k.run(30);
    let (mut loaded, _) = SimWorld::restore(k.sim.snapshot(), &k.registry, None).unwrap();
    assert_eq!(
        loaded.player_till().unwrap().customer,
        Some(customer.clone())
    );
    assert_eq!(loaded.state_hash(), k.sim.state_hash());
    for sim in [&mut loaded, &mut k.sim] {
        let done = Intent::CompleteInteraction {
            quality: 0.6,
            elapsed: 90,
        };
        sim.push_intent(sim.now(), done).unwrap();
        sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
    }
    assert_eq!(loaded.state_hash(), k.sim.state_hash());
}

/// Der Kiosk schließt pünktlich, auch wenn der Spieler an der Kasse stehen bleibt.
#[test]
fn ladenschluss_trotz_dienst() {
    let staff_left = |till: Option<&str>| {
        let mut k = kiosk_at(SimTime::at(5, 17, 0), till);
        if till.is_some() {
            k.take_over();
        }
        while k.sim.now() < SimTime::at(5, 20, 0) {
            k.serve();
        }
        let world = k.sim.world();
        let shop = world.get::<Location>(k.player).unwrap().place;
        let mut there = world.resource::<AgentIndex>().0.iter();
        let others = there.any(|(&id, &e)| {
            id != k.id && world.get::<Location>(e).is_some_and(|l| l.place == shop)
        });
        (others, k.duty())
    };
    assert_eq!(staff_left(None), (false, false));
    assert_eq!(staff_left(Some("kiosk_counter_1")), (false, true));
}

/// Schließt der Laden ohne Personal, bezahlt der Kunde vor dem Spieler zu Ende.
#[test]
fn ladenschluss_mitten_im_kunden() {
    let (mut k, customer) = Kiosk::at_work();
    let now = k.sim.now();
    let world = k.sim.world_mut();
    let place = world.get::<Location>(k.player).unwrap().place;
    let directory = world.resource::<crate::economy::AccountDirectory>();
    let account = directory.business_by_place[&place].clone();
    let mut businesses = world.resource_mut::<crate::business::Businesses>();
    let state = businesses.by_account.get_mut(&account).unwrap();
    state.held.clear();
    state.days.get_mut(&now.day()).unwrap().duty.clear();
    assert!(!crate::business::staffed_now(world, &account, now));
    crate::business::close_shop(world, &account, now);
    assert_eq!(k.customer(), Some(customer.clone()));
    k.run(SimTime::TICKS_PER_HOUR);
    assert!(k.customer().unwrap().active);
    k.complete(1.0, MAX);
    k.run(2);
    assert_eq!(k.paid.len(), 1);
    assert!(k.aborted.iter().all(|&(id, _)| id != customer.agent));
}

/// Lässt er jemanden über Ladenschluss und Mitternacht stehen, macht der Rest des Ladens
/// Feierabend. Der Stand lädt, und danach ist alles wieder frei.
#[test]
fn kunde_ueber_nacht() {
    let (mut k, customer) = Kiosk::at_work();
    let mut full = SimWorld::restore(k.sim.snapshot(), &k.registry, None)
        .unwrap()
        .0;
    let end = SimTime::at(6, 1, 0);
    k.sim.run_until(end, true);
    full.run_until(end, false);
    assert_eq!(k.sim.state_hash(), full.state_hash());
    assert_eq!(k.customer().unwrap().agent, customer.agent);
    let world = k.sim.world();
    let shop = world.get::<Location>(k.player).unwrap().place;
    let there: Vec<AgentId> = (world.resource::<AgentIndex>().0.iter())
        .filter(|&(_, &e)| world.get::<Location>(e).is_some_and(|l| l.place == shop))
        .map(|(&id, _)| id)
        .collect();
    let mut both = vec![k.id, customer.agent];
    both.sort();
    assert_eq!(there, both, "niemand sonst bleibt");
    // Auch nicht auf Abruf: Der Betrieb hat abgeschlossen.
    let businesses = world.resource::<crate::business::Businesses>();
    let held = businesses.by_account.values().map(|b| b.held.len());
    assert_eq!(held.sum::<usize>(), 0);
    let directory = world.resource::<crate::economy::AccountDirectory>();
    let kiosk = &businesses.by_account[&directory.business_by_place[&shop]];
    let windows = kiosk.days[&5].windows.values().flatten();
    let mut phases = windows.map(|w| w.phase);
    assert!(phases.all(|p| p == crate::business::WindowPhase::Done));

    let (mut loaded, _) = SimWorld::restore(k.sim.snapshot(), &k.registry, None).unwrap();
    assert_eq!(loaded.state_hash(), k.sim.state_hash());
    for sim in [&mut loaded, &mut k.sim] {
        let done = Intent::CompleteInteraction {
            quality: 1.0,
            elapsed: MAX,
        };
        sim.push_intent(sim.now(), done).unwrap();
        sim.run_until(SimTime::at(7, 12, 0), true);
        let world = sim.world();
        let entity = world.resource::<AgentIndex>().0[&customer.agent];
        assert_ne!(world.get::<Location>(entity).unwrap().place, shop);
    }
    assert_eq!(loaded.state_hash(), k.sim.state_hash());
    k.assert_conserved();
}

/// Nach Ladenschluss wartet in der Schlange niemand mehr ohne Ende, auch wenn er weiter
/// kassiert.
#[test]
fn schlange_nach_ladenschluss() {
    let (mut k, customer) = Kiosk::at_work();
    k.only_his_till();
    k.run(2 * SimTime::TICKS_PER_HOUR);
    let place = k.sim.world().get::<Location>(k.player).unwrap().place;
    // Heute schließt er früher, mit vollem Laden.
    let closes = SimTime::at(5, k.sim.now().hour() + 1, 0);
    let world = k.sim.world_mut();
    let directory = world.resource::<crate::economy::AccountDirectory>();
    let account = directory.business_by_place[&place].clone();
    let mut businesses = world.resource_mut::<crate::business::Businesses>();
    let today = businesses.by_account.get_mut(&account).unwrap();
    let windows = today.days.get_mut(&5).unwrap().windows.values_mut();
    for w in windows.flatten() {
        w.window.closes = closes;
    }
    k.sim.run_until(closes + 1, false);
    assert!(!crate::business::open_at(k.sim.world(), place, k.sim.now()));
    assert!(!queue(&k).is_empty(), "sonst prüft das nichts");
    k.run(2 * SimTime::TICKS_PER_HOUR);
    assert_eq!(queue(&k), []);
    assert_eq!(k.customer().map(|c| c.agent), Some(customer.agent));
    let businesses = k.sim.world().resource::<crate::business::Businesses>();
    assert!(businesses.by_account[&account].held.is_empty());
    k.assert_conserved();
}

/// Vor der Öffnung darf er an seine Kasse, aber nichts aus dem Regal nehmen.
#[test]
fn vor_der_oeffnung_nur_kassieren() {
    let options = |k: &Kiosk, key: &str| k.sim.player_options(object_id("mini", key));
    let mut k = kiosk();
    assert_eq!(options(&k, "kiosk_counter_1")[0].blocked, None);
    let closed = options(&k, SHELF);
    assert!(!closed.is_empty());
    for option in &closed {
        assert_eq!(option.blocked, Some(InteractionError::RoomInaccessible));
    }
    k.sim.run_until(SimTime::at(5, 8, 1), true);
    let open = options(&k, SHELF);
    let shut =
        |o: &crate::player::PlayerOption| o.blocked == Some(InteractionError::RoomInaccessible);
    assert!(!open.iter().any(shut), "{open:?}");
}

/// Umsehen im Raum beendet nichts.
#[test]
fn umsehen_haelt_den_dienst() {
    let mut k = kiosk();
    k.take_over();
    let eye = k.sim.inputs().player_pose.unwrap().position;
    pose(&mut k.sim, Vec3::new(eye.x + 0.5, eye.y, eye.z));
    k.step();
    assert!(k.duty());
}
